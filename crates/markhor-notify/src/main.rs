// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-notify — the notification daemon. Owns org.freedesktop.Notifications
//! on the session bus (so a real `notify-send` works), records history to
//! disk, DRAWS stacked banner windows top-right (5 s expiry, click to
//! dismiss — a daemon that only records is a failure), and provides the
//! Notice Center panel (history + Clear All) toggled from the panel
//! clock or `markhor-notify gui`.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

use markhor_theme::LiveTheme;

type Conn = markhor_x11::Conn;

/// v0.0.19 entrance motion: shared markhor_appkit::Entrance on
/// markhor-theme split duration tokens (0/instant under Reduce Motion).
use markhor_appkit::Entrance;

/// (alpha, offset) for this frame. Reduce Motion is read live
/// from the current metrics, so toggling it mid-entrance (live
/// theme reload) settles the surface instantly.
fn entrance_frame(e: Option<&Entrance>, m: &markhor_theme::Metrics) -> (f64, f64) {
    match e {
        Some(e) if m.fade_on() => { e.note_frame(); (e.alpha(), e.offset(m)) }
        _ => (1.0, 0.0),
    }
}

fn entrance_active(e: Option<&Entrance>, m: &markhor_theme::Metrics) -> bool {
    m.fade_on() && e.map(|e| e.active() && e.due(m.frame_interval_ms(false))).unwrap_or(false)
}

/// v0.0.67 Notice Center scrollbar geometry, shared by
/// painting and the press hit-test so they can never disagree
/// (the markhor-player v0.0.66 pattern). The thumb was
/// affordance-only before: wheel was the only way to scroll
/// the Center, unlike macOS and unlike Files/Photos/Player
/// after v0.0.65/v0.0.66. Row units throughout: `visible`
/// rows on screen of `total`, scrolled `off` rows.
struct CenterScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: usize,
}

fn center_scrollbar(h: i32, total: usize, visible: usize, off: usize) -> Option<CenterScrollbar> {
    if visible == 0 || total <= visible {
        return None;
    }
    let max_off = total - visible;
    let track_y = 74;
    let track_h = (h - 90).max(0);
    if track_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible as i32, max_off as i32, off.min(max_off) as i32);
    // Thumb painted 6 px wide at the panel's right edge.
    Some(CenterScrollbar { track_x: CENTER_W - 10, track_y, track_h, thumb_y, thumb_h, max_off })
}

/// v0.0.67 scrollbar thumb drag: row offset for a pointer
/// that grabbed the thumb `grab_offset` px below its top.
/// Delegates to the shared appkit math (v0.0.65) in row
/// units, so the grab offset is preserved (no jump; a plain
/// click on the thumb changes nothing) and the thumb tracks
/// the pointer 1:1. Pure.
fn center_sb_drag_offset(pointer_y: i32, grab_offset: i32, track_y: i32, track_h: i32, thumb_h: i32, max_off: usize) -> usize {
    markhor_appkit::scrollbar_drag_scroll(pointer_y, grab_offset, track_y, track_h, thumb_h, max_off as i32).max(0) as usize
}

/// v0.0.67 scrollbar track click (the scrollbar_click
/// token): "position" jumps proportionally, "page" pages one
/// visible screen of rows towards the click. Shared appkit
/// math in row units. Pure.
fn center_sb_click_offset(y: i32, track_y: i32, track_h: i32, current: usize, max_off: usize, page_rows: usize, position: bool) -> usize {
    markhor_appkit::scrollbar_click_scroll(y, track_y, track_h, current as i32, max_off as i32, page_rows as i32, position).max(0) as usize
}

fn default_urgency() -> u8 { 1 }

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Notif {
    id: u32,
    app: String,
    summary: String,
    body: String,
    icon: String,
    time: String,
    /// freedesktop urgency hint: 0 low, 1 normal, 2 critical.
    #[serde(default = "default_urgency")]
    urgency: u8,
    /// (key, label) action pairs; "default" is the
    /// whole-banner click, the rest are buttons.
    #[serde(default)]
    actions: Vec<(String, String)>,
    /// R8: epoch seconds, so the Center can date old
    /// entries (time alone read as today forever).
    #[serde(default)]
    epoch: i64,
    /// R8: freedesktop `transient` hint — banner only,
    /// never recorded in history.
    #[serde(default)]
    transient: bool,
    /// R8: `suppress-sound` hint.
    #[serde(default)]
    suppress_sound: bool,
}

/// S8-004: notification markup to plain text. We do NOT
/// advertise body-markup (the multiline renderer has no
/// rich spans), but clients send <b>/<i>/<a> anyway and it
/// must never show literally. Tags drop, <br> breaks,
/// entities decode.
/// R25: bound a notification's fields. A D-Bus sender
/// could hand over MBs of summary/body/actions, which
/// landed in banner layout and the history file verbatim.
fn cap_notif(n: &mut Notif) {
    let cap = |s: &mut String, max: usize| {
        if s.chars().count() > max {
            *s = s.chars().take(max).collect();
        }
    };
    cap(&mut n.app, 128);
    cap(&mut n.summary, 512);
    cap(&mut n.body, 4096);
    cap(&mut n.icon, 512);
    n.urgency = n.urgency.min(2);
    n.actions.truncate(8);
    for (k, v) in &mut n.actions {
        cap(k, 128);
        cap(v, 128);
    }
}

fn strip_markup(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('>') else {
            out.push_str(&rest[i..]);
            rest = "";
            break;
        };
        let tag = rest[i + 1..i + j].trim().to_lowercase();
        if tag == "br" || tag == "br/" || tag == "/p" {
            out.push('\n');
        }
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out.replace("&lt;", "<").replace("&gt;", ">")
        .replace("&quot;", "\"").replace("&apos;", "'")
        .replace("&#39;", "'").replace("&amp;", "&")
}

/// freedesktop actions are a flat [key, label, key, label…].
fn parse_actions(flat: &[String]) -> Vec<(String, String)> {
    flat.chunks_exact(2)
        .filter(|c| !c[0].is_empty())
        .map(|c| (c[0].clone(), if c[1].is_empty() { c[0].clone() } else { c[1].clone() }))
        .collect()
}

/// Expiry in ms, 0 = never. Spec: -1 = server default,
/// 0 = never expire. Critical never auto-expires on the
/// default either (S8-004: a critical alert vanished in 5 s).
fn effective_expire(expire_ms: i32, urgency: u8) -> i32 {
    match expire_ms {
        0 => 0,
        n if n > 0 => n,
        _ => match urgency { 2 => 0, 0 => 4000, _ => 5000 },
    }
}

fn action_buttons(n: &Notif) -> Vec<(String, String)> {
    n.actions.iter().filter(|(k, _)| k != "default")
        .take(3).cloned().collect()
}

/// r300fix2 batch B banner vertical layout (pure):
/// the app/summary/body text block and the icon are
/// centred in the card's content area (card minus the
/// 40 px action-button row). Root cause of "banner
/// text not y-centred": the painter pinned app at
/// y=4, summary at y=20, body at y=42 and the icon at
/// y=16 whatever the card height — a one-line banner's
/// ink sat ~9 px above centre with ~26 px of empty
/// card below it. Line boxes: app 16, summary 20,
/// 2 px gap, then the measured wrapped body height.
const BANNER_APP_H: f64 = 16.0;
const BANNER_SUMMARY_H: f64 = 20.0;
const BANNER_BODY_GAP: f64 = 2.0;
const BANNER_ICON: f64 = 36.0;
const BANNER_BUTTONS_H: f64 = 40.0;

fn banner_block_h(body_h: Option<f64>) -> f64 {
    BANNER_APP_H + BANNER_SUMMARY_H
        + body_h.map(|b| BANNER_BODY_GAP + b).unwrap_or(0.0)
}

/// (icon_y, app_y, summary_y, body_y), card-local.
fn banner_content_ys(card_h: f64, buttons: bool, body_h: Option<f64>)
    -> (f64, f64, f64, f64) {
    let content_h = card_h - if buttons { BANNER_BUTTONS_H } else { 0.0 };
    let block_h = banner_block_h(body_h);
    // Centre the block; a clamped/overfull card keeps a
    // sane top pad instead of negative offsets.
    let top = ((content_h - block_h) / 2.0).max(8.0);
    let icon_y = (top + (block_h - BANNER_ICON) / 2.0).max(8.0);
    (icon_y, top, top + BANNER_APP_H,
     top + BANNER_APP_H + BANNER_SUMMARY_H + BANNER_BODY_GAP)
}

/// Button row rects (card-local), shared by paint + press.
fn action_rects(w: i32, h: i32, count: usize) -> Vec<(i32, i32, i32, i32)> {
    if count == 0 { return Vec::new(); }
    let lay = markhor_appkit::banner_layout(w as f64);
    let (x0, gap, bh) = (lay.text_x as i32, 8, 28);
    let avail = lay.text_w as i32;
    let bw = (avail - gap * (count as i32 - 1)) / count as i32;
    (0..count as i32)
        .map(|i| (x0 + i * (bw + gap), h - 38, bw, bh))
        .collect()
}

/// Notice Center geometry (owner screenshot, 2026-12-17).
/// Cards used to be one fixed 76 px box on an 84 px pitch with
/// the app/time line pinned at y+54 whatever the body did, so
/// a one-line body left a measured 16.5 px ink gap above the
/// meta line (a blank line) while a two-line body's ink
/// actually overlapped the meta ink by 0.5 px — and at large
/// text the card (88 px) was taller than its pitch (84 px).
/// A card is now sized from its own wrapped body: line boxes
/// measured from the real font (Pango layout height, so the
/// leading is inside the box and heights depend only on the
/// line count, never on which letters have descenders),
/// row_padding_y above/below, and one spacing_xs of extra
/// separation before the meta line. At the defaults (small
/// 10, line box 17) that is a 65 px one-line card with an
/// 8 px body-ink-to-meta-ink gap, 82 px for two lines and
/// 48 px with no body; cards keep spacing_sm between them.
const CENTER_W: i32 = 380; // §3.5 Notice Center panel (R8: was 360 while the window was 380 — a 20px unpainted strip and the scrollbar at x=370 sat outside the press hit-test, so drag/track-click were dead)
const CENTER_TOP: i32 = 74;
const CENTER_ICON: f64 = 32.0;

/// §6.1 Notice Center grouping: notifications grouped by
/// app, groups ordered by their newest entry, entries
/// newest-first inside a group. Input is oldest-first
/// history; output is indices into it, display order.
/// Pure so paint, hit-testing and scroll all share it.
fn group_by_app(apps: &[String]) -> Vec<usize> {
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, app) in apps.iter().enumerate().rev() {
        match groups.iter_mut().find(|(a, _)| a == app) {
            Some((_, idx)) => idx.push(i),
            None => groups.push((app.clone(), vec![i])),
        }
    }
    groups.into_iter().flat_map(|(_, idx)| idx).collect()
}

/// R8: Center meta time — HH:MM today, "Mon 29 Dec
/// 14:05" before that. Pure given now-parts.
fn center_time_label(n: &Notif, now: Option<&markhor_core::LocalParts>) -> String {
    if n.epoch <= 0 { return n.time.clone(); }
    let Some(p) = markhor_core::local_time_parts_at(n.epoch) else {
        return n.time.clone();
    };
    let same_day = now.map(|q| q.y == p.y && q.m == p.m && q.d == p.d)
        .unwrap_or(false);
    if same_day {
        markhor_core::fmt_clock(p.h, p.mi, None) // R278
    } else {
        const MON: [&str; 12] = ["Jan","Feb","Mar","Apr","May","Jun",
            "Jul","Aug","Sep","Oct","Nov","Dec"];
        format!("{} {} {}",
            MON[(p.m.saturating_sub(1) % 12) as usize], p.d,
            markhor_core::fmt_clock(p.h, p.mi, None))
    }
}

#[derive(Clone, Copy, Debug)]
struct CenterCard {
    /// Card height in px (the pitch adds spacing_sm).
    h: i32,
    card_x: f64,
    card_w: f64,
    icon_x: f64,
    /// Icon top, card-local: the icon is centred on the card
    /// whatever its height (it was pinned at y+22, the centre
    /// of the old fixed card only).
    icon_y: f64,
    text_x: f64,
    text_w: f64,
    /// One measured line box at small_font_size.
    line_h: f64,
    title_y: f64,
    /// Body layout origin, card-local; None when the body is
    /// empty, so no blank line is reserved for it.
    body_y: Option<f64>,
    meta_y: f64,
}

