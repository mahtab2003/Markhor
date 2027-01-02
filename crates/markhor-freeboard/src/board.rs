// SPDX-License-Identifier: GPL-3.0-or-later
//! Freeboard model: boards of canvas items (ink strokes,
//! shapes, text, sticky notes) in world coordinates, JSON
//! persistence, hit-testing and bounds. Pure logic, tested;
//! rendering and tools live in main.rs.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShapeKind {
    Rectangle,
    Ellipse,
    Line,
    Arrow,
}

impl ShapeKind {
    pub fn name(self) -> &'static str {
        match self {
            ShapeKind::Rectangle => "rectangle",
            ShapeKind::Ellipse => "ellipse",
            ShapeKind::Line => "line",
            ShapeKind::Arrow => "arrow",
        }
    }
    pub fn from_name(s: &str) -> Option<ShapeKind> {
        match s {
            "rectangle" => Some(ShapeKind::Rectangle),
            "ellipse" => Some(ShapeKind::Ellipse),
            "line" => Some(ShapeKind::Line),
            "arrow" => Some(ShapeKind::Arrow),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Item {
    Stroke {
        points: Vec<(f64, f64)>,
        color: String,
        width: f64,
        highlighter: bool,
    },
    Shape {
        kind: ShapeKind,
        x: f64,
        y: f64,
        w: f64, // may be negative (dragged up/left); normalised on draw
        h: f64,
        color: String,
        width: f64,
    },
    Text {
        x: f64,
        y: f64,
        text: String,
        color: String,
        size: f64,
    },
    Sticky {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        text: String,
        color: String, // paper colour
    },
}

impl Item {
    /// World-space bounding box (x, y, w, h), w/h positive.
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        match self {
            Item::Stroke { points, width, .. } => {
                let mut min_x = f64::INFINITY;
                let mut min_y = f64::INFINITY;
                let mut max_x = f64::NEG_INFINITY;
                let mut max_y = f64::NEG_INFINITY;
                for (x, y) in points {
                    min_x = min_x.min(*x);
                    min_y = min_y.min(*y);
                    max_x = max_x.max(*x);
                    max_y = max_y.max(*y);
                }
                if !min_x.is_finite() {
                    return (0.0, 0.0, 0.0, 0.0);
                }
                let pad = width / 2.0 + 2.0;
                (
                    min_x - pad,
                    min_y - pad,
                    (max_x - min_x) + pad * 2.0,
                    (max_y - min_y) + pad * 2.0,
                )
            }
            Item::Shape {
                x, y, w, h, width, ..
            } => {
                let pad = width / 2.0 + 2.0;
                (
                    x.min(x + w) - pad,
                    y.min(y + h) - pad,
                    w.abs() + pad * 2.0,
                    h.abs() + pad * 2.0,
                )
            }
            Item::Text {
                x, y, text, size, ..
            } => {
                // Rough advance estimate; exact metrics are a
                // rendering concern, bounds only drive export
                // framing and hit-testing slack.
                let lines = text.lines().count().max(1) as f64;
                let longest = text.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f64;
                (
                    *x,
                    *y,
                    (longest * size * 0.58).max(24.0),
                    lines * size * 1.35,
                )
            }
            Item::Sticky { x, y, w, h, .. } => (*x, *y, *w, *h),
        }
    }

    pub fn contains(&self, px: f64, py: f64, slack: f64) -> bool {
        match self {
            Item::Stroke { points, width, .. } => {
                let tol = width / 2.0 + slack;
                points
                    .windows(2)
                    .any(|seg| point_segment_distance(px, py, seg[0], seg[1]) <= tol)
                    || points
                        .first()
                        .map(|p| (px - p.0).hypot(py - p.1) <= tol)
                        .unwrap_or(false)
            }
            Item::Shape {
                kind,
                x,
                y,
                w,
                h,
                width,
                ..
            } => {
                if matches!(kind, ShapeKind::Line | ShapeKind::Arrow) {
                    return point_segment_distance(px, py, (*x, *y), (x + w, y + h))
                        <= width / 2.0 + slack;
                }
                let (bx, by, bw, bh) = self.bounds();
                px >= bx - slack
                    && px <= bx + bw + slack
                    && py >= by - slack
                    && py <= by + bh + slack
            }
            _ => {
                let (bx, by, bw, bh) = self.bounds();
                px >= bx - slack
                    && px <= bx + bw + slack
                    && py >= by - slack
                    && py <= by + bh + slack
            }
        }
    }

    pub fn translate(&mut self, dx: f64, dy: f64) {
        match self {
            Item::Stroke { points, .. } => {
                for p in points.iter_mut() {
                    p.0 += dx;
                    p.1 += dy;
                }
            }
            Item::Shape { x, y, .. } | Item::Text { x, y, .. } | Item::Sticky { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Item::Stroke {
                points,
                color,
                width,
                highlighter,
            } => serde_json::json!({
                "type": "stroke",
                "points": points.iter().map(|p| serde_json::json!([round2(p.0), round2(p.1)])).collect::<Vec<_>>(),
                "color": color, "width": width, "highlighter": highlighter,
            }),
            Item::Shape {
                kind,
                x,
                y,
                w,
                h,
                color,
                width,
            } => serde_json::json!({
                "type": "shape", "kind": kind.name(),
                "x": round2(*x), "y": round2(*y), "w": round2(*w), "h": round2(*h),
                "color": color, "width": width,
            }),
            Item::Text {
                x,
                y,
                text,
                color,
                size,
            } => serde_json::json!({
                "type": "text", "x": round2(*x), "y": round2(*y),
                "text": text, "color": color, "size": size,
            }),
            Item::Sticky {
                x,
                y,
                w,
                h,
                text,
                color,
            } => serde_json::json!({
                "type": "sticky", "x": round2(*x), "y": round2(*y),
                "w": round2(*w), "h": round2(*h), "text": text, "color": color,
            }),
        }
    }

    pub fn from_json(v: &serde_json::Value) -> Option<Item> {
        let f = |key: &str| v.get(key).and_then(|n| n.as_f64());
        let s = |key: &str| v.get(key).and_then(|n| n.as_str()).map(String::from);
        match v.get("type").and_then(|t| t.as_str())? {
            "stroke" => {
                let points = v
                    .get("points")?
                    .as_array()?
                    .iter()
                    .filter_map(|p| {
                        let a = p.as_array()?;
                        Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))
                    })
                    .collect::<Vec<_>>();
                if points.is_empty() {
                    return None;
                }
                Some(Item::Stroke {
                    points,
                    color: s("color").unwrap_or_else(|| "#1d1d1f".into()),
                    width: f("width").unwrap_or(3.0),
                    highlighter: v
                        .get("highlighter")
                        .and_then(|h| h.as_bool())
                        .unwrap_or(false),
                })
            }
            "shape" => Some(Item::Shape {
                kind: ShapeKind::from_name(&s("kind")?)?,
                x: f("x")?,
                y: f("y")?,
                w: f("w")?,
                h: f("h")?,
                color: s("color").unwrap_or_else(|| "#1d1d1f".into()),
                width: f("width").unwrap_or(3.0),
            }),
            "text" => Some(Item::Text {
                x: f("x")?,
                y: f("y")?,
                text: s("text").unwrap_or_default(),
                color: s("color").unwrap_or_else(|| "#1d1d1f".into()),
                size: f("size").unwrap_or(20.0),
            }),
            "sticky" => Some(Item::Sticky {
                x: f("x")?,
                y: f("y")?,
                w: f("w").unwrap_or(180.0),
                h: f("h").unwrap_or(180.0),
                text: s("text").unwrap_or_default(),
                color: s("color").unwrap_or_else(|| "#fff3a6".into()),
            }),
            _ => None,
        }
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

pub fn point_segment_distance(px: f64, py: f64, a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((px - a.0) * dx + (py - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    (px - (a.0 + t * dx)).hypot(py - (a.1 + t * dy))
}

/// Drop points closer than `min_dist` to the last kept one —
/// keeps pen strokes smooth but the JSON small.
pub fn simplify(points: &[(f64, f64)], min_dist: f64) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(points.len());
    for p in points {
        match out.last() {
            Some(last) if (p.0 - last.0).hypot(p.1 - last.1) < min_dist => {}
            _ => out.push(*p),
        }
    }
    if let Some(last) = points.last() {
        if out.last() != Some(last) {
            out.push(*last);
        }
    }
    out
}

#[derive(Clone, PartialEq, Debug)]
pub struct Board {
    pub id: String,
    pub title: String,
    pub items: Vec<Item>,
}

impl Board {
    pub fn new(id: String, title: String) -> Board {
        Board {
            id,
            title,
            items: Vec::new(),
        }
    }

    /// Union bounds of all items, padded; a default 800x600
    /// frame at the origin for an empty board.
    pub fn content_bounds(&self, pad: f64) -> (f64, f64, f64, f64) {
        if self.items.is_empty() {
            return (-pad, -pad, 800.0 + pad * 2.0, 600.0 + pad * 2.0);
        }
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for item in &self.items {
            let (x, y, w, h) = item.bounds();
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x + w);
            max_y = max_y.max(y + h);
        }
        (
            min_x - pad,
            min_y - pad,
            (max_x - min_x) + pad * 2.0,
            (max_y - min_y) + pad * 2.0,
        )
    }

    /// Topmost item under a world point.
    pub fn hit(&self, px: f64, py: f64, slack: f64) -> Option<usize> {
        self.items
            .iter()
            .rposition(|item| item.contains(px, py, slack))
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "title": self.title,
            "items": self.items.iter().map(|i| i.to_json()).collect::<Vec<_>>(),
        })
    }

    pub fn from_json(v: &serde_json::Value) -> Option<Board> {
        Some(Board {
            id: v.get("id")?.as_str()?.to_string(),
            title: v
                .get("title")
                .and_then(|t| t.as_str())
                .unwrap_or("Untitled")
                .to_string(),
            items: v
                .get("items")
                .and_then(|i| i.as_array())
                .map(|a| a.iter().filter_map(Item::from_json).collect())
                .unwrap_or_default(),
        })
    }
}

