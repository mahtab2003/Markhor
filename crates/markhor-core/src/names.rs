// SPDX-License-Identifier: GPL-3.0-or-later
//! v0.0.228 (owner round 2 slice 5, audit C §3):
//! human-readable names. Friendly name primary, raw
//! code only as secondary detail — never a button
//! label or row title. iso-codes is absent on the
//! target, so a compact ISO 639 / ISO 3166 table is
//! embedded here (countries generated once from the
//! public-domain tzdb iso3166.tab; no runtime dep).
//! zone.tab / evdev.lst are read from the system
//! where present. Pure formatters are unit-tested;
//! the few runtime lookups cache after first use so
//! painters never respawn subprocesses per band.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// ISO 639-1 (+ common 639-2/3 locale codes).
pub const LANGUAGES: &[(&str, &str)] = &[
    ("aa", "Afar"), ("ab", "Abkhazian"), ("af", "Afrikaans"),
    ("agr", "Aguaruna"), ("ak", "Akan"), ("am", "Amharic"),
    ("an", "Aragonese"), ("ar", "Arabic"), ("as", "Assamese"),
    ("ast", "Asturian"), ("ay", "Aymara"), ("az", "Azerbaijani"),
    ("be", "Belarusian"), ("bem", "Bemba"), ("ber", "Berber"),
    ("bg", "Bulgarian"), ("bh", "Bihari"), ("bi", "Bislama"),
    ("bn", "Bengali"), ("bo", "Tibetan"), ("br", "Breton"),
    ("bs", "Bosnian"), ("byn", "Blin"), ("ca", "Catalan"),
    ("ce", "Chechen"), ("ch", "Chamorro"), ("ckb", "Central Kurdish"),
    ("co", "Corsican"), ("crh", "Crimean Tatar"), ("cs", "Czech"),
    ("csb", "Kashubian"), ("cu", "Church Slavic"), ("cv", "Chuvash"),
    ("cy", "Welsh"), ("da", "Danish"), ("de", "German"),
    ("doi", "Dogri"), ("dv", "Divehi"), ("dz", "Dzongkha"),
    ("el", "Greek"), ("en", "English"), ("eo", "Esperanto"),
    ("es", "Spanish"), ("et", "Estonian"), ("eu", "Basque"),
    ("fa", "Persian"), ("ff", "Fulah"), ("fi", "Finnish"),
    ("fil", "Filipino"), ("fj", "Fijian"), ("fo", "Faroese"),
    ("fr", "French"), ("fur", "Friulian"), ("fy", "Western Frisian"),
    ("ga", "Irish"), ("gd", "Scottish Gaelic"), ("gez", "Geez"),
    ("gl", "Galician"), ("gu", "Gujarati"), ("gv", "Manx"),
    ("ha", "Hausa"), ("hak", "Hakka Chinese"), ("he", "Hebrew"),
    ("hi", "Hindi"), ("hne", "Chhattisgarhi"), ("hr", "Croatian"),
    ("hsb", "Upper Sorbian"), ("ht", "Haitian"), ("hu", "Hungarian"),
    ("hy", "Armenian"), ("ia", "Interlingua"), ("id", "Indonesian"),
    ("ig", "Igbo"), ("ik", "Inupiaq"), ("is", "Icelandic"),
    ("it", "Italian"), ("iu", "Inuktitut"), ("ja", "Japanese"),
    ("ka", "Georgian"), ("kab", "Kabyle"), ("kk", "Kazakh"),
    ("kl", "Kalaallisut"), ("km", "Khmer"), ("kn", "Kannada"),
    ("ko", "Korean"), ("kok", "Konkani"), ("ks", "Kashmiri"),
    ("ku", "Kurdish"), ("kw", "Cornish"), ("ky", "Kyrgyz"),
    ("la", "Latin"), ("lb", "Luxembourgish"), ("lg", "Ganda"),
    ("li", "Limburgish"), ("lij", "Ligurian"), ("ln", "Lingala"),
    ("lo", "Lao"), ("lt", "Lithuanian"), ("lv", "Latvian"),
    ("lzh", "Literary Chinese"), ("mag", "Magahi"), ("mai", "Maithili"),
    ("mg", "Malagasy"), ("mhr", "Eastern Mari"), ("mi", "Maori"),
    ("mk", "Macedonian"), ("ml", "Malayalam"), ("mn", "Mongolian"),
    ("mni", "Manipuri"), ("mr", "Marathi"), ("ms", "Malay"),
    ("mt", "Maltese"), ("my", "Burmese"), ("nan", "Min Nan Chinese"),
    ("nb", "Norwegian Bokmål"), ("nds", "Low German"), ("ne", "Nepali"),
    ("nhn", "Central Nahuatl"), ("niu", "Niuean"), ("nl", "Dutch"),
    ("nn", "Norwegian Nynorsk"), ("no", "Norwegian"), ("nr", "South Ndebele"),
    ("nso", "Northern Sotho"), ("oc", "Occitan"), ("om", "Oromo"),
    ("or", "Odia"), ("os", "Ossetian"), ("pa", "Punjabi"),
    ("pap", "Papiamento"), ("pl", "Polish"), ("ps", "Pashto"),
    ("pt", "Portuguese"), ("qu", "Quechua"), ("quz", "Cusco Quechua"),
    ("raj", "Rajasthani"), ("ro", "Romanian"), ("ru", "Russian"),
    ("rw", "Kinyarwanda"), ("sa", "Sanskrit"), ("sat", "Santali"),
    ("sc", "Sardinian"), ("sd", "Sindhi"), ("se", "Northern Sami"),
    ("shs", "Shuswap"), ("si", "Sinhala"), ("sid", "Sidamo"),
    ("sk", "Slovak"), ("sl", "Slovenian"), ("sm", "Samoan"),
    ("so", "Somali"), ("sq", "Albanian"), ("sr", "Serbian"),
    ("ss", "Swati"), ("st", "Southern Sotho"), ("su", "Sundanese"),
    ("sv", "Swedish"), ("sw", "Swahili"), ("szl", "Silesian"),
    ("ta", "Tamil"), ("tcy", "Tulu"), ("te", "Telugu"),
    ("tg", "Tajik"), ("th", "Thai"), ("the", "Tharu"),
    ("ti", "Tigrinya"), ("tig", "Tigre"), ("tk", "Turkmen"),
    ("tl", "Tagalog"), ("tn", "Tswana"), ("to", "Tongan"),
    ("tr", "Turkish"), ("ts", "Tsonga"), ("tt", "Tatar"),
    ("ug", "Uyghur"), ("uk", "Ukrainian"), ("unm", "Unami"),
    ("ur", "Urdu"), ("uz", "Uzbek"), ("ve", "Venda"),
    ("vi", "Vietnamese"), ("wa", "Walloon"), ("wae", "Walser"),
    ("wal", "Wolaitta"), ("wo", "Wolof"), ("xh", "Xhosa"),
    ("yi", "Yiddish"), ("yo", "Yoruba"), ("yue", "Cantonese"),
    ("zh", "Chinese"), ("zu", "Zulu"),
];