fn center_card_layout(ctx: &cairo::Context, m: &markhor_theme::Metrics, body: &str) -> CenterCard {
    // Horizontal: spacing_md card inset from the panel, the
    // same spacing_md inside the card before the icon and
    // after the text, spacing_sm between icon and text.
    // Defaults: card 12..368, icon 24, text 64..356 (the old
    // text left edge, with the right inset now equal to the
    // left instead of 8 against 10).
    let inset = m.spacing_md.max(0) as f64;
    let card_x = inset;
    let card_w = (CENTER_W as f64 - 2.0 * inset).max(0.0);
    let icon_x = card_x + inset;
    let text_x = icon_x + CENTER_ICON + m.spacing_sm.max(0) as f64;
    let text_w = (card_x + card_w - inset - text_x).max(40.0);
    let line_h = markhor_render::text_size(
        ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, "Ag").1.max(1.0);
    let pad = m.row_padding_y.max(0) as f64;
    let title_y = pad;
    // Title and body boxes touch: each box already carries
    // the font's leading, which is the ~5 px ink gap the old
    // card had there. The meta line gets spacing_xs more so
    // it reads as its own line without floating away.
    let (body_y, after_body) = if body.trim().is_empty() {
        (None, title_y + line_h)
    } else {
        let (body_h, _, _) = markhor_render::wrapped_text_height(
            ctx, text_w, &m.font_family, m.small_font_size,
            markhor_render::Weight::Normal, body, 2);
        let y = title_y + line_h;
        (Some(y), y + body_h.max(line_h))
    };
    let meta_y = after_body + m.spacing_xs.max(0) as f64;
    let h = (meta_y + line_h + pad).ceil() as i32;
    CenterCard {
        h,
        card_x,
        card_w,
        icon_x,
        icon_y: (h as f64 - CENTER_ICON) / 2.0,
        text_x,
        text_w,
        line_h,
        title_y,
        body_y,
        meta_y,
    }
}

/// Rows the scrollbar should treat as one screen, from the
/// real card heights (newest first): the largest scroll
/// offset is the first one whose remaining cards fit the
/// viewport, and `total - that offset` is what the shared
/// row-unit scrollbar math needs for its thumb and its max
/// to both be right. Pure.
fn center_visible_rows(heights: &[i32], viewport_h: i32, gap: i32) -> usize {
    let total = heights.len();
    if total == 0 {
        return 1;
    }
    let mut remaining: i32 = heights.iter().sum::<i32>() + gap * (total as i32 - 1).max(0);
    let mut max_off = total - 1;
    for (off, h) in heights.iter().enumerate() {
        if remaining <= viewport_h {
            max_off = off;
            break;
        }
        remaining -= h + gap;
    }
    (total - max_off).max(1)
}

/// Card tops for the rows that fit from `off`, panel-local.
/// A row is shown whole or not at all (as before), except
/// the first, so a very short screen still shows one card.
/// Pure.
fn center_row_tops(heights: &[i32], off: usize, panel_h: i32, gap: i32) -> Vec<(usize, i32)> {
    let bottom = panel_h - gap;
    let mut tops = Vec::new();
    let mut y = CENTER_TOP;
    for (i, h) in heights.iter().enumerate().skip(off) {
        if !tops.is_empty() && y + h > bottom {
            break;
        }
        tops.push((i, y));
        y += h + gap;
    }
    tops
}

/// Clear All rect, shared by painting and the press hit-test
/// (they disagreed before: painted 27 px tall, hit 24, and
/// neither grew with large text, so the label ellipsised at
/// font 17). Width from the measured label plus the appkit
/// button's row_padding_x insets — exactly the old 80 px at
/// the defaults — height the button_height token, floored so
/// the ink always keeps selection_padding_y above and below.
fn clear_all_rect(ctx: &cairo::Context, m: &markhor_theme::Metrics) -> (i32, i32, i32, i32) {
    let size = m.small_font_size + 1.0;
    let (tw, _) = markhor_render::text_size(ctx, &m.font_family, size, markhor_render::Weight::Normal, "Clear All");
    let (_, _, _, ink_h, _, _, _) = markhor_render::text_ink(ctx, &m.font_family, size, markhor_render::Weight::Normal, "Clear All");
    let w = tw.ceil() as i32 + 2 * m.row_padding_x.max(0);
    let h = m.button_height.max(ink_h.ceil() as i32 + 2 * m.selection_padding_y.max(0));
    (CENTER_W - m.spacing_lg.max(0) - w, 12, w, h)
}

fn gray_aa(ctx: &cairo::Context) {
    let mut fo = cairo::FontOptions::new().unwrap();
    fo.set_antialias(cairo::Antialias::Gray);
    ctx.set_font_options(&fo);
}

/// Notice Center header, panel-local. The Clear All label is
/// ink-centred in its rect with the shared
/// draw_text_box_vcenter — it used to be the one hand-rolled
/// button in the shell that placed the Pango layout origin
/// spacing_sm below the rect top, which put the ink 12 px
/// from the top edge and 3 px from the bottom (owner: "text
/// is too down"). The shared appkit button was never wrong;
/// this call site bypassed it.
fn paint_center_header(ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, held_label: &str, total: usize) {
    gray_aa(ctx);
    markhor_render::draw_text(ctx, 18.0, 14.0, &m.font_family, m.heading_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), "Notice Center");
    // Clear All only when there is something to clear;
    // otherwise the header carries the count/hint instead.
    if total > 0 {
        let (bx, by, bw, bh) = clear_all_rect(ctx, m);
        markhor_render::fill_rounded(ctx, bx as f64, by as f64, bw as f64, bh as f64, m.control_radius, t.colors.c(&t.colors.surface).with_alpha(0.8));
        markhor_render::draw_text_box_vcenter(ctx, bx as f64, by as f64, bw as f64, bh as f64, &m.font_family, m.small_font_size + 1.0, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), "Clear All", true);
    }
    if !held_label.is_empty() {
        // R8: Focus modes held banners too but the header
        // only ever named Do Not Disturb.
        markhor_render::draw_text(ctx, 18.0, 44.0, &m.font_family, m.small_font_size + 1.0, markhor_render::Weight::Normal, t.colors.c(&t.colors.accent), held_label);
    }
}

/// One notification card, card-local (y = 0 is the card top),
/// laid out by [`center_card_layout`].
fn paint_center_card(ctx: &cairo::Context, icons: &mut markhor_render::IconCache, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, n: &Notif, c: &CenterCard) {
    gray_aa(ctx);
    markhor_render::fill_rounded(ctx, c.card_x, 0.0, c.card_w, c.h as f64, m.radius_lg, t.colors.c(&t.colors.surface).with_alpha(0.75));
    icons.draw_icon_app(ctx, &n.icon, &n.app, "", c.icon_x, c.icon_y, CENTER_ICON);
    markhor_render::draw_text_box_vcenter(ctx, c.text_x, c.title_y, c.text_w, c.line_h, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &n.summary, false);
    if let Some(body_y) = c.body_y {
        markhor_render::draw_text_multiline(ctx, c.text_x, body_y, c.text_w, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &n.body, 2, false);
    }
    // Boxed (ellipsised) so a long app name cannot run past
    // the card's right inset.
    markhor_render::draw_text_box_vcenter(ctx, c.text_x, c.meta_y, c.text_w, c.line_h, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("{} · {}", n.app, center_time_label(n, markhor_core::local_time_parts().as_ref())), false);
}

enum Msg {
    New(Notif, i32), // notif, expire ms (-1 default)
    Close(u32),
    ToggleCenter,
    ClearHistory,
}

/// One live banner window (v0.0.38: named fields + its own
/// retained scene; was a 7-tuple).
struct Banner {
    id: u32,
    /// R8: the banner owns its notification (transient
    /// ones are not in history; Clear All must not blank
    /// a live banner by deleting its lookup target).
    notif: Notif,
    hover_since: Option<std::time::Instant>,
    win: Window,
    shown: std::time::Instant,
    expire_ms: i32,
    height: i32,
    truncated: bool,
    entrance: Entrance,
    scene: markhor_render::scene::Scene,
    exposes: u32,
    prev_alpha: f64,
    /// S8-001: the settled final frame has been presented.
    slide_done: bool,
}

struct Daemon {
    conn: Conn,
    screen: usize,
    root: Window,
    atoms: markhor_x11::Atoms,
    visual: Visualid,
    colormap: Colormap,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    history: Vec<Notif>,
    banners: Vec<Banner>,
    center: Option<Window>,
    /// Notice Center scroll offset in items (v0.0.8 scroll
    /// tokens drive the wheel behaviour here too).
    center_scroll: usize,
    center_last_scroll: std::time::Instant,
    /// v0.0.67 Center scrollbar thumb drag in progress:
    /// (grab offset within the thumb, track_y, track_h,
    /// thumb_h) captured at press.
    center_sb_drag: Option<(i32, i32, i32, i32)>,
    /// Frosted backdrop snapshot for the Notice Center
    /// (v0.0.7), taken just before the panel is created.
    center_bg: Option<cairo::ImageSurface>,
    /// v0.0.38: retained Notice Center scene + frost
    /// snapshot generation + expose count (uncover re-present).
    center_scene: markhor_render::scene::Scene,
    center_bg_gen: u64,
    center_exposes: u32,
    /// Item P8: popup epoch set when the Center opens + grab state.
    center_epoch: u32,
    /// R8: banners held by lock/Mission Deck/fullscreen,
    /// re-shown when the block clears (DND/Focus-held stay
    /// Center-only, like macOS).
    /// (notif, expire_ms, held_since) — R27 capped +
    /// stale-held expiry (see show_banner / re-show).
    held: Vec<(Notif, i32, std::time::Instant)>,
    center_grabbed: bool,
    /// v0.1.4 stage 2: Notice Center slide (entrance,
    /// closing, final x, y, width). Window move only —
    /// works comp-off, rasters untouched.
    center_anim: Option<(Entrance, bool, i32, i32, i32)>,
    epoch_atom: Atom,
    #[allow(dead_code)] // carried data, read by tests/debug paths
    tx: Sender<Msg>,
}

fn history_path() -> std::path::PathBuf {
    markhor_core::data_dir().join("notifications.json")
}

fn load_history() -> Vec<Notif> {
    // Corrupt history is preserved aside (round-6):
    // defaulting then saving over it destroyed the
    // only copy, same as the appkit stores in R4.
    match std::fs::read(history_path()) {
        Ok(bytes) => match serde_json::from_slice::<Vec<Notif>>(&bytes) {
            Ok(mut h) => {
                // R25: corrupt/oversized history loaded
                // unbounded into the Center. Newest 50,
                // fields capped, urgency clamped.
                if h.len() > 50 { h.drain(..h.len() - 50); }
                for n in &mut h { cap_notif(n); }
                h
            }
            Err(_) => {
                markhor_core::preserve_corrupt_bytes(
                    &history_path(), &bytes);
                Vec::new()
            }
        },
        Err(_) => Vec::new(),
    }
}

fn save_history(h: &[Notif]) {
    if let Ok(text) = serde_json::to_string_pretty(h) {
        // R34: bodies can hold OTPs/message text — 0600.
        let _ = markhor_core::write_atomic_mode(
            &history_path(), &text, Some(0o600));
    }
}

fn dnd() -> bool {
    // v0.0.232: manual Do Not Disturb OR the Focus
    // schedule (Settings -> Focus writes
    // focus_schedule_enabled/start/end minutes in
    // notify.toml; the window math is markhor-core's, shared
    // with Settings' "active now" line).
    let v = markhor_core::read_toml_json(&markhor_core::config_file("notify.toml"));
    // R25: focus_mode="dnd" is DND even if the legacy bool
    // desynced (Control Hub/Settings already read it so;
    // banners showed while the DND tile said on).
    if v.get("dnd").and_then(|x| x.as_bool()).unwrap_or(false)
        || v.get("focus_mode").and_then(|x| x.as_str()) == Some("dnd")
    {
        return true;
    }
    let enabled = v.get("focus_schedule_enabled")
        .and_then(|x| x.as_bool()).unwrap_or(false);
    if !enabled {
        return false;
    }
    let start = v.get("focus_start_minutes")
        .and_then(|x| x.as_i64()).unwrap_or(22 * 60);
    let end = v.get("focus_end_minutes")
        .and_then(|x| x.as_i64()).unwrap_or(7 * 60);
    markhor_core::local_minutes()
        .map(|m| markhor_core::focus_schedule_active(true, start, end, m))
        .unwrap_or(false)
}

/// Per-app notification switches (v0.0.9): Settings → Notifications
/// writes `disabled_apps` in notify.toml; a disabled app's
/// notifications are dropped entirely (no banner, no history) —
/// the macOS "notifications off for this app" behaviour.
fn app_disabled(app: &str) -> bool {
    markhor_core::read_toml_json(&markhor_core::config_file("notify.toml"))
        .get("disabled_apps")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().any(|x| x.as_str() == Some(app)))
        .unwrap_or(false)
}