/// The whole store: every board plus which one is open.
#[derive(Clone, PartialEq, Debug)]
pub struct Store {
    pub boards: Vec<Board>,
    pub current: usize,
}

impl Store {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "boards": self.boards.iter().map(|b| b.to_json()).collect::<Vec<_>>(),
            "current": self.current,
        })
    }

    pub fn from_json(v: &serde_json::Value) -> Option<Store> {
        let boards: Vec<Board> = v
            .get("boards")?
            .as_array()?
            .iter()
            .filter_map(Board::from_json)
            .collect();
        if boards.is_empty() {
            return None;
        }
        let current = v
            .get("current")
            .and_then(|c| c.as_u64())
            .unwrap_or(0)
            .min((boards.len() - 1) as u64) as usize;
        Some(Store { boards, current })
    }
}

/// Undo/redo over item-list snapshots of one board.
#[derive(Default)]
pub struct History {
    undo: Vec<Vec<Item>>,
    redo: Vec<Vec<Item>>,
}

impl History {
    const CAP: usize = 100;

    /// Record the state BEFORE a mutation.
    pub fn push(&mut self, items: &[Item]) {
        self.undo.push(items.to_vec());
        if self.undo.len() > Self::CAP {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self, current: &[Item]) -> Option<Vec<Item>> {
        let prev = self.undo.pop()?;
        self.redo.push(current.to_vec());
        Some(prev)
    }

    pub fn redo(&mut self, current: &[Item]) -> Option<Vec<Item>> {
        let next = self.redo.pop()?;
        self.undo.push(current.to_vec());
        Some(next)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

/// Camera: world -> screen is (world - origin) * zoom + view offset
/// handled by the caller; here the pure transform pair.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Camera {
    pub pan_x: f64, // world coordinate at the view's top-left
    pub pan_y: f64,
    pub zoom: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            pan_x: -40.0,
            pan_y: -40.0,
            zoom: 1.0,
        }
    }
}

