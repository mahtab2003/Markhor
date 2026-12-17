// SPDX-License-Identifier: GPL-3.0-or-later
//! Desktop-widget configuration (`widgets.toml`), shared by
//! Settings (the writer) and markhor-widgets (the consumer) so
//! the two can never disagree about defaults or about what an
//! empty selection means.
//!
//! Owner order 2026-12-17: "add options in settings to
//! disable / enable desktop widgets". Before this module the
//! only control was the Theme Editor chip row, and it could
//! not actually turn the widgets off: markhor-widgets treated
//! `widgets = []` as "unset" and fell back to Clock + Calendar,
//! while Settings assumed a missing file meant all five
//! widgets even though the consumer showed two. One model now
//! decides all of it:
//!
//! ```toml
//! enabled = true
//! widgets = ["clock", "calendar"]
//! ```
//!
//! * `enabled` (default `true`) is the master switch. Turning
//!   it off hides every desktop widget but KEEPS the selection,
//!   so turning it back on restores exactly the same stack.
//! * `widgets` is the selection, in stack order. A missing or
//!   non-array key means the built-in default (Clock, Calendar
//!   — what markhor-widgets always showed); an array is
//!   authoritative, including an empty one. Unknown names are
//!   dropped and duplicates collapse to their first position.
//! * Any other key in the file is carried through a save
//!   untouched, so a Settings toggle never eats a key another
//!   version (or the user) wrote.

/// Every desktop widget, `(config name, Settings label)`, in
/// canonical stack order. Settings paints one switch per row
/// and markhor-widgets maps the names to its card kinds, so a
/// new widget is added here first.
pub const KINDS: [(&str, &str); 5] = [
    ("clock", "Clock"),
    ("calendar", "Calendar"),
    ("weather", "Weather"),
    ("reminders", "Reminders"),
    ("upnext", "Up Next"),
];

/// Selection when `widgets.toml` has no `widgets` array: the
/// stack markhor-widgets showed before the Settings switches
/// existed, so an upgrade changes nothing on the desktop.
pub const DEFAULT_WIDGETS: [&str; 2] = ["clock", "calendar"];

/// Human-readable label for a config name ("Up Next", never
/// the raw `upnext` key); unknown names come back unchanged.
pub fn label(kind: &str) -> &str {
    KINDS
        .iter()
        .find(|(name, _)| *name == kind)
        .map(|(_, label)| *label)
        .unwrap_or(kind)
}

fn canonical_index(kind: &str) -> Option<usize> {
    KINDS.iter().position(|(name, _)| *name == kind)
}

#[derive(Debug, Clone, PartialEq)]
pub struct WidgetsConfig {
    /// Master switch: false hides the whole stack.
    pub enabled: bool,
    /// Selected widgets in stack order (kept while disabled).
    pub selected: Vec<String>,
    /// Keys this model does not own, preserved across a save.
    other: serde_json::Map<String, serde_json::Value>,
}

impl Default for WidgetsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            selected: DEFAULT_WIDGETS.iter().map(|s| s.to_string()).collect(),
            other: serde_json::Map::new(),
        }
    }
}

impl WidgetsConfig {
    pub fn from_value(value: &serde_json::Value) -> Self {
        let mut other = value.as_object().cloned().unwrap_or_default();
        let enabled = other
            .remove("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let selected = match other.remove("widgets") {
            // An array is the user's set, empty included: only
            // known names survive, each once, in file order.
            Some(serde_json::Value::Array(items)) => {
                let mut out: Vec<String> = Vec::new();
                for item in items {
                    if let Some(name) = item.as_str() {
                        if canonical_index(name).is_some() && !out.iter().any(|k| k == name) {
                            out.push(name.to_string());
                        }
                    }
                }
                out
            }
            // Missing (or not an array): never configured.
            _ => DEFAULT_WIDGETS.iter().map(|s| s.to_string()).collect(),
        };
        Self {
            enabled,
            selected,
            other,
        }
    }

    pub fn load_from(path: &std::path::Path) -> Self {
        Self::from_value(&crate::read_toml_json(path))
    }

    /// The live `~/.config/markhor/widgets.toml`.
    pub fn load() -> Self {
        Self::load_from(&crate::config_file("widgets.toml"))
    }

    pub fn to_value(&self) -> serde_json::Value {
        let mut obj = self.other.clone();
        obj.insert("enabled".into(), serde_json::json!(self.enabled));
        obj.insert("widgets".into(), serde_json::json!(self.selected));
        serde_json::Value::Object(obj)
    }

