// SPDX-License-Identifier: GPL-3.0-or-later
//! Chess engine: complete FIDE move rules (legal moves,
//! check / checkmate / stalemate, castling, en passant,
//! promotion, fifty-move and insufficient-material draws),
//! FEN in/out, SAN + PGN, and a negamax alpha-beta AI
//! (depth 1/2/3 by difficulty) with material + piece-square
//! evaluation. Pure logic, unit-tested; the UI lives in main.rs.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Color {
    White,
    Black,
}

impl Color {
    pub fn other(self) -> Color {
        match self {
            Color::White => Color::Black,
            Color::Black => Color::White,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Color::White => "White",
            Color::Black => "Black",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Pawn,
    Knight,
    Bishop,
    Rook,
    Queen,
    King,
}

impl Kind {
    pub fn letter(self) -> char {
        match self {
            Kind::Pawn => 'P',
            Kind::Knight => 'N',
            Kind::Bishop => 'B',
            Kind::Rook => 'R',
            Kind::Queen => 'Q',
            Kind::King => 'K',
        }
    }
    pub fn value(self) -> i32 {
        match self {
            Kind::Pawn => 100,
            Kind::Knight => 320,
            Kind::Bishop => 330,
            Kind::Rook => 500,
            Kind::Queen => 900,
            Kind::King => 20000,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Piece {
    pub color: Color,
    pub kind: Kind,
}

/// Square index: rank * 8 + file, rank 0 = rank 1 (White home).
pub fn sq(file: i32, rank: i32) -> Option<usize> {
    if (0..8).contains(&file) && (0..8).contains(&rank) {
        Some((rank * 8 + file) as usize)
    } else {
        None
    }
}
pub fn file_of(s: usize) -> i32 {
    (s % 8) as i32
}
pub fn rank_of(s: usize) -> i32 {
    (s / 8) as i32
}
pub fn square_name(s: usize) -> String {
    format!("{}{}", (b'a' + file_of(s) as u8) as char, rank_of(s) + 1)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Move {
    pub from: usize,
    pub to: usize,
    pub promo: Option<Kind>,
}

pub const CASTLE_WK: u8 = 1;
pub const CASTLE_WQ: u8 = 2;
pub const CASTLE_BK: u8 = 4;
pub const CASTLE_BQ: u8 = 8;

#[derive(Clone, PartialEq, Debug)]
pub struct Board {
    pub squares: [Option<Piece>; 64],
    pub turn: Color,
    pub castling: u8,
    pub ep: Option<usize>, // square behind a pawn that just double-pushed
    pub halfmove: u32,
    pub fullmove: u32,
}

impl Default for Board {
    fn default() -> Self {
        Board::start()
    }
}

impl Board {
    pub fn empty() -> Board {
        Board {
            squares: [None; 64],
            turn: Color::White,
            castling: 0,
            ep: None,
            halfmove: 0,
            fullmove: 1,
        }
    }

    pub fn start() -> Board {
        Board::from_fen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1")
            .expect("start FEN")
    }

    pub fn from_fen(fen: &str) -> Option<Board> {
        let mut parts = fen.split_whitespace();
        let rows = parts.next()?;
        let mut b = Board::empty();
        let row_strs: Vec<&str> = rows.split('/').collect();
        if row_strs.len() != 8 {
            return None;
        }
        for (i, row) in row_strs.iter().enumerate() {
            let rank = 7 - i as i32;
            let mut file = 0i32;
            for ch in row.chars() {
                if let Some(d) = ch.to_digit(10) {
                    file += d as i32;
                    continue;
                }
                let kind = match ch.to_ascii_uppercase() {
                    'P' => Kind::Pawn,
                    'N' => Kind::Knight,
                    'B' => Kind::Bishop,
                    'R' => Kind::Rook,
                    'Q' => Kind::Queen,
                    'K' => Kind::King,
                    _ => return None,
                };
                let color = if ch.is_ascii_uppercase() {
                    Color::White
                } else {
                    Color::Black
                };
                b.squares[sq(file, rank)?] = Some(Piece { color, kind });
                file += 1;
            }
            if file != 8 {
                return None;
            }
        }
        b.turn = match parts.next() {
            Some("w") | None => Color::White,
            Some("b") => Color::Black,
            _ => return None,
        };
        b.castling = 0;
        if let Some(c) = parts.next() {
            for ch in c.chars() {
                b.castling |= match ch {
                    'K' => CASTLE_WK,
                    'Q' => CASTLE_WQ,
                    'k' => CASTLE_BK,
                    'q' => CASTLE_BQ,
                    '-' => 0,
                    _ => return None,
                };
            }
        }
        b.ep = match parts.next() {
            None | Some("-") => None,
            Some(s) => {
                let bytes = s.as_bytes();
                if bytes.len() != 2 {
                    return None;
                }
                sq((bytes[0] - b'a') as i32, (bytes[1] - b'1') as i32)
            }
        };
        b.halfmove = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        b.fullmove = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
        // Both kings must exist for a playable position.
        let kings = b
            .squares
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    Some(Piece {
                        kind: Kind::King,
                        ..
                    })
                )
            })
            .count();
        if kings != 2 {
            return None;
        }
        Some(b)
    }

    pub fn to_fen(&self) -> String {
        let mut out = String::new();
        for rank in (0..8).rev() {
            let mut empty = 0;
            for file in 0..8 {
                match self.squares[sq(file, rank).unwrap()] {
                    None => empty += 1,
                    Some(p) => {
                        if empty > 0 {
                            out.push_str(&empty.to_string());
                            empty = 0;
                        }
                        let ch = p.kind.letter();
                        out.push(if p.color == Color::White {
                            ch
                        } else {
                            ch.to_ascii_lowercase()
                        });
                    }
                }
            }
            if empty > 0 {
                out.push_str(&empty.to_string());
            }
            if rank > 0 {
                out.push('/');
            }
        }
        out.push_str(if self.turn == Color::White {
            " w "
        } else {
            " b "
        });
        let mut c = String::new();
        if self.castling & CASTLE_WK != 0 {
            c.push('K');
        }
        if self.castling & CASTLE_WQ != 0 {
            c.push('Q');
        }
        if self.castling & CASTLE_BK != 0 {
            c.push('k');
        }
        if self.castling & CASTLE_BQ != 0 {
            c.push('q');
        }
        out.push_str(if c.is_empty() { "-" } else { &c });
        out.push(' ');
        out.push_str(&self.ep.map(square_name).unwrap_or_else(|| "-".into()));
        out.push_str(&format!(" {} {}", self.halfmove, self.fullmove));
        out
    }

    fn king_square(&self, color: Color) -> Option<usize> {
        self.squares.iter().position(|p| {
            *p == Some(Piece {
                color,
                kind: Kind::King,
            })
        })
    }

    /// Is `target` attacked by any piece of `by`?
    pub fn attacked(&self, target: usize, by: Color) -> bool {
        let (tf, tr) = (file_of(target), rank_of(target));
        // Pawns: a `by` pawn attacks from one rank behind its march.
        let pr = if by == Color::White { tr - 1 } else { tr + 1 };
        for df in [-1, 1] {
            if let Some(s) = sq(tf + df, pr) {
                if self.squares[s]
                    == Some(Piece {
                        color: by,
                        kind: Kind::Pawn,
                    })
                {
                    return true;
                }
            }
        }
        for (df, dr) in [
            (1, 2),
            (2, 1),
            (-1, 2),
            (-2, 1),
            (1, -2),
            (2, -1),
            (-1, -2),
            (-2, -1),
        ] {
            if let Some(s) = sq(tf + df, tr + dr) {
                if self.squares[s]
                    == Some(Piece {
                        color: by,
                        kind: Kind::Knight,
                    })
                {
                    return true;
                }
            }
        }
        for df in -1..=1 {
            for dr in -1..=1 {
                if df == 0 && dr == 0 {
                    continue;
                }
                if let Some(s) = sq(tf + df, tr + dr) {
                    if self.squares[s]
                        == Some(Piece {
                            color: by,
                            kind: Kind::King,
                        })
                    {
                        return true;
                    }
                }
            }
        }
        // Sliders.
        let rays: [([(i32, i32); 4], [Kind; 2]); 2] = [
            (
                [(1, 0), (-1, 0), (0, 1), (0, -1)],
                [Kind::Rook, Kind::Queen],
            ),
            (
                [(1, 1), (1, -1), (-1, 1), (-1, -1)],
                [Kind::Bishop, Kind::Queen],
            ),
        ];
        for (dirs, kinds) in rays {
            for (df, dr) in dirs {
                let (mut f, mut r) = (tf + df, tr + dr);
                while let Some(s) = sq(f, r) {
                    match self.squares[s] {
                        None => {}
                        Some(p) => {
                            if p.color == by && kinds.contains(&p.kind) {
                                return true;
                            }
                            break;
                        }
                    }
                    f += df;
                    r += dr;
                }
            }
        }
        false
    }

    pub fn in_check(&self, color: Color) -> bool {
        self.king_square(color)
            .map(|k| self.attacked(k, color.other()))
            .unwrap_or(false)
    }

    fn pseudo_moves(&self, from: usize, out: &mut Vec<Move>) {
        let Some(piece) = self.squares[from] else {
            return;
        };
        if piece.color != self.turn {
            return;
        }
        let (f, r) = (file_of(from), rank_of(from));
        let push = |out: &mut Vec<Move>, to: usize| {
            out.push(Move {
                from,
                to,
                promo: None,
            })
        };
        let capturable = |b: &Board, s: usize| match b.squares[s] {
            None => true,
            Some(p) => p.color != piece.color && p.kind != Kind::King,
        };
        match piece.kind {
            Kind::Pawn => {
                let dir = if piece.color == Color::White { 1 } else { -1 };
                let home = if piece.color == Color::White { 1 } else { 6 };
                let last = if piece.color == Color::White { 7 } else { 0 };
                let pawn_push = |out: &mut Vec<Move>, to: usize| {
                    if rank_of(to) == last {
                        for kind in [Kind::Queen, Kind::Rook, Kind::Bishop, Kind::Knight] {
                            out.push(Move {
                                from,
                                to,
                                promo: Some(kind),
                            });
                        }
                    } else {
                        push(out, to);
                    }
                };
                if let Some(one) = sq(f, r + dir) {
                    if self.squares[one].is_none() {
                        pawn_push(out, one);
                        if r == home {
                            if let Some(two) = sq(f, r + 2 * dir) {
                                if self.squares[two].is_none() {
                                    push(out, two);
                                }
                            }
                        }
                    }
                }
                for df in [-1, 1] {
                    if let Some(to) = sq(f + df, r + dir) {
                        let enemy = matches!(self.squares[to], Some(p) if p.color != piece.color && p.kind != Kind::King);
                        if enemy || self.ep == Some(to) {
                            pawn_push(out, to);
                        }
                    }
                }
            }
            Kind::Knight | Kind::King => {
                let deltas: &[(i32, i32)] = if piece.kind == Kind::Knight {
                    &[
                        (1, 2),
                        (2, 1),
                        (-1, 2),
                        (-2, 1),
                        (1, -2),
                        (2, -1),
                        (-1, -2),
                        (-2, -1),
                    ]
                } else {
                    &[
                        (1, 0),
                        (-1, 0),
                        (0, 1),
                        (0, -1),
                        (1, 1),
                        (1, -1),
                        (-1, 1),
                        (-1, -1),
                    ]
                };
                for (df, dr) in deltas {
                    if let Some(to) = sq(f + df, r + dr) {
                        if capturable(self, to) {
                            push(out, to);
                        }
                    }
                }
                if piece.kind == Kind::King {
                    self.castle_moves(from, out);
                }
            }
            Kind::Bishop | Kind::Rook | Kind::Queen => {
                let dirs: &[(i32, i32)] = match piece.kind {
                    Kind::Bishop => &[(1, 1), (1, -1), (-1, 1), (-1, -1)],
                    Kind::Rook => &[(1, 0), (-1, 0), (0, 1), (0, -1)],
                    _ => &[
                        (1, 0),
                        (-1, 0),
                        (0, 1),
                        (0, -1),
                        (1, 1),
                        (1, -1),
                        (-1, 1),
                        (-1, -1),
                    ],
                };
                for (df, dr) in dirs {
                    let (mut nf, mut nr) = (f + df, r + dr);
                    while let Some(to) = sq(nf, nr) {
                        if self.squares[to].is_none() {
                            push(out, to);
                        } else {
                            if capturable(self, to) {
                                push(out, to);
                            }
                            break;
                        }
                        nf += df;
                        nr += dr;
                    }
                }
            }
        }
    }

    fn castle_moves(&self, from: usize, out: &mut Vec<Move>) {
        let color = self.turn;
        let home = if color == Color::White { 0 } else { 7 };
        if from != sq(4, home).unwrap() || self.in_check(color) {
            return;
        }
        let enemy = color.other();
        let sides: [(u8, i32, &[i32], &[i32], i32); 2] = [
            (
                if color == Color::White {
                    CASTLE_WK
                } else {
                    CASTLE_BK
                },
                7,
                &[5, 6],
                &[5, 6],
                6,
            ),
            (
                if color == Color::White {
                    CASTLE_WQ
                } else {
                    CASTLE_BQ
                },
                0,
                &[1, 2, 3],
                &[3, 2],
                2,
            ),
        ];
        for (bit, rook_file, empty_files, safe_files, king_file) in sides {
            if self.castling & bit == 0 {
                continue;
            }
            let rook_sq = sq(rook_file, home).unwrap();
            if self.squares[rook_sq]
                != Some(Piece {
                    color,
                    kind: Kind::Rook,
                })
            {
                continue;
            }
            if empty_files
                .iter()
                .any(|&ef| self.squares[sq(ef, home).unwrap()].is_some())
            {
                continue;
            }
            if safe_files
                .iter()
                .any(|&sf| self.attacked(sq(sf, home).unwrap(), enemy))
            {
                continue;
            }
            out.push(Move {
                from,
                to: sq(king_file, home).unwrap(),
                promo: None,
            });
        }
    }

    /// Apply a (pseudo-legal or legal) move, returning the new board.
    pub fn applied(&self, mv: Move) -> Board {
        let mut b = self.clone();
        let piece = b.squares[mv.from].expect("move from occupied square");
        let captured = b.squares[mv.to];
        // En passant capture: pawn moves diagonally onto the ep square.
        if piece.kind == Kind::Pawn
            && self.ep == Some(mv.to)
            && captured.is_none()
            && file_of(mv.from) != file_of(mv.to)
        {
            let cap_sq = sq(file_of(mv.to), rank_of(mv.from)).unwrap();
            b.squares[cap_sq] = None;
        }
        b.squares[mv.from] = None;
        b.squares[mv.to] = Some(Piece {
            color: piece.color,
            kind: mv.promo.unwrap_or(piece.kind),
        });
        // Castling rook swing.
        if piece.kind == Kind::King && (file_of(mv.to) - file_of(mv.from)).abs() == 2 {
            let home = rank_of(mv.from);
            let (rook_from, rook_to) = if file_of(mv.to) == 6 { (7, 5) } else { (0, 3) };
            let rf = sq(rook_from, home).unwrap();
            let rt = sq(rook_to, home).unwrap();
            b.squares[rt] = b.squares[rf].take();
        }
        // Castling rights.
        if piece.kind == Kind::King {
            b.castling &= if piece.color == Color::White {
                !(CASTLE_WK | CASTLE_WQ)
            } else {
                !(CASTLE_BK | CASTLE_BQ)
            };
        }
        for (square, bit) in [
            (sq(7, 0).unwrap(), CASTLE_WK),
            (sq(0, 0).unwrap(), CASTLE_WQ),
            (sq(7, 7).unwrap(), CASTLE_BK),
            (sq(0, 7).unwrap(), CASTLE_BQ),
        ] {
            if mv.from == square || mv.to == square {
                b.castling &= !bit;
            }
        }
        b.ep = if piece.kind == Kind::Pawn && (rank_of(mv.to) - rank_of(mv.from)).abs() == 2 {
            sq(file_of(mv.from), (rank_of(mv.from) + rank_of(mv.to)) / 2)
        } else {
            None
        };
        b.halfmove = if piece.kind == Kind::Pawn || captured.is_some() {
            0
        } else {
            self.halfmove + 1
        };
        if piece.color == Color::Black {
            b.fullmove = self.fullmove + 1;
        }
        b.turn = self.turn.other();
        b
    }

    pub fn legal_moves(&self) -> Vec<Move> {
        let mut pseudo = Vec::with_capacity(64);
        for from in 0..64 {
            if matches!(self.squares[from], Some(p) if p.color == self.turn) {
                self.pseudo_moves(from, &mut pseudo);
            }
        }
        pseudo
            .into_iter()
            .filter(|mv| !self.applied(*mv).in_check(self.turn))
            .collect()
    }

    pub fn legal_moves_from(&self, from: usize) -> Vec<Move> {
        self.legal_moves()
            .into_iter()
            .filter(|mv| mv.from == from)
            .collect()
    }

    pub fn status(&self) -> Status {
        let moves = self.legal_moves();
        if moves.is_empty() {
            return if self.in_check(self.turn) {
                Status::Checkmate(self.turn.other())
            } else {
                Status::Stalemate
            };
        }
        if self.halfmove >= 100 {
            return Status::Draw("fifty-move rule");
        }
        if self.insufficient_material() {
            return Status::Draw("insufficient material");
        }
        if self.in_check(self.turn) {
            Status::Check
        } else {
            Status::Ongoing
        }
    }

    fn insufficient_material(&self) -> bool {
        let mut minors = 0;
        let mut bishop_colors = Vec::new();
        for (i, p) in self.squares.iter().enumerate() {
            match p {
                None => {}
                Some(Piece {
                    kind: Kind::King, ..
                }) => {}
                Some(Piece {
                    kind: Kind::Bishop, ..
                }) => {
                    minors += 1;
                    bishop_colors.push((file_of(i) + rank_of(i)) % 2);
                }
                Some(Piece {
                    kind: Kind::Knight, ..
                }) => minors += 1,
                Some(_) => return false,
            }
        }
        if minors <= 1 {
            return true;
        }
        // Only bishops, all on one square colour: mate impossible.
        bishop_colors.len() == minors && bishop_colors.iter().all(|c| *c == bishop_colors[0])
    }

    /// Standard algebraic notation for a legal move on this board.
    pub fn san(&self, mv: Move) -> String {
        let piece = self.squares[mv.from].expect("san from occupied");
        let mut s = String::new();
        if piece.kind == Kind::King && (file_of(mv.to) - file_of(mv.from)).abs() == 2 {
            s = if file_of(mv.to) == 6 {
                "O-O".into()
            } else {
                "O-O-O".into()
            };
        } else {
            let is_capture = self.squares[mv.to].is_some()
                || (piece.kind == Kind::Pawn
                    && self.ep == Some(mv.to)
                    && file_of(mv.from) != file_of(mv.to));
            if piece.kind == Kind::Pawn {
                if is_capture {
                    s.push((b'a' + file_of(mv.from) as u8) as char);
                    s.push('x');
                }
                s.push_str(&square_name(mv.to));
                if let Some(promo) = mv.promo {
                    s.push('=');
                    s.push(promo.letter());
                }
            } else {
                s.push(piece.kind.letter());
                // Disambiguation against other same-kind pieces
                // that can also legally reach the target.
                let others: Vec<Move> = self
                    .legal_moves()
                    .into_iter()
                    .filter(|m| {
                        m.to == mv.to
                            && m.from != mv.from
                            && matches!(self.squares[m.from], Some(p) if p.kind == piece.kind)
                    })
                    .collect();
                if !others.is_empty() {
                    let same_file = others.iter().any(|m| file_of(m.from) == file_of(mv.from));
                    let same_rank = others.iter().any(|m| rank_of(m.from) == rank_of(mv.from));
                    if !same_file {
                        s.push((b'a' + file_of(mv.from) as u8) as char);
                    } else if !same_rank {
                        s.push_str(&(rank_of(mv.from) + 1).to_string());
                    } else {
                        s.push_str(&square_name(mv.from));
                    }
                }
                if is_capture {
                    s.push('x');
                }
                s.push_str(&square_name(mv.to));
            }
        }
        let next = self.applied(mv);
        match next.status() {
            Status::Checkmate(_) => s.push('#'),
            Status::Check => s.push('+'),
            _ => {
                if next.in_check(next.turn) {
                    s.push('+');
                }
            }
        }
        s
    }

    /// Pieces of `color` captured so far (missing vs the start set,
    /// promotions netted out), strongest first.
    pub fn captured(&self, color: Color) -> Vec<Kind> {
        let start = [
            (Kind::Pawn, 8),
            (Kind::Knight, 2),
            (Kind::Bishop, 2),
            (Kind::Rook, 2),
            (Kind::Queen, 1),
        ];
        let mut out = Vec::new();
        for (kind, n) in start {
            let have = self
                .squares
                .iter()
                .filter(|p| **p == Some(Piece { color, kind }))
                .count() as i32;
            for _ in 0..(n - have).max(0) {
                out.push(kind);
            }
        }
        out.sort_by_key(|k| -k.value());
        out
    }

    /// Material balance in pawns from White's side (+ = White ahead).
    pub fn material_balance(&self) -> i32 {
        self.squares
            .iter()
            .flatten()
            .map(|p| {
                let v = if p.kind == Kind::King {
                    0
                } else {
                    p.kind.value()
                };
                if p.color == Color::White {
                    v
                } else {
                    -v
                }
            })
            .sum::<i32>()
            / 100
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Ongoing,
    Check,
    Checkmate(Color), // winner
    Stalemate,
    Draw(&'static str),
}

impl Status {
    pub fn is_over(&self) -> bool {
        matches!(
            self,
            Status::Checkmate(_) | Status::Stalemate | Status::Draw(_)
        )
    }
    pub fn result(&self) -> &'static str {
        match self {
            Status::Checkmate(Color::White) => "1-0",
            Status::Checkmate(Color::Black) => "0-1",
            Status::Stalemate | Status::Draw(_) => "1/2-1/2",
            _ => "*",
        }
    }
}

/// PGN text for a game given its SAN list and final status.
pub fn pgn(sans: &[String], status: Status, white: &str, black: &str) -> String {
    let mut out = format!(
        "[Event \"Markhor Chess game\"]\n[Site \"Markhor\"]\n[White \"{}\"]\n[Black \"{}\"]\n[Result \"{}\"]\n\n",
        white,
        black,
        status.result()
    );
    for (i, san) in sans.iter().enumerate() {
        if i % 2 == 0 {
            out.push_str(&format!("{}. ", i / 2 + 1));
        }
        out.push_str(san);
        out.push(' ');
        if i % 10 == 9 {
            out.push('\n');
        }
    }
    out.push_str(status.result());
    out.push('\n');
    out
}

// --- AI: negamax alpha-beta with PST evaluation ---

// Piece-square tables from White's perspective, rank 1 first
// (index = rank*8+file). Classic simplified-evaluation values.
const PST_PAWN: [i32; 64] = [
    0, 0, 0, 0, 0, 0, 0, 0, 5, 10, 10, -20, -20, 10, 10, 5, 5, -5, -10, 0, 0, -10, -5, 5, 0, 0, 0,
    20, 20, 0, 0, 0, 5, 5, 10, 25, 25, 10, 5, 5, 10, 10, 20, 30, 30, 20, 10, 10, 50, 50, 50, 50,
    50, 50, 50, 50, 0, 0, 0, 0, 0, 0, 0, 0,
];
const PST_KNIGHT: [i32; 64] = [
    -50, -40, -30, -30, -30, -30, -40, -50, -40, -20, 0, 5, 5, 0, -20, -40, -30, 5, 10, 15, 15, 10,
    5, -30, -30, 0, 15, 20, 20, 15, 0, -30, -30, 5, 15, 20, 20, 15, 5, -30, -30, 0, 10, 15, 15, 10,
    0, -30, -40, -20, 0, 0, 0, 0, -20, -40, -50, -40, -30, -30, -30, -30, -40, -50,
];
const PST_BISHOP: [i32; 64] = [
    -20, -10, -10, -10, -10, -10, -10, -20, -10, 5, 0, 0, 0, 0, 5, -10, -10, 10, 10, 10, 10, 10,
    10, -10, -10, 0, 10, 10, 10, 10, 0, -10, -10, 5, 5, 10, 10, 5, 5, -10, -10, 0, 5, 10, 10, 5, 0,
    -10, -10, 0, 0, 0, 0, 0, 0, -10, -20, -10, -10, -10, -10, -10, -10, -20,
];
const PST_ROOK: [i32; 64] = [
    0, 0, 5, 10, 10, 5, 0, 0, -5, 0, 0, 0, 0, 0, 0, -5, -5, 0, 0, 0, 0, 0, 0, -5, -5, 0, 0, 0, 0,
    0, 0, -5, -5, 0, 0, 0, 0, 0, 0, -5, -5, 0, 0, 0, 0, 0, 0, -5, 5, 10, 10, 10, 10, 10, 10, 5, 0,
    0, 5, 10, 10, 5, 0, 0,
];
const PST_QUEEN: [i32; 64] = [
    -20, -10, -10, -5, -5, -10, -10, -20, -10, 0, 5, 0, 0, 5, 0, -10, -10, 5, 5, 5, 5, 5, 5, -10,
    -5, 0, 5, 5, 5, 5, 0, -5, 0, 0, 5, 5, 5, 5, 0, -5, -10, 0, 5, 5, 5, 5, 0, -10, -10, 0, 0, 0, 0,
    0, 0, -10, -20, -10, -10, -5, -5, -10, -10, -20,
];
const PST_KING: [i32; 64] = [
    20, 30, 10, 0, 0, 10, 30, 20, 20, 20, 0, 0, 0, 0, 20, 20, -10, -20, -20, -20, -20, -20, -20,
    -10, -20, -30, -30, -40, -40, -30, -30, -20, -30, -40, -40, -50, -50, -40, -40, -30, -30, -40,
    -40, -50, -50, -40, -40, -30, -30, -40, -40, -50, -50, -40, -40, -30, -30, -40, -40, -50, -50,
    -40, -40, -30,
];

fn pst(kind: Kind, color: Color, square: usize) -> i32 {
    let idx = if color == Color::White {
        square
    } else {
        // Mirror vertically for Black.
        (7 - rank_of(square)) as usize * 8 + file_of(square) as usize
    };
    match kind {
        Kind::Pawn => PST_PAWN[idx],
        Kind::Knight => PST_KNIGHT[idx],
        Kind::Bishop => PST_BISHOP[idx],
        Kind::Rook => PST_ROOK[idx],
        Kind::Queen => PST_QUEEN[idx],
        Kind::King => PST_KING[idx],
    }
}

/// Static evaluation in centipawns from White's perspective.
pub fn evaluate(b: &Board) -> i32 {
    let mut score = 0;
    for (i, p) in b.squares.iter().enumerate() {
        if let Some(p) = p {
            let v = p.kind.value() + pst(p.kind, p.color, i);
            score += if p.color == Color::White { v } else { -v };
        }
    }
    score
}

const MATE: i32 = 1_000_000;

fn ordered_moves(b: &Board) -> Vec<Move> {
    let mut moves = b.legal_moves();
    // Captures first (MVV-LVA-ish), promotions high: alpha-beta
    // prunes far better with the likely-best moves early.
    moves.sort_by_key(|mv| {
        let victim = b.squares[mv.to].map(|p| p.kind.value()).unwrap_or(0);
        let attacker = b.squares[mv.from].map(|p| p.kind.value()).unwrap_or(0);
        let promo = mv.promo.map(|k| k.value()).unwrap_or(0);
        -(victim * 10 - attacker / 10 + promo)
    });
    moves
}

fn negamax(b: &Board, depth: u32, mut alpha: i32, beta: i32, ply: i32) -> i32 {
    if depth == 0 {
        let e = evaluate(b);
        return if b.turn == Color::White { e } else { -e };
    }
    let moves = ordered_moves(b);
    if moves.is_empty() {
        return if b.in_check(b.turn) {
            -MATE + ply // prefer slower mates against us, faster for us
        } else {
            0 // stalemate
        };
    }
    if b.halfmove >= 100 || b.insufficient_material() {
        return 0;
    }
    let mut best = i32::MIN + 1;
    for mv in moves {
        let score = -negamax(&b.applied(mv), depth - 1, -beta, -alpha, ply + 1);
        if score > best {
            best = score;
        }
        if best > alpha {
            alpha = best;
        }
        if alpha >= beta {
            break;
        }
    }
    best
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Difficulty {
    Easy,
    Medium,
    Hard,
}

impl Difficulty {
    pub fn depth(self) -> u32 {
        match self {
            Difficulty::Easy => 1,
            Difficulty::Medium => 2,
            Difficulty::Hard => 3,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Difficulty::Easy => "Easy",
            Difficulty::Medium => "Medium",
            Difficulty::Hard => "Hard",
        }
    }
}

/// Best move for the side to move. `seed` drives Easy's
/// deliberate imperfection (it samples among near-best moves
/// with evaluation noise); Medium/Hard play the search result.
pub fn best_move(b: &Board, difficulty: Difficulty, seed: u64) -> Option<Move> {
    let moves = ordered_moves(b);
    if moves.is_empty() {
        return None;
    }
    let depth = difficulty.depth();
    let mut scored: Vec<(i32, Move)> = moves
        .iter()
        .map(|mv| {
            let score = if depth <= 1 {
                let next = b.applied(*mv);
                let e = evaluate(&next);
                if b.turn == Color::White {
                    e
                } else {
                    -e
                }
            } else {
                -negamax(&b.applied(*mv), depth - 1, -MATE - 1, MATE + 1, 1)
            };
            (score, *mv)
        })
        .collect();
    scored.sort_by_key(|(s, _)| -s);
    match difficulty {
        Difficulty::Easy => {
            // Noise up to ~a pawn and a pick among the top few:
            // beatable, but not random-legal-move silly.
            let mut rng = seed ^ 0x9E3779B97F4A7C15;
            let mut next_rand = move || {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                rng
            };
            let noisy: Vec<(i32, Move)> = scored
                .iter()
                .map(|(s, mv)| (s + (next_rand() % 160) as i32 - 80, *mv))
                .collect();
            noisy.iter().max_by_key(|(s, _)| *s).map(|(_, mv)| *mv)
        }
        _ => scored.first().map(|(_, mv)| *mv),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mv(b: &Board, uci: &str) -> Move {
        let bytes = uci.as_bytes();
        let from = sq((bytes[0] - b'a') as i32, (bytes[1] - b'1') as i32).unwrap();
        let to = sq((bytes[2] - b'a') as i32, (bytes[3] - b'1') as i32).unwrap();
        let promo = if bytes.len() > 4 {
            Some(match bytes[4] {
                b'q' => Kind::Queen,
                b'r' => Kind::Rook,
                b'b' => Kind::Bishop,
                _ => Kind::Knight,
            })
        } else {
            None
        };
        let m = Move { from, to, promo };
        assert!(
            b.legal_moves().contains(&m),
            "{} not legal in {}",
            uci,
            b.to_fen()
        );
        m
    }

    fn play(b: &Board, ucis: &[&str]) -> Board {
        let mut b = b.clone();
        for u in ucis {
            b = b.applied(mv(&b, u));
        }
        b
    }

    #[test]
    fn start_position() {
        let b = Board::start();
        assert_eq!(b.legal_moves().len(), 20);
        assert_eq!(b.status(), Status::Ongoing);
        assert_eq!(
            b.to_fen(),
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"
        );
    }

    #[test]
    fn perft_depth3() {
        fn perft(b: &Board, depth: u32) -> u64 {
            if depth == 0 {
                return 1;
            }
            b.legal_moves()
                .iter()
                .map(|m| perft(&b.applied(*m), depth - 1))
                .sum()
        }
        assert_eq!(perft(&Board::start(), 3), 8902);
        // Kiwipete: castling, pins, captures galore.
        let kiwipete =
            Board::from_fen("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1")
                .unwrap();
        assert_eq!(perft(&kiwipete, 3), 97862);
    }

    #[test]
    fn fools_mate_and_san() {
        let mut b = Board::start();
        let mut sans = Vec::new();
        for u in ["f2f3", "e7e5", "g2g4", "d8h4"] {
            let m = mv(&b, u);
            sans.push(b.san(m));
            b = b.applied(m);
        }
        assert_eq!(sans, ["f3", "e5", "g4", "Qh4#"]);
        assert_eq!(b.status(), Status::Checkmate(Color::Black));
        assert!(pgn(&sans, b.status(), "You", "Computer").contains("2. g4 Qh4# 0-1"));
    }

    #[test]
    fn stalemate_detected() {
        let b = Board::from_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap();
        assert_eq!(b.status(), Status::Stalemate);
    }

    #[test]
    fn castling_rules() {
        // Legal both sides after clearing; rights lost on rook move.
        let b = play(
            &Board::start(),
            &["e2e4", "e7e5", "g1f3", "b8c6", "f1c4", "f8c5"],
        );
        let castle = mv(&b, "e1g1");
        assert_eq!(b.san(castle), "O-O");
        let b2 = b.applied(castle);
        assert_eq!(
            b2.squares[sq(5, 0).unwrap()].map(|p| p.kind),
            Some(Kind::Rook)
        );
        assert_eq!(b2.castling & (CASTLE_WK | CASTLE_WQ), 0);
        // Cannot castle through check: black rook covers f1.
        let b3 = Board::from_fen("4k3/8/8/8/8/8/5r2/R3K2R w KQ - 0 1").unwrap();
        assert!(!b3
            .legal_moves()
            .iter()
            .any(|m| m.from == sq(4, 0).unwrap() && m.to == sq(6, 0).unwrap()));
        assert!(b3
            .legal_moves()
            .iter()
            .any(|m| m.from == sq(4, 0).unwrap() && m.to == sq(2, 0).unwrap()));
    }

    #[test]
    fn en_passant_and_pin() {
        let b = play(&Board::start(), &["e2e4", "a7a6", "e4e5", "d7d5"]);
        let ep = mv(&b, "e5d6");
        assert_eq!(b.san(ep), "exd6");
        let b2 = b.applied(ep);
        assert!(
            b2.squares[sq(3, 4).unwrap()].is_none(),
            "captured pawn removed"
        );
        // EP that exposes the king to a rook is illegal.
        let pinned = Board::from_fen("8/8/8/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1").unwrap();
        let b3 = play(&pinned, &["e2e4"]);
        assert!(!b3
            .legal_moves()
            .iter()
            .any(|m| m.to == sq(4, 2).unwrap() && m.from == sq(5, 3).unwrap()));
    }

    #[test]
    fn promotion_choices() {
        let b = Board::from_fen("8/P7/8/8/8/8/k6K/8 w - - 0 1").unwrap();
        let promos: Vec<Move> = b
            .legal_moves_from(sq(0, 6).unwrap())
            .into_iter()
            .filter(|m| m.to == sq(0, 7).unwrap())
            .collect();
        assert_eq!(promos.len(), 4);
        assert_eq!(b.san(mv(&b, "a7a8n")), "a8=N");
    }

    #[test]
    fn fen_round_trip_and_rejects() {
        let fen = "r1bqk2r/pppp1ppp/2n2n2/2b1p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 4 4";
        assert_eq!(Board::from_fen(fen).unwrap().to_fen(), fen);
        assert!(Board::from_fen("8/8/8/8/8/8/8/8 w - - 0 1").is_none());
        assert!(Board::from_fen("garbage").is_none());
    }

    #[test]
    fn san_disambiguation() {
        // Nb1 and Nf1 both reach d2: file disambiguation.
        let b = Board::from_fen("4k3/8/8/8/8/8/8/1N2KN2 w - - 0 1").unwrap();
        assert_eq!(b.san(mv(&b, "b1d2")), "Nbd2");
        assert_eq!(b.san(mv(&b, "f1d2")), "Nfd2");
        assert_eq!(b.san(mv(&b, "b1c3")), "Nc3");
    }

    #[test]
    fn captured_and_material() {
        let b = play(&Board::start(), &["e2e4", "d7d5", "e4d5", "d8d5"]);
        assert_eq!(b.captured(Color::White), vec![Kind::Pawn]);
        assert_eq!(b.captured(Color::Black), vec![Kind::Pawn]);
        assert_eq!(b.material_balance(), 0);
    }

    #[test]
    fn ai_finds_mate_and_free_queen() {
        // Mate in one (back rank) at Hard.
        let b = Board::from_fen("6k1/5ppp/8/8/8/8/8/R6K w - - 0 1").unwrap();
        let m = best_move(&b, Difficulty::Hard, 1).unwrap();
        assert_eq!(b.san(m), "Ra8#");
        // Hanging queen is taken at Medium.
        let b = Board::from_fen("4k3/8/8/3q4/4P3/8/8/4K3 w - - 0 1").unwrap();
        let m = best_move(&b, Difficulty::Medium, 1).unwrap();
        assert_eq!(b.san(m), "exd5");
        // AI vs AI from start stays legal for 20 plies (Easy, fast).
        let mut b = Board::start();
        for i in 0..20 {
            let m = best_move(&b, Difficulty::Easy, i).unwrap();
            assert!(b.legal_moves().contains(&m));
            b = b.applied(m);
        }
    }

    #[test]
    fn draws() {
        let b = Board::from_fen("8/8/4k3/8/8/3NK3/8/8 w - - 0 1").unwrap();
        assert_eq!(b.status(), Status::Draw("insufficient material"));
        let b = Board::from_fen("4k3/8/8/8/8/8/4P3/4K3 w - - 100 60").unwrap();
        assert_eq!(b.status(), Status::Draw("fifty-move rule"));
    }
}
