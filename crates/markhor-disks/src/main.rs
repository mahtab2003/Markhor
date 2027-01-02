// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-disks — Disks (Disk Utility equivalent).
//!
//! Real lsblk data: devices, partitions, usage, mount /
//! unmount / eject via udisksctl, filesystem info, SMART
//! via smartctl when present, a read/write benchmark on a
//! mounted volume, and Erase behind a typed confirmation
//! + pkexec — never on the disk the system runs from
//! (guards in core.rs, unit-tested).

mod core;

use std::sync::mpsc::{channel, Receiver, Sender};

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

use core::Device;
use markhor_appkit::{Hits, Key};
use markhor_theme::LiveTheme;

enum Msg {
    Smart(String, Result<core::SmartInfo, String>),
    Done(String), // status text after an async operation
    Bench(Result<(f64, f64), String>),
}

struct EraseState {
    path: String,
    name: String,
    label: String,
    label_c: usize,
    format: usize,
    typed: String,
    typed_c: usize,
    focus: u8, // 0 label, 1 typed
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    glyphs: markhor_render::GlyphCache,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    devices: Vec<Device>,
    sources: Vec<String>,
    selected: Option<String>,
    scroll: usize,
    status: String,
    busy: Option<String>,
    smart: Option<(String, Result<core::SmartInfo, String>)>,
    bench: Option<(String, f64, f64)>,
    erase: Option<EraseState>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    demo: bool,
    dirty: bool,
}

fn which(prog: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|d| d.join(prog).is_file()))
        .unwrap_or(false)
}

fn run_capture(argv: &[String]) -> Result<String, String> {
    let out = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .output()
        .map_err(|e| format!("{}: {}", argv[0], e))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let out_s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Err(if !err.is_empty() {
            err.lines().last().unwrap_or("failed").to_string()
        } else if !out_s.is_empty() {
            out_s.lines().last().unwrap_or("failed").to_string()
        } else {
            format!("{} exited with {}", argv[0], out.status)
        })
    }
}

fn load_devices() -> Result<Vec<Device>, String> {
    let json = run_capture(&[
        "lsblk".into(),
        "-J".into(),
        "-b".into(),
        "-o".into(),
        "NAME,PATH,SIZE,TYPE,FSTYPE,LABEL,MOUNTPOINTS,RM,RO,MODEL,SERIAL,UUID,FSUSED,FSUSE%".into(),
    ])?;
    core::parse_lsblk(&json)
}

fn demo_devices() -> Vec<Device> {
    let json = r#"{"blockdevices":[
      {"name":"nvme0n1","path":"/dev/nvme0n1","size":512110190592,"type":"disk","mountpoints":[null],"rm":false,"ro":false,"model":"WD Black SN770 500GB","serial":"WD-1234","children":[
        {"name":"nvme0n1p1","path":"/dev/nvme0n1p1","size":536870912,"type":"part","fstype":"vfat","label":"EFI","mountpoints":["/boot/efi"],"rm":false,"ro":false,"fsused":104857600,"fsuse%":"20%"},
        {"name":"nvme0n1p2","path":"/dev/nvme0n1p2","size":511000000000,"type":"part","fstype":"ext4","label":"Markhor HD","mountpoints":["/"],"rm":false,"ro":false,"fsused":198000000000,"fsuse%":"39%"}
      ]},
      {"name":"sda","path":"/dev/sda","size":1000204886016,"type":"disk","mountpoints":[null],"rm":false,"ro":false,"model":"Samsung SSD 870","serial":"S6PT","children":[
        {"name":"sda1","path":"/dev/sda1","size":1000203837440,"type":"part","fstype":"ext4","label":"Data","mountpoints":["/run/media/demo/Data"],"rm":false,"ro":false,"fsused":640000000000,"fsuse%":"64%"}
      ]},
      {"name":"sdb","path":"/dev/sdb","size":32010928128,"type":"disk","mountpoints":[null],"rm":true,"ro":false,"model":"SanDisk Ultra","children":[
        {"name":"sdb1","path":"/dev/sdb1","size":32000000000,"type":"part","fstype":"exfat","label":"BACKUP","mountpoints":["/run/media/demo/BACKUP"],"rm":true,"ro":false,"fsused":8000000000,"fsuse%":"25%"}
      ]}
    ]}"#;
    core::parse_lsblk(json).unwrap_or_default()
}

