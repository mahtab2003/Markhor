// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-chess — Chess, the macOS Chess equivalent.
//!
//! Complete rules via engine.rs (legal moves, check / mate /
//! stalemate, castling, en passant, promotion picker), play
//! the computer (alpha-beta, Easy/Medium/Hard) or a friend on
//! the same screen, undo, flip board, captured pieces, SAN
//! move list, optional clock, save/load slot, FEN load, and
//! PGN export to ~/Documents. Pieces are own vector artwork.

mod engine;

use engine::{best_move, Board, Color, Difficulty, Kind, Move, Piece, Status};
use markhor_appkit::{Hits, Key};
use markhor_theme::{LiveTheme, Rgba};
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

#[derive(Clone, Copy, PartialEq)]
enum Opponent {
    Computer,
    Friend,
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    boards: Vec<Board>, // boards[i] = position after i plies
    sans: Vec<String>,
    selected: Option<usize>,
    promo_pending: Option<(usize, usize)>,
    flipped: bool, // Black at the bottom
    opponent: Opponent,
    difficulty: Difficulty,
    clock_mins: u32,  // 0 = off
    clocks: [f64; 2], // seconds left [white, black]
    flagged: Option<Color>,
    last_tick: std::time::Instant,
    ai_due: Option<std::time::Instant>,
    fen_text: String,
    fen_cursor: usize,
    fen_focus: bool,
    status: String,
    move_scroll: usize,
    dirty: bool,
}

impl App {
    fn board(&self) -> &Board {
        self.boards.last().unwrap()
    }

    fn human_color(&self) -> Color {
        if self.flipped {
            Color::Black
        } else {
            Color::White
        }
    }

    fn ai_turn(&self) -> bool {
        self.opponent == Opponent::Computer
            && self.board().turn != self.human_color()
            && !self.game_over()
    }

    fn game_over(&self) -> bool {
        self.flagged.is_some() || self.board().status().is_over()
    }

    fn new_game(&mut self) {
        self.boards = vec![Board::start()];
        self.sans.clear();
        self.selected = None;
        self.promo_pending = None;
        self.flagged = None;
        self.clocks = [self.clock_mins as f64 * 60.0; 2];
        self.move_scroll = 0;
        self.status = "New game. White to move.".into();
        self.sync_fen();
        self.maybe_ai();
        self.dirty = true;
    }

    fn sync_fen(&mut self) {
        if !self.fen_focus {
            self.fen_text = self.board().to_fen();
            self.fen_cursor = self.fen_text.len();
        }
    }

    fn maybe_ai(&mut self) {
        if self.ai_turn() {
            self.ai_due = Some(std::time::Instant::now() + std::time::Duration::from_millis(380));
        }
    }

    fn play(&mut self, mv: Move) {
        let san = self.board().san(mv);
        let next = self.board().applied(mv);
        self.sans.push(san);
        self.boards.push(next);
        self.selected = None;
        self.promo_pending = None;
        self.status = self.describe();
        self.sync_fen();
        self.maybe_ai();
        self.dirty = true;
    }

    fn describe(&self) -> String {
        if let Some(loser) = self.flagged {
            return format!("{} wins on time.", loser.other().name());
        }
        match self.board().status() {
            Status::Checkmate(winner) => format!("Checkmate — {} wins.", winner.name()),
            Status::Stalemate => "Stalemate — the game is drawn.".into(),
            Status::Draw(why) => format!("Drawn ({why})."),
            Status::Check => format!("{} to move — check!", self.board().turn.name()),
            Status::Ongoing => {
                if self.ai_turn() {
                    "Computer is thinking…".into()
                } else {
                    format!("{} to move.", self.board().turn.name())
                }
            }
        }
    }

    fn undo(&mut self) {
        // Against the computer, take back the pair so it is
        // the human's move again.
        let plies = if self.opponent == Opponent::Computer && self.boards.len() > 2 {
            2
        } else {
            1
        };
        for _ in 0..plies {
            if self.boards.len() > 1 {
                self.boards.pop();
                self.sans.pop();
            }
        }
        self.flagged = None;
        self.selected = None;
        self.promo_pending = None;
        self.ai_due = None;
        self.status = format!("Taken back. {}", self.describe());
        self.sync_fen();
        self.dirty = true;
    }

    fn save_slot(&mut self) {
        let path = markhor_core::data_dir().join("chess.json");
        let v = serde_json::json!({
            "fen": self.board().to_fen(),
            "sans": self.sans,
            "flipped": self.flipped,
            "opponent": if self.opponent == Opponent::Computer { "computer" } else { "friend" },
            "difficulty": self.difficulty.name(),
            "clock_mins": self.clock_mins,
            "clocks": self.clocks,
        });
        self.status = if markhor_appkit::save_json(&path, &v) {
            "Game saved.".into()
        } else {
            "Could not save the game.".into()
        };
        self.dirty = true;
    }