impl Camera {
    pub fn to_screen(&self, wx: f64, wy: f64) -> (f64, f64) {
        ((wx - self.pan_x) * self.zoom, (wy - self.pan_y) * self.zoom)
    }
    pub fn to_world(&self, sx: f64, sy: f64) -> (f64, f64) {
        (sx / self.zoom + self.pan_x, sy / self.zoom + self.pan_y)
    }
    /// Zoom keeping the world point under (sx, sy) fixed.
    pub fn zoom_at(&mut self, sx: f64, sy: f64, factor: f64) {
        let (wx, wy) = self.to_world(sx, sy);
        self.zoom = (self.zoom * factor).clamp(0.15, 6.0);
        self.pan_x = wx - sx / self.zoom;
        self.pan_y = wy - sy / self.zoom;
    }
}

/// The seeded first-run / screenshot board: a little of
/// everything, laid out like a planning sketch.
pub fn welcome_board() -> Board {
    let mut b = Board::new("welcome".into(), "Welcome".into());
    b.items = vec![
        Item::Text {
            x: 60.0,
            y: 40.0,
            text: "Ideas board".into(),
            color: "#1d1d1f".into(),
            size: 34.0,
        },
        Item::Stroke {
            points: (0..=20)
                .map(|i| {
                    let t = i as f64 / 20.0;
                    (60.0 + t * 230.0, 96.0 + (t * 6.2832).sin() * 5.0)
                })
                .collect(),
            color: "#ff9500".into(),
            width: 5.0,
            highlighter: false,
        },
        Item::Shape {
            kind: ShapeKind::Rectangle,
            x: 60.0,
            y: 140.0,
            w: 190.0,
            h: 110.0,
            color: "#0a84ff".into(),
            width: 3.5,
        },
        Item::Text {
            x: 84.0,
            y: 176.0,
            text: "Sketch".into(),
            color: "#0a84ff".into(),
            size: 24.0,
        },
        Item::Shape {
            kind: ShapeKind::Arrow,
            x: 258.0,
            y: 195.0,
            w: 90.0,
            h: 0.0,
            color: "#1d1d1f".into(),
            width: 3.5,
        },
        Item::Shape {
            kind: ShapeKind::Ellipse,
            x: 356.0,
            y: 140.0,
            w: 190.0,
            h: 110.0,
            color: "#30d158".into(),
            width: 3.5,
        },
        Item::Text {
            x: 392.0,
            y: 176.0,
            text: "Refine".into(),
            color: "#1d7a38".into(),
            size: 24.0,
        },
        Item::Sticky {
            x: 600.0,
            y: 130.0,
            w: 190.0,
            h: 190.0,
            text: "Pan with the hand\ntool, scroll to zoom.\nDouble-click to edit."
                .into(),
            color: "#fff3a6".into(),
        },
        Item::Stroke {
            points: vec![
                (70.0, 330.0),
                (200.0, 306.0),
                (330.0, 336.0),
                (470.0, 300.0),
            ],
            color: "#ffd60a".into(),
            width: 22.0,
            highlighter: true,
        },
        Item::Text {
            x: 70.0,
            y: 296.0,
            text: "Highlight what matters".into(),
            color: "#1d1d1f".into(),
            size: 22.0,
        },
        Item::Sticky {
            x: 600.0,
            y: 356.0,
            w: 190.0,
            h: 150.0,
            text: "Export PNG from\nthe toolbar when\nready.".into(),
            color: "#ffd6dd".into(),
        },
    ];
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_all_items() {
        let store = Store {
            boards: vec![welcome_board(), Board::new("b2".into(), "Second".into())],
            current: 1,
        };
        let back = Store::from_json(&store.to_json()).unwrap();
        assert_eq!(back.boards.len(), 2);
        assert_eq!(back.current, 1);
        assert_eq!(back.boards[0].items.len(), store.boards[0].items.len());
        assert_eq!(back.boards[0].title, "Welcome");
        // Corrupt / empty stores are rejected, not half-loaded.
        assert!(Store::from_json(&serde_json::json!({"boards": []})).is_none());
        assert!(Store::from_json(&serde_json::Value::Null).is_none());
    }

    #[test]
    fn camera_round_trip_and_zoom_anchor() {
        let mut cam = Camera::default();
        let (sx, sy) = cam.to_screen(123.0, 456.0);
        let (wx, wy) = cam.to_world(sx, sy);
        assert!((wx - 123.0).abs() < 1e-9 && (wy - 456.0).abs() < 1e-9);
        let before = cam.to_world(300.0, 200.0);
        cam.zoom_at(300.0, 200.0, 2.0);
        let after = cam.to_world(300.0, 200.0);
        assert!((before.0 - after.0).abs() < 1e-9);
        assert!((before.1 - after.1).abs() < 1e-9);
        cam.zoom_at(0.0, 0.0, 1000.0);
        assert_eq!(cam.zoom, 6.0);
        cam.zoom_at(0.0, 0.0, 0.0001);
        assert_eq!(cam.zoom, 0.15);
    }

    #[test]
    fn hit_testing_topmost_and_strokes() {
        let mut b = Board::new("x".into(), "X".into());
        b.items.push(Item::Sticky {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
            text: "a".into(),
            color: "#fff3a6".into(),
        });
        b.items.push(Item::Stroke {
            points: vec![(0.0, 50.0), (100.0, 50.0)],
            color: "#000000".into(),
            width: 4.0,
            highlighter: false,
        });
        assert_eq!(b.hit(50.0, 50.0, 2.0), Some(1)); // stroke on top
        assert_eq!(b.hit(50.0, 20.0, 2.0), Some(0));
        assert_eq!(b.hit(500.0, 500.0, 2.0), None);
        // Segment distance clamps to endpoints.
        assert!(
            (point_segment_distance(-30.0, 50.0, (0.0, 50.0), (100.0, 50.0)) - 30.0).abs() < 1e-9
        );
    }

    #[test]
    fn history_undo_redo() {
        let mut h = History::default();
        let a = vec![Item::Text {
            x: 0.0,
            y: 0.0,
            text: "a".into(),
            color: "#000".into(),
            size: 20.0,
        }];
        let b: Vec<Item> = vec![];
        h.push(&b);
        assert!(h.can_undo() && !h.can_redo());
        assert_eq!(h.undo(&a), Some(b.clone()));
        assert!(h.can_redo());
        assert_eq!(h.redo(&b), Some(a.clone()));
        // A fresh push clears redo.
        h.undo(&a);
        h.push(&b);
        assert!(!h.can_redo());
    }

    #[test]
    fn simplify_and_bounds() {
        let pts = vec![(0.0, 0.0), (0.5, 0.0), (1.0, 0.0), (10.0, 0.0), (10.4, 0.0)];
        let s = simplify(&pts, 2.0);
        assert_eq!(s.first(), Some(&(0.0, 0.0)));
        assert_eq!(s.last(), Some(&(10.4, 0.0)));
        assert!(s.len() < pts.len());
        let board = welcome_board();
        let (x, y, w, h) = board.content_bounds(40.0);
        assert!(w > 700.0 && h > 400.0 && x < 60.0 && y < 40.0);
        let empty = Board::new("e".into(), "E".into());
        assert_eq!(empty.content_bounds(0.0), (0.0, 0.0, 800.0, 600.0));
    }

    #[test]
    fn translate_moves_every_kind() {
        let mut items = welcome_board().items;
        let before: Vec<_> = items.iter().map(|i| i.bounds()).collect();
        for item in items.iter_mut() {
            item.translate(10.0, -5.0);
        }
        for (item, b) in items.iter().zip(before.iter()) {
            let a = item.bounds();
            assert!((a.0 - b.0 - 10.0).abs() < 1e-9);
            assert!((a.1 - b.1 + 5.0).abs() < 1e-9);
        }
    }
}