/// v0.0.99: merge an app name into the seen-apps list.
/// Audit: record_seen_app sorted then truncate(50), so the
/// alphabetically-last app was dropped on every write — a
/// 51st notifying app never reached Settings →
/// Notifications and its per-app switch was unreachable
/// (the Settings list itself scrolls since v0.0.94, and
/// its reader has no cap). Now every seen app is retained,
/// sorted and deduped as before. (The notification
/// history cap is separate and intentional: oldest-first
/// FIFO at 50 entries.)
fn seen_apps_with(mut list: Vec<String>, app: &str) -> Option<Vec<String>> {
    if app.is_empty() || list.iter().any(|a| a == app) {
        return None;
    }
    list.push(app.to_string());
    list.sort();
    Some(list)
}

/// Record an app name in the seen-apps store Settings lists
/// (data dir notify-apps.json, deduped, sorted, uncapped).
fn record_seen_app(app: &str) {
    let path = markhor_core::data_dir().join("notify-apps.json");
    let list: Vec<String> = match std::fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(l) => l,
            Err(_) => {
                markhor_core::preserve_corrupt_bytes(&path, &bytes);
                Vec::new()
            }
        },
        Err(_) => Vec::new(),
    };
    if let Some(list) = seen_apps_with(list, app) {
        let _ = markhor_core::write_atomic(
            &path, &serde_json::Value::from(list).to_string());
    }
}

impl Daemon {
    /// Item P1: the live popup margin for banners — 0 under
    /// comp-off, where an ARGB margin renders as a black box.
    fn mg(&self) -> i32 {
        markhor_render::popup_margin_live(&self.theme.metrics, markhor_x11::comp_off(&self.conn, self.root))
    }

    /// v0.0.16: banner height fits the wrapped body (max 5
    /// lines) instead of ellipsising long error text into a
    /// fixed 84 px card mid-word. Short banners keep 84 px.
    /// Returns (height, truncated_beyond_cap).
    fn banner_height(&self, n: &Notif) -> (i32, bool) {
        let btn = if action_buttons(n).is_empty() { 0 } else { 40 };
        if n.body.is_empty() {
            return (84 + btn, false);
        }
        let m = &self.theme.metrics;
        let mut surf = markhor_render::new_surface(4, 4);
        let ctx = cairo::Context::new(&surf).unwrap();
        let text_w = m.banner_width as f64 - 62.0 - 14.0;
        let (bh, _lines, truncated) = markhor_render::wrapped_text_height(
            &ctx, text_w, &m.font_family, m.small_font_size + 1.0,
            markhor_render::Weight::Normal, &n.body, 5,
        );
        drop(ctx);
        let _ = &mut surf;
        // Text block + 12 px pad above/below (the painter
        // centres the block in whatever height results).
        (((banner_block_h(Some(bh)) + 24.0).ceil() as i32).clamp(84, 220) + btn, truncated)
    }

    fn banner_geom(&self, idx: usize) -> (i32, i32, i32, i32) {
        // R28: primary monitor's top-right (was the far
        // monitor's), width clamped to small screens.
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let m = &self.theme.metrics;
        let w = m.banner_width.min((mon.w - 24).max(200));
        let h = self.banners.get(idx).map(|b| b.height).unwrap_or(84);
        let x = mon.right() - w - 12;
        let mut y = mon.y + m.panel_height + 12;
        for b in self.banners.iter().take(idx) {
            y += b.height + 10;
        }
        (x, y, w, h)
    }

