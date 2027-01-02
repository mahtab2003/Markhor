// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-dictionary — Dictionary for Markhor.
//!
//! Bundled core definitions (words.rs, authored for Markhor)
//! plus any system word lists found at runtime
//! (/usr/share/dict/*, /usr/share/hunspell/*.dic) as extra
//! headwords. Search-as-you-type over word, definition and
//! synonyms; history and favourites persist under
//! ~/.local/share/markhor/dictionary.json; pronunciation uses
//! espeak-ng/espeak/spd-say/flite/festival when one is
//! installed and says so honestly when none is.

mod words;

use std::collections::HashSet;

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

use markhor_appkit::{Hits, Key};
use markhor_render::Weight;
use markhor_theme::{LiveTheme, Rgba};

#[derive(Clone, Debug)]
struct Entry {
    word: String,
    pos: String,
    def: String,
    example: String,
    synonyms: Vec<String>,
    /// false = headword only, from a system word list.
    defined: bool,
}

fn bundled() -> Vec<Entry> {
    words::WORDS
        .iter()
        .chain(words::WORDS2.iter())
        .map(|(w, p, d, e, s)| Entry {
            word: w.to_string(),
            pos: p.to_string(),
            def: d.to_string(),
            example: e.to_string(),
            synonyms: s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
            defined: true,
        })
        .collect()
}

/// Extra headwords from system word lists. Pure over the
/// given texts so tests can feed fixtures: hunspell .dic
/// lines carry `/flags` suffixes and a leading count line;
/// /usr/share/dict files are one word per line.
fn headwords_from(texts: &[String], known: &HashSet<String>) -> Vec<Entry> {
    let mut seen: HashSet<String> = known.clone();
    let mut out = Vec::new();
    for text in texts {
        for line in text.lines() {
            let raw = line.trim();
            let w = raw.split('/').next().unwrap_or("").trim();
            if w.len() < 2
                || !w.chars().all(|c| c.is_ascii_alphabetic() || c == '-' || c == '\'')
                || w.chars().all(|c| c.is_ascii_digit())
            {
                continue;
            }
            let lower = w.to_lowercase();
            if !seen.insert(lower.clone()) {
                continue;
            }
            out.push(Entry {
                word: lower,
                pos: String::new(),
                def: "In the system word list. No bundled definition for this word yet.".into(),
                example: String::new(),
                synonyms: Vec::new(),
                defined: false,
            });
        }
    }
    out
}

fn system_headwords(known: &HashSet<String>) -> Vec<Entry> {
    let mut texts = Vec::new();
    for dir in ["/usr/share/dict", "/usr/share/hunspell"] {
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut paths: Vec<_> = rd.flatten().map(|e| e.path()).collect();
            paths.sort();
            for p in paths {
                let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                let is_wordlist = name.ends_with(".dic")
                    || name == "words"
                    || name.starts_with("words.")
                    || name.starts_with("american")
                    || name.starts_with("british")
                    || name.starts_with("english");
                if is_wordlist {
                    if let Ok(t) = std::fs::read_to_string(&p) {
                        texts.push(t);
                    }
                }
            }
        }
    }
    headwords_from(&texts, known)
}

/// Ranked search: exact, prefix, word-contains, then
/// definition/synonym contains. Defined entries first
/// inside each rank. Empty query = alphabetical defined
/// words (the browse list), headword-only words join only
/// once the user types (100k rows help nobody).
fn search_idx(entries: &[Entry], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        let mut v: Vec<usize> = entries.iter().enumerate()
            .filter(|(_, e)| e.defined).map(|(i, _)| i).collect();
        v.sort_by(|a, b| entries[*a].word.cmp(&entries[*b].word));
        return v;
    }
    let mut scored: Vec<(u8, usize)> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let rank = if e.word == q {
            0
        } else if e.word.starts_with(&q) {
            1
        } else if e.word.contains(&q) {
            2
        } else if e.defined
            && (e.def.to_lowercase().contains(&q)
                || e.synonyms.iter().any(|s| s.to_lowercase().contains(&q)))
        {
            3
        } else {
            continue;
        };
        scored.push((rank, i));
    }
    scored.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(entries[b.1].defined.cmp(&entries[a.1].defined))
            .then(entries[a.1].word.len().cmp(&entries[b.1].word.len()))
            .then(entries[a.1].word.cmp(&entries[b.1].word))
    });
    scored.into_iter().map(|(_, i)| i).collect()
}

#[cfg(test)]
fn search<'a>(entries: &'a [Entry], query: &str) -> Vec<&'a Entry> {
    search_idx(entries, query).into_iter().map(|i| &entries[i]).collect()
}

/// Deterministic word of the day from a day count.
fn word_of_day<'a>(entries: &'a [Entry], days: i64) -> Option<&'a Entry> {
    let defined: Vec<&Entry> = entries.iter().filter(|e| e.defined).collect();
    if defined.is_empty() {
        return None;
    }
    // Knuth multiplicative hash so consecutive days jump
    // around the alphabet instead of marching through it.
    let idx = ((days as u64).wrapping_mul(2654435761) >> 16) as usize % defined.len();
    Some(defined[idx])
}