    fn load_slot(&mut self) {
        let path = markhor_core::data_dir().join("chess.json");
        let v = markhor_appkit::load_json(&path);
        let Some(fen) = v.get("fen").and_then(|f| f.as_str()) else {
            self.status = "No saved game yet — Save stores the current one.".into();
            self.dirty = true;
            return;
        };
        let Some(board) = Board::from_fen(fen) else {
            self.status = "The saved game is damaged (bad FEN).".into();
            self.dirty = true;
            return;
        };
        self.boards = vec![board];
        self.sans = v
            .get("sans")
            .and_then(|s| s.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        self.flipped = v.get("flipped").and_then(|f| f.as_bool()).unwrap_or(false);
        self.opponent = if v.get("opponent").and_then(|o| o.as_str()) == Some("friend") {
            Opponent::Friend
        } else {
            Opponent::Computer
        };
        self.difficulty = match v.get("difficulty").and_then(|d| d.as_str()) {
            Some("Easy") => Difficulty::Easy,
            Some("Hard") => Difficulty::Hard,
            _ => Difficulty::Medium,
        };
        self.clock_mins = v.get("clock_mins").and_then(|c| c.as_u64()).unwrap_or(0) as u32;
        if let Some(c) = v.get("clocks").and_then(|c| c.as_array()) {
            if c.len() == 2 {
                self.clocks = [c[0].as_f64().unwrap_or(0.0), c[1].as_f64().unwrap_or(0.0)];
            }
        }
        self.flagged = None;
        self.selected = None;
        self.status = format!("Saved game loaded. {}", self.describe());
        self.sync_fen();
        self.maybe_ai();
        self.dirty = true;
    }

    fn export_pgn(&mut self) {
        let (white, black) = match (self.opponent, self.human_color()) {
            (Opponent::Friend, _) => ("White", "Black"),
            (Opponent::Computer, Color::White) => ("You", "Computer"),
            (Opponent::Computer, Color::Black) => ("Computer", "You"),
        };
        let text = engine::pgn(&self.sans, self.board().status(), white, black);
        let dir = markhor_core::home_dir().join("Documents");
        let _ = std::fs::create_dir_all(&dir);
        let stamp = markhor_appkit::now_local();
        let name = format!(
            "Chess {}-{:02}-{:02} {:02}{:02}.pgn",
            stamp.date.y, stamp.date.m, stamp.date.d, stamp.h, stamp.mi
        );
        let path = dir.join(&name);
        self.status = match std::fs::write(&path, text) {
            Ok(()) => format!("PGN exported to Documents/{name}"),
            Err(e) => format!("PGN export failed: {e}"),
        };
        println!("CHESS_PGN {}", path.display());
        self.dirty = true;
    }

    fn load_fen(&mut self) {
        match Board::from_fen(self.fen_text.trim()) {
            Some(board) => {
                self.boards = vec![board];
                self.sans.clear();
                self.flagged = None;
                self.selected = None;
                self.clocks = [self.clock_mins as f64 * 60.0; 2];
                self.status = format!("Position loaded. {}", self.describe());
                self.fen_focus = false;
                self.sync_fen();
                self.maybe_ai();
            }
            None => {
                self.status = "That FEN could not be read — check the text and try again.".into();
            }
        }
        self.dirty = true;
    }

    fn square_click(&mut self, square: usize) {
        if self.game_over() || self.promo_pending.is_some() {
            return;
        }
        if self.opponent == Opponent::Computer && self.board().turn != self.human_color() {
            return;
        }
        let board = self.board().clone();
        if let Some(from) = self.selected {
            let targets: Vec<Move> = board
                .legal_moves_from(from)
                .into_iter()
                .filter(|m| m.to == square)
                .collect();
            if !targets.is_empty() {
                if targets.iter().any(|m| m.promo.is_some()) {
                    self.promo_pending = Some((from, square));
                    self.dirty = true;
                    return;
                }
                self.play(targets[0]);
                return;
            }
        }
        self.selected = match board.squares[square] {
            Some(p) if p.color == board.turn => Some(square),
            _ => None,
        };
        self.dirty = true;
    }

    fn act(&mut self, action: &str) {
        match action {
            "new" => self.new_game(),
            "undo" => self.undo(),
            "flip" => {
                self.flipped = !self.flipped;
                self.selected = None;
                self.status = format!(
                    "{} at the bottom. {}",
                    self.human_color().name(),
                    self.describe()
                );
                self.maybe_ai();
                self.dirty = true;
            }
            "save" => self.save_slot(),
            "load" => self.load_slot(),
            "export" => self.export_pgn(),
            "field:fen" => {
                self.fen_focus = true;
                self.dirty = true;
            }
            "fen:load" => self.load_fen(),
            "opp:computer" => {
                self.opponent = Opponent::Computer;
                self.maybe_ai();
                self.dirty = true;
            }
            "opp:friend" => {
                self.opponent = Opponent::Friend;
                self.ai_due = None;
                self.dirty = true;
            }
            "diff:0" => self.difficulty = Difficulty::Easy,
            "diff:1" => self.difficulty = Difficulty::Medium,
            "diff:2" => self.difficulty = Difficulty::Hard,
            "clock:0" | "clock:5" | "clock:10" => {
                self.clock_mins = action[6..].parse().unwrap_or(0);
                self.clocks = [self.clock_mins as f64 * 60.0; 2];
                self.flagged = None;
                self.dirty = true;
            }
            a if a.starts_with("sq:") => {
                if let Ok(s) = a[3..].parse::<usize>() {
                    self.square_click(s);
                }
            }
            a if a.starts_with("promo:") => {
                if let Some((from, to)) = self.promo_pending {
                    let kind = match &a[6..] {
                        "R" => Kind::Rook,
                        "B" => Kind::Bishop,
                        "N" => Kind::Knight,
                        _ => Kind::Queen,
                    };
                    self.play(Move {
                        from,
                        to,
                        promo: Some(kind),
                    });
                }
            }
            "promo:cancel" => {
                self.promo_pending = None;
                self.dirty = true;
            }
            _ => {}
        }
        if action.starts_with("diff:") {
            self.dirty = true;
        }
    }

    fn tick(&mut self) {
        let now = std::time::Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64();
        self.last_tick = now;
        if self.clock_mins > 0 && !self.sans.is_empty() && !self.game_over() {
            let idx = if self.board().turn == Color::White {
                0
            } else {
                1
            };
            let before = self.clocks[idx];
            self.clocks[idx] = (self.clocks[idx] - dt).max(0.0);
            if self.clocks[idx] <= 0.0 {
                self.flagged = Some(self.board().turn);
                self.status = self.describe();
            }
            // Redraw once a second (or on flag), not every frame.
            if before.ceil() != self.clocks[idx].ceil() || self.flagged.is_some() {
                self.dirty = true;
            }
        }
        if let Some(due) = self.ai_due {
            if now >= due {
                self.ai_due = None;
                if self.ai_turn() {
                    let seed = (self.sans.len() as u64 + 1).wrapping_mul(0x2545F4914F6CDD1D)
                        ^ (now.elapsed().as_nanos() as u64);
                    if let Some(mv) = best_move(self.board(), self.difficulty, seed) {
                        self.play(mv);
                    }
                }
            }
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
        markhor_appkit::heading_box(&ctx, pad, 14, 160, &m, &t, "Chess");

        // Toolbar: macOS-style icon glyphs (own vector art),
        // not labelled buttons. Hover names the action in the
        // status line via the tracker title below.
        let tools: [(&str, &str); 6] = [
            ("new", "New game"),
            ("undo", "Undo"),
            ("flip", "Flip board"),
            ("save", "Save game"),
            ("load", "Load saved game"),
            ("export", "Export PGN"),
        ];
        let icon_w = 34;
        let mut tx = w - pad - icon_w * tools.len() as i32;
        for (action, _label) in tools {
            let hovered = self
                .tracker
                .pointer
                .map(|(px, py)| px >= tx && px < tx + icon_w && (10..44).contains(&py))
                == Some(true);
            let disabled = action == "undo" && self.boards.len() <= 1;
            if hovered && !disabled {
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
            let ink = if disabled {
                t.colors.c(&t.colors.text_secondary).with_alpha(0.4)
            } else {
                t.colors.c(&t.colors.text)
            };
            draw_tool_icon(&ctx, action, tx as f64 + icon_w as f64 / 2.0, 27.0, ink);
            if disabled {
                self.hits.push_disabled(tx, 10, icon_w, 34, action);
            } else {
                self.hits.push(tx, 10, icon_w, 34, action);
            }
            tx += icon_w;
        }

        // Board geometry: square, sidebar reserved on the right.
        let sidebar_w = 272;
        let top = 56;
        let avail_h = h - top - 40;
        let avail_w = w - pad * 2 - sidebar_w - m.spacing_lg;
        let side = avail_h.min(avail_w).max(240);
        let bx = pad;
        let by = top + (avail_h - side).max(0) / 2;
        self.draw_board(&ctx, bx, by, side, &m, &t);
        self.draw_sidebar(
            &ctx,
            bx + side + m.spacing_lg,
            top,
            sidebar_w,
            h - top - 40,
            &m,
            &t,
        );

        if self.promo_pending.is_some() {
            self.draw_promo_picker(&ctx, bx, by, side, &m, &t);
        }

        markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        let hover_label = self
            .tracker
            .pointer
            .and_then(|(px, py)| self.hits.at(px, py))
            .and_then(|a| tools.iter().find(|(act, _)| *act == a).map(|(_, l)| *l));
        let status = match hover_label {
            Some(label) => label.to_string(),
            None => self.status.clone(),
        };
        markhor_appkit::draw_status_line(
            &ctx,
            pad as f64,
            (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64,
            (w - pad * 2) as f64,
            &status,
            &m,
            &t,
        );
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }

    fn draw_board(
        &mut self,
        ctx: &cairo::Context,
        bx: i32,
        by: i32,
        side: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        let cell = side as f64 / 8.0;
        let light = Rgba::rgb("#f0d9b5");
        let dark = Rgba::rgb("#b58863");
        let board = self.board().clone();
        let last_move = if self.boards.len() > 1 {
            // Recover from/to by diffing occupancy is fragile;
            // store via sans is worse. The UI keeps it simple:
            // highlight is derived in play() — see field note.
            self.last_from_to()
        } else {
            None
        };
        // Frame.
        markhor_render::fill_rounded(
            ctx,
            bx as f64 - 6.0,
            by as f64 - 6.0,
            side as f64 + 12.0,
            side as f64 + 12.0,
            m.card_radius,
            Rgba::rgb("#6b4a2f"),
        );
        let legal_targets: Vec<usize> = self
            .selected
            .map(|from| {
                board
                    .legal_moves_from(from)
                    .iter()
                    .map(|mv| mv.to)
                    .collect()
            })
            .unwrap_or_default();
        let checked_king = if board.in_check(board.turn) {
            board.squares.iter().position(|p| {
                *p == Some(Piece {
                    color: board.turn,
                    kind: Kind::King,
                })
            })
        } else {
            None
        };
        for rank in 0..8 {
            for file in 0..8 {
                let square = (rank * 8 + file) as usize;
                let (df, dr) = display_pos(file, rank, self.flipped);
                let x = bx as f64 + df as f64 * cell;
                let y = by as f64 + dr as f64 * cell;
                let base = if (file + rank) % 2 == 1 { light } else { dark };
                markhor_render::set(ctx, base);
                ctx.rectangle(x, y, cell, cell);
                let _ = ctx.fill();
                if let Some((lf, lt)) = last_move {
                    if square == lf || square == lt {
                        markhor_render::set(ctx, Rgba::rgb("#f7ec59").with_alpha(0.45));
                        ctx.rectangle(x, y, cell, cell);
                        let _ = ctx.fill();
                    }
                }
                if Some(square) == checked_king {
                    markhor_render::set(ctx, Rgba::rgb("#e03131").with_alpha(0.55));
                    ctx.rectangle(x, y, cell, cell);
                    let _ = ctx.fill();
                }
                if Some(square) == self.selected {
                    let (fill, _) = t.colors.accent_pair();
                    markhor_render::set(ctx, fill.with_alpha(0.45));
                    ctx.rectangle(x, y, cell, cell);
                    let _ = ctx.fill();
                }
                // Coordinates on the edge squares.
                let coord_ink = if (file + rank) % 2 == 1 { dark } else { light };
                if dr == 7 {
                    markhor_render::draw_text_box(
                        ctx,
                        x + cell - 13.0,
                        y + cell - 15.0,
                        12.0,
                        &m.font_family,
                        m.caption_font_size.max(9.0),
                        markhor_render::Weight::Bold,
                        coord_ink,
                        &((b'a' + file as u8) as char).to_string(),
                        false,
                    );
                }
                if df == 0 {
                    markhor_render::draw_text_box(
                        ctx,
                        x + 3.0,
                        y + 2.0,
                        12.0,
                        &m.font_family,
                        m.caption_font_size.max(9.0),
                        markhor_render::Weight::Bold,
                        coord_ink,
                        &(rank + 1).to_string(),
                        false,
                    );
                }
                if legal_targets.contains(&square) {
                    if board.squares[square].is_some() {
                        // Capture ring.
                        ctx.new_path();
                        markhor_render::set(ctx, Rgba(0.1, 0.1, 0.1, 0.35));
                        ctx.set_line_width(cell * 0.07);
                        ctx.arc(x + cell / 2.0, y + cell / 2.0, cell * 0.44, 0.0, 6.2832);
                        let _ = ctx.stroke();
                    } else {
                        ctx.new_path();
                        markhor_render::set(ctx, Rgba(0.1, 0.1, 0.1, 0.28));
                        ctx.arc(x + cell / 2.0, y + cell / 2.0, cell * 0.14, 0.0, 6.2832);
                        let _ = ctx.fill();
                    }
                }
                if let Some(piece) = board.squares[square] {
                    draw_piece(ctx, piece, x, y, cell);
                }
                self.hits.push(
                    x as i32,
                    y as i32,
                    cell as i32,
                    cell as i32,
                    &format!("sq:{square}"),
                );
            }
        }
    }

    fn last_from_to(&self) -> Option<(usize, usize)> {
        // The move that produced the current board: the
        // square that gained a piece of the mover's colour
        // plus the vacated square. Castling also moves a
        // rook; the king pair is picked by preferring King.
        if self.boards.len() < 2 {
            return None;
        }
        let prev = &self.boards[self.boards.len() - 2];
        let cur = self.board();
        let mover = prev.turn;
        let mut from = None;
        let mut to = None;
        for i in 0..64 {
            if prev.squares[i] != cur.squares[i] {
                match (prev.squares[i], cur.squares[i]) {
                    (Some(p), _) if p.color == mover => {
                        if p.kind == Kind::King || from.is_none() {
                            from = Some(i);
                        }
                    }
                    _ => {}
                }
                if let Some(p) = cur.squares[i] {
                    if p.color == mover && (p.kind == Kind::King || to.is_none()) {
                        // Only count squares the piece arrived on:
                        // previously empty or enemy-held.
                        if !matches!(prev.squares[i], Some(q) if q.color == mover) {
                            to = Some(i);
                        }
                    }
                }
            }
        }
        match (from, to) {
            (Some(f), Some(t)) => Some((f, t)),
            _ => None,
        }
    }

    fn draw_sidebar(
        &mut self,
        ctx: &cairo::Context,
        x: i32,
        top: i32,
        width: i32,
        height: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        let board = self.board().clone();
        let mut y = top;
        // Players: top = far side, bottom = near side (like macOS Chess).
        let far = self.human_color().other();
        let near = self.human_color();
        for (color, is_far) in [(far, true), (near, false)] {
            let name = player_name(self.opponent, self.human_color(), color);
            let active = board.turn == color && !self.game_over();
            if active {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(
                    ctx,
                    x as f64,
                    y as f64,
                    width as f64,
                    52.0,
                    m.card_radius,
                    fill.with_alpha(0.16),
                );
            }
            // King disc in the player's colour.
            draw_piece(
                ctx,
                Piece {
                    color,
                    kind: Kind::King,
                },
                x as f64 + 2.0,
                y as f64 + 4.0,
                34.0,
            );
            markhor_render::draw_text_box_vcenter(
                ctx,
                x as f64 + 40.0,
                y as f64,
                (width - 130) as f64,
                26.0,
                &m.font_family,
                m.font_size,
                markhor_render::Weight::Bold,
                t.colors.c(&t.colors.text),
                &name,
                false,
            );
            if self.clock_mins > 0 {
                let secs = self.clocks[if color == Color::White { 0 } else { 1 }];
                let label = format!("{}:{:02}", (secs / 60.0) as i32, (secs % 60.0) as i32);
                let ink = if secs < 30.0 {
                    markhor_appkit::error_ink(t)
                } else {
                    t.colors.c(&t.colors.text)
                };
                markhor_render::draw_text_box_vcenter(
                    ctx,
                    x as f64 + width as f64 - 64.0,
                    y as f64,
                    58.0,
                    26.0,
                    &m.font_family,
                    m.heading_font_size,
                    markhor_render::Weight::Bold,
                    ink,
                    &label,
                    true,
                );
            }
            // Captured pieces this player has taken + material edge.
            let taken = board.captured(color.other());
            let mut cx = x as f64 + 40.0;
            for kind in taken.iter().take(12) {
                draw_piece(
                    ctx,
                    Piece {
                        color: color.other(),
                        kind: *kind,
                    },
                    cx,
                    y as f64 + 26.0,
                    20.0,
                );
                cx += 15.0;
            }
            let balance = board.material_balance();
            let edge = if color == Color::White {
                balance
            } else {
                -balance
            };
            if edge > 0 {
                markhor_render::draw_text_box_vcenter(
                    ctx,
                    cx + 4.0,
                    y as f64 + 26.0,
                    40.0,
                    20.0,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Bold,
                    t.colors.c(&t.colors.text_secondary),
                    &format!("+{edge}"),
                    false,
                );
            }
            y += 58;
            if is_far {
                y += 2;
            }
        }

        // Controls: opponent / difficulty / clock segmented rows.
        let seg = |app: &mut App,
                   ctx: &cairo::Context,
                   y: i32,
                   label: &str,
                   labels: &[&str],
                   selected: usize,
                   actions: &[&str]| {
            markhor_render::draw_text_box_vcenter(
                ctx,
                x as f64,
                y as f64,
                74.0,
                28.0,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                label,
                false,
            );
            let avail = width - 78;
            let each = avail / labels.len() as i32;
            let widths: Vec<i32> = labels.iter().map(|_| each).collect();
            let rects = markhor_appkit::draw_segmented(
                ctx,
                x + 78,
                y,
                28,
                &widths,
                labels,
                selected,
                m.small_font_size,
                None,
                m,
                t,
            );
            for (rect, action) in rects.iter().zip(actions.iter()) {
                app.hits.push(rect.0, rect.1, rect.2, rect.3, action);
            }
        };
        seg(
            self,
            ctx,
            y,
            "Opponent",
            &["Computer", "Friend"],
            if self.opponent == Opponent::Computer {
                0
            } else {
                1
            },
            &["opp:computer", "opp:friend"],
        );
        y += 36;
        seg(
            self,
            ctx,
            y,
            "Difficulty",
            &["Easy", "Medium", "Hard"],
            match self.difficulty {
                Difficulty::Easy => 0,
                Difficulty::Medium => 1,
                Difficulty::Hard => 2,
            },
            &["diff:0", "diff:1", "diff:2"],
        );
        y += 36;
        seg(
            self,
            ctx,
            y,
            "Clock",
            &["Off", "5 min", "10 min"],
            match self.clock_mins {
                5 => 1,
                10 => 2,
                _ => 0,
            },
            &["clock:0", "clock:5", "clock:10"],
        );
        y += 44;

        // Move list (SAN pairs), newest kept in view.
        markhor_appkit::draw_section_header(ctx, x as f64, y as f64, width as f64, "Moves", m, t);
        y += 24;
        let fen_block_h = 74;
        let list_h = (top + height - fen_block_h - y).max(40);
        markhor_render::fill_rounded(
            ctx,
            x as f64,
            y as f64,
            width as f64,
            list_h as f64,
            m.card_radius,
            t.colors.c(&t.colors.surface),
        );
        let pairs = (self.sans.len() + 1) / 2;
        let row_h = 22;
        let visible = ((list_h - 8) / row_h).max(1) as usize;
        let start = pairs.saturating_sub(visible);
        if pairs == 0 {
            markhor_render::draw_text_box_vcenter(
                ctx,
                x as f64 + 12.0,
                y as f64 + 4.0,
                (width - 24) as f64,
                row_h as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "No moves yet — White begins.",
                false,
            );
        }
        for row in 0..visible {
            let pair = start + row;
            if pair >= pairs {
                break;
            }
            let ry = y + 4 + row as i32 * row_h;
            if pair == pairs - 1 {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(
                    ctx,
                    x as f64 + 4.0,
                    ry as f64,
                    (width - 8) as f64,
                    row_h as f64,
                    m.selection_radius,
                    fill.with_alpha(0.18),
                );
            }
            markhor_render::draw_text_box_vcenter(
                ctx,
                x as f64 + 10.0,
                ry as f64,
                34.0,
                row_h as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                &format!("{}.", pair + 1),
                false,
            );
            for col in 0..2 {
                if let Some(san) = self.sans.get(pair * 2 + col) {
                    markhor_render::draw_text_box_vcenter(
                        ctx,
                        x as f64 + 46.0 + col as f64 * 104.0,
                        ry as f64,
                        100.0,
                        row_h as f64,
                        &m.font_family,
                        m.font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.text),
                        san,
                        false,
                    );
                }
            }
        }
        y += list_h + 10;

        // FEN load row.
        markhor_appkit::draw_section_header(
            ctx,
            x as f64,
            y as f64,
            width as f64,
            "Position (FEN)",
            m,
            t,
        );
        y += 24;
        let load_w = 64;
        markhor_appkit::text_field_state(
            ctx,
            &mut self.hits,
            x,
            y,
            width - load_w - 8,
            &self.fen_text,
            self.fen_cursor,
            self.fen_focus,
            "Paste a FEN…",
            "field:fen",
            markhor_appkit::ControlState::default(),
            &m,
            &t,
        );
        markhor_appkit::button_state(
            ctx,
            &mut self.hits,
            x + width - load_w,
            y,
            load_w,
            "Load",
            false,
            "fen:load",
            markhor_appkit::ControlState::default(),
            &m,
            &t,
        );
    }

    fn draw_promo_picker(
        &mut self,
        ctx: &cairo::Context,
        bx: i32,
        by: i32,
        side: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        // Translucent scrim + centred card with the four pieces.
        markhor_render::set(ctx, Rgba(0.0, 0.0, 0.0, 0.35));
        ctx.rectangle(bx as f64, by as f64, side as f64, side as f64);
        let _ = ctx.fill();
        let card_w = 320;
        let card_h = 132;
        let cx = bx + (side - card_w) / 2;
        let cy = by + (side - card_h) / 2;
        markhor_appkit::draw_popup_card(
            ctx,
            cx as f64,
            cy as f64,
            card_w as f64,
            card_h as f64,
            m.menu_radius,
            markhor_appkit::popup_surface_alpha(true),
            t,
        );
        markhor_render::draw_text_box(
            ctx,
            cx as f64,
            cy as f64 + 14.0,
            card_w as f64,
            &m.font_family,
            m.font_size,
            markhor_render::Weight::Bold,
            t.colors.c(&t.colors.text),
            "Promote to",
            true,
        );
        // Scrim first: hits.at prefers later registrations,
        // so the piece choices below win over cancel.
        self.hits.push(bx, by, side, side, "promo:cancel");
        let color = self.board().turn;
        for (i, kind) in [Kind::Queen, Kind::Rook, Kind::Bishop, Kind::Knight]
            .iter()
            .enumerate()
        {
            let px = cx + 24 + i as i32 * 72;
            let py = cy + 44;
            markhor_render::fill_rounded(
                ctx,
                px as f64,
                py as f64,
                64.0,
                64.0,
                m.card_radius,
                t.colors.c(&t.colors.surface),
            );
            draw_piece(
                ctx,
                Piece { color, kind: *kind },
                px as f64 + 4.0,
                py as f64 + 4.0,
                56.0,
            );
            self.hits
                .push(px, py, 64, 64, &format!("promo:{}", kind.letter()));
        }
    }
}

fn player_name(opponent: Opponent, human: Color, color: Color) -> String {
    match opponent {
        Opponent::Friend => color.name().to_string(),
        Opponent::Computer => {
            if color == human {
                format!("You ({})", color.name())
            } else {
                format!("Computer ({})", color.name())
            }
        }
    }
}

/// Board file/rank -> display column/row (row 0 at top).
fn display_pos(file: i32, rank: i32, flipped: bool) -> (i32, i32) {
    if flipped {
        (7 - file, rank)
    } else {
        (file, 7 - rank)
    }
}

/// Own vector piece silhouettes (no font glyph dependency).
/// Drawn in a unit box scaled to `cell`, filled in the piece
/// colour with a contrasting outline and detail strokes.
fn draw_piece(ctx: &cairo::Context, piece: Piece, x: f64, y: f64, cell: f64) {
    let (fill, ink) = match piece.color {
        Color::White => (Rgba::rgb("#fafafa"), Rgba::rgb("#2b2b2b")),
        Color::Black => (Rgba::rgb("#2b2b2b"), Rgba::rgb("#f2f2f2")),
    };
    let s = cell / 100.0;
    let px = |u: f64| x + u * s;
    let py = |v: f64| y + v * s;
    ctx.save().unwrap();
    ctx.new_path();
    ctx.set_line_join(cairo::LineJoin::Round);
    ctx.set_line_cap(cairo::LineCap::Round);
    let base = |ctx: &cairo::Context| {
        // Shared plinth every piece stands on.
        ctx.move_to(px(24.0), py(88.0));
        ctx.line_to(px(76.0), py(88.0));
        ctx.line_to(px(70.0), py(78.0));
        ctx.line_to(px(30.0), py(78.0));
        ctx.close_path();
    };
    match piece.kind {
        Kind::Pawn => {
            ctx.arc(px(50.0), py(34.0), 13.0 * s, 0.0, 6.2832);
            ctx.move_to(px(38.0), py(78.0));
            ctx.curve_to(px(40.0), py(58.0), px(42.0), py(50.0), px(50.0), py(46.0));
            ctx.curve_to(px(58.0), py(50.0), px(60.0), py(58.0), px(62.0), py(78.0));
            ctx.close_path();
            base(ctx);
        }
        Kind::Rook => {
            ctx.move_to(px(30.0), py(78.0));
            ctx.line_to(px(34.0), py(42.0));
            ctx.line_to(px(28.0), py(42.0));
            ctx.line_to(px(28.0), py(24.0));
            ctx.line_to(px(40.0), py(24.0));
            ctx.line_to(px(40.0), py(34.0));
            ctx.line_to(px(60.0), py(34.0));
            ctx.line_to(px(60.0), py(24.0));
            ctx.line_to(px(72.0), py(24.0));
            ctx.line_to(px(72.0), py(42.0));
            ctx.line_to(px(66.0), py(42.0));
            ctx.line_to(px(70.0), py(78.0));
            ctx.close_path();
            base(ctx);
        }
        Kind::Knight => {
            ctx.move_to(px(32.0), py(78.0));
            ctx.line_to(px(34.0), py(58.0));
            ctx.curve_to(px(28.0), py(46.0), px(30.0), py(38.0), px(38.0), py(34.0));
            ctx.line_to(px(30.0), py(24.0));
            ctx.line_to(px(44.0), py(26.0));
            ctx.line_to(px(48.0), py(16.0));
            ctx.line_to(px(56.0), py(24.0));
            ctx.curve_to(px(68.0), py(30.0), px(72.0), py(44.0), px(70.0), py(78.0));
            ctx.close_path();
            base(ctx);
        }
        Kind::Bishop => {
            ctx.move_to(px(50.0), py(14.0));
            ctx.curve_to(px(66.0), py(30.0), px(70.0), py(44.0), px(64.0), py(58.0));
            ctx.line_to(px(70.0), py(78.0));
            ctx.line_to(px(30.0), py(78.0));
            ctx.line_to(px(36.0), py(58.0));
            ctx.curve_to(px(30.0), py(44.0), px(34.0), py(30.0), px(50.0), py(14.0));
            ctx.close_path();
            base(ctx);
        }
        Kind::Queen => {
            ctx.move_to(px(26.0), py(78.0));
            ctx.line_to(px(22.0), py(34.0));
            ctx.line_to(px(38.0), py(50.0));
            ctx.line_to(px(50.0), py(28.0));
            ctx.line_to(px(62.0), py(50.0));
            ctx.line_to(px(78.0), py(34.0));
            ctx.line_to(px(74.0), py(78.0));
            ctx.close_path();
            for cx in [22.0, 50.0, 78.0] {
                let cy = if cx == 50.0 { 22.0 } else { 28.0 };
                ctx.new_sub_path();
                ctx.arc(px(cx), py(cy), 6.0 * s, 0.0, 6.2832);
            }
            base(ctx);
        }
        Kind::King => {
            ctx.move_to(px(28.0), py(78.0));
            ctx.curve_to(px(24.0), py(52.0), px(30.0), py(38.0), px(42.0), py(34.0));
            ctx.line_to(px(42.0), py(78.0));
            ctx.close_path();
            ctx.move_to(px(72.0), py(78.0));
            ctx.curve_to(px(76.0), py(52.0), px(70.0), py(38.0), px(58.0), py(34.0));
            ctx.line_to(px(58.0), py(78.0));
            ctx.close_path();
            // Cross finial.
            ctx.rectangle(px(46.0), py(12.0), 8.0 * s, 22.0 * s);
            ctx.rectangle(px(40.0), py(18.0), 20.0 * s, 7.0 * s);
            base(ctx);
        }
    }
    markhor_render::set(ctx, fill);
    let _ = ctx.fill_preserve();
    markhor_render::set(ctx, ink);
    ctx.set_line_width((cell * 0.028).max(1.0));
    let _ = ctx.stroke();
    // Detail strokes in the outline ink.
    markhor_render::set(ctx, ink);
    ctx.set_line_width((cell * 0.022).max(0.8));
    match piece.kind {
        Kind::Pawn => {
            ctx.move_to(px(36.0), py(64.0));
            ctx.line_to(px(64.0), py(64.0));
            let _ = ctx.stroke();
        }
        Kind::Knight => {
            ctx.arc(px(48.0), py(36.0), 2.6 * s, 0.0, 6.2832);
            let _ = ctx.fill();
            ctx.move_to(px(36.0), py(48.0));
            ctx.curve_to(px(44.0), py(56.0), px(52.0), py(60.0), px(62.0), py(62.0));
            let _ = ctx.stroke();
        }
        Kind::Bishop => {
            ctx.move_to(px(42.0), py(34.0));
            ctx.line_to(px(58.0), py(50.0));
            let _ = ctx.stroke();
            ctx.arc(px(50.0), py(14.0), 3.4 * s, 0.0, 6.2832);
            let _ = ctx.fill();
        }
        Kind::Queen => {
            ctx.move_to(px(34.0), py(66.0));
            ctx.line_to(px(66.0), py(66.0));
            let _ = ctx.stroke();
        }
        Kind::King => {
            ctx.move_to(px(34.0), py(66.0));
            ctx.line_to(px(66.0), py(66.0));
            let _ = ctx.stroke();
        }
        Kind::Rook => {
            ctx.move_to(px(34.0), py(54.0));
            ctx.line_to(px(66.0), py(54.0));
            let _ = ctx.stroke();
        }
    }
    ctx.restore().unwrap();
}

/// Toolbar glyphs, SF-Symbols-style line icons drawn by hand.
fn draw_tool_icon(ctx: &cairo::Context, action: &str, cx: f64, cy: f64, ink: Rgba) {
    ctx.new_path();
    markhor_render::set(ctx, ink);
    ctx.set_line_width(1.8);
    ctx.set_line_cap(cairo::LineCap::Round);
    ctx.set_line_join(cairo::LineJoin::Round);
    match action {
        "new" => {
            // Plus in a rounded square.
            markhor_render::stroke_rounded(ctx, cx - 9.0, cy - 9.0, 18.0, 18.0, 5.0, ink, 1.8);
            ctx.move_to(cx, cy - 5.0);
            ctx.line_to(cx, cy + 5.0);
            ctx.move_to(cx - 5.0, cy);
            ctx.line_to(cx + 5.0, cy);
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
        "flip" => {
            // Up/down arrows.
            ctx.move_to(cx - 5.0, cy + 8.0);
            ctx.line_to(cx - 5.0, cy - 8.0);
            ctx.move_to(cx - 9.0, cy - 4.0);
            ctx.line_to(cx - 5.0, cy - 8.5);
            ctx.line_to(cx - 1.0, cy - 4.0);
            ctx.move_to(cx + 5.0, cy - 8.0);
            ctx.line_to(cx + 5.0, cy + 8.0);
            ctx.move_to(cx + 1.0, cy + 4.0);
            ctx.line_to(cx + 5.0, cy + 8.5);
            ctx.line_to(cx + 9.0, cy + 4.0);
            let _ = ctx.stroke();
        }
        "save" => {
            // Tray with down arrow.
            ctx.move_to(cx, cy - 9.0);
            ctx.line_to(cx, cy + 2.0);
            ctx.move_to(cx - 4.5, cy - 2.5);
            ctx.line_to(cx, cy + 2.5);
            ctx.line_to(cx + 4.5, cy - 2.5);
            let _ = ctx.stroke();
            ctx.move_to(cx - 9.0, cy + 3.0);
            ctx.line_to(cx - 9.0, cy + 8.0);
            ctx.line_to(cx + 9.0, cy + 8.0);
            ctx.line_to(cx + 9.0, cy + 3.0);
            let _ = ctx.stroke();
        }
        "load" => {
            ctx.move_to(cx, cy + 3.0);
            ctx.line_to(cx, cy - 8.0);
            ctx.move_to(cx - 4.5, cy - 3.5);
            ctx.line_to(cx, cy - 8.5);
            ctx.line_to(cx + 4.5, cy - 3.5);
            let _ = ctx.stroke();
            ctx.move_to(cx - 9.0, cy + 3.0);
            ctx.line_to(cx - 9.0, cy + 8.0);
            ctx.line_to(cx + 9.0, cy + 8.0);
            ctx.line_to(cx + 9.0, cy + 3.0);
            let _ = ctx.stroke();
        }
        "export" => {
            // Share: box with up arrow escaping.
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-chess [--seed]");
        return;
    }
    let seed = args.iter().any(|a| a == "--seed") || std::env::var("MARKHOR_CHESS_SEED").is_ok();
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-chess",
        "Chess",
        "MARKHOR_CHESS_GEOMETRY",
        (150, 60, 1020, 700),
        markhor_appkit::WindowSize {
            min: (860, 600),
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
        boards: vec![Board::start()],
        sans: Vec::new(),
        selected: None,
        promo_pending: None,
        flipped: false,
        opponent: Opponent::Computer,
        difficulty: Difficulty::Medium,
        clock_mins: 0,
        clocks: [0.0, 0.0],
        flagged: None,
        last_tick: std::time::Instant::now(),
        ai_due: None,
        fen_text: String::new(),
        fen_cursor: 0,
        fen_focus: false,
        status: "White to move. Click a piece, then its square.".into(),
        move_scroll: 0,
        dirty: true,
    };
    app.sync_fen();
    if seed {
        // Ruy Lopez position with a selected bishop showing
        // legal-move dots — the screenshot seed.
        for uci in [
            "e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "a7a6", "b5a4", "g8f6",
        ] {
            let bytes = uci.as_bytes();
            let mv = Move {
                from: engine::sq((bytes[0] - b'a') as i32, (bytes[1] - b'1') as i32).unwrap(),
                to: engine::sq((bytes[2] - b'a') as i32, (bytes[3] - b'1') as i32).unwrap(),
                promo: None,
            };
            let san = app.board().san(mv);
            let next = app.board().applied(mv);
            app.sans.push(san);
            app.boards.push(next);
        }
        app.selected = engine::sq(2, 0); // c1 bishop
        app.clock_mins = 10;
        app.clocks = [563.0, 581.0];
        app.status = app.describe();
        app.sync_fen();
    }
    let menubar: markhor_appkit::appmenu::Menus = vec![
        (
            "Game".into(),
            vec![
                ("New Game".into(), "new".into()),
                ("Undo Move".into(), "undo".into()),
                ("Flip Board".into(), "flip".into()),
                ("Save Game".into(), "save".into()),
                ("Load Saved Game".into(), "load".into()),
                ("Export PGN…".into(), "export".into()),
            ],
        ),
        (
            "Opponent".into(),
            vec![
                ("Play the Computer".into(), "opp:computer".into()),
                ("Play a Friend".into(), "opp:friend".into()),
                ("Easy".into(), "diff:0".into()),
                ("Medium".into(), "diff:1".into()),
                ("Hard".into(), "diff:2".into()),
            ],
        ),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("CHESS_READY moves={}", app.sans.len());
    markhor_core::log("markhor-chess", "CHESS_READY");
    app.draw();
    loop {
        if app.theme.poll() {
            app.dirty = true;
        }
        app.tick();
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
                    if e.event_y < 48 {
                        app.dirty = true; // toolbar hover wash
                    }
                }
                Event::ButtonPress(e) => {
                    if e.detail == 1 {
                        if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                            if !action.starts_with("sq:") {
                                app.fen_focus = action == "field:fen";
                            }
                            app.act(&action);
                        } else {
                            app.selected = None;
                            app.fen_focus = false;
                            app.dirty = true;
                        }
                    }
                }
                Event::KeyPress(e) => {
                    if let Some(fk) = app
                        .tracker
                        .focus_key(&app.hits, e.detail, u16::from(e.state))
                    {
                        match fk {
                            markhor_appkit::FocusKey::Moved(a, kind) => {
                                app.fen_focus = kind == markhor_appkit::HitKind::TextField;
                                println!("CHESS_FOCUS {}", a);
                            }
                            markhor_appkit::FocusKey::Activate(a) => app.act(&a),
                        }
                        app.dirty = true;
                    } else if let Some(key) =
                        markhor_appkit::decode_key(e.detail, u16::from(e.state))
                    {
                        match key {
                            Key::Escape => {
                                app.promo_pending = None;
                                app.selected = None;
                                app.fen_focus = false;
                                app.dirty = true;
                            }
                            Key::Enter if app.fen_focus => app.load_fen(),
                            _ if app.fen_focus => {
                                markhor_appkit::edit_line(
                                    &mut app.fen_text,
                                    &mut app.fen_cursor,
                                    &key,
                                );
                                app.dirty = true;
                            }
                            Key::Char('u') => app.undo(),
                            Key::Char('f') => app.act("flip"),
                            Key::Char('n') => app.new_game(),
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
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}
