// SPDX-License-Identifier: GPL-3.0-or-later
//! Phase 6 i18n/RTL foundation (REDESIGN-2026-12-29 §7
//! Phase 6, queued final stage: Nastaleeq + Urdu/Arabic).
//!
//! What this is: locale detection from the standard POSIX
//! environment, layout-direction classification, mirroring
//! helpers for leading/trailing geometry, per-string
//! direction detection, and the font fallback chain that
//! puts Nastaleeq first for Urdu.
//!
//! What this is NOT (honest limits, stated in the Phase 6
//! report): no translated UI strings ship yet, apps do not
//! yet mirror their layouts through these helpers, and the
//! Nastaleeq font itself is not bundled — the chain names
//! system fonts ("Noto Nastaliq Urdu" first) and Pango
//! falls through to whatever Arabic-script font is
//! installed. Wiring order for the final stage: Settings →
//! Language & Region writes MARKHOR_LOCALE/LANG, render
//! picks the chain (done, markhor-render::make_layout),
//! then Settings/Minder/Markpad mirror via mirror_rect.

/// Layout direction for a locale or a string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Ltr,
    Rtl,
}

impl Direction {
    pub fn is_rtl(self) -> bool {
        matches!(self, Direction::Rtl)
    }
    /// Sign for leading-edge offsets: +1 LTR (leading =
    /// left), -1 RTL (leading = right).
    pub fn leading_sign(self) -> i32 {
        match self {
            Direction::Ltr => 1,
            Direction::Rtl => -1,
        }
    }
}

/// A parsed locale: language subtag (lowercase, 2-3
/// letters) plus optional region (uppercase). Script and
/// variant subtags are dropped — direction and font choice
/// key off the language for every locale Markhor targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locale {
    pub language: String,
    pub region: Option<String>,
}

impl Locale {
    pub fn direction(&self) -> Direction {
        direction_for_language(&self.language)
    }
    pub fn is_rtl(&self) -> bool {
        self.direction().is_rtl()
    }
}

/// Languages whose primary script is right-to-left.
/// (ur/ar/fa/ps/he/yi plus the smaller Arabic-script and
/// Hebrew-script languages a Linux locale can name.)
pub fn direction_for_language(language: &str) -> Direction {
    match language.to_ascii_lowercase().as_str() {
        "ur" | "ar" | "fa" | "ps" | "he" | "iw" | "yi" | "sd" | "ckb"
        | "ug" | "dv" | "ha" | "ks" | "ku" | "mzn" | "nqo" | "pnb"
        | "prs" | "rhg" | "skr" | "syr" | "bal" | "brh" | "lrc" => {
            Direction::Rtl
        }
        _ => Direction::Ltr,
    }
}

/// Parse a POSIX/BCP-47-ish locale name: "ur_PK.UTF-8",
/// "ar-EG", "en_US@latin", "C", "POSIX". Returns None for
/// the C/POSIX locales and unparseable values (caller
/// treats those as the default LTR English UI).
pub fn parse_locale(raw: &str) -> Option<Locale> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "C" || raw == "POSIX" {
        return None;
    }
    // Strip encoding (.UTF-8) and modifier (@latin).
    let base = raw.split(['.', '@']).next().unwrap_or("");
    let mut parts = base.split(['_', '-']);
    let language = parts.next()?.to_ascii_lowercase();
    if language.len() < 2
        || language.len() > 3
        || !language.bytes().all(|b| b.is_ascii_alphabetic())
    {
        return None;
    }
    if language == "c" {
        return None;
    }
    let region = parts.next().and_then(|r| {
        let r = r.to_ascii_uppercase();
        (r.len() == 2 && r.bytes().all(|b| b.is_ascii_alphabetic()))
            .then_some(r)
    });
    Some(Locale { language, region })
}