/// ISO 3166 alpha-2 (generated from tzdb iso3166.tab).
pub const COUNTRIES: &[(&str, &str)] = &[
    ("AD", "Andorra"),
    ("AE", "United Arab Emirates"),
    ("AF", "Afghanistan"),
    ("AG", "Antigua & Barbuda"),
    ("AI", "Anguilla"),
    ("AL", "Albania"),
    ("AM", "Armenia"),
    ("AO", "Angola"),
    ("AQ", "Antarctica"),
    ("AR", "Argentina"),
    ("AS", "Samoa (American)"),
    ("AT", "Austria"),
    ("AU", "Australia"),
    ("AW", "Aruba"),
    ("AX", "Åland Islands"),
    ("AZ", "Azerbaijan"),
    ("BA", "Bosnia & Herzegovina"),
    ("BB", "Barbados"),
    ("BD", "Bangladesh"),
    ("BE", "Belgium"),
    ("BF", "Burkina Faso"),
    ("BG", "Bulgaria"),
    ("BH", "Bahrain"),
    ("BI", "Burundi"),
    ("BJ", "Benin"),
    ("BL", "St Barthelemy"),
    ("BM", "Bermuda"),
    ("BN", "Brunei"),
    ("BO", "Bolivia"),
    ("BQ", "Caribbean NL"),
    ("BR", "Brazil"),
    ("BS", "Bahamas"),
    ("BT", "Bhutan"),
    ("BV", "Bouvet Island"),
    ("BW", "Botswana"),
    ("BY", "Belarus"),
    ("BZ", "Belize"),
    ("CA", "Canada"),
    ("CC", "Cocos (Keeling) Islands"),
    ("CD", "Congo (Dem. Rep.)"),
    ("CF", "Central African Rep."),
    ("CG", "Congo (Rep.)"),
    ("CH", "Switzerland"),
    ("CI", "Côte d’Ivoire"),
    ("CK", "Cook Islands"),
    ("CL", "Chile"),
    ("CM", "Cameroon"),
    ("CN", "China"),
    ("CO", "Colombia"),
    ("CR", "Costa Rica"),
    ("CU", "Cuba"),
    ("CV", "Cape Verde"),
    ("CW", "Curaçao"),
    ("CX", "Christmas Island"),
    ("CY", "Cyprus"),
    ("CZ", "Czech Republic"),
    ("DE", "Germany"),
    ("DJ", "Djibouti"),
    ("DK", "Denmark"),
    ("DM", "Dominica"),
    ("DO", "Dominican Republic"),
    ("DZ", "Algeria"),
    ("EC", "Ecuador"),
    ("EE", "Estonia"),
    ("EG", "Egypt"),
    ("EH", "Western Sahara"),
    ("ER", "Eritrea"),
    ("ES", "Spain"),
    ("ET", "Ethiopia"),
    ("FI", "Finland"),
    ("FJ", "Fiji"),
    ("FK", "Falkland Islands"),
    ("FM", "Micronesia"),
    ("FO", "Faroe Islands"),
    ("FR", "France"),
    ("GA", "Gabon"),
    ("GB", "United Kingdom"),
    ("GD", "Grenada"),
    ("GE", "Georgia"),
    ("GF", "French Guiana"),
    ("GG", "Guernsey"),
    ("GH", "Ghana"),
    ("GI", "Gibraltar"),
    ("GL", "Greenland"),
    ("GM", "Gambia"),
    ("GN", "Guinea"),
    ("GP", "Guadeloupe"),
    ("GQ", "Equatorial Guinea"),
    ("GR", "Greece"),
    ("GS", "South Georgia & the South Sandwich Islands"),
    ("GT", "Guatemala"),
    ("GU", "Guam"),
    ("GW", "Guinea-Bissau"),
    ("GY", "Guyana"),
    ("HK", "Hong Kong"),
    ("HM", "Heard Island & McDonald Islands"),
    ("HN", "Honduras"),
    ("HR", "Croatia"),
    ("HT", "Haiti"),
    ("HU", "Hungary"),
    ("ID", "Indonesia"),
    ("IE", "Ireland"),
    ("IL", "Israel"),
    ("IM", "Isle of Man"),
    ("IN", "India"),
    ("IO", "British Indian Ocean Territory"),
    ("IQ", "Iraq"),
    ("IR", "Iran"),
    ("IS", "Iceland"),
    ("IT", "Italy"),
    ("JE", "Jersey"),
    ("JM", "Jamaica"),
    ("JO", "Jordan"),
    ("JP", "Japan"),
    ("KE", "Kenya"),
    ("KG", "Kyrgyzstan"),
    ("KH", "Cambodia"),
    ("KI", "Kiribati"),
    ("KM", "Comoros"),
    ("KN", "St Kitts & Nevis"),
    ("KP", "Korea (North)"),
    ("KR", "Korea (South)"),
    ("KW", "Kuwait"),
    ("KY", "Cayman Islands"),
    ("KZ", "Kazakhstan"),
    ("LA", "Laos"),
    ("LB", "Lebanon"),
    ("LC", "St Lucia"),
    ("LI", "Liechtenstein"),
    ("LK", "Sri Lanka"),
    ("LR", "Liberia"),
    ("LS", "Lesotho"),
    ("LT", "Lithuania"),
    ("LU", "Luxembourg"),
    ("LV", "Latvia"),
    ("LY", "Libya"),
    ("MA", "Morocco"),
    ("MC", "Monaco"),
    ("MD", "Moldova"),
    ("ME", "Montenegro"),
    ("MF", "St Martin (French)"),
    ("MG", "Madagascar"),
    ("MH", "Marshall Islands"),
    ("MK", "North Macedonia"),
    ("ML", "Mali"),
    ("MM", "Myanmar (Burma)"),
    ("MN", "Mongolia"),
    ("MO", "Macau"),
    ("MP", "Northern Mariana Islands"),
    ("MQ", "Martinique"),
    ("MR", "Mauritania"),
    ("MS", "Montserrat"),
    ("MT", "Malta"),
    ("MU", "Mauritius"),
    ("MV", "Maldives"),
    ("MW", "Malawi"),
    ("MX", "Mexico"),
    ("MY", "Malaysia"),
    ("MZ", "Mozambique"),
    ("NA", "Namibia"),
    ("NC", "New Caledonia"),
    ("NE", "Niger"),
    ("NF", "Norfolk Island"),
    ("NG", "Nigeria"),
    ("NI", "Nicaragua"),
    ("NL", "Netherlands"),
    ("NO", "Norway"),
    ("NP", "Nepal"),
    ("NR", "Nauru"),
    ("NU", "Niue"),
    ("NZ", "New Zealand"),
    ("OM", "Oman"),
    ("PA", "Panama"),
    ("PE", "Peru"),
    ("PF", "French Polynesia"),
    ("PG", "Papua New Guinea"),
    ("PH", "Philippines"),
    ("PK", "Pakistan"),
    ("PL", "Poland"),
    ("PM", "St Pierre & Miquelon"),
    ("PN", "Pitcairn"),
    ("PR", "Puerto Rico"),
    ("PS", "Palestine"),
    ("PT", "Portugal"),
    ("PW", "Palau"),
    ("PY", "Paraguay"),
    ("QA", "Qatar"),
    ("RE", "Réunion"),
    ("RO", "Romania"),
    ("RS", "Serbia"),
    ("RU", "Russia"),
    ("RW", "Rwanda"),
    ("SA", "Saudi Arabia"),
    ("SB", "Solomon Islands"),
    ("SC", "Seychelles"),
    ("SD", "Sudan"),
    ("SE", "Sweden"),
    ("SG", "Singapore"),
    ("SH", "St Helena"),
    ("SI", "Slovenia"),
    ("SJ", "Svalbard & Jan Mayen"),
    ("SK", "Slovakia"),
    ("SL", "Sierra Leone"),
    ("SM", "San Marino"),
    ("SN", "Senegal"),
    ("SO", "Somalia"),
    ("SR", "Suriname"),
    ("SS", "South Sudan"),
    ("ST", "Sao Tome & Principe"),
    ("SV", "El Salvador"),
    ("SX", "St Maarten (Dutch)"),
    ("SY", "Syria"),
    ("SZ", "Eswatini (Swaziland)"),
    ("TC", "Turks & Caicos Is"),
    ("TD", "Chad"),
    ("TF", "French S. Terr."),
    ("TG", "Togo"),
    ("TH", "Thailand"),
    ("TJ", "Tajikistan"),
    ("TK", "Tokelau"),
    ("TL", "East Timor"),
    ("TM", "Turkmenistan"),
    ("TN", "Tunisia"),
    ("TO", "Tonga"),
    ("TR", "Turkey"),
    ("TT", "Trinidad & Tobago"),
    ("TV", "Tuvalu"),
    ("TW", "Taiwan"),
    ("TZ", "Tanzania"),
    ("UA", "Ukraine"),
    ("UG", "Uganda"),
    ("UM", "US minor outlying islands"),
    ("US", "United States"),
    ("UY", "Uruguay"),
    ("UZ", "Uzbekistan"),
    ("VA", "Vatican City"),
    ("VC", "St Vincent"),
    ("VE", "Venezuela"),
    ("VG", "Virgin Islands (UK)"),
    ("VI", "Virgin Islands (US)"),
    ("VN", "Vietnam"),
    ("VU", "Vanuatu"),
    ("WF", "Wallis & Futuna"),
    ("WS", "Samoa (western)"),
    ("YE", "Yemen"),
    ("YT", "Mayotte"),
    ("ZA", "South Africa"),
    ("ZM", "Zambia"),
    ("ZW", "Zimbabwe"),
];

