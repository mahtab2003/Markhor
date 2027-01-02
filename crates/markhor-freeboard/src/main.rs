// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-freeboard — Freeboard, the macOS Freeform
//! equivalent: an infinite-ish canvas (pan + zoom) with pen,
//! highlighter, shapes, text and sticky notes, colours,
//! undo/redo, a boards list persisted as JSON in
//! ~/.local/share/markhor/freeboard.json, and PNG export to
//! ~/Pictures/Freeboard.

mod board;

use board::{welcome_board, Board, Camera, History, Item, ShapeKind, Store};
use markhor_appkit::{Hits, Key};
use markhor_theme::{LiveTheme, Rgba};
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Select,
    Hand,
    Pen,
    Highlighter,
    Rectangle,
    Ellipse,
    Line,
    Arrow,
    Text,
    Sticky,
    Eraser,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Tool::Select => "Select — drag items to move them, Delete removes",
            Tool::Hand => "Hand — drag to pan the canvas",
            Tool::Pen => "Pen",
            Tool::Highlighter => "Highlighter",
            Tool::Rectangle => "Rectangle",
            Tool::Ellipse => "Ellipse",
            Tool::Line => "Line",
            Tool::Arrow => "Arrow",
            Tool::Text => "Text — click the canvas and type",
            Tool::Sticky => "Sticky note — click the canvas, then type",
            Tool::Eraser => "Eraser — click or drag over items to remove them",
        }
    }
    fn action(self) -> &'static str {
        match self {
            Tool::Select => "tool:select",
            Tool::Hand => "tool:hand",
            Tool::Pen => "tool:pen",
            Tool::Highlighter => "tool:highlighter",
            Tool::Rectangle => "tool:rectangle",
            Tool::Ellipse => "tool:ellipse",
            Tool::Line => "tool:line",
            Tool::Arrow => "tool:arrow",
            Tool::Text => "tool:text",
            Tool::Sticky => "tool:sticky",
            Tool::Eraser => "tool:eraser",
        }
    }
    fn from_action(a: &str) -> Option<Tool> {
        Some(match a {
            "tool:select" => Tool::Select,
            "tool:hand" => Tool::Hand,
            "tool:pen" => Tool::Pen,
            "tool:highlighter" => Tool::Highlighter,
            "tool:rectangle" => Tool::Rectangle,
            "tool:ellipse" => Tool::Ellipse,
            "tool:line" => Tool::Line,
            "tool:arrow" => Tool::Arrow,
            "tool:text" => Tool::Text,
            "tool:sticky" => Tool::Sticky,
            "tool:eraser" => Tool::Eraser,
            _ => return None,
        })
    }
}

const TOOLS: [Tool; 11] = [
    Tool::Select,
    Tool::Hand,
    Tool::Pen,
    Tool::Highlighter,
    Tool::Rectangle,
    Tool::Ellipse,
    Tool::Line,
    Tool::Arrow,
    Tool::Text,
    Tool::Sticky,
    Tool::Eraser,
];

/// (ink, sticky paper) colour pairs.
const COLORS: [(&str, &str); 9] = [
    ("#1d1d1f", "#fff3a6"),
    ("#8e8e93", "#e9ecef"),
    ("#ff3b30", "#ffd6dd"),
    ("#ff9500", "#ffe3bf"),
    ("#e6b800", "#fff3a6"),
    ("#1d9e4b", "#d3f9d8"),
    ("#0a84ff", "#d0ebff"),
    ("#bf5af2", "#e5dbff"),
    ("#ff375f", "#ffd6dd"),
];

const WIDTHS: [f64; 3] = [2.0, 4.0, 8.0];

enum Drag {
    None,
    Pan {
        last: (i32, i32),
    },
    Stroke,
    Shape {
        index: usize,
    },
    MoveItem {
        index: usize,
        last_world: (f64, f64),
        moved: bool,
    },
    Erase,
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    store: Store,
    camera: Camera,
    tool: Tool,
    color: usize,
    width: usize,
    history: History,
    selected: Option<usize>,
    editing: Option<usize>,
    drag: Drag,
    canvas: (i32, i32, i32, i32), // x, y, w, h from last draw
    title_focus: bool,
    title_cursor: usize,
    last_click: Option<(std::time::Instant, i32, i32)>,
    status: String,
    dirty: bool,
}

impl App {
    fn board(&self) -> &Board {
        &self.store.boards[self.store.current]
    }
    fn board_mut(&mut self) -> &mut Board {
        let i = self.store.current;
        &mut self.store.boards[i]
    }

    fn save(&self) {
        let path = markhor_core::data_dir().join("freeboard.json");
        let _ = markhor_appkit::save_json(&path, &self.store.to_json());
    }

    /// Snapshot for undo, then mutate via the closure's caller.
    fn checkpoint(&mut self) {
        let items = self.board().items.clone();
        self.history.push(&items);
    }

    fn finish_editing(&mut self) {
        if let Some(index) = self.editing.take() {
            let empty = match self.board().items.get(index) {
                Some(Item::Text { text, .. }) | Some(Item::Sticky { text, .. }) => {
                    text.trim().is_empty()
                }
                _ => false,
            };
            if empty {
                self.board_mut().items.remove(index);
                if self.selected == Some(index) {
                    self.selected = None;
                }
            }
            self.save();
        }
    }