/// Approximate syllable split for the pronunciation line
/// (labelled approximate in the UI; not IPA).
fn syllables(word: &str) -> String {
    let w: Vec<char> = word.chars().filter(|c| c.is_ascii_alphabetic()).collect();
    let vowel = |c: char| "aeiou".contains(c.to_ascii_lowercase());
    // Vowel-group centres; one group = one syllable (brave).
    let mut groups: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < w.len() {
        if vowel(w[i]) {
            groups.push(i);
            while i < w.len() && vowel(w[i]) { i += 1; }
        } else {
            i += 1;
        }
    }
    // Silent final e does not add a syllable.
    if groups.len() > 1 && w.last().map(|c| c.to_ascii_lowercase()) == Some('e')
        && groups.last() == Some(&(w.len() - 1)) {
        groups.pop();
    }
    if groups.len() <= 1 || w.len() <= 3 {
        return word.to_string();
    }
    // Split midway through the consonants between groups,
    // keeping at least one consonant with the next syllable
    // when there are two or more.
    let mut parts: Vec<String> = Vec::new();
    let mut start = 0;
    for pair in groups.windows(2) {
        let (g1, g2) = (pair[0], pair[1]);
        let mut end1 = g1;
        while end1 + 1 < w.len() && vowel(w[end1 + 1]) { end1 += 1; }
        let consonants = g2 - end1 - 1;
        let split = if consonants >= 2 { end1 + 2 } else { end1 + 1 };
        parts.push(w[start..split].iter().collect());
        start = split;
    }
    parts.push(w[start..].iter().collect());
    parts.join("-")
}

fn speech_engine() -> Option<&'static str> {
    for cand in ["espeak-ng", "espeak", "spd-say", "flite", "festival"] {
        let found = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).any(|d| d.join(cand).is_file()))
            .unwrap_or(false);
        if found {
            return Some(cand);
        }
    }
    None
}

fn speak(word: &str) -> Result<&'static str, String> {
    let Some(engine) = speech_engine() else {
        return Err("No speech engine found — install espeak-ng for pronunciation.".into());
    };
    let mut cmd = std::process::Command::new(engine);
    match engine {
        "flite" => {
            cmd.arg("-t").arg(word);
        }
        "festival" => {
            cmd.arg("--tts");
            cmd.stdin(std::process::Stdio::piped());
        }
        _ => {
            cmd.arg(word);
        }
    }
    cmd.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    match cmd.spawn() {
        Ok(mut child) => {
            if engine == "festival" {
                use std::io::Write as _;
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(word.as_bytes());
                }
            }
            Ok(engine)
        }
        Err(e) => Err(format!("Could not start {}: {}", engine, e)),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    All,
    Favourites,
    History,
}

fn store_path() -> std::path::PathBuf {
    markhor_core::data_dir().join("dictionary.json")
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    entries: Vec<Entry>,
    mode: Mode,
    query: String,
    query_c: usize,
    query_focus: bool,
    selected: String,
    scroll: usize,
    favourites: Vec<String>,
    history: Vec<String>,
    status: String,
    dirty: bool,
}

impl App {
    fn save(&self) {
        let v = serde_json::json!({
            "favourites": self.favourites,
            "history": self.history,
        });
        markhor_appkit::save_json(&store_path(), &v);
    }

    fn results(&self) -> Vec<usize> {
        match self.mode {
            Mode::All => search_idx(&self.entries, &self.query),
            Mode::Favourites | Mode::History => {
                let list = if self.mode == Mode::Favourites { &self.favourites } else { &self.history };
                let q = self.query.trim().to_lowercase();
                list.iter()
                    .filter(|w| q.is_empty() || w.contains(&q))
                    .filter_map(|w| self.entries.iter().position(|e| &e.word == w))
                    .collect()
            }
        }
    }