pub fn language_name(code: &str) -> Option<&'static str> {
    let c = code.trim().to_lowercase();
    LANGUAGES.iter().find(|(k, _)| *k == c).map(|(_, v)| *v)
}

pub fn country_name(code: &str) -> Option<&'static str> {
    let c = code.trim().to_uppercase();
    COUNTRIES.iter().find(|(k, _)| *k == c).map(|(_, v)| *v)
}

/// Locale modifier (@euro, @latin…) friendly word.
fn modifier_name(m: &str) -> Option<&'static str> {
    Some(match m.to_lowercase().as_str() {
        "euro" => "Euro",
        "latin" => "Latin script",
        "cyrillic" => "Cyrillic script",
        "devanagari" => "Devanagari script",
        "valencia" => "Valencian",
        "shaw" => "Shavian script",
        "iqtelif" => "Iqtelif script",
        "saaho" => "Saaho",
        _ => return None,
    })
}

/// "en_US.UTF-8" -> "English (United States)";
/// "C.UTF-8"/"C"/"POSIX" -> "System default (English)";
/// "ur_PK.utf8" -> "Urdu (Pakistan)"; unknown language
/// code keeps the code visible but never alone when a
/// territory is known. Pure.
pub fn locale_friendly(code: &str) -> String {
    let raw = code.trim();
    if raw.is_empty() {
        return "System default (English)".into();
    }
    let (base, modifier) = match raw.split_once('@') {
        Some((b, m)) => (b, Some(m)),
        None => (raw, None),
    };
    let base = base.split('.').next().unwrap_or(base);
    if matches!(base, "C" | "POSIX") {
        return "System default (English)".into();
    }
    let (lang, territory) = match base.split_once('_') {
        Some((l, t)) => (l, Some(t)),
        None => (base, None),
    };
    let lang_name = language_name(lang)
        .map(|s| s.to_string())
        .unwrap_or_else(|| lang.to_string());
    let mut out = lang_name;
    let mut parts: Vec<String> = Vec::new();
    if let Some(t) = territory {
        // Territory may carry a script subtag (zh_Hans_CN
        // style in some lists): take the 2-letter part.
        let terr = t.split('_').last().unwrap_or(t);
        if let Some(c) = country_name(terr) {
            parts.push(c.to_string());
        } else if terr.len() == 2 {
            parts.push(terr.to_uppercase());
        }
    }
    if let Some(m) = modifier {
        if let Some(name) = modifier_name(m) {
            parts.push(name.to_string());
        }
    }
    if !parts.is_empty() {
        out = format!("{} ({})", out, parts.join(", "));
    }
    out
}

/// zone.tab rows: (zone, country code). Pure.
pub fn parse_zone_tab(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() >= 3 {
                Some((f[2].trim().to_string(), f[0].trim().to_string()))
            } else {
                None
            }
        })
        .collect()
}

/// "+0500" (date +%z) -> "UTC+05:00". Pure.
pub fn utc_offset_friendly(z: &str) -> Option<String> {
    let z = z.trim();
    let (sign, digits) = z.split_at(1.min(z.len()));
    if !(sign == "+" || sign == "-") || digits.len() != 4
        || !digits.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    if digits == "0000" {
        return Some("UTC".into());
    }
    Some(format!("UTC{}{}:{}", sign, &digits[..2], &digits[2..]))
}

/// Friendly zone label from parts. Pure:
/// ("Asia/Karachi", Some("PK"), Some("UTC+05:00")) ->
/// "Karachi, Pakistan — UTC+05:00". Etc/GMT±n inverts
/// the sign (POSIX convention) and says so.
pub fn timezone_friendly_with(
    zone: &str,
    country: Option<&str>,
    offset: Option<&str>,
) -> String {
    let zone = zone.trim();
    if zone.is_empty() {
        return "System default".into();
    }
    if zone == "UTC" || zone == "Etc/UTC" || zone == "Etc/GMT" {
        return "UTC (no daylight saving)".into();
    }
    if let Some(rest) = zone.strip_prefix("Etc/GMT") {
        if let Ok(n) = rest.parse::<i32>() {
            // Etc/GMT+5 means UTC-05:00.
            let off = -n;
            return format!(
                "UTC{:+03}:00 (no daylight saving)",
                off
            );
        }
    }
    let city = zone
        .rsplit('/')
        .next()
        .unwrap_or(zone)
        .replace('_', " ");
    let mut out = city;
    if let Some(cc) = country {
        if let Some(name) = country_name(cc) {
            out = format!("{}, {}", out, name);
        }
    }
    if let Some(off) = offset {
        if !off.is_empty() {
            out = format!("{} — {}", out, off);
        }
    }
    out
}

fn zone_tab() -> &'static Vec<(String, String)> {
    static TAB: OnceLock<Vec<(String, String)>> = OnceLock::new();
    TAB.get_or_init(|| {
        std::fs::read_to_string("/usr/share/zoneinfo/zone.tab")
            .map(|t| parse_zone_tab(&t))
            .unwrap_or_default()
    })
}

/// Current UTC offset for a zone, cached per zone
/// (one `date` spawn per zone per process, never
/// per paint).
fn zone_offset(zone: &str) -> Option<String> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock() {
        if let Some(v) = map.get(zone) {
            return v.clone();
        }
    }
    let out = crate::run_command_timeout(
        std::process::Command::new("date").arg("+%z").env("TZ", zone),
        crate::COMMAND_TIMEOUT,
    )
    .ok()
        .and_then(|o| {
            utc_offset_friendly(&String::from_utf8_lossy(&o.stdout))
        });
    if let Ok(mut map) = cache.lock() {
        map.insert(zone.to_string(), out.clone());
    }
    out
}

/// Runtime friendly zone label (zone.tab + cached
/// offset). Raw zone stays the caller's detail line.
pub fn timezone_friendly(zone: &str) -> String {
    let country = zone_tab()
        .iter()
        .find(|(z, _)| z == zone)
        .map(|(_, c)| c.as_str());
    let offset = zone_offset(zone);
    timezone_friendly_with(zone, country, offset.as_deref())
}