/// Locale from an environment lookup, POSIX precedence:
/// MARKHOR_LOCALE (Markhor's own override, written by
/// Settings → Language & Region in the final stage) >
/// LANGUAGE (first entry of the colon list) > LC_ALL >
/// LC_MESSAGES > LANG. Pure given the lookup.
pub fn locale_from_env(get: impl Fn(&str) -> Option<String>) -> Option<Locale> {
    if let Some(v) = get("MARKHOR_LOCALE") {
        if let Some(l) = parse_locale(&v) {
            return Some(l);
        }
    }
    if let Some(v) = get("LANGUAGE") {
        for entry in v.split(':') {
            if let Some(l) = parse_locale(entry) {
                return Some(l);
            }
        }
    }
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(v) = get(key) {
            if let Some(l) = parse_locale(&v) {
                return Some(l);
            }
        }
    }
    None
}

/// The process locale (env read once per call; locale does
/// not change under a running app — a language change
/// restarts the session, as on macOS).
pub fn current_locale() -> Option<Locale> {
    locale_from_env(|k| std::env::var(k).ok())
}

/// Layout direction for the process locale (LTR default).
pub fn current_direction() -> Direction {
    current_locale()
        .map(|l| l.direction())
        .unwrap_or(Direction::Ltr)
}

/// Mirror a rect's x inside a container of `container_w`
/// under RTL; identity under LTR. The one helper every
/// leading/trailing layout should route through instead
/// of hand-rolling `w - x - width` per app.
pub fn mirror_x(x: i32, w: i32, container_w: i32, dir: Direction) -> i32 {
    match dir {
        Direction::Ltr => x,
        Direction::Rtl => container_w - x - w,
    }
}

/// Mirror an (x, y, w, h) rect inside `container_w`.
pub fn mirror_rect(
    rect: (i32, i32, i32, i32),
    container_w: i32,
    dir: Direction,
) -> (i32, i32, i32, i32) {
    (mirror_x(rect.0, rect.2, container_w, dir), rect.1, rect.2, rect.3)
}

/// X of a leading-edge inset: `inset` from the left in
/// LTR, from the right (accounting for the item width) in
/// RTL. For sidebar rows, traffic-light groups, back
/// chevrons — anything anchored to the leading edge.
pub fn leading_x(inset: i32, item_w: i32, container_w: i32, dir: Direction) -> i32 {
    match dir {
        Direction::Ltr => inset,
        Direction::Rtl => container_w - inset - item_w,
    }
}

/// Direction of a string by its first strong character
/// (simplified UAX #9 P2/P3): Hebrew/Arabic-script ranges
/// are strong RTL, other alphabetic is strong LTR, digits
/// and punctuation are weak and skipped. None when the
/// string has no strong character (caller uses the locale
/// direction). Used for user content (file names, note
/// titles) inside an opposite-direction UI.
pub fn text_direction(text: &str) -> Option<Direction> {
    for ch in text.chars() {
        let cp = ch as u32;
        let rtl = matches!(cp,
            0x0590..=0x05FF   // Hebrew
            | 0x0600..=0x06FF // Arabic
            | 0x0700..=0x074F // Syriac
            | 0x0750..=0x077F // Arabic Supplement
            | 0x07C0..=0x07FF // NKo
            | 0x08A0..=0x08FF // Arabic Extended-A
            | 0xFB1D..=0xFDFF // Hebrew/Arabic presentation forms
            | 0xFE70..=0xFEFF);
        // R170: digits/punctuation inside RTL ranges are
        // weak (UAX #9) — Arabic-Indic digits alone must
        // not force RTL; only letters are strong.
        if rtl && ch.is_alphabetic() {
            return Some(Direction::Rtl);
        }
        if ch.is_alphabetic() {
            return Some(Direction::Ltr);
        }
    }
    None
}