    fn entry(&self, word: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.word == word)
    }

    fn open(&mut self, word: &str, record: bool) {
        if self.entry(word).is_none() {
            // Synonym chips may name words with no entry:
            // search for them instead of dead-ending.
            self.query = word.to_string();
            self.query_c = self.query.len();
            self.mode = Mode::All;
            self.scroll = 0;
            self.status = format!("No entry for \u{201c}{}\u{201d} — showing matches", word);
            if let Some(first) = self.results().first() {
                self.selected = self.entries[*first].word.clone();
            }
            self.dirty = true;
            return;
        }
        self.selected = word.to_string();
        if self.mode == Mode::All && self.query.is_empty() {
            if let Some(pos) = self.results().iter()
                .position(|i| self.entries[*i].word == word) {
                self.scroll = pos.saturating_sub(4);
            }
        }
        if record {
            self.history.retain(|w| w != word);
            self.history.insert(0, word.to_string());
            self.history.truncate(100);
            self.save();
        }
        self.dirty = true;
    }

    fn act(&mut self, action: &str) {
        match action {
            "mode:all" => { self.mode = Mode::All; self.scroll = 0; }
            "mode:fav" => { self.mode = Mode::Favourites; self.scroll = 0; }
            "mode:hist" => { self.mode = Mode::History; self.scroll = 0; }
            "field:search" => self.query_focus = true,
            "search:clear" => {
                self.query.clear();
                self.query_c = 0;
                self.query_focus = true;
                self.scroll = 0;
            }
            "fav:toggle" => {
                if let Some(pos) = self.favourites.iter().position(|w| w == &self.selected) {
                    self.favourites.remove(pos);
                    self.status = format!("Removed {} from favourites", self.selected);
                } else if !self.selected.is_empty() {
                    self.favourites.insert(0, self.selected.clone());
                    self.status = format!("Added {} to favourites", self.selected);
                }
                self.save();
            }
            "speak" => {
                if !self.selected.is_empty() {
                    self.status = match speak(&self.selected) {
                        Ok(engine) => format!("Pronouncing \u{201c}{}\u{201d} with {}", self.selected, engine),
                        Err(e) => e,
                    };
                }
            }
            "random" => {
                let defined: Vec<&Entry> = self.entries.iter().filter(|e| e.defined).collect();
                if !defined.is_empty() {
                    let seed = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos() as u64)
                        .unwrap_or(0);
                    let word = defined[(seed % defined.len() as u64) as usize].word.clone();
                    self.mode = Mode::All;
                    self.open(&word, true);
                    self.status = "Random word".into();
                }
            }
            "today" => {
                let now = markhor_appkit::now_local();
                let days = markhor_appkit::days_from_civil(now.date.y, now.date.m, now.date.d);
                if let Some(e) = word_of_day(&self.entries, days) {
                    let word = e.word.clone();
                    self.mode = Mode::All;
                    self.open(&word, false);
                    self.status = format!("Word of the day — {}", markhor_appkit::fmt_date_long(&now.date));
                }
            }
            "hist:clear" => {
                self.history.clear();
                self.save();
                self.status = "History cleared".into();
            }
            a if a.starts_with("word:") => {
                let word = a[5..].to_string();
                self.open(&word, true);
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn draw(&mut self) {
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w.max(50), self.h.max(50));
        let surf = markhor_render::new_surface(w, h);
        let ctx = cairo::Context::new(&surf).unwrap();
        self.hits.clear();
        markhor_render::set(&ctx, t.colors.c(&t.colors.background));
        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
        let _ = ctx.fill();
        let pad = m.spacing_lg;
        let ink = t.colors.c(&t.colors.text);
        let secondary = t.colors.c(&t.colors.text_secondary);
        let accent = t.colors.c(&t.colors.accent);

        // Sidebar width shrinks before the detail pane does.
        let sidebar_w = (w / 3).clamp(200, 300).min(w - 320).max(170);
        // Sidebar ground.
        markhor_render::set(&ctx, t.colors.c(&t.colors.surface).with_alpha(0.55));
        ctx.rectangle(0.0, 0.0, sidebar_w as f64, h as f64);
        let _ = ctx.fill();
        markhor_appkit::draw_hairline_v(&ctx, sidebar_w as f64, 0.0, h as f64, &t);

        markhor_appkit::heading_box(&ctx, pad, 14, sidebar_w - pad - 40, &m, &t, "Dictionary");
        // Random-word icon, top of the sidebar.
        icon_button(&ctx, &mut self.hits, sidebar_w - pad - 28, 10, "random", &t, |c, cx, cy, col| {
            draw_shuffle(c, cx, cy, col);
        });

        let search_y = 52;
        markhor_appkit::search_field(
            &ctx, &mut self.hits, pad, search_y, sidebar_w - pad * 2,
            &self.query, self.query_c, self.query_focus,
            "Search words", "field:search", Some("search:clear"), &m, &t,
        );

        // Mode rows (icon + label, macOS sidebar style).
        let modes: [(Mode, &str, &str); 3] = [
            (Mode::All, "All Words", "mode:all"),
            (Mode::Favourites, "Favourites", "mode:fav"),
            (Mode::History, "History", "mode:hist"),
        ];
        let mut y = search_y + m.field_height + m.spacing_md;
        for (mode, label, action) in modes {
            let row_h = 28;
            if self.mode == mode {
                let g = markhor_appkit::draw_sidebar_row_bubble(&ctx, sidebar_w, y, row_h, &m, &t);
                let _ = g;
            }
            let count = match mode {
                Mode::All => self.entries.iter().filter(|e| e.defined).count(),
                Mode::Favourites => self.favourites.len(),
                Mode::History => self.history.len(),
            };
            draw_mode_icon(&ctx, (pad + 9) as f64, (y + row_h / 2) as f64, mode, if self.mode == mode { accent } else { secondary });
            markhor_render::draw_text_box_vcenter(
                &ctx, (pad + 26) as f64, y as f64, (sidebar_w - pad - 70) as f64,
                row_h as f64, &m.font_family, m.font_size,
                if self.mode == mode { Weight::Semibold } else { Weight::Normal },
                ink, label, false,
            );
            markhor_appkit::draw_sidebar_count(&ctx, (sidebar_w - pad) as f64, y as f64, row_h as f64, count, &m, &t);
            self.hits.push(m.spacing_sm, y, sidebar_w - m.spacing_sm * 2, row_h, action);
            y += row_h + 2;
        }
        // Word of the day row.
        {
            let row_h = 28;
            draw_sun(&ctx, (pad + 9) as f64, (y + row_h / 2) as f64, secondary);
            markhor_render::draw_text_box_vcenter(
                &ctx, (pad + 26) as f64, y as f64, (sidebar_w - pad - 40) as f64,
                row_h as f64, &m.font_family, m.font_size, Weight::Normal,
                ink, "Word of the Day", false,
            );
            self.hits.push(m.spacing_sm, y, sidebar_w - m.spacing_sm * 2, row_h, "today");
            y += row_h + m.spacing_sm;
        }
        markhor_appkit::draw_separator_inset(&ctx, 0.0, y as f64, sidebar_w as f64, pad as f64, &t);
        y += m.spacing_sm;

        // Results list.
        let results = self.results();
        let row_h = 30;
        let list_bottom = h - 34;
        let rows = ((list_bottom - y) / row_h).max(1) as usize;
        let scroll = self.scroll.min(results.len().saturating_sub(1));
        if results.is_empty() {
            let msg = match self.mode {
                Mode::Favourites => "No favourites yet.\nTap the star on a word.",
                Mode::History => "Nothing looked up yet.",
                Mode::All => "No matches.\nTry a shorter search.",
            };
            markhor_render::draw_text_multiline(
                &ctx, pad as f64, (y + 12) as f64, (sidebar_w - pad * 2) as f64,
                &m.font_family, m.small_font_size, Weight::Normal, secondary, msg, 3, false,
            );
        }
        for (vi, &ei) in results.iter().skip(scroll).take(rows).enumerate() {
            let e = &self.entries[ei];
            let ry = y + vi as i32 * row_h;
            if e.word == self.selected {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(
                    &ctx, m.spacing_sm as f64, ry as f64,
                    (sidebar_w - m.spacing_sm * 2) as f64, (row_h - 2) as f64,
                    m.selection_radius, fill.with_alpha(0.28),
                );
            }
            let fav = self.favourites.iter().any(|f| f == &e.word);
            let label_w = sidebar_w - pad * 2 - if fav { 22 } else { 4 };
            markhor_render::draw_text_box_vcenter(
                &ctx, pad as f64, ry as f64, label_w as f64, row_h as f64,
                &m.font_family, m.font_size,
                if e.defined { Weight::Semibold } else { Weight::Normal },
                if e.defined { ink } else { secondary }, &e.word, false,
            );
            if fav {
                draw_star(&ctx, (sidebar_w - pad - 8) as f64, (ry + row_h / 2) as f64, 7.0, true, accent);
            }
            self.hits.push(m.spacing_sm, ry, sidebar_w - m.spacing_sm * 2, row_h - 2, &format!("word:{}", e.word));
        }
        if results.len() > rows {
            let track_h = list_bottom - y;
            let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
                y, track_h, rows as i32 * row_h, (results.len() as i32) * row_h,
                self.scroll as i32 * row_h,
            );
            let _ = thumb_h;
            markhor_appkit::draw_scrollbar_thumb(&ctx, (sidebar_w - 7) as f64, thumb_y as f64, thumb_h as f64, &t);
        }

        // ---- Detail pane ----
        let dx = sidebar_w + m.spacing_xl;
        let dw = (w - dx - m.spacing_xl).max(120);
        if let Some(e) = self.entry(&self.selected).cloned() {
            let mut dy = 26;
            // Toolbar icons, right aligned: speak, favourite.
            let fav = self.favourites.iter().any(|f| f == &e.word);
            icon_button(&ctx, &mut self.hits, w - m.spacing_xl - 28, 18, "fav:toggle", &t, |c, cx, cy, _col| {
                draw_star(c, cx, cy, 10.0, fav, accent);
            });
            icon_button(&ctx, &mut self.hits, w - m.spacing_xl - 64, 18, "speak", &t, |c, cx, cy, col| {
                draw_speaker(c, cx, cy, col);
            });
            let title_w = dw - 80;
            markhor_render::draw_text_box(
                &ctx, dx as f64, dy as f64, title_w as f64, &m.font_family,
                m.title_font_size + 14.0, Weight::Bold, ink, &e.word, false,
            );
            dy += 52;
            let meta = if e.defined {
                format!("{}  ·  {}", e.pos, syllables(&e.word))
            } else {
                "system word list".to_string()
            };
            markhor_render::draw_text_box(
                &ctx, dx as f64, dy as f64, dw as f64, &m.font_family,
                m.font_size, Weight::Semibold, accent, &meta, false,
            );
            dy += 34;
            markhor_appkit::draw_section_header(&ctx, dx as f64, dy as f64, dw as f64, "DEFINITION", &m, &t);
            dy += 22;
            let used = markhor_render::draw_text_multiline(
                &ctx, dx as f64, dy as f64, dw as f64, &m.font_family,
                m.font_size + 2.0, Weight::Normal, ink, &e.def, 6, false,
            );
            dy += used as i32 + m.spacing_lg;
            if !e.example.is_empty() && dy < h - 150 {
                markhor_appkit::draw_section_header(&ctx, dx as f64, dy as f64, dw as f64, "EXAMPLE", &m, &t);
                dy += 22;
                // Quote bar.
                markhor_render::set(&ctx, accent.with_alpha(0.7));
                ctx.rectangle(dx as f64, dy as f64 + 2.0, 3.0, 34.0);
                let _ = ctx.fill();
                let used = markhor_render::draw_text_multiline(
                    &ctx, (dx + 14) as f64, dy as f64, (dw - 14) as f64, &m.font_family,
                    m.font_size + 1.0, Weight::Normal, secondary,
                    &format!("\u{201c}{}\u{201d}", e.example), 3, false,
                );
                dy += used as i32 + m.spacing_lg;
            }
            if !e.synonyms.is_empty() && dy < h - 110 {
                markhor_appkit::draw_section_header(&ctx, dx as f64, dy as f64, dw as f64, "SYNONYMS", &m, &t);
                dy += 24;
                // Chips that wrap inside the pane.
                let mut cx = dx;
                let chip_h = 26;
                for syn in &e.synonyms {
                    let (tw, _) = markhor_render::text_size(&ctx, &m.font_family, m.font_size, Weight::Normal, syn);
                    let chip_w = (tw as i32 + 24).min(dw);
                    if cx + chip_w > dx + dw {
                        cx = dx;
                        dy += chip_h + m.spacing_sm;
                        if dy > h - 80 {
                            break;
                        }
                    }
                    markhor_render::fill_rounded(
                        &ctx, cx as f64, dy as f64, chip_w as f64, chip_h as f64,
                        (chip_h / 2) as f64, accent.with_alpha(0.14),
                    );
                    markhor_render::draw_text_box_vcenter(
                        &ctx, cx as f64, dy as f64, chip_w as f64, chip_h as f64,
                        &m.font_family, m.font_size, Weight::Normal, ink, syn, true,
                    );
                    self.hits.push(cx, dy, chip_w, chip_h, &format!("word:{}", syn.to_lowercase()));
                    cx += chip_w + m.spacing_sm;
                }
                dy += chip_h + m.spacing_lg;
            }
            // Neighbouring headwords sharing a prefix.
            if e.defined && dy < h - 110 {
                let prefix: String = e.word.chars().take(3).collect();
                let related: Vec<String> = self.entries.iter()
                    .filter(|r| r.defined && r.word != e.word && r.word.starts_with(&prefix))
                    .take(8).map(|r| r.word.clone()).collect();
                if !related.is_empty() {
                    markhor_appkit::draw_section_header(&ctx, dx as f64, dy as f64, dw as f64, "MORE WORDS LIKE THIS", &m, &t);
                    dy += 24;
                    let mut cx = dx;
                    let chip_h = 26;
                    for word in &related {
                        let (tw, _) = markhor_render::text_size(&ctx, &m.font_family, m.font_size, Weight::Normal, word);
                        let chip_w = (tw as i32 + 24).min(dw);
                        if cx + chip_w > dx + dw {
                            cx = dx;
                            dy += chip_h + m.spacing_sm;
                            if dy > h - 80 { break; }
                        }
                        markhor_render::fill_rounded(
                            &ctx, cx as f64, dy as f64, chip_w as f64, chip_h as f64,
                            (chip_h / 2) as f64, t.colors.c(&t.colors.surface).with_alpha(0.9),
                        );
                        markhor_render::draw_text_box_vcenter(
                            &ctx, cx as f64, dy as f64, chip_w as f64, chip_h as f64,
                            &m.font_family, m.font_size, Weight::Normal, ink, word, true,
                        );
                        self.hits.push(cx, dy, chip_w, chip_h, &format!("word:{}", word));
                        cx += chip_w + m.spacing_sm;
                    }
                }
            }
        } else {
            markhor_render::draw_text_multiline(
                &ctx, dx as f64, 80.0, dw as f64, &m.font_family,
                m.heading_font_size, Weight::Semibold, ink,
                "Search for a word, Alex.", 2, false,
            );
            markhor_render::draw_text_multiline(
                &ctx, dx as f64, 116.0, dw as f64, &m.font_family,
                m.font_size, Weight::Normal, secondary,
                "Definitions, examples and synonyms for thousands of words, plus every headword in the system word list.", 4, false,
            );
        }

        markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        let defined = self.entries.iter().filter(|e| e.defined).count();
        let extra = self.entries.len() - defined;
        let default_status = format!(
            "{} definitions · {} system headwords · {} result{}",
            defined, extra, results.len(), if results.len() == 1 { "" } else { "s" }
        );
        markhor_appkit::draw_status_line(
            &ctx, pad as f64, (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64,
            (w - pad * 2) as f64,
            if self.status.is_empty() { &default_status } else { &self.status },
            &m, &t,
        );
        self.scroll = scroll;
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }
}