/// Title-case a hyphen/underscore/space name:
/// "aurora-dark" -> "Aurora Dark". A name with no
/// separator is returned as-is ("WhiteSur" stays).
/// Pure.
pub fn prettify_name(raw: &str) -> String {
    let raw = raw.trim();
    if !raw.contains(['-', '_', ' ']) {
        return raw.to_string();
    }
    raw.split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => {
                    first.to_uppercase().collect::<String>()
                        + &chars.as_str().to_lowercase()
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Window class/instance -> the app name a person
/// recognises (switcher, panel, dock). Markhor apps set
/// instance=markhor-<app> with a generic class, and their
/// window titles are document/folder names — labelling a
/// switcher by title made two Minder windows read as two
/// unrelated folders and Settings read as its page name
/// (round-2 audit). Pure.
pub fn app_friendly(class: &str, instance: &str, title: &str) -> String {
    for raw in [instance, class] {
        let key = raw.trim().to_lowercase();
        let name = match key.as_str() {
            "markhor-files" => "Minder",
            "markhor-settings" | "settings" => "System Settings",
            "markhor-launcher" => "Markpad",
            "markhor-search" => "Moonlight",
            "markhor-store" => "Markhor Store",
            "markhor-stickies" => "Sticky Notes",
            "markhor-voicememos" => "Voice Notes",
            "markhor-terminal" | "xfce4-terminal" => "Terminal",
            "markhor-mail" | "mail" => "Mail",
            "markhor-control" => "Control Hub",
            "markhor-notify" => "Notice Center",
            "markhor-widgets" => "Desktop Widgets",
            // First-party apps via appkit set WM_CLASS to the
            // bare app id (notes/music/weather/...).
            "files" => "Minder",
            "launcher" => "Markpad",
            "search" => "Moonlight",
            "store" => "Markhor Store",
            "stickies" => "Sticky Notes",
            "voicememos" => "Voice Notes",
            "control" => "Control Hub",
            "notify" => "Notice Center",
            "widgets" => "Desktop Widgets",
            "notes" => "Notes",
            "music" => "Music",
            "weather" => "Weather",
            "player" => "Player",
            "calculator" => "Calculator",
            "calendar" => "Calendar",
            "clock" => "Clock",
            "contacts" => "Contacts",
            "photos" => "Photos",
            "preview" => "Preview",
            "reminders" => "Reminders",
            "maps" => "Maps",
            "fonts" => "Fonts",
            "podcasts" => "Podcasts",
            "screenshot" => "Screenshot",
            _ => "",
        };
        if !name.is_empty() {
            return name.into();
        }
        if let Some(rest) = key.strip_prefix("markhor-") {
            if !rest.is_empty() {
                // Title-case: markhor-notes -> Notes (the
                // switcher showed lowercase "notes").
                let pretty = prettify_name(rest);
                let mut chars = pretty.chars();
                return match chars.next() {
                    Some(first) => first.to_uppercase()
                        .collect::<String>() + chars.as_str(),
                    None => pretty,
                };
            }
        }
    }
    let cap = |raw: &str| {
        let pretty = prettify_name(raw);
        let mut chars = pretty.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>()
                + chars.as_str(),
            None => pretty,
        }
    };
    let class = class.trim();
    if !class.is_empty() {
        return cap(class);
    }
    let instance = instance.trim();
    if !instance.is_empty() {
        return cap(instance);
    }
    let title = title.trim();
    if title.is_empty() { "App".into() } else { title.into() }
}

/// Switcher cell labels for (class, instance, title)
/// windows: the app name, disambiguated only where the
/// same app appears more than once — by its window title
/// when titles differ, else by a (2)/(3) suffix so two
/// identical entries are never indistinguishable. Pure.
pub fn switcher_labels(windows: &[(&str, &str, &str)]) -> Vec<String> {
    let apps: Vec<String> = windows.iter()
        .map(|(c, i, t)| app_friendly(c, i, t)).collect();
    let mut seen: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    windows.iter().enumerate().map(|(idx, (_, _, title))| {
        let app = &apps[idx];
        let count = apps.iter().filter(|a| *a == app).count();
        if count <= 1 {
            return app.clone();
        }
        let title = title.trim();
        let same_title = windows.iter().enumerate()
            .filter(|(j, (_, _, t2))| &apps[*j] == app
                && t2.trim() == title).count();
        if !title.is_empty() && title != app && same_title <= 1 {
            return format!("{app} — {title}");
        }
        let n = seen.entry(format!("{app}|{title}")).or_insert(0);
        *n += 1;
        if *n <= 1 { app.clone() } else { format!("{app} ({n})") }
    }).collect()
}

/// "aurora-dark.png" -> "Aurora Dark". Pure.
pub fn wallpaper_friendly(file_name: &str) -> String {
    let stem = file_name
        .rsplit_once('.')
        .map(|(s, _)| s)
        .filter(|s| !s.is_empty())
        .unwrap_or(file_name);
    let pretty = prettify_name(stem);
    if pretty.is_empty() {
        file_name.to_string()
    } else {
        pretty
    }
}

/// index.theme `Name=` for an icon/cursor theme dir,
/// searched in the standard locations; falls back to
/// the prettified directory name. Cached per name.
pub fn theme_friendly(name: &str) -> String {
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock() {
        if let Some(v) = map.get(name) {
            return v.clone();
        }
    }
    let mut dirs: Vec<std::path::PathBuf> =
        vec!["/usr/share/icons".into()];
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(format!("{}/.local/share/icons", home).into());
        dirs.push(format!("{}/.icons", home).into());
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
        {
            dirs.push(d.join("assets/icons"));
            dirs.push(d.join("assets/cursors"));
        }
    }
    // An icon pack and a cursor set can share a name
    // (WhiteSur): the cursor index.theme Name
    // ("WhiteSur Cursors") must not label the icon
    // pack. Prefer non-cursor dirs; use a cursor dir
    // only when no icon dir of that name exists.
    let has_icon_dir = dirs.iter()
        .any(|d| !d.ends_with("cursors") && d.join(name).is_dir());
    let mut found: Option<String> = None;
    for dir in dirs.iter()
        .filter(|d| !(has_icon_dir && d.ends_with("cursors")))
    {
        let index = dir.join(name).join("index.theme");
        if let Ok(text) = std::fs::read_to_string(&index) {
            for line in text.lines() {
                if let Some(v) = line.trim().strip_prefix("Name=") {
                    let v = v.trim();
                    if !v.is_empty() {
                        found = Some(v.to_string());
                        break;
                    }
                }
            }
        }
        if found.is_some() {
            break;
        }
    }
    let out = found.unwrap_or_else(|| prettify_name(name));
    if let Ok(mut map) = cache.lock() {
        map.insert(name.to_string(), out.clone());
    }
    out
}

/// Power profile id -> friendly. Pure.
pub fn power_profile_friendly(id: &str) -> String {
    match id.trim() {
        "power-saver" => "Power Saver".into(),
        "balanced" => "Balanced".into(),
        "performance" => "Performance".into(),
        "" => "Unknown".into(),
        other => prettify_name(other),
    }
}

/// Battery sysfs `status` -> friendly. Raw values
/// ("Not charging", "Unknown", vendor strings) must
/// never reach the Battery page verbatim. Pure.
pub fn battery_status_friendly(raw: &str) -> String {
    match raw.trim() {
        "Charging" => "Charging".into(),
        "Discharging" => "On battery".into(),
        "Full" => "Fully charged".into(),
        "Not charging" => "Plugged in, not charging".into(),
        "" | "Unknown" => "Battery state unknown".into(),
        other => prettify_name(other),
    }
}

/// Battery sysfs `technology` -> friendly. Pure.
pub fn battery_technology_friendly(raw: &str) -> String {
    match raw.trim() {
        "Li-ion" | "LiIon" | "LION" => "Lithium-ion".into(),
        "Li-poly" | "LiPo" | "LIP" => "Lithium polymer".into(),
        "NiMH" => "Nickel-metal hydride".into(),
        "NiCd" => "Nickel-cadmium".into(),
        "" | "Unknown" => String::new(),
        other => other.to_string(),
    }
}

/// Battery sysfs `manufacturer` -> friendly. Vendors
/// report terse codes (LGC, SMP, SDI…); known codes
/// expand, anything else is shown as reported rather
/// than invented. Pure.
pub fn battery_manufacturer_friendly(raw: &str) -> String {
    match raw.trim() {
        "LGC" => "LG Chem".into(),
        "SMP" => "Simplo".into(),
        "SDI" => "Samsung SDI".into(),
        "PAN" | "Panasonic" => "Panasonic".into(),
        "SONY" | "Sony" => "Sony".into(),
        "BYD" => "BYD".into(),
        "ATL" => "Amperex".into(),
        "COSMX" => "Cosmx".into(),
        "SANYO" => "Sanyo".into(),
        "Unknown" | "" => String::new(),
        other => other.to_string(),
    }
}