/// Font fallback chain for a locale, as a Pango family
/// list ("A, B, C"): the user's UI family first for Latin,
/// then script fonts. Urdu puts Nastaleeq first (the
/// queued final stage's headline requirement — Naskh
/// rendering of Urdu is readable but wrong); other
/// Arabic-script languages put Naskh first with Nastaleeq
/// behind it; Hebrew gets its Noto face. The fonts are
/// system fonts, not bundled: if none is installed Pango
/// falls back to its own default for the script, which
/// still renders (tofu only when the system has no
/// Arabic-script font at all — the OS image ships Noto).
pub fn font_fallback_chain(locale: Option<&Locale>, ui_family: &str) -> String {
    let lang = locale.map(|l| l.language.as_str()).unwrap_or("en");
    let script: &[&str] = match lang {
        "ur" | "pnb" | "skr" => &[
            "Noto Nastaliq Urdu",
            "Noto Naskh Arabic",
            "Noto Sans Arabic",
        ],
        "ar" | "fa" | "ps" | "sd" | "ckb" | "ug" | "ks" | "prs" | "bal"
        | "brh" | "lrc" | "mzn" => &[
            "Noto Naskh Arabic",
            "Noto Sans Arabic",
            "Noto Nastaliq Urdu",
        ],
        "he" | "iw" | "yi" => &["Noto Sans Hebrew"],
        _ => &[],
    };
    if script.is_empty() {
        return ui_family.to_string();
    }
    let mut chain = String::from(ui_family);
    for f in script {
        chain.push_str(", ");
        chain.push_str(f);
    }
    chain
}

/// R29: script fallback chain chosen by the TEXT, not the
/// locale. An Urdu filename under an English locale used
/// only the UI family, so Pango/fontconfig picked whatever
/// Arabic face it liked (Naskh, not Nastaleeq) — the chain
/// existed but only engaged for RTL locales. Returns the
/// family unchanged for plain Latin text (common path).
/// True when the text contains Arabic-script characters
/// (Urdu/Arabic/Persian…). Nastaleeq line boxes are ~3.4x
/// the font size vs ~1.9x Latin, so fixed-height label
/// cells clip the second line — layout code uses this to
/// reserve real height (R29).
pub fn has_arabic_script(text: &str) -> bool {
    text.chars().any(|ch| matches!(ch as u32,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF
        | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF))
}