    pub fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        crate::write_toml_json(path, &self.to_value())
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&crate::config_file("widgets.toml"))
    }

    pub fn is_selected(&self, kind: &str) -> bool {
        self.selected.iter().any(|k| k == kind)
    }

    /// What the desktop actually shows: nothing while the
    /// master switch is off, whatever the selection is.
    pub fn effective(&self) -> &[String] {
        if self.enabled {
            &self.selected
        } else {
            &[]
        }
    }

    /// Flip the master switch; returns the new state. The
    /// selection is deliberately untouched.
    pub fn toggle_enabled(&mut self) -> bool {
        self.enabled = !self.enabled;
        self.enabled
    }

    /// Flip one widget in the selection; returns its new
    /// selected state, or `None` for an unknown name (nothing
    /// changes). A widget switched back on returns to its
    /// canonical place in the stack — appending it would put
    /// the Clock at the bottom after one off/on cycle — while
    /// the relative order of the widgets already there (which
    /// the user may have hand-edited) is kept.
    pub fn toggle_kind(&mut self, kind: &str) -> Option<bool> {
        let index = canonical_index(kind)?;
        if self.is_selected(kind) {
            self.selected.retain(|k| k != kind);
            return Some(false);
        }
        let at = self
            .selected
            .iter()
            .position(|k| canonical_index(k).unwrap_or(usize::MAX) > index)
            .unwrap_or(self.selected.len());
        self.selected.insert(at, kind.to_string());
        Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(text: &str) -> WidgetsConfig {
        WidgetsConfig::from_value(&serde_json::from_str(text).unwrap())
    }

    #[test]
    fn missing_file_is_the_historical_default() {
        // No file / no keys: master on, Clock + Calendar — the
        // stack markhor-widgets always showed, and now also
        // what Settings paints (it used to claim all five).
        let c = cfg("{}");
        assert!(c.enabled);
        assert_eq!(c.selected, ["clock", "calendar"]);
        assert_eq!(c.effective(), ["clock", "calendar"]);
        assert_eq!(WidgetsConfig::default(), c);
        // A non-array widgets key is "never configured", not
        // an empty desktop.
        assert_eq!(
            cfg(r#"{"widgets": "clock"}"#).selected,
            ["clock", "calendar"]
        );
        assert!(cfg(r#"{"enabled": "yes"}"#).enabled);
    }

    #[test]
    fn empty_selection_stays_empty() {
        // The pre-switch bug: [] fell back to Clock + Calendar,
        // so the widgets could not be turned off at all.
        let c = cfg(r#"{"widgets": []}"#);
        assert!(c.enabled);
        assert!(c.selected.is_empty());
        assert!(c.effective().is_empty());
    }

    #[test]
    fn master_off_hides_but_keeps_the_selection() {
        let mut c = cfg(r#"{"widgets": ["clock", "weather", "upnext"]}"#);
        assert_eq!(c.toggle_enabled(), false);
        assert!(c.effective().is_empty());
        assert_eq!(c.selected, ["clock", "weather", "upnext"]);
        // Choices can still be edited while off.
        assert_eq!(c.toggle_kind("calendar"), Some(true));
        assert!(c.effective().is_empty());
        assert_eq!(c.toggle_enabled(), true);
        assert_eq!(c.effective(), ["clock", "calendar", "weather", "upnext"]);
    }

    #[test]
    fn toggle_restores_canonical_place() {
        let mut c = cfg(r#"{"widgets": ["clock", "calendar", "weather"]}"#);
        assert_eq!(c.toggle_kind("clock"), Some(false));
        assert_eq!(c.selected, ["calendar", "weather"]);
        // Back on top, not appended under Weather.
        assert_eq!(c.toggle_kind("clock"), Some(true));
        assert_eq!(c.selected, ["clock", "calendar", "weather"]);
        // A hand-edited order keeps its relative order.
        let mut c = cfg(r#"{"widgets": ["upnext", "clock"]}"#);
        assert_eq!(c.toggle_kind("reminders"), Some(true));
        assert_eq!(c.selected, ["reminders", "upnext", "clock"]);
        // Unknown names change nothing.
        assert_eq!(c.toggle_kind("stocks"), None);
        assert_eq!(c.selected, ["reminders", "upnext", "clock"]);
    }

    #[test]
    fn file_order_unknowns_and_duplicates() {
        let c =
            cfg(r#"{"enabled": false, "widgets": ["weather", "bogus", "clock", "weather", 7]}"#);
        assert!(!c.enabled);
        assert_eq!(c.selected, ["weather", "clock"]);
        // An array of only unknown names is an empty set, not
        // a silent return to the defaults.
        assert!(cfg(r#"{"widgets": ["bogus"]}"#).selected.is_empty());
    }

    #[test]
    fn toml_round_trip_preserves_other_keys() {
        let path = std::env::temp_dir().join(format!(
            "markhor-widgets-cfg-test-{}.toml",
            std::process::id()
        ));
        let mut c = cfg(r#"{"widgets": ["clock"], "future_key": 3}"#);
        c.toggle_enabled();
        c.toggle_kind("upnext");
        c.save_to(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let back = WidgetsConfig::load_from(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(back, c, "written file was:\n{text}");
        assert!(text.contains("enabled = false"), "{text}");
        assert!(text.contains("future_key = 3"), "{text}");
        assert!(back.effective().is_empty());
        // Empty selection survives the file too.
        let empty = cfg(r#"{"enabled": true, "widgets": []}"#);
        empty.save_to(&path).unwrap();
        let back = WidgetsConfig::load_from(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(back, empty);
    }

    #[test]
    fn labels_are_human_readable() {
        assert_eq!(label("upnext"), "Up Next");
        assert_eq!(label("clock"), "Clock");
        assert_eq!(label("bogus"), "bogus");
        for (name, _) in KINDS {
            assert!(canonical_index(name).is_some());
        }
    }
}