/// Filesystem type -> friendly. Pure.
pub fn fstype_friendly(fs: &str) -> String {
    match fs.trim() {
        "" => String::new(),
        "ext4" => "ext4 (Linux)".into(),
        "ext3" => "ext3 (Linux)".into(),
        "ext2" => "ext2 (Linux)".into(),
        "xfs" => "XFS (Linux)".into(),
        "btrfs" => "Btrfs (Linux)".into(),
        "vfat" => "FAT32".into(),
        "exfat" => "exFAT".into(),
        "ntfs" => "NTFS (Windows)".into(),
        "crypto_LUKS" => "Encrypted (LUKS)".into(),
        "swap" => "Swap".into(),
        "iso9660" => "CD/DVD image".into(),
        "squashfs" => "SquashFS (read-only)".into(),
        "tmpfs" => "Temporary (RAM)".into(),
        "f2fs" => "F2FS (flash)".into(),
        "zfs_member" => "ZFS".into(),
        "LVM2_member" => "LVM volume".into(),
        "raid" | "linux_raid_member" => "RAID".into(),
        other => other.to_string(),
    }
}

/// lsblk TYPE -> friendly word. Pure.
pub fn disk_type_friendly(typ: &str) -> String {
    match typ.trim() {
        "disk" => "Disk".into(),
        "part" => "Partition".into(),
        "rom" => "CD-ROM".into(),
        "loop" => "Disk image".into(),
        "lvm" => "LVM volume".into(),
        "crypt" => "Encrypted volume".into(),
        "raid" => "RAID array".into(),
        "" => String::new(),
        other => prettify_name(other),
    }
}

/// nmcli SECURITY verbatim -> friendly. Pure.
pub fn wifi_security_friendly(sec: &str) -> String {
    let s = sec.trim();
    if s.is_empty() || s == "--" || s.eq_ignore_ascii_case("open") {
        return "Open network".into();
    }
    // "WPA1 WPA2" -> "WPA/WPA2"; keep WPA3/SAE/WEP.
    let words: Vec<String> = s
        .split_whitespace()
        .map(|w| match w {
            "WPA1" => "WPA".to_string(),
            other => other.to_string(),
        })
        .collect();
    let mut dedup: Vec<String> = Vec::new();
    for w in words {
        if !dedup.contains(&w) {
            dedup.push(w);
        }
    }
    dedup.join("/")
}

/// R296 global Wi-Fi signal label: "78% \u{b7} Good" /
/// "-55 dBm \u{b7} Good" one spelling with a strength word
/// (Control Center and Panel menu each hand-joined the
/// raw number; a bare %/dBm means little). Signal 0 =
/// unknown -> None. dBm bands: >=-50 Excellent,
/// >=-60 Good, >=-70 Fair, else Weak; % bands match.
pub fn wifi_signal_label(signal: i32) -> Option<String> {
    if signal == 0 { return None; }
    let (num, pct) = if signal < 0 {
        (format!("{signal} dBm"), ((signal + 90) * 2).clamp(0, 100))
    } else {
        (format!("{}%", signal.min(100)), signal.min(100))
    };
    let word = match pct {
        80..=100 => "Excellent",
        60..=79 => "Good",
        40..=59 => "Fair",
        _ => "Weak",
    };
    Some(format!("{num} \u{b7} {word}"))
}

/// Connector name -> friendly display name. Pure.
pub fn connector_friendly(output: &str) -> String {
    let o = output.trim();
    if o.is_empty() {
        return "No display detected".into();
    }
    if o.eq_ignore_ascii_case("screen") {
        // Xvfb/Xephyr/RDP virtual framebuffers report one
        // output literally named "screen" (round-2 audit:
        // About showed the redundant "Display · 1280 × 800",
        // and "No display detected" when xrandr was absent).
        return "Virtual display".into();
    }
    if o.starts_with("eDP") || o.starts_with("LVDS") || o.starts_with("DSI") {
        return "Built-in display".into();
    }
    // QEMU/virtio outputs are Virtual-1, Virtual-2…: the
    // number only matters past the first, and the raw
    // connector id is never the label (2026-12-19 raw-
    // string sweep: "Virtual display (Virtual-1)").
    if let Some(n) = o.strip_prefix("Virtual") {
        let n = n.trim_start_matches('-');
        return if n.is_empty() || n == "1" {
            "Virtual display".into()
        } else {
            format!("Virtual display {n}")
        };
    }
    for (prefix, label) in
        [("HDMI", "HDMI display"), ("DP", "DisplayPort display"),
         ("DVI", "DVI display"), ("VGA", "VGA display")]
    {
        if let Some(rest) = o.strip_prefix(prefix) {
            // "HDMI-A-1" / "DP-2": keep only a port number
            // past the first so two externals stay distinct.
            let n: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
            return if n.is_empty() || n == "1" {
                label.into()
            } else {
                format!("{label} {n}")
            };
        }
    }
    o.to_string()
}

/// Common resolution name, if any. Pure.
pub fn resolution_name(w: u32, h: u32) -> Option<&'static str> {
    Some(match (w, h) {
        (1280, 720) => "HD",
        (1920, 1080) => "Full HD",
        (2560, 1440) => "QHD",
        (3840, 2160) => "4K",
        (5120, 2880) => "5K",
        (1366, 768) => "HD",
        (1600, 900) => "HD+",
        (1920, 1200) => "WUXGA",
        (2560, 1600) => "WQXGA",
        _ => return None,
    })
}

/// "1920x1080" + Hz -> "1920 × 1080 (Full HD) — 60 Hz".
/// Pure.
pub fn resolution_friendly(mode: &str, hz: Option<f64>) -> String {
    let pretty = mode.replace('x', " × ");
    let mut out = pretty;
    if let Some((a, b)) = mode.split_once('x') {
        if let (Ok(w), Ok(h)) = (a.parse::<u32>(), b.parse::<u32>()) {
            if let Some(name) = resolution_name(w, h) {
                out = format!("{} ({})", out, name);
            }
        }
    }
    if let Some(hz) = hz {
        if hz > 0.0 {
            out = format!("{} — {:.0} Hz", out, hz);
        }
    }
    out
}

/// Shell path -> friendly. Pure.
pub fn shell_friendly(path: &str) -> String {
    let base = path.rsplit('/').next().unwrap_or(path);
    match base {
        "bash" => "Bash".into(),
        "zsh" => "Zsh".into(),
        "fish" => "Fish".into(),
        "sh" => "POSIX shell".into(),
        "dash" => "Dash".into(),
        "tcsh" => "Tcsh".into(),
        "csh" => "C shell".into(),
        "ksh" => "Korn shell".into(),
        "nologin" | "false" => "No login".into(),
        "" => String::new(),
        other => prettify_name(other),
    }
}

/// BlueZ Icon class -> friendly device kind. Pure.
pub fn bt_kind_friendly(icon: &str) -> String {
    match icon.trim() {
        "audio-headphones" => "Headphones".into(),
        "audio-headset" => "Headset".into(),
        "audio-card" | "audio-speakers" => "Speaker".into(),
        "input-keyboard" => "Keyboard".into(),
        "input-mouse" => "Mouse".into(),
        "input-gaming" => "Game controller".into(),
        "input-tablet" => "Tablet".into(),
        "phone" => "Phone".into(),
        "computer" => "Computer".into(),
        "camera-photo" | "camera-video" => "Camera".into(),
        "printer" => "Printer".into(),
        "network-wireless" => "Network device".into(),
        "" => String::new(),
        other => prettify_name(other),
    }
}

/// Minutes -> "3 h 20 min" / "45 min". Pure.
pub fn duration_friendly(minutes: i64) -> String {
    if minutes <= 0 {
        return String::new();
    }
    let (h, m) = (minutes / 60, minutes % 60);
    if h > 0 && m > 0 {
        format!("{} h {} min", h, m)
    } else if h > 0 {
        format!("{} h", h)
    } else {
        format!("{} min", m)
    }
}