    /// S8-011: why a banner must be held right now.
    /// Lock/saver (a viewable _MARKHOR_LOCK window) holds
    /// EVERYTHING, critical included — no content leak.
    /// Mission Deck and a fullscreen active window hold
    /// non-critical banners; history is recorded either
    /// way, so the Notice Center still has them.
    fn banner_block(&self) -> Option<&'static str> {
        let tree = self.conn.query_tree(self.root).ok()?.reply().ok()?;
        let viewable = |w: &Window| self.conn.get_window_attributes(*w)
            .ok().and_then(|c| c.reply().ok())
            .map(|a| a.map_state == MapState::VIEWABLE).unwrap_or(false);
        for w in &tree.children {
            if !viewable(w) { continue; }
            if !markhor_x11::get_cardinals(&self.conn, *w, self.atoms.markhor_lock).is_empty() {
                return Some("lock");
            }
        }
        for w in &tree.children {
            if viewable(w) && markhor_x11::get_text_property(
                &self.conn, *w, AtomEnum::WM_NAME.into(), &self.atoms)
                .as_deref() == Some("markhor-mission-control")
            {
                return Some("mission-deck");
            }
        }
        if let Some(active) = markhor_x11::get_cardinals(
            &self.conn, self.root, self.atoms.net_active_window).first()
        {
            if *active != 0 && markhor_x11::get_cardinals(
                &self.conn, *active, self.atoms.net_wm_state)
                .contains(&self.atoms.net_wm_state_fullscreen)
            {
                return Some("fullscreen");
            }
        }
        None
    }

    fn show_banner(&mut self, n: &Notif, expire_ms: i32) {
        // replaces_id updates the existing banner in
        // place (freedesktop spec). Round-3 audit: the
        // old banner stayed and a second one with the
        // same id stacked under it; dismiss(id) then
        // removed only the stale first copy. History was
        // already deduped; banners were not.
        if self.banners.iter().any(|b| b.id == n.id) {
            self.dismiss_silent(n.id);
        }
        if let Some(why) = self.banner_block() {
            if why == "lock" || n.urgency < 2 {
                println!("BANNER_HELD id={} reason={} urgency={}", n.id, why, n.urgency);
                // R8: re-show once the block clears instead
                // of silently dropping to history-only.
                self.held.retain(|(h, _, _)| h.id != n.id);
                // R27: held was unbounded — a flood while
                // locked grew memory and re-showed hundreds
                // of stale banners at unlock. Cap 20,
                // oldest non-critical dropped first (it is
                // still in history).
                while self.held.len() >= 20 {
                    let victim = self.held.iter()
                        .position(|(h, _, _)| h.urgency < 2)
                        .unwrap_or(0);
                    self.held.remove(victim);
                }
                self.held.push((n.clone(), expire_ms,
                                std::time::Instant::now()));
                return;
            }
        }
        if dnd() && n.urgency < 2 {
            // Critical breaks through Do Not Disturb.
            println!("BANNER_HELD id={} reason=dnd urgency={}", n.id, n.urgency);
            return;
        }
        // Batch 4 Focus modes: work/personal/sleep hold
        // banners except allowed apps (critical breaks
        // through inside focus_holds). Held banners still
        // land in history, like DND.
        {
            let v = markhor_core::read_toml_json(&markhor_core::config_file("notify.toml"));
            let mode = v.get("focus_mode").and_then(|x| x.as_str()).unwrap_or("");
            if !mode.is_empty() && mode != "dnd" {
                let allow: Vec<String> = v.get(&format!("focus_allow_{}", mode))
                    .and_then(|a| a.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();
                if markhor_core::focus_holds(mode, &n.app, n.urgency, &allow) {
                    println!("BANNER_HELD id={} reason=focus:{} app={} urgency={}", n.id, mode, n.app, n.urgency);
                    return;
                }
            }
        }
        // R27: flood cap AFTER the hold checks — a
        // DND/lock-held notification used to evict a
        // visible banner even though it never showed.
        // Flood guard: a chatty app could stack banners
        // past the bottom of the screen. Cap visible
        // banners; oldest non-critical goes first (it
        // remains in history / Notice Center).
        // R8: cap by screen fit as well as count — five
        // tall banners on a 600px screen stacked past the
        // bottom edge, unreachable (critical ones never
        // expire). Oldest non-critical goes first.
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let avail_h = mon.h - self.theme.metrics.panel_height - 24;
        let (new_h, _) = self.banner_height(n);
        while self.banners.len() >= 5
            || (!self.banners.is_empty()
                && self.banners.iter().map(|b| b.height + 10).sum::<i32>()
                    + new_h > avail_h)
        {
            let victim = self.banners.iter()
                .position(|b| b.notif.urgency < 2)
                .unwrap_or(0);
            let id = self.banners[victim].id;
            self.dismiss_silent(id);
        }
        let idx = self.banners.len();
        let (bh, truncated) = self.banner_height(n);
        let (x, y, w, _) = self.banner_geom(idx);
        let h = bh;
        // Item K1: window = card + popup margin; the card keeps
        // its screen position, the shadow gets room to render.
        let mg = self.mg();
        // v0.0.151: comp-off surface background pixel.
        let win = match markhor_x11::create_argb_window_bg(
            &self.conn,
            self.screen,
            self.root,
            (x - mg) as i16,
            (y - mg) as i16,
            (w + 2 * mg) as u16,
            (h + 2 * mg) as u16,
            self.visual,
            self.colormap,
            EventMask::BUTTON_PRESS | EventMask::EXPOSURE
                | EventMask::ENTER_WINDOW | EventMask::LEAVE_WINDOW,
            true,
            if mg == 0 { 0xff00_0000 | self.theme.theme.colors.surface_pixel() } else { 0 },
        ) {
            Ok(w) => w,
            Err(_) => return,
        };
        let _ = self.conn.change_property32(
            PropMode::REPLACE,
            win,
            self.atoms.net_wm_window_type,
            AtomEnum::ATOM,
            &[self.atoms.net_wm_window_type_notification],
        );
        let _ = self.conn.map_window(win);
        // Banners share the top-right corner with the desktop
        // widgets; a widget rebuild racing a login-time alarm
        // (session checker, v0.0.23) could stack over the banner
        // and hide it. Raise explicitly — banners are topmost.
        let _ = self.conn.configure_window(
            win,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
        );
        markhor_appkit::mark_above(&self.conn, win);
        let entrance = Entrance::new_perf(&self.theme.metrics, markhor_theme::MotionKind::Banner, self.theme.metrics.reduced_performance(markhor_x11::comp_off(&self.conn, self.root)));
        println!("ENTRANCE kind=banner dur_ms={}", entrance.duration_ms());
        self.banners.push(Banner {
            id: n.id,
            notif: n.clone(),
            hover_since: None,
            win,
            shown: std::time::Instant::now(),
            expire_ms: effective_expire(expire_ms, n.urgency),
            height: h,
            truncated,
            entrance,
            scene: markhor_render::scene::Scene::new(),
            exposes: 0,
            prev_alpha: 1.0,
            slide_done: false,
        });
        println!("BANNER_SHOWN id={} height={} truncated={}", n.id, h, truncated);
        // v0.0.231: alert sound (Settings → Sound,
        // sound.toml alert_sound + bell). Played via
        // paplay when set; absent = silent as before.
        {
            let sv = markhor_core::read_toml_json(
                &markhor_core::config_file("sound.toml"));
            let bell = sv.get("bell").and_then(|v| v.as_bool())
                .unwrap_or(true);
            let alert = sv.get("alert_sound")
                .and_then(|v| v.as_str()).unwrap_or("");
            if bell && !n.suppress_sound && !alert.is_empty()
                && !alert.contains('/')
            {
                let home = std::env::var("HOME").unwrap_or_default();
                let path = [
                    format!("/usr/share/sounds/freedesktop/stereo/{}", alert),
                    format!("{}/.local/share/sounds/freedesktop/stereo/{}", home, alert),
                ].into_iter()
                    .find(|p| std::path::Path::new(p).exists())
                    .unwrap_or_default();
                if !path.is_empty() {
                    let _ = std::process::Command::new("paplay")
                        .arg(&path)
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn();
                    println!("ALERT_SOUND played={}", alert);
                }
            }
        }
        self.draw_banner(n.id);
        let _ = self.conn.flush();
    }

    /// Retained-mode banner (v0.0.38): shadow/backdrop node +
    /// card/content node carrying the entrance fade as opacity
    /// and the slide as bounds, so entrance damage is the card
    /// bounds, never the shadow margin (comp-on margin is
    /// 68px/side; the old full-window present per entrance
    /// frame was the presented-Mpx cost). Settled redraws
    /// (expose, theme poll with no change) present 0. Named
    /// deltas: shadow full-strength from frame one, slide
    /// offset rounded to whole pixels, banner text grayscale
    /// AA on the retained raster.
    fn draw_banner(&mut self, id: u32) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let Some(idx) = self.banners.iter().position(|b| b.id == id) else {
            return;
        };
        let (win, bh, entrance) = {
            let b = &self.banners[idx];
            (b.win, b.height, b.entrance.clone())
        };
        let n = self.banners[idx].notif.clone();
        let (bx, by, w, _) = self.banner_geom(idx);
        let h = bh;
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let mg = self.mg();
        let (alpha, dx) = entrance_frame(Some(&entrance), &m);
        // v0.1.4 stage 2: comp-off the banner window slides
        // in from the right edge (its own width x intensity),
        // macOS-style; comp-on keeps fade+offset in-margin.
        let (alpha, dx) = if mg > 0 { (alpha, dx) } else {
            let t = if m.animations_on() { entrance.travel(w as f64, &m) } else { 0.0 };
            markhor_appkit::slide_window(&self.conn, win, bx + t.round() as i32, by);
            (1.0, 0.0)
        };
        if mg == 0 {
            markhor_render::shape_window_rounded(&self.conn, win, 0, 0, w, h, m.banner_radius);
            // S8-001 BLOCKER root cause: comp-off the window
            // SLIDES (partially off-screen at first), the X
            // server keeps no backing store for the clipped
            // part, and the retained scene saw unchanged
            // node versions so it presented 0 px forever —
            // invisible/smeared banners. A moved comp-off
            // window must re-present in full, every frame.
            self.banners[idx].scene.invalidate_present();
        }
        if !entrance.active() || !m.fade_on() {
            self.banners[idx].slide_done = true;
        }
        let dx_i = dx.round() as i32;
        let shadow_version = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation).i32(mg).i32(w).i32(h);
            if mg == 0 {
                // Comp-off backdrop is the wallpaper region
                // behind this banner's current position.
                v.i32(bx).i32(by).str(markhor_theme::desktop_wallpaper_path(&t).as_deref().and_then(|p| p.to_str()).unwrap_or(""));
            }
            v.finish()
        };
        let card_version = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation)
                .str(&t.icon_theme)
                .bool(m.mac_style_icons)
                .str(&n.app)
                .str(&n.summary)
                .str(&n.body)
                .str(&n.icon)
                .u64(n.urgency as u64)
                .str(&format!("{:?}", n.actions))
                .str(&markhor_render::dynamic_icon_version(&n.icon, ""));
            v.finish()
        };
        let specs = [
            NodeSpec::new(1, Bounds::new(0, 0, w + 2 * mg, h + 2 * mg), shadow_version),
            NodeSpec::new(2, Bounds::new(mg + dx_i, mg, w, h), card_version).with_opacity(alpha),
        ];
        let icons = &mut self.icons;
        let conn = &self.conn;
        let (_screen, _root) = (self.screen, self.root);
        let use_pc = alpha < 0.999 || self.banners[idx].prev_alpha < 0.999;
        self.banners[idx].prev_alpha = alpha;
        let scene = &mut self.banners[idx].scene;
        let painter = &mut |node, ctx: &cairo::Context, _nw, _nh| {
            if node == 1 {
                if mg > 0 {
                    ctx.translate(mg as f64, mg as f64);
                    markhor_render::draw_shadow(ctx, &m, 4.0, 2.0, (w - 8) as f64, (h - 8) as f64, m.banner_radius);
                }
                return;
            }
            // Card + content, node-local = card coords.
            let mut fo = cairo::FontOptions::new().unwrap();
            fo.set_antialias(cairo::Antialias::Gray);
            ctx.set_font_options(&fo);
            let (ix, iy, iw, ih) = if mg == 0 { (0.0, 0.0, w as f64, h as f64) } else { (4.0, 2.0, (w - 8) as f64, (h - 8) as f64) };
            markhor_appkit::draw_popup_card(ctx, ix, iy, iw, ih,
                m.banner_radius, m.popup_card_alpha(mg == 0), &t);
            let lay = markhor_appkit::banner_layout(w as f64);
            let text_x = lay.text_x;
            // Centre the whole text block + icon in the
            // card (batch B; was top-pinned at 4/20/42).
            let body_h = if n.body.is_empty() { None } else {
                Some(markhor_render::wrapped_text_height(
                    ctx, lay.text_w, &m.font_family,
                    m.small_font_size + 1.0,
                    markhor_render::Weight::Normal, &n.body, 5).0)
            };
            let (icon_y, app_y, summary_y, body_y) = banner_content_ys(
                ih, !action_buttons(&n).is_empty(), body_h);
            icons.draw_icon_app(ctx, &n.icon, &n.app, "", lay.icon_x, iy + icon_y, BANNER_ICON);
            let app_up = n.app.to_uppercase();
            markhor_render::draw_text_box_vcenter(ctx, text_x, iy + app_y, lay.text_w, BANNER_APP_H, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &app_up, false);
            markhor_render::draw_text_box_vcenter(ctx, text_x, iy + summary_y, lay.text_w, BANNER_SUMMARY_H, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &n.summary, false);
            if !n.body.is_empty() {
                markhor_render::draw_text_multiline(
                    ctx, text_x, iy + body_y, lay.text_w,
                    &m.font_family, m.small_font_size + 1.0,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary), &n.body, 5, false,
                );
            }
            if n.urgency >= 2 {
                // Critical: red edge bar, unmistakable at a glance.
                markhor_render::fill_rounded(ctx, ix + 2.0, iy + 10.0, 4.0,
                    ih - 20.0, 2.0, markhor_appkit::error_ink(&t));
            }
            // S8-002 action buttons.
            let buttons = action_buttons(&n);
            for (i, (bx2, by2, bw2, bh2)) in
                action_rects(w, h, buttons.len()).iter().enumerate()
            {
                let primary = i == 0;
                // 2026-12-21: filled pair (raw accent +
                // on_accent gave black ink on dark blue).
                let (accent_fill, accent_ink) = t.colors.accent_pair();
                markhor_render::fill_rounded(ctx, *bx2 as f64, *by2 as f64,
                    *bw2 as f64, *bh2 as f64, m.control_radius,
                    if primary { accent_fill }
                    else { t.colors.c(&t.colors.background) });
                if !primary {
                    markhor_render::stroke_rounded(ctx, *bx2 as f64, *by2 as f64,
                        *bw2 as f64, *bh2 as f64, m.control_radius,
                        t.colors.c(&t.colors.border), 1.0);
                }
                markhor_render::draw_text_box_vcenter(ctx, *bx2 as f64,
                    *by2 as f64, *bw2 as f64, *bh2 as f64, &m.font_family,
                    m.small_font_size + 1.0, markhor_render::Weight::Semibold,
                    if primary { accent_ink }
                    else { t.colors.c(&t.colors.text) },
                    &buttons[i].1, true);
            }
        };
        if use_pc {
            scene.frame_present_changed(conn, win, w + 2 * mg, h + 2 * mg, &specs, painter, m.repaint_block_px);
        } else {
            scene.frame(conn, win, w + 2 * mg, h + 2 * mg, &specs, painter);
        }
    }

    /// Remove a banner without emitting
    /// NotificationClosed (replacement / flood cap:
    /// the notification itself is not closed).
    fn dismiss_silent(&mut self, id: u32) {
        if let Some(pos) = self.banners.iter().position(|b| b.id == id) {
            let win = self.banners.remove(pos).win;
            let _ = self.conn.destroy_window(win);
            let rest: Vec<Banner> = self.banners.drain(..).collect();
            let mg = self.mg();
            for (i, banner) in rest.into_iter().enumerate() {
                let w = banner.win;
                self.banners.push(banner);
                let (x, y, _, _) = self.banner_geom(i);
                let _ = self.conn.configure_window(w,
                    &ConfigureWindowAux::new().x(x - mg).y(y - mg));
            }
            let ids: Vec<u32> = self.banners.iter().map(|b| b.id).collect();
            for bid in ids {
                self.draw_banner(bid);
            }
            let _ = self.conn.flush();
        }
    }

    fn dismiss(&mut self, id: u32, reason: u32) {
        if let Some(pos) = self.banners.iter().position(|b| b.id == id) {
            let win = self.banners.remove(pos).win;
            let _ = self.conn.destroy_window(win);
            // Re-stack remaining banners.
            let rest: Vec<Banner> = self.banners.drain(..).collect();
            let mg = self.mg();
            for (i, banner) in rest.into_iter().enumerate() {
                let w = banner.win;
                // banner_geom reads stored heights of banners
                // before i — push first, then position.
                self.banners.push(banner);
                let (x, y, _, _) = self.banner_geom(i);
                let _ = self.conn.configure_window(w, &ConfigureWindowAux::new().x(x - mg).y(y - mg));
            }
            // Re-stack moved the windows: comp-off backdrops
            // must follow (scene repaints only that node;
            // comp-on this presents 0).
            let ids: Vec<u32> = self.banners.iter().map(|b| b.id).collect();
            for bid in ids {
                self.draw_banner(bid);
            }
            let _ = self.conn.flush();
        }
        emit_closed(id, reason);
    }

    /// v0.1.4 stage 2: one Notice Center slide frame.
    /// Returns true while frames are owed; the closing
    /// run destroys the window on its settled frame.
    fn center_tick(&mut self) -> bool {
        let Some((e, closing, fx, y, w)) = self.center_anim.clone() else { return false };
        let Some(win) = self.center else { self.center_anim = None; return false };
        if !e.due(self.theme.metrics.frame_interval_ms(false)) { return true; }
        e.note_frame();
        let m = &self.theme.metrics;
        let off = if closing {
            (e.progress() * w as f64 * m.effective_intensity()).round() as i32
        } else {
            e.travel(w as f64, m).round() as i32
        };
        markhor_appkit::slide_window(&self.conn, win, fx + off, y);
        let _ = self.conn.flush();
        if !e.active() {
            self.center_anim = None;
            if closing {
                self.center = None;
                self.center_bg = None;
                let _ = self.conn.destroy_window(win);
                let _ = self.conn.flush();
            }
            return false;
        }
        true
    }

    fn toggle_center(&mut self) {
        if let Some(w) = self.center {
            self.center_sb_drag = None;
            if self.center_grabbed {
                self.center_grabbed = false;
                markhor_x11::ungrab_popup_pointer(&self.conn);
                let _ = self.conn.ungrab_keyboard(Time::CURRENT_TIME);
            }
            // Slide out (grabs already released); a second
            // toggle mid-close, or motion off, ends it now.
            let closing = self.center_anim.as_ref().map(|a| a.1).unwrap_or(false);
            let dur = self.theme.metrics.motion_ms_perf(
                markhor_theme::MotionKind::Banner,
                self.theme.metrics.reduced_performance(markhor_x11::comp_off(&self.conn, self.root)));
            if dur > 0 && !closing {
                let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
                let cw = CENTER_W.min(mon.w);
                self.center_anim = Some((Entrance::named(dur, "notice-center-out"),
                    true, mon.right() - cw,
                    mon.y + self.theme.metrics.panel_height, cw));
                return;
            }
            self.center = None;
            self.center_anim = None;
            self.center_bg = None;
            let _ = self.conn.destroy_window(w);
            let _ = self.conn.flush();
            return;
        }
        self.center_scroll = 0;
        self.center_exposes = 0;
        self.center_bg_gen = self.center_bg_gen.wrapping_add(1);
        // New window each open: re-present the retained
        // composite (rows repaint only if changed).
        self.center_scene.invalidate_present();
        // R28: primary monitor's right edge.
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let m = &self.theme.metrics;
        let w = CENTER_W.min(mon.w);
        let x = mon.right() - w;
        let y = mon.y + m.panel_height;
        let h = mon.h - m.panel_height;
        // Frosted backdrop: region snapshot before the panel
        // window exists (r300fix batch3: was full-screen
        // capture+blur on the UI thread = open hang).
        let open_t0 = std::time::Instant::now();
        self.center_bg = markhor_render::frosted_background_region(
            &self.conn,
            self.screen,
            self.root,
            &self.atoms,
            self.theme.metrics.blur_divisor,
            x,
            y,
            w,
            h,
        );
        println!("CENTER_OPEN frost_ms={}", open_t0.elapsed().as_millis());
        // v0.0.151: surface background pixel when comp-off
        // (the center is an opaque card there; comp-on keeps
        // transparent for the frosted entrance fade).
        let win = match markhor_x11::create_argb_window_bg(
            &self.conn,
            self.screen,
            self.root,
            x as i16,
            y as i16,
            w as u16,
            h as u16,
            self.visual,
            self.colormap,
            EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::EXPOSURE | EventMask::KEY_PRESS,
            true,
            if markhor_x11::comp_off(&self.conn, self.root) {
                0xff00_0000 | self.theme.theme.colors.surface_pixel()
            } else {
                0
            },
        ) {
            Ok(w) => w,
            Err(_) => return,
        };
        let _ = self.conn.map_window(win);
        self.center = Some(win);
        // v0.1.4 stage 2: slide in from the right edge.
        let dur = self.theme.metrics.motion_ms_perf(
            markhor_theme::MotionKind::Banner,
            self.theme.metrics.reduced_performance(markhor_x11::comp_off(&self.conn, self.root)));
        if dur > 0 {
            self.center_anim = Some((Entrance::named(dur, "notice-center"), false, x, y, w));
            self.center_tick();
        }
        self.draw_center();
        // Item P8: opening closes other popups (epoch), and the
        // grabs make outside clicks + Esc dismiss us.
        self.center_epoch = markhor_x11::bump_popup_epoch(&self.conn, self.root, &self.atoms);
        self.center_grabbed = markhor_x11::grab_popup_pointer(&self.conn, win);
        if self.center_grabbed {
            let _ = self.conn.grab_keyboard(false, win, Time::CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC);
        }
        let _ = self.conn.flush();
    }

    /// Every history card, newest first, with its measured
    /// layout. History is capped at 50 and the measure is one
    /// Pango wrap each, so painting, the scrollbar and its
    /// hit-tests can all afford the real heights instead of
    /// sharing a guessed pitch (the banner_height pattern).
    fn center_cards(&self) -> Vec<(Notif, CenterCard)> {
        let surf = markhor_render::new_surface(4, 4);
        let ctx = cairo::Context::new(&surf).unwrap();
        // §6.1: grouped by app (newest group first).
        let apps: Vec<String> = self.history.iter().map(|n| n.app.clone()).collect();
        group_by_app(&apps)
            .into_iter()
            .map(|i| {
                let n = &self.history[i];
                (n.clone(), center_card_layout(&ctx, &self.theme.metrics, &n.body))
            })
            .collect()
    }

    /// Screenful of rows for a Center `h` px tall, from the
    /// real card heights (see center_visible_rows).
    fn center_visible(&self, h: i32) -> usize {
        let gap = self.theme.metrics.spacing_sm.max(0);
        let heights: Vec<i32> = self.center_cards().iter().map(|(_, c)| c.h).collect();
        center_visible_rows(&heights, h - CENTER_TOP - gap, gap)
    }

    /// v0.0.67 Center scrollbar press: a press on the thumb
    /// starts a drag (grab offset preserved, no jump); a
    /// press on the track pages/jumps per the scrollbar_click
    /// token. Returns true when the press landed on the
    /// scrollbar, checked before the Clear All / row zones so
    /// the gutter strip cannot be stolen. Only while the
    /// scrollbar is shown (scrollbar_visibility token): an
    /// invisible thumb is not a hidden grab target.
    fn center_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let (_, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let m = self.theme.metrics.clone();
        let h = sh as i32 - m.panel_height;
        let total = self.history.len();
        let visible_rows = self.center_visible(h);
        let shown = match m.scrollbar_visibility.as_str() {
            "when-scrolling" => self.center_last_scroll.elapsed().as_millis() < 1200,
            _ => true,
        };
        if !shown {
            return false;
        }
        let Some(sb) = center_scrollbar(h, total, visible_rows, self.center_scroll) else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs || x >= CENTER_W
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.center_last_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.center_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h));
            println!("NOTIFY_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.center_scroll, sb.max_off, y - sb.thumb_y);
        } else {
            let next = center_sb_click_offset(y, sb.track_y, sb.track_h,
                self.center_scroll, sb.max_off, visible_rows,
                m.scrollbar_click == "position");
            self.center_scroll = next;
            println!("NOTIFY_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw_center();
        true
    }

    /// Retained-mode Notice Center (v0.0.38): frosted
    /// background node + header node + one node per history
    /// row (id hashed from the notification id, so scrolling
    /// moves cached rasters without repainting, a new
    /// notification paints only its row, and Clear All
    /// damages only the vacated rows + empty state) +
    /// scrollbar node. Unchanged redraws present 0. Row text
    /// grayscale AA on the retained raster (named delta).
    fn draw_center(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let Some(win) = self.center else { return };
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let w = CENTER_W.min(mon.w);
        let h = mon.h - m.panel_height;
        let _ = mon;
        // R145: one popup alpha for the center card.
        let center_alpha = m.popup_card_alpha(
            markhor_x11::comp_off(&self.conn, self.root));
        let total = self.history.len();
        // Real measured cards (owner screenshot round): the
        // scroll range, the rows on screen and each node
        // height all come from these, never a fixed pitch.
        let gap = m.spacing_sm.max(0);
        let cards = self.center_cards();
        let heights: Vec<i32> = cards.iter().map(|(_, c)| c.h).collect();
        let visible_rows = center_visible_rows(&heights, h - CENTER_TOP - gap, gap);
        let max_off = total.saturating_sub(visible_rows);
        if self.center_scroll > max_off {
            self.center_scroll = max_off;
        }
        let off = self.center_scroll;
        let held_label = {
            let v = markhor_core::read_toml_json(&markhor_core::config_file("notify.toml"));
            let mode = v.get("focus_mode").and_then(|x| x.as_str()).unwrap_or("");
            if dnd() {
                "Do Not Disturb is on — banners are held".to_string()
            } else if let Some(label) = markhor_core::focus_mode_label(mode) {
                format!("Focus ({}) is on — banners are held", label)
            } else { String::new() }
        };
        // Rows actually on screen, whole cards only.
        let rows: Vec<(i32, Notif, CenterCard)> = center_row_tops(&heights, off, h, gap)
            .into_iter()
            .map(|(i, y)| (y, cards[i].0.clone(), cards[i].1))
            .collect();
        let show_scrollbar = max_off > 0
            && match m.scrollbar_visibility.as_str() {
                "when-scrolling" => self.center_last_scroll.elapsed().as_millis() < 1200,
                _ => true,
            };

        let bg_version = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation)
                .u64(self.center_bg_gen)
                .bool(self.center_bg.is_some())
                .i32(w)
                .i32(h)
                .i32(m.panel_height);
            v.finish()
        };
        let header_version = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation).str(&held_label).u64(total as u64);
            v.finish()
        };
        let mut specs: Vec<NodeSpec> = vec![
            NodeSpec::new(1, Bounds::new(0, 0, w, h), bg_version),
            NodeSpec::new(2, Bounds::new(0, 0, w, CENTER_TOP), header_version),
        ];
        if total == 0 {
            let version = {
                let mut v = VersionBuilder::new();
                v.u64(self.theme.generation).str(&t.icon_theme).bool(m.mac_style_icons);
                v.finish()
            };
            specs.push(NodeSpec::new(3, Bounds::new(0, CENTER_TOP, w, (h - CENTER_TOP).max(0)), version));
        }
        for (y, n, card) in &rows {
            let y = *y;
            let id = VersionBuilder::new().str("center-row").u64(n.id as u64).finish();
            let version = {
                let mut v = VersionBuilder::new();
                v.u64(self.theme.generation)
                    .str(&t.icon_theme)
                    .bool(m.mac_style_icons)
                    .str(&n.app)
                    .str(&n.summary)
                    .str(&n.body)
                    .str(&n.icon)
                    .str(&markhor_render::dynamic_icon_version(&n.icon, ""))
                    .str(&n.time)
                    .i32(card.h);
                v.finish()
            };
            specs.push(NodeSpec::new(id, Bounds::new(0, y, w, card.h), version));
        }
        // v0.0.67: one geometry helper for the painted thumb
        // and the press hit-test.
        let scrollbar = if show_scrollbar {
            center_scrollbar(h, total, visible_rows, off)
        } else {
            None
        };
        if let Some(sb) = &scrollbar {
            let version = {
                let mut v = VersionBuilder::new();
                v.u64(self.theme.generation)
                    .u64(off as u64)
                    .u64(total as u64)
                    .u64(visible_rows as u64);
                v.finish()
            };
            specs.push(NodeSpec::new(4, Bounds::new(sb.track_x, sb.track_y, 6, sb.track_h), version));
        }

        let icons = &mut self.icons;
        let bg = &self.center_bg;
        let conn = &self.conn;
        self.center_scene.frame(conn, win, w, h, &specs, &mut |id, ctx, _nw, _nh| {
            match id {
                1 => {
                    // Frosted glass (v0.0.7) + left border.
                    if let Some(bg) = bg {
                        let _ = ctx.set_source_surface(bg, 0.0, 0.0); // region frost
                        let _ = ctx.paint();
                        markhor_render::set(ctx, t.colors.c(&t.colors.menu_background).with_alpha(center_alpha));
                        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
                        let _ = ctx.fill();
                    } else {
                        markhor_render::set(ctx, t.colors.c(&t.colors.menu_background).with_alpha(center_alpha));
                        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
                        let _ = ctx.fill();
                    }
                    markhor_render::set(ctx, t.colors.c(&t.colors.border).with_alpha(0.6));
                    ctx.rectangle(0.0, 0.0, 1.0, h as f64);
                    let _ = ctx.fill();
                }
                2 => paint_center_header(ctx, &m, &t, &held_label, total),
                3 => {
                    // Designed empty state, node-local (origin
                    // y=74): centred glyph + caption.
                    let ccy = (h as f64) / 2.0 - 60.0 - CENTER_TOP as f64;
                    // Tinted disc behind the white bell glyph
                    // (white-on-light was invisible).
                    ctx.arc(w as f64 / 2.0, ccy + 28.0, 36.0, 0.0, std::f64::consts::TAU);
                    markhor_render::set(ctx, t.colors.c(&t.colors.accent).with_alpha(0.22));
                    let _ = ctx.fill();
                    icons.draw_icon(ctx, "notification-empty", "", (w as f64 - 56.0) / 2.0, ccy, 56.0);
                    let mut fo = cairo::FontOptions::new().unwrap();
                    fo.set_antialias(cairo::Antialias::Gray);
                    ctx.set_font_options(&fo);
                    markhor_render::draw_text_box(ctx, 0.0, ccy + 68.0, w as f64, &m.font_family, m.font_size + 1.0, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "No notifications", true);
                    markhor_render::draw_text_multiline(ctx, 40.0, ccy + 96.0, (w - 80) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "New notifications will appear here.", 2, true);
                }
                4 => {
                    // Scrollbar thumb (v0.0.8 tokens; v0.0.67
                    // shared geometry), node-local origin
                    // (track_x, track_y).
                    if let Some(sb) = &scrollbar {
                        markhor_render::fill_rounded(ctx, 0.0, (sb.thumb_y - sb.track_y) as f64, markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
                    }
                }
                _ => {
                    let Some((_, n, card)) = rows.iter().find(|(_, n, _)| {
                        VersionBuilder::new().str("center-row").u64(n.id as u64).finish() == id
                    }) else {
                        return;
                    };
                    // Node-local: the node is the card itself.
                    paint_center_card(ctx, &mut *icons, &m, &t, n, card);
                }
            }
        });
    }
}