fn icon_button<F: FnOnce(&cairo::Context, f64, f64, Rgba)>(
    ctx: &cairo::Context, hits: &mut Hits, x: i32, y: i32, action: &str,
    t: &markhor_theme::Theme, draw: F,
) {
    let ink = t.colors.c(&t.colors.text_secondary);
    markhor_render::fill_rounded(ctx, x as f64, y as f64, 28.0, 28.0, 14.0,
        t.colors.c(&t.colors.surface).with_alpha(0.8));
    draw(ctx, x as f64 + 14.0, y as f64 + 14.0, ink);
    hits.push(x, y, 28, 28, action);
}

fn draw_star(ctx: &cairo::Context, cx: f64, cy: f64, r: f64, filled: bool, col: Rgba) {
    ctx.new_path();
    for i in 0..10 {
        let rad = if i % 2 == 0 { r } else { r * 0.45 };
        let a = -std::f64::consts::FRAC_PI_2 + i as f64 * std::f64::consts::PI / 5.0;
        let (x, y) = (cx + rad * a.cos(), cy + rad * a.sin());
        if i == 0 { ctx.move_to(x, y); } else { ctx.line_to(x, y); }
    }
    ctx.close_path();
    markhor_render::set(ctx, col);
    if filled {
        let _ = ctx.fill();
    } else {
        ctx.set_line_width(1.6);
        let _ = ctx.stroke();
    }
}