/// upower "time to empty: 3.5 hours" value -> minutes.
/// Pure.
pub fn upower_time_minutes(value: &str) -> Option<i64> {
    let mut it = value.split_whitespace();
    let n: f64 = it.next()?.parse().ok()?;
    let unit = it.next().unwrap_or("");
    let mins = if unit.starts_with("hour") {
        n * 60.0
    } else if unit.starts_with("minute") {
        n
    } else if unit.starts_with("day") {
        n * 1440.0
    } else {
        return None;
    };
    Some(mins.round() as i64)
}

/// Decimal SI storage size (disk vendors / macOS):
/// 500_000_000_000 -> "500 GB", never the binary
/// 465 GB the old 1024-divisor-with-GB-label gave.
/// Pure.
pub fn fmt_storage_bytes(n: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 {
        format!("{} B", n)
    } else if v >= 100.0 || (v - v.round()).abs() < 0.05 {
        // R252: no trailing ".0" (Finder shows "26 KB",
        // never "26.0 KB").
        format!("{:.0} {}", v, UNITS[u])
    } else {
        format!("{:.1} {}", v, UNITS[u])
    }
}

/// R295 global battery time label: "3 h 20 min
/// remaining" / "45 min until full", None when the
/// backend reports no estimate (Settings printed a bare
/// " remaining" when duration_friendly was empty).
pub fn battery_time_label(minutes: i64, charging: bool) -> Option<String> {
    let d = duration_friendly(minutes);
    if d.is_empty() { None }
    else if charging { Some(format!("{d} until full")) }
    else { Some(format!("{d} remaining")) }
}

/// R294 global uptime spelling: "2 days, 3 h 20 min" /
/// "Less than a minute" one helper (Settings About had
/// a private copy with hand-rolled day plural; Activity
/// Monitor now shows it too, macOS-style).
pub fn fmt_uptime(secs: u64) -> String {
    let days = secs / 86_400;
    let rest = duration_friendly(((secs % 86_400) / 60) as i64);
    if days > 0 {
        let d = crate::count_noun(days, "day", "days");
        if rest.is_empty() { d } else { format!("{d}, {rest}") }
    } else if rest.is_empty() {
        "Less than a minute".into()
    } else { rest }
}

/// R293 global storage line: "80 GB of 256 GB used ·
/// 176 GB free" one spelling. Settings About had two:
/// the line formatted, the detail raw byte counts
/// ("85899345920 used of 274877906944 ..."). Percent
/// clamped; avail derived when caller passes 0.
pub fn fmt_storage_line(used: u64, total: u64, avail: u64) -> String {
    let avail = if avail == 0 { total.saturating_sub(used) } else { avail };
    format!("{} of {} used \u{b7} {} free",
        fmt_storage_bytes(used), fmt_storage_bytes(total), fmt_storage_bytes(avail))
}
pub fn storage_pct(used: u64, total: u64) -> i32 {
    if total == 0 { 0 } else { ((used.min(total) * 100) / total) as i32 }
}

/// Memory size, macOS-style marketed rounding:
/// 15.5 GiB of RAM -> "16 GB". Exact bytes belong in
/// the system report. Pure.
pub fn fmt_memory_bytes(n: u64) -> String {
    let gib = n as f64 / 1_073_741_824.0;
    if gib < 1.0 {
        return format!("{:.0} MB", n as f64 / 1_048_576.0);
    }
    // Snap to a marketed size when within 7%.
    for marketed in [2.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0,
                     48.0, 64.0, 96.0, 128.0, 192.0, 256.0] {
        if (gib - marketed).abs() / marketed <= 0.07 {
            return format!("{:.0} GB", marketed);
        }
    }
    format!("{:.1} GB", gib)
}

/// Link speed Mb/s -> "1 Gb/s" / "100 Mb/s". Pure.
pub fn fmt_speed_mbps(mbps: i64) -> String {
    if mbps <= 0 {
        return String::new();
    }
    if mbps >= 1000 {
        let g = mbps as f64 / 1000.0;
        if (g - g.round()).abs() < 0.01 {
            format!("{:.0} Gb/s", g)
        } else {
            format!("{:.1} Gb/s", g)
        }
    } else {
        format!("{} Mb/s", mbps)
    }
}

/// Fallback sink prettifier when pactl Description is
/// unavailable: "alsa_output.pci-0000_00_1f.3.analog-stereo"
/// -> "Built-in Audio Analog Stereo";
/// "bluez_sink.AA_BB.a2dp_sink" -> "Bluetooth audio".
/// Pure.
pub fn sink_friendly_name(raw: &str) -> String {
    let r = raw.trim();
    if r.is_empty() {
        return "Default output".into();
    }
    if r.starts_with("bluez_sink") || r.starts_with("bluez_output") {
        return "Bluetooth audio".into();
    }
    if let Some(rest) = r.strip_prefix("alsa_output.") {
        let tail = rest.rsplit('.').next().unwrap_or(rest);
        let kind = match tail {
            "analog-stereo" => "Analog Stereo",
            "analog-mono" => "Analog Mono",
            "hdmi-stereo" => "HDMI Stereo",
            "iec958-stereo" => "Digital Stereo (S/PDIF)",
            other => return format!("Built-in Audio {}", prettify_name(other)),
        };
        return format!("Built-in Audio {}", kind);
    }
    if r.starts_with("alsa_input.") {
        return "Built-in Microphone".into();
    }
    prettify_name(&r.replace('.', "-"))
}

/// A pactl Description without the profile jargon:
/// "Built-in Audio Analog Stereo" -> "Built-in Audio"
/// (the port — Speakers / Line Out / Headphones — is
/// what tells outputs apart), "… Digital Stereo
/// (IEC958)" -> "… Digital Output", HDMI kept because
/// it is the connector a person looks for. Pure.
pub fn audio_desc_friendly(desc: &str) -> String {
    let d = desc.trim();
    for (suffix, repl) in [
        (" Digital Stereo (IEC958)", " Digital Output"),
        (" Digital Surround 5.1 (IEC958/AC3)", " Digital Output"),
        (" Analog Stereo", ""),
        (" Analog Mono", ""),
        (" Analog Surround 5.1", " Surround"),
        (" Analog Surround 7.1", " Surround"),
        (" HDMI Stereo", " HDMI"),
        (" HDMI Surround 5.1", " HDMI"),
        (" HDMI Surround 7.1", " HDMI"),
    ] {
        if let Some(base) = d.strip_suffix(suffix) {
            return format!("{}{}", base.trim(), repl);
        }
    }
    d.to_string()
}

/// One `pactl list` port value -> (human label,
/// available). PulseAudio writes
/// "Speakers (priority: 10000, latency offset: 0 usec,
/// available)"; PipeWire writes "Line Out (type: Line,
/// priority: 9000, availability group: Legacy 2,
/// availability unknown)". The parsers only split on
/// " (priority", so the PipeWire form reached the owner's
/// volume menu verbatim (QEMU test, 2026-12-19):
/// "Built-in Audio Analog Stereo · Line Out (type: Line,
/// priority: 9000, availability group: Legacy 2,
/// availability unknown)". Strip the trailing metadata
/// parenthetical — identified by its keys, so a real
/// parenthetical in the label ("Digital Output (S/PDIF)")
/// survives. "availability unknown" is PipeWire for a
/// jack it cannot sense (QEMU Line Out is the actual
/// output), so only an explicit not-available disables.
/// Pure.
pub fn pactl_port_label(rest: &str) -> (String, bool) {
    let rest = rest.trim();
    let lower = rest.to_ascii_lowercase();
    let available = !lower.contains("not available")
        && !lower.contains("availability: no")
        && !lower.contains("unavailable");
    let mut label = rest;
    if let Some(open) = rest.rfind(" (") {
        let meta = &lower[open..];
        if meta.contains("priority:") || meta.contains("availability")
            || meta.contains("latency offset") || meta.starts_with(" (type:")
        {
            label = rest[..open].trim();
        }
    }
    (label.to_string(), available)
}