    fn new_board(&mut self) {
        self.finish_editing();
        let n = self.store.boards.len() + 1;
        let id = format!(
            "board-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );
        self.store
            .boards
            .push(Board::new(id, format!("Untitled {n}")));
        self.store.current = self.store.boards.len() - 1;
        self.history = History::default();
        self.selected = None;
        self.camera = Camera::default();
        self.status = "New board. Pick a tool and draw.".into();
        self.save();
        self.dirty = true;
    }

    fn delete_board(&mut self) {
        if self.store.boards.len() <= 1 {
            self.status = "The last board stays — clear it with the eraser instead.".into();
            self.dirty = true;
            return;
        }
        let title = self.board().title.clone();
        self.store.boards.remove(self.store.current);
        self.store.current = self.store.current.min(self.store.boards.len() - 1);
        self.history = History::default();
        self.selected = None;
        self.editing = None;
        self.status = format!("Deleted board “{title}”.");
        self.save();
        self.dirty = true;
    }

    fn export_png(&mut self) {
        self.finish_editing();
        let board = self.board().clone();
        let (bx, by, bw, bh) = board.content_bounds(48.0);
        // 2x for crispness, capped so a sprawling board
        // cannot allocate an unbounded surface.
        let scale = (4096.0 / bw.max(bh)).min(2.0).max(0.1);
        let pw = (bw * scale).ceil() as i32;
        let ph = (bh * scale).ceil() as i32;
        let surf = markhor_render::new_surface(pw.max(1), ph.max(1));
        let ctx = cairo::Context::new(&surf).unwrap();
        markhor_render::set(&ctx, Rgba::rgb("#ffffff"));
        ctx.rectangle(0.0, 0.0, pw as f64, ph as f64);
        let _ = ctx.fill();
        let cam = Camera {
            pan_x: bx,
            pan_y: by,
            zoom: scale,
        };
        for item in &board.items {
            draw_item(&ctx, item, &cam, &self.theme.metrics.font_family);
        }
        drop(ctx);
        let dir = markhor_core::home_dir().join("Pictures").join("Freeboard");
        let _ = std::fs::create_dir_all(&dir);
        let safe: String = board
            .title
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == ' ' || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let path = dir.join(format!("{}.png", safe.trim()));
        let result = std::fs::File::create(&path)
            .and_then(|mut f| surf.write_to_png(&mut f).map_err(std::io::Error::other));
        self.status = match result {
            Ok(()) => format!("Exported Pictures/Freeboard/{}.png", safe.trim()),
            Err(e) => format!("PNG export failed: {e}"),
        };
        println!("FREEBOARD_EXPORT {}", path.display());
        self.dirty = true;
    }

    fn act(&mut self, action: &str) {
        if let Some(tool) = Tool::from_action(action) {
            self.finish_editing();
            self.tool = tool;
            self.status = tool.name().into();
            self.dirty = true;
            return;
        }
        match action {
            "undo" => {
                self.finish_editing();
                let current = self.board().items.clone();
                if let Some(prev) = self.history.undo(&current) {
                    self.board_mut().items = prev;
                    self.selected = None;
                    self.save();
                }
                self.dirty = true;
            }
            "redo" => {
                self.finish_editing();
                let current = self.board().items.clone();
                if let Some(next) = self.history.redo(&current) {
                    self.board_mut().items = next;
                    self.selected = None;
                    self.save();
                }
                self.dirty = true;
            }
            "export" => self.export_png(),
            "board:new" => self.new_board(),
            "board:delete" => self.delete_board(),
            "field:title" => {
                self.title_focus = true;
                self.title_cursor = self.board().title.len();
                self.dirty = true;
            }
            "zoom:in" => {
                let (cx, cy, cw, ch) = self.canvas;
                let _ = (cx, cy);
                self.camera.zoom_at(cw as f64 / 2.0, ch as f64 / 2.0, 1.25);
                self.dirty = true;
            }
            "zoom:out" => {
                let (_, _, cw, ch) = self.canvas;
                self.camera.zoom_at(cw as f64 / 2.0, ch as f64 / 2.0, 0.8);
                self.dirty = true;
            }
            "zoom:fit" => {
                let (_, _, cw, ch) = self.canvas;
                let (bx, by, bw, bh) = self.board().content_bounds(40.0);
                self.camera.zoom = ((cw as f64 / bw).min(ch as f64 / bh)).clamp(0.15, 6.0);
                self.camera.pan_x = bx - (cw as f64 / self.camera.zoom - bw) / 2.0;
                self.camera.pan_y = by - (ch as f64 / self.camera.zoom - bh) / 2.0;
                self.dirty = true;
            }
            a if a.starts_with("board:") => {
                if let Ok(i) = a[6..].parse::<usize>() {
                    if i < self.store.boards.len() && i != self.store.current {
                        self.finish_editing();
                        self.store.current = i;
                        self.history = History::default();
                        self.selected = None;
                        self.camera = Camera::default();
                        self.status = format!("Board “{}”.", self.board().title);
                        self.save();
                    }
                    self.dirty = true;
                }
            }
            a if a.starts_with("color:") => {
                if let Ok(i) = a[6..].parse::<usize>() {
                    self.color = i.min(COLORS.len() - 1);
                    // Recolour the selection too, like Freeform.
                    if let Some(sel) = self.selected {
                        self.checkpoint();
                        let (ink, paper) = COLORS[self.color];
                        match self.board_mut().items.get_mut(sel) {
                            Some(Item::Stroke { color, .. })
                            | Some(Item::Shape { color, .. })
                            | Some(Item::Text { color, .. }) => {
                                *color = ink.into();
                            }
                            Some(Item::Sticky { color, .. }) => {
                                *color = paper.into();
                            }
                            None => {}
                        }
                        self.save();
                    }
                    self.dirty = true;
                }
            }
            a if a.starts_with("width:") => {
                if let Ok(i) = a[6..].parse::<usize>() {
                    self.width = i.min(WIDTHS.len() - 1);
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }

    fn canvas_world(&self, px: i32, py: i32) -> (f64, f64) {
        let (cx, cy, _, _) = self.canvas;
        self.camera.to_world((px - cx) as f64, (py - cy) as f64)
    }

    fn press(&mut self, px: i32, py: i32, button: u8) {
        let (cx, cy, cw, ch) = self.canvas;
        let in_canvas = px >= cx && px < cx + cw && py >= cy && py < cy + ch;
        if !in_canvas {
            if let Some(action) = self.hits.at(px, py) {
                self.title_focus = action == "field:title";
                self.act(&action);
            } else {
                self.title_focus = false;
                self.finish_editing();
                self.dirty = true;
            }
            return;
        }
        self.title_focus = false;
        // Toolbar strip hits are registered over the canvas.
        if let Some(action) = self.hits.at(px, py) {
            if action.starts_with("tool:")
                || action.starts_with("color:")
                || action.starts_with("width:")
                || action.starts_with("zoom:")
            {
                self.act(&action);
                return;
            }
        }
        let (wx, wy) = self.canvas_world(px, py);
        let now = std::time::Instant::now();
        let double = self
            .last_click
            .map(|(t, lx, ly)| {
                now.duration_since(t).as_millis() < 400
                    && (px - lx).abs() < 6
                    && (py - ly).abs() < 6
            })
            .unwrap_or(false);
        self.last_click = Some((now, px, py));

        if button == 2 || button == 3 || self.tool == Tool::Hand {
            self.finish_editing();
            self.drag = Drag::Pan { last: (px, py) };
            return;
        }
        if button != 1 {
            return;
        }
        match self.tool {
            Tool::Select => {
                let slack = 6.0 / self.camera.zoom;
                match self.board().hit(wx, wy, slack) {
                    Some(index) => {
                        self.selected = Some(index);
                        if double
                            && matches!(
                                self.board().items[index],
                                Item::Text { .. } | Item::Sticky { .. }
                            )
                        {
                            self.checkpoint();
                            self.editing = Some(index);
                            self.status = "Editing — Enter for a new line, Esc when done.".into();
                        } else {
                            self.checkpoint();
                            self.drag = Drag::MoveItem {
                                index,
                                last_world: (wx, wy),
                                moved: false,
                            };
                        }
                    }
                    None => {
                        self.finish_editing();
                        self.selected = None;
                        self.drag = Drag::Pan { last: (px, py) };
                    }
                }
                self.dirty = true;
            }
            Tool::Pen | Tool::Highlighter => {
                self.finish_editing();
                self.checkpoint();
                let highlighter = self.tool == Tool::Highlighter;
                let (ink, width) = (COLORS[self.color].0, WIDTHS[self.width]);
                self.board_mut().items.push(Item::Stroke {
                    points: vec![(wx, wy)],
                    color: ink.into(),
                    width: width * if highlighter { 5.0 } else { 1.0 },
                    highlighter,
                });
                self.selected = None;
                self.drag = Drag::Stroke;
                self.dirty = true;
            }
            Tool::Rectangle | Tool::Ellipse | Tool::Line | Tool::Arrow => {
                self.finish_editing();
                self.checkpoint();
                let kind = match self.tool {
                    Tool::Rectangle => ShapeKind::Rectangle,
                    Tool::Ellipse => ShapeKind::Ellipse,
                    Tool::Line => ShapeKind::Line,
                    _ => ShapeKind::Arrow,
                };
                let (ink, width) = (COLORS[self.color].0, WIDTHS[self.width]);
                self.board_mut().items.push(Item::Shape {
                    kind,
                    x: wx,
                    y: wy,
                    w: 0.0,
                    h: 0.0,
                    color: ink.into(),
                    width,
                });
                let index = self.board().items.len() - 1;
                self.selected = Some(index);
                self.drag = Drag::Shape { index };
                self.dirty = true;
            }
            Tool::Text => {
                self.finish_editing();
                self.checkpoint();
                let ink = COLORS[self.color].0;
                self.board_mut().items.push(Item::Text {
                    x: wx,
                    y: wy,
                    text: String::new(),
                    color: ink.into(),
                    size: 24.0,
                });
                let index = self.board().items.len() - 1;
                self.selected = Some(index);
                self.editing = Some(index);
                self.status = "Type your text — Esc when done.".into();
                self.dirty = true;
            }
            Tool::Sticky => {
                self.finish_editing();
                self.checkpoint();
                let paper = COLORS[self.color].1;
                self.board_mut().items.push(Item::Sticky {
                    x: wx - 90.0,
                    y: wy - 90.0,
                    w: 180.0,
                    h: 180.0,
                    text: String::new(),
                    color: paper.into(),
                });
                let index = self.board().items.len() - 1;
                self.selected = Some(index);
                self.editing = Some(index);
                self.status = "Type on the sticky — Esc when done.".into();
                self.dirty = true;
            }
            Tool::Eraser => {
                self.finish_editing();
                self.checkpoint();
                self.erase_at(wx, wy);
                self.drag = Drag::Erase;
                self.dirty = true;
            }
            Tool::Hand => unreachable!(),
        }
    }

    fn erase_at(&mut self, wx: f64, wy: f64) {
        let slack = 8.0 / self.camera.zoom;
        if let Some(index) = self.board().hit(wx, wy, slack) {
            self.board_mut().items.remove(index);
            self.selected = None;
        }
    }

    fn motion(&mut self, px: i32, py: i32) {
        let (wx, wy) = self.canvas_world(px, py);
        let zoom = self.camera.zoom;
        match &mut self.drag {
            Drag::None => {}
            Drag::Pan { last } => {
                let dx = (px - last.0) as f64 / self.camera.zoom;
                let dy = (py - last.1) as f64 / self.camera.zoom;
                self.camera.pan_x -= dx;
                self.camera.pan_y -= dy;
                *last = (px, py);
                self.dirty = true;
            }
            Drag::Stroke => {
                if let Some(Item::Stroke { points, .. }) = self.board_mut().items.last_mut() {
                    let far = points
                        .last()
                        .map(|p| (wx - p.0).hypot(wy - p.1) > 1.5 / zoom)
                        .unwrap_or(true);
                    if far {
                        points.push((wx, wy));
                        self.dirty = true;
                    }
                }
            }
            Drag::Shape { index } => {
                let index = *index;
                if let Some(Item::Shape { x, y, w, h, .. }) = self.board_mut().items.get_mut(index)
                {
                    *w = wx - *x;
                    *h = wy - *y;
                    self.dirty = true;
                }
            }
            Drag::MoveItem { .. } => {
                // Extract, mutate the board, write back: the
                // drag borrow and board borrow cannot overlap.
                let (index, last_world, was_moved) = match self.drag {
                    Drag::MoveItem {
                        index,
                        last_world,
                        moved,
                    } => (index, last_world, moved),
                    _ => unreachable!(),
                };
                let (dx, dy) = (wx - last_world.0, wy - last_world.1);
                let mut moved = was_moved;
                if dx.abs() > 0.01 || dy.abs() > 0.01 {
                    moved = true;
                    if let Some(item) = self.board_mut().items.get_mut(index) {
                        item.translate(dx, dy);
                    }
                    self.dirty = true;
                }
                self.drag = Drag::MoveItem {
                    index,
                    last_world: (wx, wy),
                    moved,
                };
            }
            Drag::Erase => {
                self.erase_at(wx, wy);
                self.dirty = true;
            }
        }
    }

    fn release(&mut self) {
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::Stroke => {
                if let Some(Item::Stroke { points, .. }) = self.board_mut().items.last_mut() {
                    *points = board::simplify(points, 1.2);
                }
                self.save();
            }
            Drag::Shape { index } => {
                // A click without a drag leaves a dot shape: drop it.
                let tiny = match self.board().items.get(index) {
                    Some(Item::Shape { w, h, .. }) => w.abs() < 4.0 && h.abs() < 4.0,
                    _ => false,
                };
                if tiny {
                    self.board_mut().items.remove(index);
                    self.selected = None;
                }
                self.save();
            }
            Drag::MoveItem { moved, .. } => {
                if moved {
                    self.save();
                }
            }
            Drag::Erase => self.save(),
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
        markhor_appkit::heading_box(&ctx, pad, 14, 180, &m, &t, "Freeboard");

        // Top-right icon toolbar: undo / redo / export.
        let tools: [(&str, bool); 3] = [
            ("undo", self.history.can_undo()),
            ("redo", self.history.can_redo()),
            ("export", true),
        ];
        let icon_w = 34;
        let mut tx = w - pad - icon_w * tools.len() as i32;
        for (action, enabled) in tools {
            let hovered = self
                .tracker
                .pointer
                .map(|(px, py)| px >= tx && px < tx + icon_w && (10..44).contains(&py))
                == Some(true);
            if hovered && enabled {
                markhor_render::fill_rounded(
                    &ctx,
                    tx as f64 + 2.0,
                    10.0,
                    (icon_w - 4) as f64,
                    34.0,
                    m.control_radius,
                    t.colors.c(&t.colors.surface),
                );
            }
            let ink = if enabled {
                t.colors.c(&t.colors.text)
            } else {
                t.colors.c(&t.colors.text_secondary).with_alpha(0.4)
            };
            draw_tool_icon(&ctx, action, tx as f64 + icon_w as f64 / 2.0, 27.0, ink);
            if enabled {
                self.hits.push(tx, 10, icon_w, 34, action);
            } else {
                self.hits.push_disabled(tx, 10, icon_w, 34, action);
            }
            tx += icon_w;
        }

        // Sidebar: boards list.
        let sidebar_w = 216;
        let top = 56;
        let bottom = h - 40;
        markhor_render::fill_rounded(
            &ctx,
            pad as f64,
            top as f64,
            sidebar_w as f64,
            (bottom - top) as f64,
            m.card_radius,
            t.colors.c(&t.colors.surface),
        );
        let title = self.board().title.clone();
        markhor_appkit::text_field_state(
            &ctx,
            &mut self.hits,
            pad + 10,
            top + 10,
            sidebar_w - 20,
            &title,
            self.title_cursor.min(title.len()),
            self.title_focus,
            "Board name",
            "field:title",
            markhor_appkit::ControlState::default(),
            &m,
            &t,
        );
        markhor_appkit::draw_section_header(
            &ctx,
            (pad + 12) as f64,
            (top + 52) as f64,
            (sidebar_w - 24) as f64,
            "Boards",
            &m,
            &t,
        );
        let row_h = 34;
        let list_top = top + 76;
        let list_bottom = bottom - 92;
        let rows = ((list_bottom - list_top) / row_h).max(0) as usize;
        for (i, b) in self.store.boards.iter().take(rows).enumerate() {
            let y = list_top + i as i32 * row_h;
            if i == self.store.current {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(
                    &ctx,
                    (pad + 6) as f64,
                    y as f64,
                    (sidebar_w - 12) as f64,
                    (row_h - 4) as f64,
                    m.selection_radius,
                    fill.with_alpha(0.22),
                );
            }
            // Mini board glyph: rounded rect with a scribble.
            let gx = pad + 16;
            let gy = y + 6;
            markhor_render::stroke_rounded(
                &ctx,
                gx as f64,
                gy as f64,
                26.0,
                19.0,
                4.0,
                t.colors.c(&t.colors.text_secondary),
                1.4,
            );
            markhor_render::set(&ctx, t.colors.c(&t.colors.text_secondary));
            ctx.set_line_width(1.4);
            ctx.move_to(gx as f64 + 5.0, gy as f64 + 13.0);
            ctx.curve_to(
                gx as f64 + 10.0,
                gy as f64 + 5.0,
                gx as f64 + 15.0,
                gy as f64 + 14.0,
                gx as f64 + 21.0,
                gy as f64 + 7.0,
            );
            let _ = ctx.stroke();
            markhor_render::draw_text_box_vcenter(
                &ctx,
                (pad + 52) as f64,
                y as f64,
                (sidebar_w - 64) as f64,
                (row_h - 4) as f64,
                &m.font_family,
                m.font_size,
                if i == self.store.current {
                    markhor_render::Weight::Bold
                } else {
                    markhor_render::Weight::Normal
                },
                t.colors.c(&t.colors.text),
                &b.title,
                false,
            );
            self.hits
                .push(pad + 6, y, sidebar_w - 12, row_h - 4, &format!("board:{i}"));
        }
        if self.store.boards.len() > rows {
            markhor_render::draw_text_box(
                &ctx,
                (pad + 12) as f64,
                (list_top + rows as i32 * row_h + 2) as f64,
                (sidebar_w - 24) as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                &format!("…and {} more", self.store.boards.len() - rows),
                false,
            );
        }
        // Sidebar footer buttons.
        let new_w = markhor_appkit::button_width(&ctx, "New Board", &m);
        markhor_appkit::button_state(
            &ctx,
            &mut self.hits,
            pad + 10,
            bottom - 84,
            new_w,
            "New Board",
            false,
            "board:new",
            markhor_appkit::ControlState::default(),
            &m,
            &t,
        );
        let del_w = markhor_appkit::button_width(&ctx, "Delete", &m);
        markhor_appkit::button_state(
            &ctx,
            &mut self.hits,
            pad + sidebar_w - 10 - del_w,
            bottom - 84,
            del_w,
            "Delete",
            false,
            "board:delete",
            markhor_appkit::ControlState {
                disabled: self.store.boards.len() <= 1,
                ..Default::default()
            },
            &m,
            &t,
        );
        markhor_render::draw_text_box(
            &ctx,
            (pad + 12) as f64,
            (bottom - 42) as f64,
            (sidebar_w - 24) as f64,
            &m.font_family,
            m.small_font_size,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            &format!(
                "{} item{} · saved automatically",
                self.board().items.len(),
                if self.board().items.len() == 1 {
                    ""
                } else {
                    "s"
                }
            ),
            false,
        );

        // Canvas.
        let cx = pad + sidebar_w + m.spacing_md;
        let cw = w - cx - pad;
        let ch = bottom - top;
        self.canvas = (cx, top, cw, ch);
        ctx.save().unwrap();
        markhor_render::rounded_rect(
            &ctx,
            cx as f64,
            top as f64,
            cw as f64,
            ch as f64,
            m.card_radius,
        );
        ctx.clip();
        markhor_render::set(&ctx, Rgba::rgb("#ffffff"));
        ctx.rectangle(cx as f64, top as f64, cw as f64, ch as f64);
        let _ = ctx.fill();
        self.draw_dot_grid(&ctx, cx, top, cw, ch);
        ctx.translate(cx as f64, top as f64);
        let items = self.board().items.clone();
        for (i, item) in items.iter().enumerate() {
            draw_item(&ctx, item, &self.camera, &m.font_family);
            if self.selected == Some(i) || self.editing == Some(i) {
                let (bx, by, bw, bh) = item.bounds();
                let (sx, sy) = self.camera.to_screen(bx, by);
                let (fill, _) = t.colors.accent_pair();
                markhor_render::set(&ctx, fill);
                ctx.set_line_width(1.6);
                ctx.set_dash(&[5.0, 4.0], 0.0);
                ctx.rectangle(
                    sx - 4.0,
                    sy - 4.0,
                    bw * self.camera.zoom + 8.0,
                    bh * self.camera.zoom + 8.0,
                );
                let _ = ctx.stroke();
                ctx.set_dash(&[], 0.0);
            }
        }
        ctx.restore().unwrap();
        markhor_render::stroke_rounded(
            &ctx,
            cx as f64 + 0.5,
            top as f64 + 0.5,
            cw as f64 - 1.0,
            ch as f64 - 1.0,
            m.card_radius,
            t.colors.c(&t.colors.border).with_alpha(0.6),
            1.0,
        );

        self.draw_tool_strip(&ctx, cx, top, cw, &m, &t);
        // Zoom cluster, bottom-right of the canvas.
        let zoom_label = format!("{}%", (self.camera.zoom * 100.0).round() as i32);
        let zw = 136;
        let zx = cx + cw - zw - 10;
        let zy = top + ch - 42;
        markhor_appkit::draw_popup_card(
            &ctx,
            zx as f64,
            zy as f64,
            zw as f64,
            32.0,
            m.menu_radius,
            markhor_appkit::popup_surface_alpha(true),
            &t,
        );
        for (i, action) in ["zoom:out", "zoom:fit", "zoom:in"].iter().enumerate() {
            let bx = zx + 4 + i as i32 * 44;
            let label = match *action {
                "zoom:out" => "−",
                "zoom:in" => "+",
                _ => &zoom_label,
            };
            markhor_render::draw_text_box_vcenter(
                &ctx,
                bx as f64,
                zy as f64,
                42.0,
                32.0,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Bold,
                t.colors.c(&t.colors.text),
                label,
                true,
            );
            self.hits.push(bx, zy, 42, 32, action);
        }

        markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        markhor_appkit::draw_status_line(
            &ctx,
            pad as f64,
            (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64,
            (w - pad * 2) as f64,
            &self.status,
            &m,
            &t,
        );
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }

    fn draw_dot_grid(&self, ctx: &cairo::Context, cx: i32, cy: i32, cw: i32, ch: i32) {
        let step_world = 28.0;
        let step = step_world * self.camera.zoom;
        if step < 7.0 {
            return;
        }
        let (wx0, wy0) = self.camera.to_world(0.0, 0.0);
        let start_x = (wx0 / step_world).floor() * step_world;
        let start_y = (wy0 / step_world).floor() * step_world;
        ctx.new_path();
        markhor_render::set(ctx, Rgba::rgb("#d8d8de"));
        let mut wy = start_y;
        while wy < wy0 + ch as f64 / self.camera.zoom + step_world {
            let mut wx = start_x;
            while wx < wx0 + cw as f64 / self.camera.zoom + step_world {
                let (sx, sy) = self.camera.to_screen(wx, wy);
                ctx.arc(cx as f64 + sx, cy as f64 + sy, 1.3, 0.0, 6.2832);
                let _ = ctx.fill();
                wx += step_world;
            }
            wy += step_world;
        }
    }

    fn draw_tool_strip(
        &mut self,
        ctx: &cairo::Context,
        cx: i32,
        top: i32,
        cw: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        // Floating pill: tools | colours | widths.
        let tool_w = 34;
        let swatch_w = 22;
        let strip_w =
            TOOLS.len() as i32 * tool_w + 12 + COLORS.len() as i32 * swatch_w + 12 + 3 * 30 + 16;
        let sx = cx + (cw - strip_w).max(0) / 2;
        let sy = top + 10;
        markhor_appkit::draw_popup_card(
            ctx,
            sx as f64,
            sy as f64,
            strip_w as f64,
            44.0,
            22.0,
            markhor_appkit::popup_surface_alpha(true),
            t,
        );
        let mut x = sx + 8;
        for tool in TOOLS {
            if tool == self.tool {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(
                    ctx,
                    x as f64 + 2.0,
                    sy as f64 + 6.0,
                    (tool_w - 4) as f64,
                    32.0,
                    m.control_radius,
                    fill.with_alpha(0.25),
                );
            }
            draw_tool_icon(
                ctx,
                tool.action(),
                x as f64 + tool_w as f64 / 2.0,
                sy as f64 + 22.0,
                t.colors.c(&t.colors.text),
            );
            self.hits.push(x, sy + 4, tool_w, 36, tool.action());
            x += tool_w;
        }
        x += 6;
        markhor_appkit::draw_hairline_v(ctx, x as f64, (sy + 10) as f64, 24.0, t);
        x += 6;
        for (i, (ink, _)) in COLORS.iter().enumerate() {
            let ccx = x as f64 + swatch_w as f64 / 2.0;
            let ccy = sy as f64 + 22.0;
            ctx.new_path();
            markhor_render::set(ctx, Rgba::rgb(ink));
            ctx.arc(ccx, ccy, 8.0, 0.0, 6.2832);
            let _ = ctx.fill();
            if i == self.color {
                let (fill, _) = t.colors.accent_pair();
                ctx.new_path();
                markhor_render::set(ctx, fill);
                ctx.set_line_width(2.0);
                ctx.arc(ccx, ccy, 10.5, 0.0, 6.2832);
                let _ = ctx.stroke();
            }
            self.hits
                .push(x, sy + 4, swatch_w, 36, &format!("color:{i}"));
            x += swatch_w;
        }
        x += 6;
        markhor_appkit::draw_hairline_v(ctx, x as f64, (sy + 10) as f64, 24.0, t);
        x += 6;
        for (i, width) in WIDTHS.iter().enumerate() {
            if i == self.width {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(
                    ctx,
                    x as f64 + 2.0,
                    sy as f64 + 6.0,
                    26.0,
                    32.0,
                    m.control_radius,
                    fill.with_alpha(0.25),
                );
            }
            markhor_render::set(ctx, t.colors.c(&t.colors.text));
            ctx.set_line_width(*width);
            ctx.set_line_cap(cairo::LineCap::Round);
            ctx.move_to(x as f64 + 7.0, sy as f64 + 22.0);
            ctx.line_to(x as f64 + 23.0, sy as f64 + 22.0);
            let _ = ctx.stroke();
            self.hits.push(x, sy + 4, 30, 36, &format!("width:{i}"));
            x += 30;
        }
    }
}

/// Render one item through a camera (canvas or PNG export).
fn draw_item(ctx: &cairo::Context, item: &Item, cam: &Camera, font_family: &str) {
    match item {
        Item::Stroke {
            points,
            color,
            width,
            highlighter,
        } => {
            let mut ink = Rgba::rgb(color);
            if *highlighter {
                ink = ink.with_alpha(0.45);
            }
            markhor_render::set(ctx, ink);
            ctx.set_line_width((width * cam.zoom).max(0.6));
            ctx.set_line_cap(cairo::LineCap::Round);
            ctx.set_line_join(cairo::LineJoin::Round);
            for (i, p) in points.iter().enumerate() {
                let (sx, sy) = cam.to_screen(p.0, p.1);
                if i == 0 {
                    ctx.move_to(sx, sy);
                } else {
                    ctx.line_to(sx, sy);
                }
            }
            if points.len() == 1 {
                let (sx, sy) = cam.to_screen(points[0].0, points[0].1);
                ctx.arc(sx, sy, (width * cam.zoom / 2.0).max(0.6), 0.0, 6.2832);
                let _ = ctx.fill();
            } else {
                let _ = ctx.stroke();
            }
        }
        Item::Shape {
            kind,
            x,
            y,
            w,
            h,
            color,
            width,
        } => {
            let (sx, sy) = cam.to_screen(*x, *y);
            let (ex, ey) = cam.to_screen(x + w, y + h);
            markhor_render::set(ctx, Rgba::rgb(color));
            ctx.set_line_width((width * cam.zoom).max(0.6));
            ctx.set_line_cap(cairo::LineCap::Round);
            ctx.set_line_join(cairo::LineJoin::Round);
            match kind {
                ShapeKind::Rectangle => {
                    markhor_render::rounded_rect(
                        ctx,
                        sx.min(ex),
                        sy.min(ey),
                        (ex - sx).abs(),
                        (ey - sy).abs(),
                        6.0 * cam.zoom,
                    );
                    let _ = ctx.stroke();
                }
                ShapeKind::Ellipse => {
                    ctx.save().unwrap();
                    ctx.translate((sx + ex) / 2.0, (sy + ey) / 2.0);
                    ctx.scale(
                        ((ex - sx) / 2.0).abs().max(0.1),
                        ((ey - sy) / 2.0).abs().max(0.1),
                    );
                    ctx.arc(0.0, 0.0, 1.0, 0.0, 6.2832);
                    ctx.restore().unwrap();
                    let _ = ctx.stroke();
                }
                ShapeKind::Line | ShapeKind::Arrow => {
                    ctx.move_to(sx, sy);
                    ctx.line_to(ex, ey);
                    let _ = ctx.stroke();
                    if *kind == ShapeKind::Arrow {
                        let angle = (ey - sy).atan2(ex - sx);
                        let head = (14.0 * cam.zoom).max(6.0);
                        for spread in [2.65, -2.65] {
                            ctx.move_to(ex, ey);
                            ctx.line_to(
                                ex + head * (angle + spread).cos(),
                                ey + head * (angle + spread).sin(),
                            );
                        }
                        let _ = ctx.stroke();
                    }
                }
            }
        }
        Item::Text {
            x,
            y,
            text,
            color,
            size,
        } => {
            let (sx, sy) = cam.to_screen(*x, *y);
            let shown = if text.is_empty() {
                "Type…"
            } else {
                text.as_str()
            };
            markhor_render::draw_text_multiline(
                ctx,
                sx,
                sy,
                600.0 * cam.zoom,
                font_family,
                size * cam.zoom,
                markhor_render::Weight::Normal,
                Rgba::rgb(color),
                shown,
                0,
                false,
            );
        }
        Item::Sticky {
            x,
            y,
            w,
            h,
            text,
            color,
        } => {
            let (sx, sy) = cam.to_screen(*x, *y);
            let sw = w * cam.zoom;
            let sh = h * cam.zoom;
            // Soft shadow + paper + folded corner.
            markhor_render::fill_rounded(
                ctx,
                sx + 3.0,
                sy + 5.0,
                sw,
                sh,
                4.0,
                Rgba(0.0, 0.0, 0.0, 0.16),
            );
            markhor_render::fill_rounded(ctx, sx, sy, sw, sh, 4.0, Rgba::rgb(color));
            let fold = 18.0 * cam.zoom;
            markhor_render::set(ctx, Rgba(0.0, 0.0, 0.0, 0.10));
            ctx.move_to(sx + sw - fold, sy + sh);
            ctx.line_to(sx + sw, sy + sh - fold);
            ctx.line_to(sx + sw, sy + sh);
            ctx.close_path();
            let _ = ctx.fill();
            let shown = if text.is_empty() {
                "Type…"
            } else {
                text.as_str()
            };
            let max_lines = (((h - 24.0) / (17.0 * 1.6)).floor() as i32).max(1);
            markhor_render::draw_text_multiline(
                ctx,
                sx + 14.0 * cam.zoom,
                sy + 12.0 * cam.zoom,
                sw - 28.0 * cam.zoom,
                font_family,
                17.0 * cam.zoom,
                markhor_render::Weight::Normal,
                Rgba::rgb("#1d1d1f"),
                shown,
                max_lines,
                false,
            );
        }
    }
}

/// SF-Symbols-style line glyphs for tools + toolbar actions.
fn draw_tool_icon(ctx: &cairo::Context, action: &str, cx: f64, cy: f64, ink: Rgba) {
    ctx.new_path();
    markhor_render::set(ctx, ink);
    ctx.set_line_width(1.8);
    ctx.set_line_cap(cairo::LineCap::Round);
    ctx.set_line_join(cairo::LineJoin::Round);
    match action {
        "tool:select" => {
            // Cursor arrow.
            ctx.move_to(cx - 5.0, cy - 9.0);
            ctx.line_to(cx + 7.0, cy + 2.0);
            ctx.line_to(cx + 1.0, cy + 3.0);
            ctx.line_to(cx + 4.0, cy + 9.0);
            ctx.line_to(cx + 1.0, cy + 10.0);
            ctx.line_to(cx - 2.0, cy + 4.0);
            ctx.line_to(cx - 5.0, cy + 7.0);
            ctx.close_path();
            let _ = ctx.stroke();
        }
        "tool:hand" => {
            // Simplified palm: rounded rect + finger lines.
            markhor_render::stroke_rounded(ctx, cx - 6.0, cy - 2.0, 12.0, 11.0, 5.0, ink, 1.8);
            for dx in [-4.0, -1.3, 1.3, 4.0] {
                ctx.move_to(cx + dx, cy - 2.0);
                ctx.line_to(cx + dx, cy - 8.0);
            }
            let _ = ctx.stroke();
        }
        "tool:pen" => {
            ctx.move_to(cx - 8.0, cy + 8.0);
            ctx.line_to(cx + 5.0, cy - 5.0);
            ctx.line_to(cx + 8.0, cy - 8.0);
            ctx.line_to(cx + 9.0, cy - 5.0);
            ctx.line_to(cx - 4.0, cy + 8.0);
            ctx.close_path();
            let _ = ctx.stroke();
            ctx.move_to(cx - 8.0, cy + 9.0);
            ctx.curve_to(cx - 3.0, cy + 6.0, cx + 2.0, cy + 10.0, cx + 7.0, cy + 7.0);
            let _ = ctx.stroke();
        }
        "tool:highlighter" => {
            ctx.move_to(cx - 2.0, cy + 4.0);
            ctx.line_to(cx + 6.0, cy - 8.0);
            ctx.line_to(cx + 9.0, cy - 5.0);
            ctx.line_to(cx + 3.0, cy + 5.0);
            ctx.close_path();
            let _ = ctx.stroke();
            ctx.move_to(cx - 8.0, cy + 8.0);
            ctx.line_to(cx + 6.0, cy + 8.0);
            ctx.set_line_width(3.2);
            let _ = ctx.stroke();
        }
        "tool:rectangle" => {
            markhor_render::stroke_rounded(ctx, cx - 9.0, cy - 7.0, 18.0, 14.0, 3.0, ink, 1.8);
        }
        "tool:ellipse" => {
            ctx.arc(cx, cy, 8.5, 0.0, 6.2832);
            let _ = ctx.stroke();
        }
        "tool:line" => {
            ctx.move_to(cx - 8.0, cy + 8.0);
            ctx.line_to(cx + 8.0, cy - 8.0);
            let _ = ctx.stroke();
        }
        "tool:arrow" => {
            ctx.move_to(cx - 8.0, cy + 8.0);
            ctx.line_to(cx + 7.0, cy - 7.0);
            ctx.move_to(cx + 1.0, cy - 8.0);
            ctx.line_to(cx + 8.0, cy - 8.0);
            ctx.line_to(cx + 8.0, cy - 1.0);
            let _ = ctx.stroke();
        }
        "tool:text" => {
            ctx.move_to(cx - 7.0, cy - 8.0);
            ctx.line_to(cx + 7.0, cy - 8.0);
            ctx.move_to(cx, cy - 8.0);
            ctx.line_to(cx, cy + 8.0);
            ctx.move_to(cx - 4.0, cy + 8.0);
            ctx.line_to(cx + 4.0, cy + 8.0);
            let _ = ctx.stroke();
        }
        "tool:sticky" => {
            markhor_render::stroke_rounded(ctx, cx - 8.0, cy - 8.0, 16.0, 16.0, 2.0, ink, 1.8);
            ctx.move_to(cx + 3.0, cy + 8.0);
            ctx.line_to(cx + 8.0, cy + 3.0);
            ctx.line_to(cx + 8.0, cy + 8.0);
            ctx.close_path();
            let _ = ctx.stroke();
        }
        "tool:eraser" => {
            ctx.move_to(cx - 8.0, cy + 4.0);
            ctx.line_to(cx + 2.0, cy - 8.0);
            ctx.line_to(cx + 9.0, cy - 3.0);
            ctx.line_to(cx + 3.0, cy + 5.0);
            ctx.line_to(cx - 4.0, cy + 5.0);
            ctx.close_path();
            let _ = ctx.stroke();
            ctx.move_to(cx - 8.0, cy + 9.0);
            ctx.line_to(cx + 9.0, cy + 9.0);
            let _ = ctx.stroke();
        }
        "undo" => {
            ctx.arc(cx + 2.0, cy, 8.0, 2.6, 6.0);
            let _ = ctx.stroke();
            ctx.move_to(cx - 8.0, cy - 7.0);
            ctx.line_to(cx - 3.5, cy - 1.5);
            ctx.line_to(cx + 2.0, cy - 6.0);
            let _ = ctx.stroke();
        }
        "redo" => {
            ctx.arc(cx - 2.0, cy, 8.0, 3.4, 0.5);
            let _ = ctx.stroke();
            ctx.move_to(cx + 8.0, cy - 7.0);
            ctx.line_to(cx + 3.5, cy - 1.5);
            ctx.line_to(cx - 2.0, cy - 6.0);
            let _ = ctx.stroke();
        }
        "export" => {
            ctx.move_to(cx, cy + 1.0);
            ctx.line_to(cx, cy - 9.0);
            ctx.move_to(cx - 4.5, cy - 4.5);
            ctx.line_to(cx, cy - 9.5);
            ctx.line_to(cx + 4.5, cy - 4.5);
            let _ = ctx.stroke();
            ctx.move_to(cx - 8.0, cy - 3.0);
            ctx.line_to(cx - 8.0, cy + 8.0);
            ctx.line_to(cx + 8.0, cy + 8.0);
            ctx.line_to(cx + 8.0, cy - 3.0);
            let _ = ctx.stroke();
        }
        _ => {}
    }
}

fn load_store(seed: bool) -> Store {
    if seed {
        return Store {
            boards: vec![
                welcome_board(),
                Board::new("sketches".into(), "Sketches".into()),
                Board::new("planning".into(), "Planning".into()),
            ],
            current: 0,
        };
    }
    let path = markhor_core::data_dir().join("freeboard.json");
    let v = markhor_appkit::load_json(&path);
    if let Some(store) = Store::from_json(&v) {
        return store;
    }
    Store {
        boards: vec![welcome_board()],
        current: 0,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-freeboard [--seed]");
        return;
    }
    let seed =
        args.iter().any(|a| a == "--seed") || std::env::var("MARKHOR_FREEBOARD_SEED").is_ok();
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-freeboard",
        "Freeboard",
        "MARKHOR_FREEBOARD_GEOMETRY",
        (120, 60, 1120, 720),
        markhor_appkit::WindowSize {
            min: (900, 560),
            max: None,
        },
    );
    let mut app = App {
        conn,
        win,
        w,
        h,
        theme: LiveTheme::new(),
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        store: load_store(seed),
        camera: Camera::default(),
        tool: Tool::Pen,
        color: 6,
        width: 1,
        history: History::default(),
        selected: None,
        editing: None,
        drag: Drag::None,
        canvas: (0, 0, 0, 0),
        title_focus: false,
        title_cursor: 0,
        last_click: None,
        status: "Pen — draw on the canvas. Scroll zooms, drag empty space with Select to pan."
            .into(),
        dirty: true,
    };
    if !seed {
        app.save();
    }
    let menubar: markhor_appkit::appmenu::Menus = vec![
        (
            "Board".into(),
            vec![
                ("New Board".into(), "board:new".into()),
                ("Delete Board".into(), "board:delete".into()),
                ("Export as PNG…".into(), "export".into()),
            ],
        ),
        (
            "Edit".into(),
            vec![
                ("Undo".into(), "undo".into()),
                ("Redo".into(), "redo".into()),
            ],
        ),
        (
            "View".into(),
            vec![
                ("Zoom In".into(), "zoom:in".into()),
                ("Zoom Out".into(), "zoom:out".into()),
                ("Zoom to Fit".into(), "zoom:fit".into()),
            ],
        ),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!(
        "FREEBOARD_READY boards={} items={}",
        app.store.boards.len(),
        app.board().items.len()
    );
    markhor_core::log("markhor-freeboard", "FREEBOARD_READY");
    app.draw();
    let mut pointer_down = false;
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
                    if e.window == app.win && (app.w != e.width as i32 || app.h != e.height as i32)
                    {
                        app.w = e.width as i32;
                        app.h = e.height as i32;
                        app.dirty = true;
                    }
                }
                Event::MotionNotify(e) => {
                    app.tracker.pointer = Some((e.event_x as i32, e.event_y as i32));
                    app.tracker
                        .apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                    if pointer_down {
                        app.motion(e.event_x as i32, e.event_y as i32);
                    } else if e.event_y < 48 {
                        app.dirty = true;
                    }
                }
                Event::ButtonPress(e) => {
                    let (px, py) = (e.event_x as i32, e.event_y as i32);
                    if e.detail == 4 || e.detail == 5 {
                        // Wheel zooms at the pointer over the canvas.
                        let (cx, cy, cw, ch) = app.canvas;
                        if px >= cx && px < cx + cw && py >= cy && py < cy + ch {
                            let factor = if e.detail == 4 { 1.12 } else { 1.0 / 1.12 };
                            app.camera
                                .zoom_at((px - cx) as f64, (py - cy) as f64, factor);
                            app.dirty = true;
                        }
                    } else {
                        pointer_down = true;
                        app.press(px, py, e.detail);
                    }
                }
                Event::ButtonRelease(e) => {
                    if e.detail <= 3 {
                        pointer_down = false;
                        app.release();
                    }
                }
                Event::KeyPress(e) => {
                    let ctrl = u16::from(e.state) & 0x4 != 0;
                    if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                        if app.title_focus {
                            let mut title = app.board().title.clone();
                            match key {
                                Key::Enter | Key::Escape => {
                                    app.title_focus = false;
                                    app.save();
                                }
                                _ => {
                                    markhor_appkit::edit_line(
                                        &mut title,
                                        &mut app.title_cursor,
                                        &key,
                                    );
                                    if title.trim().is_empty() {
                                        title = "Untitled".into();
                                    }
                                    app.board_mut().title = title;
                                    app.save();
                                }
                            }
                            app.dirty = true;
                        } else if app.editing.is_some() {
                            let index = app.editing.unwrap();
                            match key {
                                Key::Escape => {
                                    app.finish_editing();
                                    app.dirty = true;
                                }
                                Key::Enter => {
                                    if let Some(Item::Text { text, .. })
                                    | Some(Item::Sticky { text, .. }) =
                                        app.board_mut().items.get_mut(index)
                                    {
                                        text.push('\n');
                                    }
                                    app.dirty = true;
                                }
                                Key::Backspace => {
                                    if let Some(Item::Text { text, .. })
                                    | Some(Item::Sticky { text, .. }) =
                                        app.board_mut().items.get_mut(index)
                                    {
                                        text.pop();
                                    }
                                    app.dirty = true;
                                }
                                Key::Char(c) if !ctrl => {
                                    if let Some(Item::Text { text, .. })
                                    | Some(Item::Sticky { text, .. }) =
                                        app.board_mut().items.get_mut(index)
                                    {
                                        text.push(c);
                                    }
                                    app.dirty = true;
                                }
                                _ => {}
                            }
                        } else {
                            match key {
                                Key::Escape => {
                                    app.selected = None;
                                    app.dirty = true;
                                }
                                Key::Delete | Key::Backspace => {
                                    if let Some(sel) = app.selected.take() {
                                        app.checkpoint();
                                        if sel < app.board().items.len() {
                                            app.board_mut().items.remove(sel);
                                        }
                                        app.save();
                                        app.dirty = true;
                                    }
                                }
                                Key::Char('z') if ctrl => app.act("undo"),
                                Key::Char('y') if ctrl => app.act("redo"),
                                Key::Char('+') | Key::Char('=') => app.act("zoom:in"),
                                Key::Char('-') => app.act("zoom:out"),
                                Key::Char('0') => app.act("zoom:fit"),
                                Key::Char(c) => {
                                    let tool = match c {
                                        'v' => Some(Tool::Select),
                                        'h' => Some(Tool::Hand),
                                        'p' => Some(Tool::Pen),
                                        't' => Some(Tool::Text),
                                        's' => Some(Tool::Sticky),
                                        'e' => Some(Tool::Eraser),
                                        _ => None,
                                    };
                                    if let Some(tool) = tool {
                                        app.act(tool.action());
                                    }
                                }
                                _ => {}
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
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
}