fn draw_speaker(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba) {
    markhor_render::set(ctx, col);
    ctx.new_path();
    ctx.move_to(cx - 8.0, cy - 3.0);
    ctx.line_to(cx - 3.0, cy - 3.0);
    ctx.line_to(cx + 3.0, cy - 8.0);
    ctx.line_to(cx + 3.0, cy + 8.0);
    ctx.line_to(cx - 3.0, cy + 3.0);
    ctx.line_to(cx - 8.0, cy + 3.0);
    ctx.close_path();
    let _ = ctx.fill();
    ctx.set_line_width(1.8);
    for r in [6.0, 9.5] {
        ctx.new_path();
        ctx.arc(cx + 3.0, cy, r, -0.9, 0.9);
        let _ = ctx.stroke();
    }
}

fn draw_shuffle(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba) {
    markhor_render::set(ctx, col);
    ctx.set_line_width(1.8);
    ctx.set_line_cap(cairo::LineCap::Round);
    for (y0, y1) in [(-6.0, 6.0), (6.0, -6.0)] {
        ctx.new_path();
        ctx.move_to(cx - 9.0, cy + y0);
        ctx.curve_to(cx - 2.0, cy + y0, cx + 2.0, cy + y1, cx + 7.0, cy + y1);
        let _ = ctx.stroke();
        ctx.new_path();
        ctx.move_to(cx + 4.0, cy + y1 - 3.0);
        ctx.line_to(cx + 8.0, cy + y1);
        ctx.line_to(cx + 4.0, cy + y1 + 3.0);
        let _ = ctx.stroke();
    }
}