/// Parse `pactl list sinks` (long form) into
/// (name, description, active port description).
/// Pure.
pub fn parse_pactl_sinks(text: &str) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    let mut name = String::new();
    let mut desc = String::new();
    let mut active_port = String::new();
    let mut ports: Vec<(String, String)> = Vec::new();
    let mut in_ports = false;
    let flush = |name: &str,
                     desc: &str,
                     active_port: &str,
                     ports: &Vec<(String, String)>,
                     out: &mut Vec<(String, String, String)>| {
        if !name.is_empty() {
            let port_desc = ports
                .iter()
                .find(|(p, _)| p == active_port)
                .map(|(_, d)| d.clone())
                .unwrap_or_default();
            out.push((
                name.to_string(),
                if desc.is_empty() {
                    audio_desc_friendly(&sink_friendly_name(name))
                } else {
                    audio_desc_friendly(desc)
                },
                port_desc,
            ));
        }
    };
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("Sink #") {
            flush(&name, &desc, &active_port, &ports, &mut out);
            name.clear();
            desc.clear();
            active_port.clear();
            ports.clear();
            in_ports = false;
        } else if let Some(v) = t.strip_prefix("Name: ") {
            name = v.trim().to_string();
            in_ports = false;
        } else if let Some(v) = t.strip_prefix("Description: ") {
            desc = v.trim().to_string();
            in_ports = false;
        } else if t == "Ports:" {
            in_ports = true;
        } else if let Some(v) = t.strip_prefix("Active Port: ") {
            active_port = v.trim().to_string();
            in_ports = false;
        } else if in_ports {
            // "analog-output-speaker: Speakers (priority: …)"
            // or PipeWire's "(type: Line, priority: …)".
            if let Some((port, rest)) = t.split_once(": ") {
                let (d, _) = pactl_port_label(rest);
                ports.push((port.trim().to_string(), d));
            }
        }
    }
    flush(&name, &desc, &active_port, &ports, &mut out);
    out
}