impl App {
    fn refresh(&mut self) {
        if self.demo {
            self.devices = demo_devices();
            self.sources = vec!["/dev/nvme0n1p2".into(), "/dev/nvme0n1p1".into()];
        } else {
            match load_devices() {
                Ok(d) => {
                    self.devices = d;
                    let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
                    let swaps = std::fs::read_to_string("/proc/swaps").unwrap_or_default();
                    self.sources = core::system_sources(&mounts, &swaps);
                    if self.status.is_empty() {
                        self.status = format!("{} devices", core::flatten(&self.devices).len());
                    }
                }
                Err(e) => self.status = e,
            }
        }
        if self
            .selected
            .as_ref()
            .map(|p| core::find(&self.devices, p).is_none())
            .unwrap_or(true)
        {
            self.selected = self.devices.first().map(|d| d.path.clone());
        }
        self.dirty = true;
    }

    fn selected_dev(&self) -> Option<&Device> {
        self.selected
            .as_ref()
            .and_then(|p| core::find(&self.devices, p))
    }

    fn is_system(&self, path: &str) -> bool {
        core::is_system_device(path, &self.devices, &self.sources)
    }

    fn spawn_op<F>(&mut self, label: &str, f: F)
    where
        F: FnOnce() -> String + Send + 'static,
    {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(label.to_string());
        self.status = format!("{}…", label);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Done(f()));
        });
        self.dirty = true;
    }

    fn request_smart(&mut self, path: &str) {
        if self.demo {
            self.smart = Some((
                path.to_string(),
                Ok(core::SmartInfo {
                    passed: Some(true),
                    temp_c: Some(38),
                    power_on_hours: Some(4211),
                    reallocated: Some(0),
                    model: None,
                    serial: None,
                }),
            ));
            return;
        }
        let tx = self.tx.clone();
        let path = path.to_string();
        std::thread::spawn(move || {
            let result = if !which("smartctl") {
                Err("smartctl is not installed (smartmontools) — SMART unavailable".into())
            } else {
                match run_capture(&["smartctl".into(), "-j".into(), "-a".into(), path.clone()]) {
                    Ok(json) => core::parse_smart(&json),
                    Err(e) => {
                        // smartctl exits non-zero for failing
                        // drives but still prints JSON; try
                        // stdout before giving up.
                        match std::process::Command::new("smartctl")
                            .args(["-j", "-a", &path])
                            .output()
                        {
                            Ok(out) if !out.stdout.is_empty() => {
                                core::parse_smart(&String::from_utf8_lossy(&out.stdout))
                            }
                            _ => Err(format!("SMART read failed: {} (try Check as Administrator)", e)),
                        }
                    }
                }
            };
            let _ = tx.send(Msg::Smart(path, result));
        });
    }

    fn act(&mut self, action: &str) {
        if self.erase.is_some() {
            self.erase_act(action);
            self.dirty = true;
            return;
        }
        match action {
            "refresh" => {
                self.status.clear();
                self.refresh();
                if let Some(p) = self.selected.clone() {
                    self.smart = None;
                    self.request_smart(&p);
                }
            }
            "mount" | "unmount" | "eject" => {
                let Some(dev) = self.selected_dev().cloned() else { return };
                if self.demo {
                    self.status = "Demo data — no device was touched".into();
                    self.dirty = true;
                    return;
                }
                let action = action.to_string();
                let path = dev.path.clone();
                let name = dev.display_name();
                self.spawn_op(&format!("{} {}", action, name), move || {
                    if which("udisksctl") {
                        let argv = core::udisks_args(&action, &path).unwrap();
                        match run_capture(&argv) {
                            Ok(out) => {
                                let line = out.lines().last().unwrap_or("").trim().to_string();
                                if line.is_empty() {
                                    format!("{}: {} done", name, action)
                                } else {
                                    line
                                }
                            }
                            Err(e) => format!("{} failed: {}", action, e),
                        }
                    } else if action == "eject" && which("eject") {
                        match run_capture(&["eject".into(), path]) {
                            Ok(_) => format!("Ejected {}", name),
                            Err(e) => format!("Eject failed: {}", e),
                        }
                    } else if which("pkexec") {
                        // Fallback without udisks: privileged
                        // mount under /run/media/<user>/.
                        let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
                        let dir = format!("/run/media/{}/{}", user, dev.name);
                        let script = if action == "mount" {
                            format!("mkdir -p '{}' && mount '{}' '{}'", dir, path, dir)
                        } else {
                            format!("umount '{}'", path)
                        };
                        match run_capture(&["pkexec".into(), "sh".into(), "-c".into(), script]) {
                            Ok(_) => format!("{}: {} done", name, action),
                            Err(e) => format!("{} failed: {}", action, e),
                        }
                    } else {
                        "udisksctl is not installed — cannot mount/unmount".into()
                    }
                });
            }
            "erase" => {
                let Some(dev) = self.selected_dev().cloned() else { return };
                if self.is_system(&dev.path) {
                    self.status = format!(
                        "{} is part of the disk this system runs from — erase is refused",
                        dev.name
                    );
                } else if dev.mounted_subtree() {
                    self.status = format!("Unmount {} before erasing it", dev.display_name());
                } else {
                    self.erase = Some(EraseState {
                        path: dev.path.clone(),
                        name: dev.name.clone(),
                        label: dev.label.clone().unwrap_or_else(|| "Untitled".into()),
                        label_c: dev.label.as_ref().map(|l| l.len()).unwrap_or(8),
                        format: 0,
                        typed: String::new(),
                        typed_c: 0,
                        focus: 1,
                    });
                }
            }
            "bench" => {
                let Some(dev) = self.selected_dev().cloned() else { return };
                let Some(mp) = dev.mountpoint().map(|s| s.to_string()) else {
                    self.status = "Mount the volume first — the benchmark writes a test file on it".into();
                    self.dirty = true;
                    return;
                };
                if self.demo {
                    self.bench = Some((dev.path.clone(), 412.0, 3890.0));
                    self.status = "Demo benchmark result".into();
                    self.dirty = true;
                    return;
                }
                if self.busy.is_some() {
                    return;
                }
                self.busy = Some("Benchmarking".into());
                self.status = "Benchmarking (64 MB test file)…".into();
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Bench(core::benchmark(
                        std::path::Path::new(&mp),
                        64 << 20,
                    )));
                });
            }
            "smart-admin" => {
                let Some(dev) = self.selected_dev().cloned() else { return };
                if self.demo || !which("pkexec") || !which("smartctl") {
                    self.status = "pkexec/smartctl unavailable".into();
                    self.dirty = true;
                    return;
                }
                let tx = self.tx.clone();
                let path = dev.path.clone();
                std::thread::spawn(move || {
                    let result = run_capture(&[
                        "pkexec".into(),
                        "smartctl".into(),
                        "-j".into(),
                        "-a".into(),
                        path.clone(),
                    ])
                    .and_then(|json| core::parse_smart(&json));
                    let _ = tx.send(Msg::Smart(path, result));
                });
                self.status = "Reading SMART as administrator…".into();
            }
            "check" => {
                // First Aid: read-only fsck. Never on a
                // mounted volume (fsck on mounted fs lies).
                let Some(dev) = self.selected_dev().cloned() else { return };
                if dev.mountpoint().is_some() {
                    self.status = "Unmount the volume before running First Aid".into();
                    self.dirty = true;
                    return;
                }
                if self.demo {
                    self.status = "Demo data — no check was run".into();
                    self.dirty = true;
                    return;
                }
                let path = dev.path.clone();
                let name = dev.display_name();
                self.spawn_op(&format!("Checking {}", name), move || {
                    if !which("pkexec") {
                        return "pkexec is not installed — First Aid needs administrator rights".into();
                    }
                    match run_capture(&[
                        "pkexec".into(),
                        "fsck".into(),
                        "-n".into(),
                        path,
                    ]) {
                        Ok(out) => {
                            let last = out.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("clean");
                            format!("First Aid {}: {}", name, last.trim())
                        }
                        Err(e) => format!("First Aid {}: {}", name, e),
                    }
                });
            }
            a if a.starts_with("dev:") => {
                self.selected = Some(a[4..].to_string());
                self.bench = None;
                self.smart = None;
                self.request_smart(&a[4..]);
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn erase_act(&mut self, action: &str) {
        match action {
            "erase:cancel" => self.erase = None,
            "erase:focus-label" => {
                if let Some(e) = &mut self.erase {
                    e.focus = 0;
                }
            }
            "erase:focus-typed" => {
                if let Some(e) = &mut self.erase {
                    e.focus = 1;
                }
            }
            a if a.starts_with("erase:format:") => {
                if let Some(e) = &mut self.erase {
                    e.format = a[13..].parse().unwrap_or(0);
                }
            }
            "erase:confirm" => {
                let Some(e) = self.erase.take() else { return };
                let Some(dev) = core::find(&self.devices, &e.path).cloned() else {
                    self.status = "Device disappeared — refresh and try again".into();
                    return;
                };
                let fstype = core::FORMATS[e.format].0;
                if let Err(msg) = core::erase_guard(&dev, &self.devices, &self.sources, &e.typed) {
                    self.status = msg;
                    self.erase = Some(e);
                    return;
                }
                let script = match core::erase_script(&dev, fstype, &e.label) {
                    Ok(s) => s,
                    Err(msg) => {
                        self.status = msg;
                        self.erase = Some(e);
                        return;
                    }
                };
                if self.demo {
                    self.status = "Demo data — nothing was erased".into();
                    return;
                }
                if !which("pkexec") {
                    self.status = "pkexec is not installed — erase needs administrator rights".into();
                    return;
                }
                let name = dev.display_name();
                self.spawn_op(&format!("Erasing {}", name), move || {
                    match run_capture(&["pkexec".into(), "sh".into(), "-c".into(), script]) {
                        Ok(_) => format!("Erased {} as {}", name, fstype),
                        Err(err) => format!("Erase failed: {}", err),
                    }
                });
            }
            _ => {}
        }
    }

    fn poll_msgs(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Smart(path, result) => {
                    if self.selected.as_deref() == Some(path.as_str()) {
                        self.smart = Some((path, result));
                        self.dirty = true;
                    }
                }
                Msg::Done(status) => {
                    self.busy = None;
                    self.status = status;
                    self.refresh();
                    if let Some(p) = self.selected.clone() {
                        self.request_smart(&p);
                    }
                    self.dirty = true;
                }
                Msg::Bench(result) => {
                    self.busy = None;
                    match result {
                        Ok((w, r)) => {
                            if let Some(p) = self.selected.clone() {
                                self.bench = Some((p, w, r));
                            }
                            self.status =
                                "Benchmark done (read may be page-cache assisted)".into();
                        }
                        Err(e) => self.status = format!("Benchmark failed: {}", e),
                    }
                    self.dirty = true;
                }
            }
        }
    }
}