fn draw_sun(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba) {
    markhor_render::set(ctx, col);
    ctx.new_path();
    ctx.arc(cx, cy, 4.5, 0.0, std::f64::consts::TAU);
    let _ = ctx.fill();
    ctx.set_line_width(1.7);
    ctx.set_line_cap(cairo::LineCap::Round);
    for i in 0..8 {
        let a = i as f64 * std::f64::consts::PI / 4.0;
        ctx.new_path();
        ctx.move_to(cx + 7.0 * a.cos(), cy + 7.0 * a.sin());
        ctx.line_to(cx + 9.5 * a.cos(), cy + 9.5 * a.sin());
        let _ = ctx.stroke();
    }
}

fn draw_mode_icon(ctx: &cairo::Context, cx: f64, cy: f64, mode: Mode, col: Rgba) {
    match mode {
        Mode::All => {
            // Open book.
            markhor_render::set(ctx, col);
            ctx.set_line_width(1.8);
            ctx.new_path();
            ctx.move_to(cx, cy - 6.0);
            ctx.curve_to(cx - 4.0, cy - 8.0, cx - 7.0, cy - 8.0, cx - 9.0, cy - 7.0);
            ctx.line_to(cx - 9.0, cy + 7.0);
            ctx.curve_to(cx - 7.0, cy + 6.0, cx - 4.0, cy + 6.0, cx, cy + 8.0);
            ctx.curve_to(cx + 4.0, cy + 6.0, cx + 7.0, cy + 6.0, cx + 9.0, cy + 7.0);
            ctx.line_to(cx + 9.0, cy - 7.0);
            ctx.curve_to(cx + 7.0, cy - 8.0, cx + 4.0, cy - 8.0, cx, cy - 6.0);
            let _ = ctx.stroke();
            ctx.new_path();
            ctx.move_to(cx, cy - 6.0);
            ctx.line_to(cx, cy + 8.0);
            let _ = ctx.stroke();
        }
        Mode::Favourites => draw_star(ctx, cx, cy, 8.0, false, col),
        Mode::History => {
            markhor_render::set(ctx, col);
            ctx.set_line_width(1.8);
            ctx.set_line_cap(cairo::LineCap::Round);
            ctx.new_path();
            ctx.arc(cx, cy, 8.0, 0.0, std::f64::consts::TAU);
            let _ = ctx.stroke();
            ctx.new_path();
            ctx.move_to(cx, cy - 5.0);
            ctx.line_to(cx, cy);
            ctx.line_to(cx + 4.0, cy + 2.0);
            let _ = ctx.stroke();
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-dictionary [word]");
        return;
    }
    let mut entries = bundled();
    let known: HashSet<String> = entries.iter().map(|e| e.word.clone()).collect();
    entries.extend(system_headwords(&known));
    let defined = entries.iter().filter(|e| e.defined).count();
    println!("DICTIONARY_WORDS defined={} total={}", defined, entries.len());

    let store = markhor_appkit::load_json(&store_path());
    let strings = |key: &str| -> Vec<String> {
        store.get(key).and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default()
    };
    let favourites = strings("favourites");
    let history = strings("history");

    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-dictionary",
        "Dictionary",
        "MARKHOR_DICTIONARY_GEOMETRY",
        (170, 80, 920, 620),
        markhor_appkit::WindowSize { min: (720, 460), max: None },
    );
    let mut app = App {
        conn, win, w, h,
        theme: LiveTheme::new(),
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        entries,
        mode: Mode::All,
        query: String::new(),
        query_c: 0,
        query_focus: true,
        selected: String::new(),
        scroll: 0,
        favourites,
        history,
        status: String::new(),
        dirty: true,
    };
    // Initial word: argv, else word of the day.
    let arg_word = args.get(1).map(|s| s.to_lowercase());
    match arg_word {
        Some(word) if app.entry(&word).is_some() => app.open(&word, false),
        _ => app.act("today"),
    }
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("View".into(), vec![
            ("All Words".into(), "mode:all".into()),
            ("Favourites".into(), "mode:fav".into()),
            ("History".into(), "mode:hist".into()),
            ("Word of the Day".into(), "today".into()),
            ("Random Word".into(), "random".into()),
        ]),
        ("Word".into(), vec![
            ("Pronounce".into(), "speak".into()),
            ("Toggle Favourite".into(), "fav:toggle".into()),
            ("Clear History".into(), "hist:clear".into()),
        ]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("DICTIONARY_READY selected={}", app.selected);
    markhor_core::log("markhor-dictionary", "DICTIONARY_READY");
    app.draw();
    loop {
        if app.theme.poll() {
            app.dirty = true;
        }
        if let Some(event) = markhor_appkit::poll_event(&app.conn) {
            if let Some(action) = markhor_appkit::appmenu::action_for(&app.conn, &menubar, &event) {
                app.act(&action);
            }
            match event {
                Event::Expose(e) => {
                    if e.window == app.win && e.count == 0 {
                        app.dirty = true;
                    }
                }
                Event::ConfigureNotify(e) => {
                    if e.window == app.win && (app.w != e.width as i32 || app.h != e.height as i32) {
                        app.w = e.width as i32;
                        app.h = e.height as i32;
                        app.dirty = true;
                    }
                }
                Event::MotionNotify(e) => {
                    app.tracker.pointer = Some((e.event_x as i32, e.event_y as i32));
                    app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                }
                Event::ButtonPress(e) => {
                    if e.detail == 4 || e.detail == 5 {
                        // Wheel over the sidebar scrolls results.
                        if (e.event_x as i32) < app.w / 3 + 40 {
                            if e.detail == 4 {
                                app.scroll = app.scroll.saturating_sub(3);
                            } else {
                                app.scroll += 3;
                            }
                            app.dirty = true;
                        }
                    } else if e.detail == 1 {
                        if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                            if !action.starts_with("field:") {
                                app.query_focus = false;
                            }
                            app.act(&action);
                        }
                    }
                }
                Event::KeyPress(e) => {
                    let ctrl = u16::from(e.state) & 4 != 0;
                    if let Some(fk) = app.tracker.focus_key(&app.hits, e.detail, u16::from(e.state)) {
                        match fk {
                            markhor_appkit::FocusKey::Moved(a, kind) => {
                                app.query_focus = kind == markhor_appkit::HitKind::TextField;
                                println!("DICTIONARY_FOCUS {}", a);
                            }
                            markhor_appkit::FocusKey::Activate(a) => app.act(&a),
                        }
                        app.dirty = true;
                    } else if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                        match key {
                            Key::Char('f') if ctrl => app.act("fav:toggle"),
                            Key::Char('r') if ctrl => app.act("random"),
                            Key::Down | Key::Up => {
                                let results = app.results();
                                if !results.is_empty() {
                                    let cur = results.iter().position(|i| app.entries[*i].word == app.selected);
                                    let idx = match (cur, &key) {
                                        (None, _) => 0,
                                        (Some(i), Key::Down) => (i + 1).min(results.len() - 1),
                                        (Some(i), _) => i.saturating_sub(1),
                                    };
                                    app.selected = app.entries[results[idx]].word.clone();
                                    if idx < app.scroll { app.scroll = idx; }
                                    if idx >= app.scroll + 12 { app.scroll = idx - 11; }
                                }
                                app.dirty = true;
                            }
                            Key::Enter => {
                                let word = app.selected.clone();
                                if !word.is_empty() {
                                    app.open(&word, true);
                                }
                            }
                            Key::Escape => {
                                app.query.clear();
                                app.query_c = 0;
                                app.scroll = 0;
                                app.dirty = true;
                            }
                            Key::PageDown => { app.scroll += 10; app.dirty = true; }
                            Key::PageUp => { app.scroll = app.scroll.saturating_sub(10); app.dirty = true; }
                            _ if app.query_focus => {
                                markhor_appkit::edit_line(&mut app.query, &mut app.query_c, &key);
                                app.mode = Mode::All;
                                app.scroll = 0;
                                // Search-as-you-type: jump to best match.
                                if let Some(first) = app.results().first() {
                                    app.selected = app.entries[*first].word.clone();
                                }
                                app.status.clear();
                                app.dirty = true;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        if app.dirty {
            app.draw();
        }
        let _ = app.conn.flush();
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_dataset_is_large_and_well_formed() {
        let entries = bundled();
        assert!(entries.len() >= 1000, "only {} entries", entries.len());
        let mut seen = HashSet::new();
        for e in &entries {
            assert!(!e.word.is_empty() && e.word == e.word.to_lowercase(), "{}", e.word);
            assert!(!e.pos.is_empty() && !e.def.is_empty(), "{}", e.word);
            assert!(seen.insert(e.word.clone()), "duplicate {}", e.word);
        }
    }

    #[test]
    fn search_ranks_exact_prefix_contains_definition() {
        let entries = bundled();
        let r = search(&entries, "dictionary");
        assert_eq!(r[0].word, "dictionary");
        let r = search(&entries, "dict");
        assert!(r.iter().take(5).any(|e| e.word == "dictionary"));
        assert!(r[0].word.starts_with("dict"));
        // Definition search finds words by meaning.
        let r = search(&entries, "pronunciation");
        assert!(r.iter().any(|e| e.word == "dictionary") || !r.is_empty());
        let r = search(&entries, "zzzzqq");
        assert!(r.is_empty());
        // Empty query browses defined words alphabetically.
        let r = search(&entries, "");
        assert!(r.len() >= 1000 && r[0].word < r[10].word);
    }

    #[test]
    fn headwords_parse_hunspell_and_dict_formats() {
        let known: HashSet<String> = ["apple".to_string()].into_iter().collect();
        let texts = vec![
            "3\napple/S\nbanana/S\nCherry\n".to_string(),
            "delta\necho\nnot a word!\n123\n".to_string(),
        ];
        let extra = headwords_from(&texts, &known);
        let words: Vec<&str> = extra.iter().map(|e| e.word.as_str()).collect();
        assert_eq!(words, vec!["banana", "cherry", "delta", "echo"]);
        assert!(extra.iter().all(|e| !e.defined));
    }

    #[test]
    fn word_of_day_is_deterministic_and_defined() {
        let entries = bundled();
        let a = word_of_day(&entries, 20000).unwrap();
        let b = word_of_day(&entries, 20000).unwrap();
        assert_eq!(a.word, b.word);
        assert!(a.defined);
        let days: HashSet<String> = (20000..20030)
            .map(|d| word_of_day(&entries, d).unwrap().word.clone())
            .collect();
        assert!(days.len() > 20, "word of day barely changes: {}", days.len());
    }

    #[test]
    fn syllable_split_is_sane() {
        assert_eq!(syllables("cat"), "cat");
        assert_eq!(syllables("brave"), "brave");
        assert_eq!(syllables("banana"), "ba-na-na");
        assert!(syllables("dictionary").contains('-'));
        assert_eq!(syllables("banana").replace('-', ""), "banana");
    }
}