/// Friendly primary status for a failed host action.
/// Raw argv/stderr never leads: known auth failures
/// read as cancelled/not authorised; anything else
/// keeps a short backend reason with the command
/// prefix stripped. The caller keeps the raw text as
/// secondary detail (Copy Status). Pure.
pub fn error_friendly(what: &str, err: &str) -> String {
    let e = err.trim();
    let low = e.to_lowercase();
    let reason = if low.contains("not authorized")
        || low.contains("not authorised")
        || low.contains("this incident has been reported")
        || e.contains("(127)")
    {
        "authentication was not authorised".to_string()
    } else if low.contains("authentication was cancelled")
        || low.contains("authentication was canceled")
        || low.contains("request dismissed")
        || low.contains("dismissed")
        || e.contains("(126)")
    {
        "authentication was cancelled".to_string()
    } else if low.contains("interactive authentication required") {
        "administrator authentication is required".to_string()
    } else if low.contains("permission denied") {
        "permission denied".to_string()
    } else if low.contains("not available") || low.contains("no such file") {
        "the required system tool is not available".to_string()
    } else {
        // Strip a leading "cmd args failed (code): "
        // prefix so argv never leads the status.
        let tail = match e.split_once("): ") {
            Some((_, rest)) if e.contains(" failed (") => rest,
            _ => e,
        };
        let tail = tail
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let short: String = tail.chars().take(110).collect();
        if short.is_empty() {
            "the system refused the change".to_string()
        } else {
            short
        }
    };
    format!("{} couldn't be completed — {}.", what, reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_names() {
        assert_eq!(locale_friendly("en_US.UTF-8"), "English (United States)");
        assert_eq!(locale_friendly("en_GB.utf8"), "English (United Kingdom)");
        assert_eq!(locale_friendly("ur_PK.UTF-8"), "Urdu (Pakistan)");
        assert_eq!(locale_friendly("C.UTF-8"), "System default (English)");
        assert_eq!(locale_friendly("C"), "System default (English)");
        assert_eq!(locale_friendly("POSIX"), "System default (English)");
        assert_eq!(locale_friendly(""), "System default (English)");
        assert_eq!(locale_friendly("de_DE@euro"), "German (Germany, Euro)");
        assert_eq!(locale_friendly("sr_RS@latin"), "Serbian (Serbia, Latin script)");
        assert_eq!(locale_friendly("fr"), "French");
        assert!(LANGUAGES.len() > 150 && COUNTRIES.len() > 240);
    }

    #[test]
    fn timezone_names() {
        let tab = parse_zone_tab(
            "# comment\nPK\t+2452+06703\tAsia/Karachi\nUS\t+404251-0740023\tAmerica/New_York\n");
        assert_eq!(tab.len(), 2);
        assert_eq!(
            timezone_friendly_with("Asia/Karachi", Some("PK"), Some("UTC+05:00")),
            "Karachi, Pakistan — UTC+05:00");
        assert_eq!(
            timezone_friendly_with("America/New_York", Some("US"), Some("UTC-04:00")),
            "New York, United States — UTC-04:00");
        // Etc/GMT sign inversion.
        assert_eq!(timezone_friendly_with("Etc/GMT+5", None, None),
                   "UTC-05:00 (no daylight saving)");
        assert_eq!(timezone_friendly_with("Etc/GMT-2", None, None),
                   "UTC+02:00 (no daylight saving)");
        assert_eq!(timezone_friendly_with("UTC", None, None),
                   "UTC (no daylight saving)");
        assert_eq!(utc_offset_friendly("+0500").unwrap(), "UTC+05:00");
        assert_eq!(utc_offset_friendly("-0530").unwrap(), "UTC-05:30");
        assert_eq!(utc_offset_friendly("+0000").unwrap(), "UTC");
        assert!(utc_offset_friendly("junk").is_none());
    }

    #[test]
    fn prettify_and_wallpaper() {
        assert_eq!(wallpaper_friendly("aurora-dark.png"), "Aurora Dark");
        assert_eq!(wallpaper_friendly("aurora-light.png"), "Aurora Light");
        assert_eq!(wallpaper_friendly("my_photo.jpg"), "My Photo");
        assert_eq!(prettify_name("WhiteSur"), "WhiteSur");
        assert_eq!(prettify_name("power-saver"), "Power Saver");
    }

    #[test]
    fn maps() {
        assert_eq!(power_profile_friendly("power-saver"), "Power Saver");
        assert_eq!(power_profile_friendly("balanced"), "Balanced");
        // Battery sysfs strings -> human names (batch A).
        assert_eq!(battery_status_friendly("Discharging"), "On battery");
        assert_eq!(battery_status_friendly("Full"), "Fully charged");
        assert_eq!(battery_status_friendly("Not charging"),
                   "Plugged in, not charging");
        assert_eq!(battery_status_friendly(""),
                   "Battery state unknown");
        assert_eq!(battery_technology_friendly("Li-ion"), "Lithium-ion");
        assert_eq!(battery_technology_friendly("Li-poly"),
                   "Lithium polymer");
        assert_eq!(battery_technology_friendly("Unknown"), "");
        assert_eq!(battery_manufacturer_friendly("LGC"), "LG Chem");
        assert_eq!(battery_manufacturer_friendly("SMP"), "Simplo");
        assert_eq!(battery_manufacturer_friendly("DemoCell"), "DemoCell");
        assert_eq!(battery_manufacturer_friendly("Unknown"), "");
        assert_eq!(fstype_friendly("crypto_LUKS"), "Encrypted (LUKS)");
        assert_eq!(fstype_friendly("vfat"), "FAT32");
        assert_eq!(disk_type_friendly("part"), "Partition");
        assert_eq!(wifi_security_friendly("--"), "Open network");
        assert_eq!(wifi_security_friendly(""), "Open network");
        assert_eq!(wifi_security_friendly("WPA1 WPA2"), "WPA/WPA2");
        assert_eq!(wifi_security_friendly("WPA2"), "WPA2");
        assert_eq!(wifi_signal_label(78).as_deref(), Some("78% \u{b7} Good"));
        assert_eq!(wifi_signal_label(-55).as_deref(), Some("-55 dBm \u{b7} Good"));
        assert_eq!(wifi_signal_label(0), None);
        assert_eq!(connector_friendly("eDP-1"), "Built-in display");
        assert_eq!(connector_friendly("HDMI-1"), "HDMI display");
        assert_eq!(connector_friendly("HDMI-A-2"), "HDMI display 2");
        assert_eq!(connector_friendly("DP-1"), "DisplayPort display");
        assert_eq!(connector_friendly("Virtual-1"), "Virtual display");
        assert_eq!(connector_friendly("Virtual-2"), "Virtual display 2");
        assert_eq!(connector_friendly("screen"), "Virtual display");
        assert_eq!(resolution_friendly("1920x1080", Some(60.0)),
                   "1920 × 1080 (Full HD) — 60 Hz");
        assert_eq!(resolution_friendly("1280x720", None), "1280 × 720 (HD)");
        assert_eq!(shell_friendly("/bin/bash"), "Bash");
        assert_eq!(bt_kind_friendly("audio-headphones"), "Headphones");
        assert_eq!(duration_friendly(200), "3 h 20 min");
        assert_eq!(upower_time_minutes("3.5 hours"), Some(210));
        assert_eq!(fmt_speed_mbps(1000), "1 Gb/s");
        // R293 storage line
        assert_eq!(fmt_storage_line(80_000_000_000, 256_000_000_000, 176_000_000_000),
            "80 GB of 256 GB used \u{b7} 176 GB free");
        assert_eq!(storage_pct(1, 4), 25);
        assert_eq!(storage_pct(9, 4), 100);
        assert_eq!(storage_pct(1, 0), 0);
        assert_eq!(fmt_uptime(2 * 86400 + 3 * 3600 + 20 * 60), "2 days, 3 h 20 min");
        assert_eq!(fmt_uptime(30), "Less than a minute");
        assert_eq!(fmt_uptime(86400), "1 day");
        assert_eq!(battery_time_label(200, false).as_deref(), Some("3 h 20 min remaining"));
        assert_eq!(battery_time_label(45, true).as_deref(), Some("45 min until full"));
        assert_eq!(battery_time_label(0, false), None);
        assert_eq!(fmt_speed_mbps(100), "100 Mb/s");
    }

    #[test]
    fn switcher_labels_name_apps_and_disambiguate() {
        // Two Minder folders + Settings: app names first,
        // titles only to tell the two Minders apart.
        let labels = switcher_labels(&[
            ("Files", "markhor-files", "Documents"),
            ("Files", "markhor-files", "Downloads"),
            ("Settings", "markhor-settings", "System Settings"),
            ("Firefox", "firefox", "Example — Mozilla Firefox"),
        ]);
        assert_eq!(labels, vec![
            "Minder — Documents", "Minder — Downloads",
            "System Settings", "Firefox"]);
        // Identical app+title pairs get numbered.
        let labels = switcher_labels(&[
            ("Notes", "markhor-notes", "Notes"),
            ("Notes", "markhor-notes", "Notes"),
            ("Notes", "markhor-notes", "Notes"),
        ]);
        assert_eq!(labels, vec!["Notes", "Notes (2)", "Notes (3)"]);
        assert_eq!(app_friendly("", "", ""), "App");
        assert_eq!(app_friendly("xfce4-terminal", "", "shell"), "Terminal");
    }

    #[test]
    fn sizes_decimal_vs_memory() {
        assert_eq!(fmt_storage_bytes(500_000_000_000), "500 GB");
        assert_eq!(fmt_storage_bytes(1_500_000), "1.5 MB");
        assert_eq!(fmt_storage_bytes(999), "999 B");
        assert_eq!(fmt_storage_bytes(2_500_000_000_000), "2.5 TB");
        assert_eq!(fmt_memory_bytes(16_650_000_000), "16 GB");
        assert_eq!(fmt_memory_bytes(8_300_000_000), "8 GB");
    }

    #[test]
    fn sink_names() {
        assert_eq!(
            sink_friendly_name("alsa_output.pci-0000_00_1f.3.analog-stereo"),
            "Built-in Audio Analog Stereo");
        assert_eq!(sink_friendly_name("bluez_sink.AA_BB.a2dp_sink"),
                   "Bluetooth audio");
        let text = "Sink #1\n\tName: alsa_output.pci.analog-stereo\n\
            \tDescription: Built-in Audio Analog Stereo\n\
            \tPorts:\n\t\tanalog-output-speaker: Speakers (priority: 10000, available)\n\
            \t\tanalog-output-headphones: Headphones (priority: 9000, available)\n\
            \tActive Port: analog-output-headphones\n\
            Sink #2\n\tName: bluez_sink.AA.a2dp_sink\n\
            \tDescription: WH-1000XM4\n";
        let sinks = parse_pactl_sinks(text);
        assert_eq!(sinks.len(), 2);
        assert_eq!(sinks[0].1, "Built-in Audio");
        assert_eq!(audio_desc_friendly("Built-in Audio Digital Stereo (IEC958)"), "Built-in Audio Digital Output");
        assert_eq!(audio_desc_friendly("HDA Intel PCH HDMI Stereo"), "HDA Intel PCH HDMI");
        assert_eq!(audio_desc_friendly("Jabra Evolve2 65"), "Jabra Evolve2 65");
        assert_eq!(sinks[0].2, "Headphones");
        assert_eq!(sinks[1].1, "WH-1000XM4");
        // PipeWire port metadata (owner QEMU screenshot,
        // 2026-12-19) must never reach a menu.
        assert_eq!(
            pactl_port_label("Line Out (type: Line, priority: 9000, availability group: Legacy 2, availability unknown)"),
            ("Line Out".to_string(), true));
        assert_eq!(
            pactl_port_label("Speakers (priority: 10000, latency offset: 0 usec, available)"),
            ("Speakers".to_string(), true));
        assert_eq!(
            pactl_port_label("Headphones (type: Headphones, priority: 9900, availability group: Legacy 2, not available)"),
            ("Headphones".to_string(), false));
        // A real parenthetical is not metadata.
        assert_eq!(pactl_port_label("Digital Output (S/PDIF)").0,
                   "Digital Output (S/PDIF)");
        assert_eq!(
            pactl_port_label("Digital Output (S/PDIF) (type: SPDIF, priority: 500, availability unknown)").0,
            "Digital Output (S/PDIF)");
        let qemu = "Sink #55\n\tName: alsa_output.pci-0000_00_1f.3.analog-stereo\n\
            \tDescription: Built-in Audio Analog Stereo\n\tPorts:\n\
            \t\tanalog-output-lineout: Line Out (type: Line, priority: 9000, availability group: Legacy 2, availability unknown)\n\
            \tActive Port: analog-output-lineout\n";
        let sinks = parse_pactl_sinks(qemu);
        assert_eq!(sinks[0].1, "Built-in Audio");
        assert_eq!(sinks[0].2, "Line Out");
    }

    #[test]
    fn error_translation() {
        let raw = "pkexec timedatectl set-ntp false failed (127): Error \
                   executing command as another user: Not authorized \
                   This incident has been reported";
        let f = error_friendly("Automatic time off", raw);
        assert_eq!(f, "Automatic time off couldn't be completed — \
                       authentication was not authorised.");
        assert!(!f.contains("pkexec") && !f.contains("timedatectl"));
        assert!(error_friendly("Time zone", "timedatectl set-timezone X \
            failed (1): Interactive authentication required")
            .contains("administrator authentication is required"));
        assert!(error_friendly("Format", "pkexec mkfs.ext4 failed (126): \
            Request dismissed").contains("cancelled"));
    }
}