// --- D-Bus service -----------------------------------------------------------

static SIGNAL_CONN: std::sync::OnceLock<zbus::blocking::Connection> = std::sync::OnceLock::new();

fn emit_closed(id: u32, reason: u32) {
    if let Some(conn) = SIGNAL_CONN.get() {
        let _ = conn.emit_signal(
            None::<&str>,
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "NotificationClosed",
            &(id, reason),
        );
    }
}

fn emit_action(id: u32, key: &str) {
    println!("BANNER_ACTION id={} key={}", id, key);
    if let Some(conn) = SIGNAL_CONN.get() {
        let _ = conn.emit_signal(
            None::<&str>,
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "ActionInvoked",
            &(id, key),
        );
    }
}

struct NotifyService {
    tx: Sender<Msg>,
    next_id: Arc<Mutex<u32>>,
    wake: Option<markhor_x11::WakeHandle>,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl NotifyService {
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: Vec<String>,
        hints: HashMap<String, zbus::zvariant::Value>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 {
            replaces_id
        } else {
            let mut n = self.next_id.lock().unwrap();
            // R27: wrapping, never 0 (0 = no replacement).
            *n = n.wrapping_add(1);
            if *n == 0 { *n = 1; }
            *n
        };
        // R27: bound + sanitise sender fields BEFORE
        // strip_markup / seen-apps (cap_notif ran after:
        // a MB app name landed in notify-apps.json, a MB
        // body was markup-stripped whole).
        let cap_in = |s: &str, max: usize| -> String {
            s.chars().take(max)
                .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
                .collect()
        };
        let app_name = cap_in(app_name, 128);
        let summary = cap_in(summary, 2048);
        let body = cap_in(body, 16384);
        let actions: Vec<String> = actions.iter().take(16)
            .map(|a| cap_in(a, 256)).collect();
        record_seen_app(&app_name);
        let mut notif = Notif {
            id,
            app: if app_name.is_empty() { "App".into() } else { app_name },
            summary: strip_markup(&summary),
            body: strip_markup(&body),
            urgency: match hints.get("urgency") {
                Some(zbus::zvariant::Value::U8(u)) => (*u).min(2),
                Some(zbus::zvariant::Value::I32(u)) => (*u).clamp(0, 2) as u8,
                _ => 1,
            },
            actions: parse_actions(&actions),
            // R8: desktop-entry hint is the icon fallback
            // when app_icon is empty (many apps send only it).
            icon: if !app_icon.is_empty() { app_icon.into() }
                else if let Some(zbus::zvariant::Value::Str(de)) =
                    hints.get("desktop-entry") {
                    if de.is_empty() { "dialog-information".into() }
                    else { de.to_string() }
                } else { "dialog-information".into() },
            time: markhor_core::local_time_parts()
                .map(|p| format!("{:02}:{:02}", p.h, p.mi))
                .unwrap_or_default(),
            epoch: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64).unwrap_or(0),
            transient: matches!(hints.get("transient"),
                Some(zbus::zvariant::Value::Bool(true))),
            suppress_sound: matches!(hints.get("suppress-sound"),
                Some(zbus::zvariant::Value::Bool(true))),
        };
        cap_notif(&mut notif);
        let _ = self.tx.send(Msg::New(notif, expire_timeout));
        if let Some(w) = self.wake { w.wake(); }
        id
    }

    fn close_notification(&self, id: u32) {
        let _ = self.tx.send(Msg::Close(id));
        if let Some(w) = self.wake { w.wake(); }
    }

    fn get_capabilities(&self) -> Vec<String> {
        // No body-markup claim: markup is stripped to
        // plain text, not rendered rich (S8-004 honesty).
        vec!["body".into(), "actions".into(), "icon-static".into(), "persistence".into()]
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "Markhor Notification Daemon".into(),
            "Markhor".into(),
            markhor_core::version().into(),
            "1.2".into(),
        )
    }
}