fn text(
    ctx: &cairo::Context,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    m: &markhor_theme::Metrics,
    size: f64,
    weight: markhor_render::Weight,
    color: markhor_theme::Rgba,
    s: &str,
) {
    markhor_render::draw_text_box_vcenter(ctx, x, y, w.max(0.0), h, &m.font_family, size, weight, color, s, false);
}

impl App {
    /// macOS-style toolbar item: icon over a small label,
    /// no button chrome at rest, wash on hover.
    #[allow(clippy::too_many_arguments)]
    fn toolbar_item(
        &mut self,
        ctx: &cairo::Context,
        x: i32,
        icon: &str,
        label: &str,
        action: &str,
        enabled: bool,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        let (w, h, y) = (70, 52, 6);
        let hovered = self
            .tracker
            .pointer
            .map(|(px, py)| px >= x && px < x + w && py >= y && py < y + h)
            .unwrap_or(false);
        if enabled && hovered {
            markhor_render::fill_rounded(
                ctx,
                x as f64 + 2.0,
                y as f64,
                (w - 4) as f64,
                h as f64,
                m.selection_radius,
                t.colors.c(&t.colors.selection).with_alpha(0.35),
            );
        }
        let ink = t
            .colors
            .c(&t.colors.text)
            .with_alpha(if enabled { 1.0 } else { 0.35 });
        if icon.starts_with("lucide:") {
            self.glyphs.draw(ctx, icon, x as f64 + (w - 24) as f64 / 2.0, y as f64 + 4.0, 24.0, ink);
        } else {
            self.icons.draw_icon(ctx, icon, label, x as f64 + (w - 26) as f64 / 2.0, y as f64 + 3.0, 26.0);
            if !enabled {
                markhor_render::fill_rounded(
                    ctx,
                    x as f64 + 2.0,
                    y as f64,
                    (w - 4) as f64,
                    h as f64,
                    m.selection_radius,
                    t.colors.c(&t.colors.background).with_alpha(0.55),
                );
            }
        }
        markhor_render::draw_text_box_vcenter(
            ctx,
            x as f64,
            (y + 30) as f64,
            w as f64,
            18.0,
            &m.font_family,
            m.small_font_size - 1.0,
            markhor_render::Weight::Normal,
            ink,
            label,
            true,
        );
        if enabled {
            self.hits.push(x, y, w, h, action);
        } else {
            self.hits.push_disabled(x, y, w, h, action);
        }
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
        markhor_appkit::heading_box(&ctx, pad, 16, 160, &m, &t, "Disks");

        let dev = self.selected_dev().cloned();
        let mounted = dev.as_ref().map(|d| d.mountpoint().is_some()).unwrap_or(false);
        let is_disk = dev.as_ref().map(|d| d.kind == "disk").unwrap_or(false);
        let system = dev.as_ref().map(|d| self.is_system(&d.path)).unwrap_or(false);
        let busy = self.busy.is_some();
        let items: Vec<(&str, &str, &str, bool)> = vec![
            ("lucide:refresh-cw", "Refresh", "refresh", !busy),
            ("lucide:shield", "First Aid", "check", dev.is_some() && !mounted && !busy),
            (
                if mounted { "media-eject" } else { "drive-removable-media" },
                if mounted { "Unmount" } else { "Mount" },
                if mounted { "unmount" } else { "mount" },
                dev.is_some() && !is_disk && !busy,
            ),
            ("media-eject", "Eject", "eject", is_disk && dev.as_ref().map(|d| d.removable).unwrap_or(false) && !busy),
            ("lucide:gauge", "Benchmark", "bench", mounted && !busy),
            ("lucide:trash-2", "Erase", "erase", dev.is_some() && !system && !busy),
        ];
        let mut tx = w - pad - items.len() as i32 * 70;
        for (icon, label, action, enabled) in &items {
            self.toolbar_item(&ctx, tx, icon, label, action, *enabled, &m, &t);
            tx += 70;
        }
        markhor_appkit::draw_hairline_h(&ctx, 0.0, 64.0, w as f64, &t);

        // Sidebar.
        let side_w = 248.min(w / 3).max(180);
        let ink = t.colors.c(&t.colors.text);
        let sub_ink = t.colors.c(&t.colors.text_secondary);
        #[derive(Clone)]
        enum Row {
            Header(String),
            Dev(String, usize),
        }
        let mut rows: Vec<Row> = Vec::new();
        for (title, pred) in [("Internal", 0), ("External", 1), ("Disk Images", 2)] {
            let tops: Vec<&Device> = self
                .devices
                .iter()
                .filter(|d| match pred {
                    0 => !d.removable && d.kind == "disk",
                    1 => d.removable && d.kind == "disk",
                    _ => d.kind != "disk",
                })
                .collect();
            if tops.is_empty() {
                continue;
            }
            rows.push(Row::Header(title.into()));
            for top in tops {
                for (d, depth, _) in core::flatten(std::slice::from_ref(top)) {
                    rows.push(Row::Dev(d.path.clone(), depth));
                }
            }
        }
        let row_h = 44;
        let list_top = 72;
        let list_h = (h - list_top - 34).max(row_h);
        let visible_rows = (list_h / row_h).max(1) as usize;
        self.scroll = self.scroll.min(rows.len().saturating_sub(1));
        for (vi, row) in rows.iter().skip(self.scroll).take(visible_rows).enumerate() {
            let y = list_top + vi as i32 * row_h;
            match row {
                Row::Header(title) => {
                    markhor_appkit::draw_section_header(
                        &ctx,
                        (pad - 4) as f64,
                        (y + 14) as f64,
                        (side_w - pad) as f64,
                        title,
                        &m,
                        &t,
                    );
                }
                Row::Dev(path, depth) => {
                    let Some(d) = core::find(&self.devices, path).cloned() else { continue };
                    let x = 8 + *depth as i32 * 18;
                    if self.selected.as_deref() == Some(path.as_str()) {
                        let _ = markhor_appkit::draw_sidebar_row_bubble(&ctx, side_w, y, row_h - 4, &m, &t);
                    }
                    let icon = if d.kind == "disk" && d.removable {
                        "drive-removable-media-usb"
                    } else if d.kind == "disk" {
                        "drive-harddisk"
                    } else if d.kind == "rom" {
                        "drive-optical"
                    } else {
                        "drive-partition"
                    };
                    self.icons.draw_icon(&ctx, icon, &d.display_name(), (x + 4) as f64, (y + 6) as f64, 28.0);
                    let label_x = x + 40;
                    let label_w = (side_w - label_x - 18).max(30) as f64;
                    text(&ctx, label_x as f64, y as f64 + 2.0, label_w, 20.0, &m, m.font_size, markhor_render::Weight::Medium, ink, &d.display_name());
                    let sub = format!(
                        "{} · {}{}",
                        core::fmt_bytes(d.size),
                        d.fstype.clone().unwrap_or_else(|| d.kind.clone()),
                        if d.mountpoint().is_some() { " · mounted" } else { "" }
                    );
                    text(&ctx, label_x as f64, y as f64 + 21.0, label_w, 18.0, &m, m.small_font_size, markhor_render::Weight::Normal, sub_ink, &sub);
                    if d.mountpoint().is_some() {
                        markhor_appkit::draw_dot(&ctx, (side_w - 12) as f64, (y + row_h / 2 - 2) as f64, 3.0, t.colors.c(&t.colors.accent));
                    }
                    self.hits.push(4, y, side_w - 8, row_h - 4, &format!("dev:{}", path));
                }
            }
        }
        markhor_appkit::draw_hairline_v(&ctx, side_w as f64, 64.0, (h - 64) as f64, &t);

        // Detail pane.
        let dx = side_w + pad;
        let dw = (w - dx - pad).max(120);
        if let Some(d) = &dev {
            let icon = if d.kind == "disk" && d.removable {
                "drive-removable-media-usb"
            } else if d.kind == "disk" {
                "drive-harddisk"
            } else {
                "drive-partition"
            };
            self.icons.draw_icon(&ctx, icon, &d.display_name(), dx as f64, 82.0, 54.0);
            markhor_appkit::heading_box(&ctx, dx + 68, 86, dw - 68, &m, &t, &d.display_name());
            let sub = format!(
                "{} · {}{}",
                core::fmt_bytes(d.size),
                d.model.clone().unwrap_or_else(|| d.name.clone()),
                if system { " · System disk" } else { "" }
            );
            text(&ctx, (dx + 68) as f64, 114.0, (dw - 68) as f64, 20.0, &m, m.small_font_size, markhor_render::Weight::Normal, sub_ink, &sub);

            let bar_y = 152;
            if d.kind == "disk" && !d.children.is_empty() {
                let total = d.size.max(1) as f64;
                let mut bx = dx as f64;
                let palette = ["#0a84ff", "#30d158", "#ff9f0a", "#bf5af2", "#64d2ff", "#ff6961"];
                for (i, c) in d.children.iter().enumerate() {
                    let seg = (dw as f64 * c.size as f64 / total).max(3.0);
                    let seg = seg.min(dx as f64 + dw as f64 - bx).max(0.0);
                    if seg > 0.0 {
                        markhor_render::fill_rounded(&ctx, bx, bar_y as f64, seg, 22.0, 5.0, markhor_theme::Rgba::rgb(palette[i % palette.len()]));
                        if seg > 64.0 {
                            markhor_render::draw_text_box_vcenter(&ctx, bx + 8.0, bar_y as f64, seg - 16.0, 22.0, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, markhor_theme::Rgba(1.0, 1.0, 1.0, 1.0), &format!("{} {}", c.display_name(), core::fmt_bytes(c.size)), false);
                        }
                    }
                    bx += seg + 2.0;
                }
            } else if let Some(frac) = d.used_frac() {
                markhor_appkit::draw_progress_bar(&ctx, dx as f64, bar_y as f64 + 6.0, dw as f64, frac, &t);
                let used = d.fsused.map(core::fmt_bytes).unwrap_or_default();
                text(&ctx, dx as f64, (bar_y + 22) as f64, dw as f64, 18.0, &m, m.small_font_size, markhor_render::Weight::Normal, sub_ink,
                     &format!("{} used of {} ({:.0}%)", used, core::fmt_bytes(d.size), frac * 100.0));
            }

            let smart = self.smart.as_ref().filter(|(p, _)| p == &d.path).map(|(_, r)| r);
            let smart_text = match smart {
                Some(Ok(info)) => match info.passed {
                    Some(true) => "Verified — SMART passed".to_string(),
                    Some(false) => "Failing — SMART reports problems".to_string(),
                    None => "Not supported".to_string(),
                },
                Some(Err(e)) => e.clone(),
                None => "Reading…".to_string(),
            };
            let mut info: Vec<(&str, String)> = vec![
                ("Capacity", core::fmt_bytes(d.size)),
                ("Format", d.fstype.clone().unwrap_or_else(|| "—".into())),
                ("Mount Point", d.mountpoint().unwrap_or("Not mounted").to_string()),
                ("Device", d.path.clone()),
                ("Connection", if d.removable { "External (removable)".into() } else { "Internal".into() }),
                ("SMART Status", smart_text),
            ];
            if let Some(Ok(si)) = smart {
                if let Some(tc) = si.temp_c {
                    info.push(("Temperature", format!("{} °C", tc)));
                }
                if let Some(hrs) = si.power_on_hours {
                    info.push(("Power-On Hours", format!("{}", hrs)));
                }
                if let Some(r) = si.reallocated {
                    info.push(("Reallocated Sectors", format!("{}", r)));
                }
            }
            if let Some(serial) = &d.serial {
                info.push(("Serial", serial.clone()));
            }
            if let Some((p, wr, rd)) = &self.bench {
                if p == &d.path {
                    info.push(("Benchmark Write", format!("{:.0} MB/s", wr)));
                    info.push(("Benchmark Read", format!("{:.0} MB/s (cache-assisted)", rd)));
                }
            }
            let mut iy = 196;
            for (label, value) in &info {
                if iy > h - 70 {
                    break;
                }
                text(&ctx, dx as f64, iy as f64, 150.0, 22.0, &m, m.font_size, markhor_render::Weight::Normal, sub_ink, label);
                let vink = if label == &"SMART Status" && value.starts_with("Failing") {
                    markhor_appkit::error_ink(&t)
                } else {
                    ink
                };
                text(&ctx, (dx + 158) as f64, iy as f64, (dw - 158) as f64, 22.0, &m, m.font_size, markhor_render::Weight::Medium, vink, value);
                iy += 26;
            }
            if matches!(smart, Some(Err(_))) && !self.demo && which("pkexec") && which("smartctl") {
                let bw = markhor_appkit::button_width(&ctx, "Check as Administrator", &m);
                markhor_appkit::button_state(&ctx, &mut self.hits, dx, iy + 6, bw.min(dw), "Check as Administrator", false, "smart-admin", Default::default(), &m, &t);
            }
        } else {
            markhor_appkit::empty_state_w(&ctx, &mut self.icons, "drive-harddisk", "No Disks Found", "Connect a drive and press Refresh", (dx + dw / 2) as f64, (h / 2) as f64, dw as f64, &m, &t);
        }

        if self.erase.is_some() {
            self.draw_erase(&ctx, w, h, &m, &t);
        }
        markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        markhor_appkit::draw_status_line(&ctx, pad as f64, (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64, (w - pad * 2) as f64, &self.status, &m, &t);
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }

    fn draw_erase(&mut self, ctx: &cairo::Context, w: i32, h: i32, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let Some(e) = self.erase.as_ref().map(|e| e.clone_state()) else { return };
        markhor_render::paint_scrim(ctx, 0.0, 0.0, w as f64, h as f64);
        let cw = 460.min(w - 32);
        let ch = 380.min(h - 32);
        let cx = (w - cw) / 2;
        let cy = (h - ch) / 2;
        markhor_appkit::draw_card(ctx, cx as f64, cy as f64, cw as f64, ch as f64, m, t);
        let sub = t.colors.c(&t.colors.text_secondary);
        let px = cx + 24;
        let pw = cw - 48;
        markhor_appkit::heading_box(ctx, px, cy + 20, pw, m, t, &format!("Erase {}?", e.name));
        markhor_render::draw_text_multiline(
            ctx,
            px as f64,
            (cy + 52) as f64,
            pw as f64,
            &m.font_family,
            m.font_size,
            markhor_render::Weight::Normal,
            sub,
            &format!(
                "Erasing {} ({}) will permanently delete everything on it. This cannot be undone.",
                e.name, e.path
            ),
            3,
            false,
        );
        let mut y = cy + 104;
        text(ctx, px as f64, y as f64, pw as f64, 20.0, m, m.small_font_size, markhor_render::Weight::Semibold, sub, "Name");
        y += 22;
        markhor_appkit::text_field(ctx, &mut self.hits, px, y, pw, &e.label, e.label_c, e.focus == 0, "Untitled", "erase:focus-label", m, t);
        y += m.field_height + 12;
        text(ctx, px as f64, y as f64, pw as f64, 20.0, m, m.small_font_size, markhor_render::Weight::Semibold, sub, "Format");
        y += 22;
        let chip_w = (pw - 16) / 3;
        for (i, (_, label)) in core::FORMATS.iter().enumerate() {
            let cxp = px + (i % 3) as i32 * (chip_w + 8);
            let cyp = y + (i / 3) as i32 * 38;
            let short = label.split(' ').next().unwrap_or(label);
            markhor_appkit::button_state(ctx, &mut self.hits, cxp, cyp, chip_w, short, e.format == i, &format!("erase:format:{}", i), Default::default(), m, t);
        }
        y += 84;
        text(ctx, px as f64, y as f64, pw as f64, 20.0, m, m.small_font_size, markhor_render::Weight::Semibold, sub,
             &format!("Type {} to confirm", e.name));
        y += 22;
        markhor_appkit::text_field(ctx, &mut self.hits, px, y, pw, &e.typed, e.typed_c, e.focus == 1, &e.name, "erase:focus-typed", m, t);
        y += m.field_height + 16;
        let ready = e.typed.trim() == e.name
            && core::validate_label(core::FORMATS[e.format].0, &e.label).is_ok();
        let cancel_w = markhor_appkit::button_width(ctx, "Cancel", m);
        let erase_w = markhor_appkit::button_width(ctx, "Erase", m);
        markhor_appkit::button_state(ctx, &mut self.hits, px + pw - cancel_w - erase_w - 10, y, cancel_w, "Cancel", false, "erase:cancel", Default::default(), m, t);
        markhor_appkit::button_state(
            ctx,
            &mut self.hits,
            px + pw - erase_w,
            y,
            erase_w,
            "Erase",
            ready,
            "erase:confirm",
            markhor_appkit::ControlState { disabled: !ready, ..Default::default() },
            m,
            t,
        );
    }
}

impl EraseState {
    fn clone_state(&self) -> EraseState {
        EraseState {
            path: self.path.clone(),
            name: self.name.clone(),
            label: self.label.clone(),
            label_c: self.label_c,
            format: self.format,
            typed: self.typed.clone(),
            typed_c: self.typed_c,
            focus: self.focus,
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-disks");
        return;
    }
    let demo = std::env::var("MARKHOR_DISKS_DEMO").is_ok();
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-disks",
        "Disks",
        "MARKHOR_DISKS_GEOMETRY",
        (170, 80, 960, 640),
        markhor_appkit::WindowSize { min: (760, 480), max: None },
    );
    let (tx, rx) = channel();
    let theme = LiveTheme::new();
    let icons = markhor_render::IconCache::new(&theme.theme.icon_theme.clone());
    let mut app = App {
        conn,
        win,
        w,
        h,
        theme,
        icons,
        glyphs: markhor_render::GlyphCache::new(),
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        devices: Vec::new(),
        sources: Vec::new(),
        selected: None,
        scroll: 0,
        status: String::new(),
        busy: None,
        smart: None,
        bench: None,
        erase: None,
        tx,
        rx,
        demo,
        dirty: true,
    };
    app.refresh();
    if let Some(p) = app.selected.clone() {
        app.request_smart(&p);
    }
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("View".into(), vec![("Refresh".into(), "refresh".into())]),
        (
            "Disk".into(),
            vec![
                ("Mount".into(), "mount".into()),
                ("Unmount".into(), "unmount".into()),
                ("Eject".into(), "eject".into()),
                ("First Aid".into(), "check".into()),
                ("Benchmark".into(), "bench".into()),
                ("Erase…".into(), "erase".into()),
            ],
        ),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("DISKS_READY devices={}", core::flatten(&app.devices).len());
    markhor_core::log("markhor-disks", "DISKS_READY");
    app.draw();
    loop {
        if app.theme.poll() {
            app.dirty = true;
        }
        app.poll_msgs();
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
                    app.dirty = true;
                }
                Event::ButtonPress(e) => {
                    if e.detail == 4 || e.detail == 5 {
                        if app.erase.is_none() {
                            if e.detail == 4 {
                                app.scroll = app.scroll.saturating_sub(2);
                            } else {
                                app.scroll += 2;
                            }
                            app.dirty = true;
                        }
                    } else if e.detail == 1 {
                        if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                            app.act(&action);
                        }
                    }
                }
                Event::KeyPress(e) => {
                    if app.erase.is_some() {
                        if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                            match key {
                                Key::Escape => app.erase = None,
                                Key::Enter => app.act("erase:confirm"),
                                Key::Tab => {
                                    if let Some(er) = &mut app.erase {
                                        er.focus = 1 - er.focus;
                                    }
                                }
                                _ => {
                                    if let Some(er) = &mut app.erase {
                                        if er.focus == 0 {
                                            markhor_appkit::edit_line(&mut er.label, &mut er.label_c, &key);
                                        } else {
                                            markhor_appkit::edit_line(&mut er.typed, &mut er.typed_c, &key);
                                        }
                                    }
                                }
                            }
                            app.dirty = true;
                        }
                    } else if let Some(fk) = app.tracker.focus_key(&app.hits, e.detail, u16::from(e.state)) {
                        match fk {
                            markhor_appkit::FocusKey::Moved(_, _) => {}
                            markhor_appkit::FocusKey::Activate(a) => app.act(&a),
                        }
                        app.dirty = true;
                    } else if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                        if matches!(key, Key::Down | Key::Up) {
                            let flat: Vec<String> = core::flatten(&app.devices)
                                .iter()
                                .map(|(d, _, _)| d.path.clone())
                                .collect();
                            if !flat.is_empty() {
                                let cur = app
                                    .selected
                                    .as_ref()
                                    .and_then(|p| flat.iter().position(|x| x == p))
                                    .unwrap_or(0);
                                let idx = if key == Key::Down {
                                    (cur + 1).min(flat.len() - 1)
                                } else {
                                    cur.saturating_sub(1)
                                };
                                app.act(&format!("dev:{}", flat[idx]));
                            }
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