pub fn font_chain_for_text(text: &str, ui_family: &str) -> String {
    let mut arabic = false;
    let mut hebrew = false;
    for ch in text.chars() {
        match ch as u32 {
            0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF
            | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => arabic = true,
            0x0590..=0x05FF | 0xFB1D..=0xFB4F => hebrew = true,
            _ => {}
        }
        if arabic && hebrew {
            break;
        }
    }
    if !arabic && !hebrew {
        return ui_family.to_string();
    }
    // Urdu chain (Nastaleeq first) for Arabic script: the
    // owner's script; Naskh behind it covers Arabic proper.
    let mut chain = String::from(ui_family);
    if arabic {
        chain.push_str(", Noto Nastaliq Urdu, Noto Naskh Arabic, Noto Sans Arabic");
    }
    if hebrew {
        chain.push_str(", Noto Sans Hebrew");
    }
    chain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_posix_and_bcp47_locales() {
        assert_eq!(
            parse_locale("ur_PK.UTF-8"),
            Some(Locale { language: "ur".into(), region: Some("PK".into()) })
        );
        assert_eq!(
            parse_locale("ar-EG"),
            Some(Locale { language: "ar".into(), region: Some("EG".into()) })
        );
        assert_eq!(parse_locale("en_US@latin").unwrap().language, "en");
        assert_eq!(parse_locale("C"), None);
        assert_eq!(parse_locale("C.UTF-8"), None);
        assert_eq!(parse_locale("POSIX"), None);
        assert_eq!(parse_locale(""), None);
        assert_eq!(parse_locale("123"), None);
    }

    #[test]
    fn env_precedence_markhor_then_language_then_lc() {
        let env = |pairs: &[(&str, &str)]| {
            let pairs: Vec<(String, String)> =
                pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            move |k: &str| {
                pairs.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.clone())
            }
        };
        let l = locale_from_env(env(&[
            ("LANG", "en_US.UTF-8"),
            ("LC_MESSAGES", "ar_EG.UTF-8"),
            ("LANGUAGE", "ur_PK:en"),
            ("MARKHOR_LOCALE", "fa_IR"),
        ]))
        .unwrap();
        assert_eq!(l.language, "fa");
        let l = locale_from_env(env(&[
            ("LANG", "en_US.UTF-8"),
            ("LANGUAGE", "ur_PK:en"),
        ]))
        .unwrap();
        assert_eq!((l.language.as_str(), l.is_rtl()), ("ur", true));
        let l = locale_from_env(env(&[("LANG", "de_DE.UTF-8")])).unwrap();
        assert_eq!((l.language.as_str(), l.is_rtl()), ("de", false));
        assert_eq!(locale_from_env(env(&[("LANG", "C.UTF-8")])), None);
        assert_eq!(locale_from_env(env(&[])), None);
    }

    #[test]
    fn rtl_languages_and_mirroring() {
        for lang in ["ur", "ar", "fa", "ps", "he"] {
            assert_eq!(direction_for_language(lang), Direction::Rtl, "{lang}");
        }
        for lang in ["en", "de", "hi", "zh"] {
            assert_eq!(direction_for_language(lang), Direction::Ltr, "{lang}");
        }
        // Sidebar 220 at leading edge of a 920 window.
        assert_eq!(leading_x(0, 220, 920, Direction::Ltr), 0);
        assert_eq!(leading_x(0, 220, 920, Direction::Rtl), 700);
        // Traffic-light group inset 20, width 52.
        assert_eq!(leading_x(20, 52, 920, Direction::Rtl), 848);
        assert_eq!(mirror_rect((20, 10, 52, 12), 920, Direction::Rtl), (848, 10, 52, 12));
        assert_eq!(mirror_rect((20, 10, 52, 12), 920, Direction::Ltr), (20, 10, 52, 12));
        // Mirroring twice is identity.
        let r = mirror_rect((100, 0, 50, 10), 800, Direction::Rtl);
        assert_eq!(mirror_rect(r, 800, Direction::Rtl), (100, 0, 50, 10));
    }

    #[test]
    fn text_direction_first_strong_char() {
        assert_eq!(text_direction("Hello"), Some(Direction::Ltr));
        // Urdu (Arabic script) and Hebrew strings.
        assert_eq!(text_direction("\u{627}\u{631}\u{62F}\u{648}"), Some(Direction::Rtl));
        assert_eq!(text_direction("\u{5E9}\u{5DC}\u{5D5}\u{5DD}"), Some(Direction::Rtl));
        // Weak prefix (digits/punct) is skipped.
        assert_eq!(text_direction("123 \u{627}"), Some(Direction::Rtl));
        assert_eq!(text_direction("123 ..."), None);
        // Arabic-Indic digits are weak, not strong RTL.
        assert_eq!(text_direction("\u{661}\u{662}\u{663}"), None);
        assert_eq!(text_direction("\u{661} \u{627}"), Some(Direction::Rtl));
        assert_eq!(text_direction(""), None);
    }

    #[test]
    fn chain_by_text_content() {
        // Urdu text under any locale gets Nastaleeq chain.
        let c = font_chain_for_text("\u{627}\u{631}\u{62F}\u{648}", "Inter");
        assert!(c.starts_with("Inter, Noto Nastaliq Urdu"), "{c}");
        // Mixed Latin + Urdu filename too.
        assert!(font_chain_for_text("notes-\u{627}.txt", "Inter")
            .contains("Nastaliq"));
        assert!(font_chain_for_text("\u{5E9}\u{5DC}\u{5D5}\u{5DD}", "Inter")
            .contains("Hebrew"));
        assert_eq!(font_chain_for_text("plain.txt", "Inter"), "Inter");
        assert_eq!(font_chain_for_text("", "Inter"), "Inter");
    }

    #[test]
    fn nastaleeq_first_for_urdu() {
        let ur = parse_locale("ur_PK.UTF-8").unwrap();
        let chain = font_fallback_chain(Some(&ur), "Inter");
        assert_eq!(chain, "Inter, Noto Nastaliq Urdu, Noto Naskh Arabic, Noto Sans Arabic");
        let ar = parse_locale("ar_EG").unwrap();
        assert!(font_fallback_chain(Some(&ar), "Inter")
            .starts_with("Inter, Noto Naskh Arabic"));
        let en = parse_locale("en_US").unwrap();
        assert_eq!(font_fallback_chain(Some(&en), "Inter"), "Inter");
        assert_eq!(font_fallback_chain(None, "Inter"), "Inter");
    }
}