fn main() {
    // v0.0.19 idle-PSS pass: return startup-transient heap pages
    // (icon/font decoding arenas) to the OS once settled, as
    // markhor-wm already does. One-shot; malloc_trim is thread-safe.
    markhor_render::spawn_heap_trim();
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) == Some("gui") {
        // Toggle the Notice Center of the running daemon.
        match markhor_ipc::call("notify", &serde_json::json!({"cmd": "toggle-center"})) {
            Ok(_) => std::process::exit(0),
            Err(e) => {
                eprintln!("[markhor-notify] daemon not reachable: {}", e);
                std::process::exit(1);
            }
        }
    }

    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log("markhor-notify", &format!("connect failed: {}", e));
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    let atoms = markhor_x11::Atoms::load(&conn).expect("atoms");
    let (visual, colormap) = markhor_x11::argb_visual(&conn, screen).expect("ARGB visual");
    let theme = LiveTheme::new();

    let (tx, rx): (Sender<Msg>, Receiver<Msg>) = std::sync::mpsc::channel();
    // Wake pipe (perf 2026-12-23): D-Bus/IPC messages cut the
    // idle socket wait short; banner expiry granularity is
    // the 250 ms timeout.
    let wake_pipe = markhor_x11::WakePipe::new();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();

    // D-Bus thread.
    {
        let tx = tx.clone();
        let wake = wake_pipe.as_ref().map(|p| p.waker());
        std::thread::spawn(move || {
            let service = NotifyService {
                tx,
                // R8: seed past persisted history ids — restarting
                // at 1 made a fresh notification replace (and
                // delete) an old history entry with the same id.
                next_id: Arc::new(Mutex::new(
                    load_history().iter().map(|n| n.id).max().unwrap_or(0))),
                wake,
            };
            let built: zbus::Result<zbus::blocking::Connection> = (|| {
                zbus::blocking::connection::Builder::session()?
                    .name("org.freedesktop.Notifications")?
                    .serve_at("/org/freedesktop/Notifications", service)?
                    .build()
            })();
            match built {
                Ok(conn) => {
                    let _ = SIGNAL_CONN.set(conn.clone());
                    let _ = ready_tx.send(Ok(()));
                    // Keep the thread (and connection) alive.
                    loop {
                        std::thread::sleep(std::time::Duration::from_secs(3600));
                    }
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                }
            }
        });
    }
    match ready_rx.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok(Ok(())) => {
            println!("NOTIFY_READY dbus=org.freedesktop.Notifications");
            markhor_core::log("markhor-notify", "NOTIFY_READY");
        }
        Ok(Err(e)) => {
            markhor_core::log("markhor-notify", &format!("D-Bus unavailable: {} (banners/IPC still active)", e));
            println!("NOTIFY_READY dbus=unavailable");
        }
        Err(_) => {
            markhor_core::log("markhor-notify", "D-Bus setup timed out (no session bus?)");
            println!("NOTIFY_READY dbus=timeout");
        }
    }

    // IPC thread.
    {
        let tx = tx.clone();
        let waker = wake_pipe.as_ref().map(|p| p.waker());
        markhor_ipc::serve_background("notify", move |req| {
            match req.get("cmd").and_then(|c| c.as_str()) {
                Some("toggle-center") => {
                    let _ = tx.send(Msg::ToggleCenter);
                    if let Some(w) = waker { w.wake(); }
                    serde_json::json!({"ok": true})
                }
                Some("clear-history") => {
                    let _ = tx.send(Msg::ClearHistory);
                    if let Some(w) = waker { w.wake(); }
                    serde_json::json!({"ok": true})
                }
                _ => serde_json::json!({"ok": false, "error": "unknown cmd"}),
            }
        });
    }

    // r100fix1: `markhor-notify center` starts the daemon
    // with the Notice Center open (panel clock fallback
    // when the daemon was not running).
    let open_center_on_start =
        args.get(1).map(|s| s.as_str()) == Some("center");
    let epoch_atom = markhor_x11::popup_epoch_atom(&conn);
    let mut daemon = Daemon {
        conn,
        screen,
        root,
        atoms,
        visual,
        colormap,
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        theme,
        history: load_history(),
        banners: Vec::new(),
        center: None,
        center_scroll: 0,
        center_last_scroll: std::time::Instant::now(),
        center_sb_drag: None,
        center_bg: None,
        center_scene: markhor_render::scene::Scene::new(),
        center_bg_gen: 0,
        center_exposes: 0,
        center_epoch: 0,
        center_grabbed: false, center_anim: None, held: Vec::new(),
        epoch_atom,
        tx,
    };
    let _ = daemon.conn.change_window_attributes(daemon.root, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE));

    if open_center_on_start {
        daemon.toggle_center();
    }
    loop {
        // Drain messages.
        while let Ok(msg) = rx.try_recv() {
            match msg {
                Msg::New(n, expire) => {
                    if app_disabled(&n.app) {
                        markhor_core::log("markhor-notify", &format!("NOTIF_DROPPED app={} (disabled in Settings)", n.app));
                        continue;
                    }
                    if !n.transient {
                        daemon.history.retain(|h| h.id != n.id);
                        daemon.history.push(n.clone());
                        if daemon.history.len() > 50 {
                            daemon.history.remove(0);
                        }
                        save_history(&daemon.history);
                    }
                    daemon.show_banner(&n, expire);
                    if daemon.center.is_some() {
                        daemon.draw_center();
                    }
                }
                Msg::Close(id) => {
                    daemon.held.retain(|(h, _, _)| h.id != id);
                    daemon.dismiss(id, 3);
                }
                Msg::ToggleCenter => daemon.toggle_center(),
                Msg::ClearHistory => {
                    daemon.history.clear();
                    save_history(&daemon.history);
                    // R8: Clear All left live banners up.
                    let ids: Vec<u32> = daemon.banners.iter().map(|b| b.id).collect();
                    for id in ids { daemon.dismiss(id, 2); }
                    daemon.held.clear();
                    if daemon.center.is_some() {
                        daemon.draw_center();
                    }
                }
            }
        }
        // R8: held banners re-show when the block clears.
        if !daemon.held.is_empty() && daemon.banner_block().is_none() {
            let held = std::mem::take(&mut daemon.held);
            for (n, expire, since) in held {
                // R27: a banner held past its own expiry
                // (locked for an hour, expire 5 s) is stale
                // news; history has it, don't re-banner it.
                // Critical / never-expire still re-show.
                let eff = effective_expire(expire, n.urgency);
                if eff > 0 && since.elapsed().as_millis() as i64
                    > (eff as i64).max(30_000) {
                    println!("BANNER_HELD_EXPIRED id={}", n.id);
                    continue;
                }
                println!("BANNER_UNHELD id={}", n.id);
                daemon.show_banner(&n, expire);
            }
        }
        // Expire banners (hover pauses the clock, macOS-style).
        let now = std::time::Instant::now();
        let expired: Vec<u32> = daemon
            .banners
            .iter()
            .filter(|b| b.expire_ms > 0 && b.hover_since.is_none()
                && now.duration_since(b.shown).as_millis() as i32 >= b.expire_ms)
            .map(|b| b.id)
            .collect();
        for id in expired {
            daemon.dismiss(id, 1);
        }
        if daemon.theme.poll() {
            daemon.icons.set_theme(&daemon.theme.theme.icon_theme.clone());
            let ids: Vec<u32> = daemon.banners.iter().map(|b| b.id).collect();
            for id in ids {
                daemon.draw_banner(id);
            }
            if daemon.center.is_some() {
                daemon.draw_center();
            }
        }
        // v0.0.19 banner entrance tick: redraw unsettled banners
        // each loop pass.
        let animating: Vec<u32> = daemon
            .banners
            .iter()
            .filter(|b| !b.slide_done && (entrance_active(Some(&b.entrance), &daemon.theme.metrics)
                || !b.entrance.active() || !daemon.theme.metrics.fade_on()))
            .map(|b| b.id)
            .collect();
        for id in &animating {
            daemon.draw_banner(*id);
        }
        let center_animating = daemon.center_tick();
        let event = match daemon.conn.poll_for_event() {
            Ok(Some(e)) => e,
            Ok(None) => {
                let wait = if animating.is_empty() && !center_animating { 250 } else { daemon.theme.metrics.frame_interval_ms(daemon.theme.metrics.reduced_performance(markhor_x11::comp_off(&daemon.conn, daemon.root))) };
                let extra: &[i32] = match &wake_pipe {
                    Some(p) => &[p.read_fd()],
                    None => &[],
                };
                markhor_x11::wait_readable_fds(&daemon.conn, extra, wait);
                if let Some(p) = &wake_pipe { p.drain(); }
                continue;
            }
            Err(_) => break,
        };
        match event {
            Event::PropertyNotify(e) => {
                // Item P8: another shell popup opened — close.
                if e.atom == daemon.epoch_atom
                    && daemon.center.is_some()
                    && markhor_x11::popup_epoch(&daemon.conn, daemon.root) != daemon.center_epoch
                {
                    daemon.toggle_center();
                    println!("NOTIFY_CENTER_EPOCH_CLOSE");
                }
            }
            Event::KeyPress(e) => {
                if e.detail == 9 && daemon.center.is_some() {
                    daemon.toggle_center();
                }
            }
            Event::Expose(e) => {
                if e.count > 0 { continue; } // coalesce shape-expose burst (v0.0.53)
                if let Some(b) = daemon.banners.iter_mut().find(|b| b.win == e.window) {
                    // S8-001: exposes during the slide were
                    // swallowed and the first counted expose
                    // skipped invalidation, so clipped content
                    // never came back. Always invalidate; the
                    // paced tick draws while sliding, a settled
                    // banner redraws now.
                    b.scene.invalidate_present();
                    b.exposes += 1;
                    let (id, sliding) = (b.id, b.entrance.active() && !b.slide_done);
                    if !sliding {
                        daemon.draw_banner(id);
                    }
                } else if Some(e.window) == daemon.center {
                    if daemon.center_exposes > 0 {
                        daemon.center_scene.invalidate_present();
                    }
                    daemon.center_exposes += 1;
                    daemon.draw_center();
                }
            }
            Event::MotionNotify(e) => {
                // v0.0.67: Center scrollbar thumb drag scrolls
                // live 1:1 (row units).
                if Some(e.event) == daemon.center {
                    if let Some((grab, track_y, track_h, thumb_h)) = daemon.center_sb_drag {
                        let (_, sh) = markhor_x11::screen_size(&daemon.conn, daemon.screen);
                        let h = sh as i32 - daemon.theme.metrics.panel_height;
                        let visible_rows = daemon.center_visible(h);
                        let max_off = daemon.history.len().saturating_sub(visible_rows);
                        let next = center_sb_drag_offset(e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                        daemon.center_last_scroll = std::time::Instant::now();
                        if next != daemon.center_scroll {
                            daemon.center_scroll = next;
                            println!("NOTIFY_SB_DRAG offset={} max={}", next, max_off);
                            daemon.draw_center();
                        }
                    }
                }
            }
            Event::ButtonRelease(e) => {
                // v0.0.67: release ends a Center scrollbar drag,
                // wherever the pointer is (popup grab delivers
                // it here even outside the panel).
                if e.detail == 1 && daemon.center_sb_drag.take().is_some() {
                    let (_, sh) = markhor_x11::screen_size(&daemon.conn, daemon.screen);
                    let h = sh as i32 - daemon.theme.metrics.panel_height;
                    let visible_rows = daemon.center_visible(h);
                    let max_off = daemon.history.len().saturating_sub(visible_rows);
                    println!("NOTIFY_SB_DRAG_END offset={} max={}", daemon.center_scroll, max_off);
                    daemon.draw_center();
                }
            }
            Event::EnterNotify(e) => {
                if let Some(b) = daemon.banners.iter_mut().find(|b| b.win == e.event) {
                    if b.hover_since.is_none() {
                        b.hover_since = Some(std::time::Instant::now());
                        println!("BANNER_HOVER id={}", b.id);
                    }
                }
            }
            Event::LeaveNotify(e) => {
                if let Some(b) = daemon.banners.iter_mut().find(|b| b.win == e.event) {
                    if let Some(since) = b.hover_since.take() {
                        b.shown += since.elapsed();
                        println!("BANNER_UNHOVER id={}", b.id);
                    }
                }
            }
            Event::ButtonPress(e) => {
                if let Some((id, bh, truncated)) = daemon.banners.iter().find(|b| b.win == e.event).map(|b| (b.id, b.height, b.truncated)) {
                    // Item K1: a click in the shadow margin is
                    // OUTSIDE the card — it must not dismiss.
                    let mg = daemon.mg();
                    let (_, _, bw, _) = daemon.banner_geom(0);
                    let (cx, cy) = (e.event_x as i32 - mg, e.event_y as i32 - mg);
                    if cx >= 4 && cx < bw - 4 && cy >= 2 && cy < bh - 2 {
                        // S8-002: button first, then the
                        // "default" whole-banner action.
                        if let Some(n) = daemon.banners.iter().find(|b| b.id == id).map(|b| b.notif.clone()) {
                            let buttons = action_buttons(&n);
                            let hit = action_rects(bw, bh, buttons.len()).iter()
                                .position(|(rx, ry, rw, rh)|
                                    cx >= *rx && cx < rx + rw && cy >= *ry && cy < ry + rh);
                            if let Some(i) = hit {
                                emit_action(id, &buttons[i].0);
                            } else if n.actions.iter().any(|(k, _)| k == "default") {
                                emit_action(id, "default");
                            }
                        }
                        daemon.dismiss(id, 2);
                        // v0.0.16: a body too long for the banner
                        // cap stays reachable — the click opens
                        // the Center, where it wraps in full.
                        if truncated && daemon.center.is_none() {
                            daemon.toggle_center();
                            println!("BANNER_CLICK_CENTER id={}", id);
                        }
                    }
                } else if Some(e.event) == daemon.center {
                    // Item P8: while grabbed, an outside press is
                    // delivered here with root coords outside the
                    // Center's rect — dismiss, consumed.
                    if daemon.center_grabbed && e.detail != 4 && e.detail != 5 {
                        let mon2 = markhor_x11::primary_monitor(&daemon.conn, daemon.screen);
                        let (rx, ry) = (e.root_x as i32, e.root_y as i32);
                        if rx < mon2.right() - CENTER_W.min(mon2.w)
                            || ry < mon2.y + daemon.theme.metrics.panel_height {
                            daemon.toggle_center();
                            let _ = daemon.conn.flush();
                            continue;
                        }
                    }
                    if e.detail == 4 || e.detail == 5 {
                        // Wheel (v0.0.8 scroll tokens): 3 items per
                        // notch, scaled/signed by the shared tokens.
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * daemon.theme.metrics.scroll_factor()).round() as i32;
                        let next = (daemon.center_scroll as i32 + delta).max(0) as usize;
                        daemon.center_scroll = next.min(daemon.history.len());
                        daemon.center_last_scroll = std::time::Instant::now();
                        daemon.draw_center();
                    } else if e.detail == 1
                        && daemon.center_scrollbar_press(e.event_x as i32, e.event_y as i32) {
                        // v0.0.67 thumb drag / track click handled.
                    } else if {
                        // The rect painting used, measured the
                        // same way (label width, button_height).
                        let surf = markhor_render::new_surface(4, 4);
                        let ctx = cairo::Context::new(&surf).unwrap();
                        let (bx, by, bw, bh) = clear_all_rect(&ctx, &daemon.theme.metrics);
                        (e.event_x as i32) >= bx && (e.event_x as i32) < bx + bw
                            && (e.event_y as i32) >= by && (e.event_y as i32) < by + bh
                    } {
                        // Clear All button zone.
                        daemon.history.clear();
                        save_history(&daemon.history);
                        let ids: Vec<u32> = daemon.banners.iter().map(|b| b.id).collect();
                        for id in ids { daemon.dismiss(id, 2); }
                        daemon.held.clear();
                        daemon.center_scroll = 0;
                        daemon.draw_center();
                    } else if e.detail == 1 {
                        // R8: Center cards were inert — the
                        // default action was unreachable once
                        // the banner expired. Click invokes it
                        // (if any) and removes the entry, the
                        // macOS notification-click behaviour.
                        let cards = daemon.center_cards();
                        let heights: Vec<i32> = cards.iter().map(|(_, c)| c.h).collect();
                        let (_, sh2) = markhor_x11::screen_size(&daemon.conn, daemon.screen);
                        let panel_h = sh2 as i32 - daemon.theme.metrics.panel_height;
                        let gap = daemon.theme.metrics.spacing_sm.max(0);
                        let rows = center_row_tops(&heights, daemon.center_scroll, panel_h, gap);
                        let (mx, my) = (e.event_x as i32, e.event_y as i32);
                        for (i, top) in rows {
                            let (n, card) = &cards[i];
                            if my >= top && my < top + card.h
                                && (mx as f64) >= card.card_x
                                && (mx as f64) < card.card_x + card.card_w
                            {
                                let n = n.clone();
                                if n.actions.iter().any(|(k, _)| k == "default") {
                                    emit_action(n.id, "default");
                                }
                                println!("CENTER_CLICK id={} app={}", n.id, n.app);
                                daemon.history.retain(|h| h.id != n.id);
                                save_history(&daemon.history);
                                daemon.dismiss(n.id, 2);
                                daemon.draw_center();
                                break;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        let _ = daemon.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seen_apps_retained_past_fifty_sorted_deduped() {
        // 60 fillers already seen; the 61st app sorts last
        // alphabetically, exactly the one the old
        // sort-then-truncate(50) dropped on every write.
        let mut list: Vec<String> =
            (1..=60).map(|i| format!("NotifyApp{:02}", i)).collect();
        list = seen_apps_with(list, "Zqxwtarget Notify").unwrap();
        assert_eq!(list.len(), 61);
        assert_eq!(list.last().map(|s| s.as_str()), Some("Zqxwtarget Notify"));
        let mut sorted = list.clone();
        sorted.sort();
        assert_eq!(list, sorted);
        // Dedupe and empty names write nothing.
        assert!(seen_apps_with(list.clone(), "Zqxwtarget Notify").is_none());
        assert!(seen_apps_with(list, "").is_none());
    }

    #[test]
    fn center_scrollbar_drag_and_click_offsets() {
        // 1280x800 panel: Center h=772, track y=74 h=682,
        // 30 notifications, 8 visible rows, max offset 22,
        // thumb h=181, travel 501.
        let sb = center_scrollbar(772, 30, 8, 0).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (370, 74, 682));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off), (74, 181, 22));
        // No overflow, no scrollbar.
        assert!(center_scrollbar(772, 8, 8, 0).is_none());
        assert!(center_scrollbar(772, 3, 8, 0).is_none());
        // Bottom offset puts the thumb flush with the track end.
        let end = center_scrollbar(772, 30, 8, 22).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 74 + 682);
        // Grabbed 90 px into the thumb at offset 0: no jump,
        // half travel (+250) is half the offset range, ends
        // clamp, no overflow stays 0.
        assert_eq!(center_sb_drag_offset(164, 90, 74, 682, 181, 22), 0);
        assert_eq!(center_sb_drag_offset(414, 90, 74, 682, 181, 22), 11);
        assert_eq!(center_sb_drag_offset(665, 90, 74, 682, 181, 22), 22);
        assert_eq!(center_sb_drag_offset(9999, 90, 74, 682, 181, 22), 22);
        assert_eq!(center_sb_drag_offset(-9999, 90, 74, 682, 181, 22), 0);
        assert_eq!(center_sb_drag_offset(400, 90, 74, 682, 181, 0), 0);
        // Round-trip: dragging to the painted thumb position
        // returns (within a row) the offset it was painted at.
        let mid = center_scrollbar(772, 30, 8, 11).unwrap();
        assert!((center_sb_drag_offset(mid.thumb_y + 90, 90, 74, 682, mid.thumb_h, 22) as i32 - 11).abs() <= 1);
        // Track click: page = one visible screen (8 rows),
        // position jumps proportionally.
        assert_eq!(center_sb_click_offset(700, 74, 682, 11, 22, 8, false), 19);
        assert_eq!(center_sb_click_offset(100, 74, 682, 11, 22, 8, false), 3);
        assert_eq!(center_sb_click_offset(415, 74, 682, 0, 22, 8, true), 11);
        assert_eq!(center_sb_click_offset(400, 74, 682, 0, 0, 8, false), 0);
    }
    fn test_ctx() -> (cairo::ImageSurface, cairo::Context) {
        let surf = markhor_render::new_surface(600, 200);
        let ctx = cairo::Context::new(&surf).unwrap();
        (surf, ctx)
    }

    /// Ink top of a line ink-centred in its line box, the way
    /// draw_text_box_vcenter places the title and meta lines.
    fn centred_ink(ctx: &cairo::Context, m: &markhor_theme::Metrics, box_y: f64, line_h: f64, weight: markhor_render::Weight, text: &str) -> (f64, f64) {
        let (_, _, _, ink_h, _, _, _) =
            markhor_render::text_ink(ctx, &m.font_family, m.small_font_size, weight, text);
        let top = box_y + (line_h - ink_h) / 2.0;
        (top, top + ink_h)
    }

    #[test]
    fn center_card_height_follows_the_body() {
        // Owner screenshot (2026-12-17): the fixed card left a
        // 16.5 px ink gap above app/time for a one-line body
        // and overlapped it by 0.5 px for two lines.
        let (_s, ctx) = test_ctx();
        let m = markhor_theme::Metrics::default();
        let one = center_card_layout(&ctx, &m, "Sunny all afternoon, cold after sunset.");
        let two = center_card_layout(&ctx, &m,
            "A much longer notification body that definitely wraps onto a second line in the card and then keeps going well past it too.");
        let none = center_card_layout(&ctx, &m, "");
        // Heights depend on the line count only: one line box
        // apart, and a descender-free body is the same card as
        // a descender-heavy one.
        assert_eq!(two.h - one.h, one.line_h.round() as i32);
        assert_eq!(one.h - none.h, one.line_h.round() as i32);
        assert_eq!(one.h, center_card_layout(&ctx, &m, "No rain in town").h);
        assert!(none.body_y.is_none());
        // Icon centred on the card at every height; text inset
        // from the card's right edge equals the icon's from
        // the left.
        for c in [one, two, none] {
            assert!((c.icon_y + CENTER_ICON / 2.0 - c.h as f64 / 2.0).abs() < 0.01);
            assert!((c.card_x + c.card_w - (c.text_x + c.text_w) - (c.icon_x - c.card_x)).abs() < 0.01);
        }
        // The gap the owner saw, in ink, for one and two lines:
        // clearly there, nowhere near a blank line, and the
        // same for both.
        let mut gaps = Vec::new();
        for (c, body) in [
            (one, "Sunny all afternoon, cold after sunset."),
            (two, "A much longer notification body that definitely wraps onto a second line in the card and then keeps going well past it too."),
        ] {
            let (_, _, _, _, ink_bottom) = markhor_render::wrapped_text_geometry(
                &ctx, c.text_w, &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal, body, 2);
            let body_ink_bottom = c.body_y.unwrap() + ink_bottom;
            let (meta_top, meta_bottom) = centred_ink(&ctx, &m, c.meta_y, c.line_h,
                markhor_render::Weight::Normal, "Weather · 12:21");
            let gap = meta_top - body_ink_bottom;
            println!("card h={} body_ink_bottom={body_ink_bottom:.1} meta_ink={meta_top:.1}..{meta_bottom:.1} gap={gap:.1}", c.h);
            assert!((4.0..=12.0).contains(&gap), "body-to-meta ink gap {gap}");
            gaps.push(gap);
            // Bottom ink pad matches the top one within 2 px.
            let (title_top, _) = centred_ink(&ctx, &m, c.title_y, c.line_h,
                markhor_render::Weight::Semibold, "Clear skies in Hunza");
            assert!((title_top - (c.h as f64 - meta_bottom)).abs() <= 2.0,
                "top ink pad {title_top}, bottom {}", c.h as f64 - meta_bottom);
        }
        assert!((gaps[0] - gaps[1]).abs() <= 2.0, "one/two line gaps {gaps:?}");
        // Large text: the card grows with the font instead of
        // outgrowing a fixed pitch (88 px card on 84 before).
        let mut big = markhor_theme::Metrics::default();
        big.font_size = 17.0;
        markhor_theme::derive_text_roles(&mut big, &[]);
        let big_one = center_card_layout(&ctx, &big, "Due later today.");
        let big_two = center_card_layout(&ctx, &big,
            "A much longer notification body that wraps onto a second line here and beyond it as well.");
        println!("font17 cards one={} two={} line={}", big_one.h, big_two.h, big_one.line_h);
        assert!(big_one.h > one.h && big_two.h > big_one.h);
    }

    #[test]
    fn center_scroll_range_uses_real_card_heights() {
        // Ten 65 px cards, 8 px gaps, 300 px viewport: four
        // whole cards fit (4*65 + 3*8 = 284), so the max
        // offset is 6 and a screenful is 4.
        let heights = vec![65; 10];
        assert_eq!(center_visible_rows(&heights, 300, 8), 4);
        // Everything fits: no scroll range at all.
        assert_eq!(center_visible_rows(&heights[..4], 300, 8), 4);
        assert_eq!(center_visible_rows(&[], 300, 8), 1);
        // Mixed heights: the end of the list is what decides.
        let mixed = [82, 82, 65, 65, 65, 65];
        assert_eq!(center_visible_rows(&mixed, 300, 8), 4);
        // Whole cards only, spacing_sm apart, first card shown
        // even when the panel is shorter than it is.
        let tops = center_row_tops(&heights, 6, CENTER_TOP + 308, 8);
        assert_eq!(tops, vec![(6, 74), (7, 147), (8, 220), (9, 293)]);
        assert_eq!(center_row_tops(&[82, 65], 0, 120, 8), vec![(0, 74)]);
        assert!(center_row_tops(&heights, 10, 700, 8).is_empty());
    }

    #[test]
    fn clear_all_label_is_ink_centred_and_never_ellipsised() {
        let (_s, ctx) = test_ctx();
        for font in [11.0, 17.0] {
            let mut m = markhor_theme::Metrics::default();
            m.font_size = font;
            markhor_theme::derive_text_roles(&mut m, &[]);
            let (bx, by, bw, bh) = clear_all_rect(&ctx, &m);
            let size = m.small_font_size + 1.0;
            let (tw, _) = markhor_render::text_size(&ctx, &m.font_family, size, markhor_render::Weight::Normal, "Clear All");
            assert!(bw as f64 >= tw + 2.0 * m.row_padding_x as f64, "font {font}: rect {bw} label {tw}");
            assert_eq!(bx + bw, CENTER_W - m.spacing_lg);
            // The ink draw_text_box_vcenter places: equal above
            // and below (12 / 3 before the fix).
            let (_, ink_y, _, ink_h, _, _, _) =
                markhor_render::text_ink(&ctx, &m.font_family, size, markhor_render::Weight::Normal, "Clear All");
            let oy = markhor_render::vcenter_origin_y(&ctx, &m.font_family, size,
                markhor_render::Weight::Normal, "Clear All", by as f64, bh as f64);
            let above = oy + ink_y - by as f64;
            let below = bh as f64 - above - ink_h;
            println!("font {font}: Clear All rect {bx},{by} {bw}x{bh} ink {above:.1} above / {below:.1} below");
            assert!((above - below).abs() < 0.01);
            assert!(above >= m.selection_padding_y as f64);
        }
    }

    #[test]
    fn center_cards_paint_with_balanced_ink() {
        // The real painters on a headless surface, measured in
        // pixels: title / body / meta ink bands per card and
        // the Clear All ink inside its rect. Writes the proof
        // PNG when MARKHOR_NOTIFY_PROOF names a path.
        let m = markhor_theme::Metrics::default();
        let t = markhor_theme::Theme::builtin("light");
        let notifs = [
            ("Weather", "Clear skies in Hunza", "Sunny all afternoon, cold after sunset.", "weather-clear", "12:21"),
            ("Reminders", "Send the proposal", "Due later today.", "reminders", "11:47"),
            ("Markhor Store", "Updates available", "Three packages can be updated, including a security fix for the browser and new icon themes.", "markhor-store", "11:04"),
            ("Calendar", "Release review at 16:00", "", "calendar", "10:19"),
        ];
        let (w, h) = (CENTER_W, 480);
        let mut surf = markhor_render::new_surface(w, h);
        let mut tops = Vec::new();
        let button;
        {
            let ctx = cairo::Context::new(&surf).unwrap();
            // The backdrop the cards sit on live, painted
            // the way draw_center node 1 paints it: the
            // wallpaper (stood in for by its fallback
            // colour) under the menu_background translucency
            // veil. The veil matters since the default
            // wallpaper became dark Highlands dusk in Light
            // too — bare fallback is ink-dark and is NOT
            // what a user sees behind the header.
            markhor_render::set(&ctx, t.colors.c(&t.colors.wallpaper_fallback));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            markhor_render::set(&ctx, t.colors.c(&t.colors.menu_background)
                .with_alpha(m.effective_translucency_alpha()));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            paint_center_header(&ctx, &m, &t, "Do Not Disturb is on — banners are held", 1);
            button = clear_all_rect(&ctx, &m);
            let mut icons = markhor_render::IconCache::new(&t.icon_theme);
            let mut y = CENTER_TOP;
            for (i, (app, summary, body, icon, time)) in notifs.iter().enumerate() {
                let n = Notif { id: i as u32 + 1, app: (*app).into(), summary: (*summary).into(),
                    body: (*body).into(), icon: (*icon).into(), time: (*time).into(), urgency: 1, actions: Vec::new(), epoch: 0, transient: false, suppress_sound: false };
                let c = center_card_layout(&ctx, &m, body);
                ctx.save().unwrap();
                ctx.translate(0.0, y as f64);
                paint_center_card(&ctx, &mut icons, &m, &t, &n, &c);
                ctx.restore().unwrap();
                tops.push((y, c));
                y += c.h + m.spacing_sm.max(0);
            }
        }
        if let Ok(path) = std::env::var("MARKHOR_NOTIFY_PROOF") {
            let mut f = std::fs::File::create(&path).unwrap();
            surf.write_to_png(&mut f).unwrap();
            println!("proof written to {path}");
        }
        // Dark-ink row bands in a zone (ARGB32, little-endian).
        // Threshold 160: text/text_secondary ink cores sit
        // well below it, while the veiled dusk backdrop
        // (~187-195) and the light cards above it do not
        // count as ink (200 counted the backdrop itself
        // once the default wallpaper went dark).
        let stride = surf.stride() as usize;
        let data = surf.data().unwrap();
        let bands = |x0: i32, x1: i32, y0: i32, y1: i32| -> Vec<(i32, i32)> {
            let mut out: Vec<(i32, i32)> = Vec::new();
            for y in y0..y1 {
                let dark = (x0..x1).any(|x| {
                    let i = y as usize * stride + x as usize * 4;
                    data[i].max(data[i + 1]).max(data[i + 2]) < 160
                });
                if dark {
                    match out.last_mut() {
                        // Merge a 1-row blank inside a line
                        // (descender separation at the §3.5
                        // 360 px width); real line gaps are
                        // far larger.
                        Some(last) if y <= last.1 + 2 => last.1 = y,
                        _ => out.push((y, y)),
                    }
                }
            }
            out
        };
        let (bx, by, bw, bh) = button;
        let ink = bands(bx, bx + bw, by, by + bh);
        assert_eq!(ink.len(), 1, "Clear All ink bands {ink:?}");
        let (above, below) = (ink[0].0 - by, by + bh - 1 - ink[0].1);
        println!("Clear All painted ink {ink:?} in rect y={by} h={bh}: {above} above / {below} below");
        assert!((above - below).abs() <= 1, "Clear All ink {above} above, {below} below");
        for (i, (y, c)) in tops.iter().enumerate() {
            let bands = bands(c.text_x as i32, (c.text_x + c.text_w) as i32, *y, y + c.h);
            let rel: Vec<(i32, i32)> = bands.iter().map(|(a, b)| (a - y, b - y)).collect();
            println!("card {i} y={y} h={} ink bands {rel:?}", c.h);
            // Title, body line(s), meta — the empty-body card
            // has two bands, two-line cards four. At the §3.5
            // 360 px panel width card 0's body stays one
            // line; descender bands merge above.
            assert_eq!(rel.len(), [3, 3, 4, 2][i], "card {i} bands {rel:?}");
            let gap = rel[rel.len() - 1].0 - rel[rel.len() - 2].1 - 1;
            if i < 3 {
                assert!((4..=12).contains(&gap), "card {i} painted body-to-meta gap {gap}");
            }
            // Ink pads: present, and top/bottom within 3 px.
            let (top, bottom) = (rel[0].0, c.h - 1 - rel[rel.len() - 1].1);
            assert!(top >= 4 && bottom >= 4 && (top - bottom).abs() <= 3,
                "card {i} ink pads {top}/{bottom}");
        }
    }
    #[test]
    fn urgency_actions_markup() {
        assert_eq!(effective_expire(0, 2), 0);
        assert_eq!(effective_expire(-1, 2), 0);
        assert_eq!(effective_expire(-1, 1), 5000);
        assert_eq!(effective_expire(-1, 0), 4000);
        assert_eq!(effective_expire(9000, 2), 9000);
        assert_eq!(strip_markup("<b>Bold</b> &amp; <a href=\"x\">link</a><br>next"),
            "Bold & link\nnext");
        let a = parse_actions(&["default".into(), "Open".into(),
            "snooze".into(), "Snooze".into()]);
        assert_eq!(a.len(), 2);
        let n = Notif { id: 1, app: "A".into(), summary: "s".into(),
            body: String::new(), icon: String::new(), time: String::new(),
            urgency: 2, actions: a, epoch: 0, transient: false, suppress_sound: false };
        assert_eq!(action_buttons(&n), vec![("snooze".to_string(), "Snooze".to_string())]);
        let rects = action_rects(360, 124, 2);
        assert_eq!(rects.len(), 2);
        assert!(rects.iter().all(|(x, y, w, h)| *x >= 62 && x + w <= 346 && y + h <= 124));
        // Old history JSON without the new fields still loads.
        let old: Notif = serde_json::from_str(
            "{\"id\":1,\"app\":\"A\",\"summary\":\"s\",\"body\":\"\",\"icon\":\"\",\"time\":\"\"}").unwrap();
        assert_eq!(old.urgency, 1);
    }

    #[test]
    fn banner_text_block_y_centred() {
        // One-line body in the 84 px card: block centre
        // == card centre (was ~9 px high, top-pinned).
        let (icon_y, app_y, summary_y, body_y) =
            banner_content_ys(84.0, false, Some(17.0));
        let block = banner_block_h(Some(17.0));
        assert!((app_y + block / 2.0 - 42.0).abs() < 0.01);
        assert!((icon_y + BANNER_ICON / 2.0 - 42.0).abs() < 0.01);
        assert_eq!(summary_y, app_y + BANNER_APP_H);
        assert_eq!(body_y, summary_y + BANNER_SUMMARY_H + BANNER_BODY_GAP);
        assert!(app_y >= 8.0 && app_y + block <= 84.0 - 8.0);
        // No body: app+summary centred too.
        let (_, app_y, _, _) = banner_content_ys(84.0, false, None);
        assert!((app_y + banner_block_h(None) / 2.0 - 42.0).abs() < 0.01);
        // Buttons: centred in the area above the row.
        let (_, app_y, _, _) = banner_content_ys(124.0, true, Some(17.0));
        assert!((app_y + block / 2.0 - 42.0).abs() < 0.01);
        // Tall body in its grown card: equal pads.
        let card = banner_block_h(Some(85.0)) + 24.0;
        let (_, app_y, _, _) = banner_content_ys(card, false, Some(85.0));
        assert!((app_y - 12.0).abs() < 0.01);
    }

    #[test]
    fn center_width_covers_scrollbar() {
        // R8 regression: window/scrollbar/press all share
        // CENTER_W; the thumb must be inside it.
        let sb = center_scrollbar(772, 30, 8, 0).unwrap();
        assert!(sb.track_x + 6 <= CENTER_W);
        assert_eq!(sb.track_x, CENTER_W - 10);
    }

    #[test]
    fn center_time_label_dates_old_entries() {
        let now = markhor_core::local_time_parts().unwrap();
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let mut n = Notif { id: 1, app: "Mail".into(), summary: "s".into(),
            body: String::new(), icon: String::new(), time: "09:41".into(),
            urgency: 1, actions: vec![], epoch, transient: false,
            suppress_sound: false };
        assert_eq!(center_time_label(&n, Some(&now)),
            markhor_core::fmt_clock(now.h, now.mi, None));
        n.epoch = epoch - 3 * 86400;
        let old = center_time_label(&n, Some(&now));
        assert!(old.len() > 5 && old.contains(' '), "dated: {old}");
        n.epoch = 0;
        assert_eq!(center_time_label(&n, Some(&now)), "09:41");
    }

    #[test]
    fn center_groups_by_app_newest_first() {
        let apps: Vec<String> = ["Mail", "Chat", "Mail", "Files", "Chat"]
            .iter().map(|s| s.to_string()).collect();
        // Newest overall is Chat(4): Chat group first (4,1),
        // then Files(3), then Mail (2,0).
        assert_eq!(group_by_app(&apps), vec![4, 1, 3, 2, 0]);
        assert!(group_by_app(&[]).is_empty());
        assert_eq!(CENTER_W, 380, "R8: panel width = window width (was 360 vs 380 window)");
    }
}
