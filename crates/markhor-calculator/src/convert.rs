// SPDX-License-Identifier: GPL-3.0-or-later
//! Unit + currency conversion engine for markhor-calculator
//! (macOS Calculator Convert-menu equivalent).
//!
//! Pure functions, no UI. Every linear unit is defined against
//! its category base by an exact factor where an exact
//! definition exists (inch = 25.4 mm, pound = 0.45359237 kg,
//! US gallon = 3.785411784 l, …). Temperature carries an offset:
//! `base = (value + offset) * factor`, inverted as
//! `value = base / factor - offset`.
//!
//! Currency uses live ECB reference rates from frankfurter.dev
//! as the primary source, topped up with the currencies the ECB
//! list does not carry (PKR among them) from open.er-api.com.
//! Both are keyless and EUR-based, so the tables merge directly
//! with ECB winning every overlap. Same curl-subprocess
//! mechanism markhor-weather uses for Open-Meteo. Rates are never
//! invented: without a fetched or cached table there is simply
//! no result, and a currency no source quoted stays absent.

use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy)]
pub struct Unit {
    pub id: &'static str,
    pub name: &'static str,
    pub symbol: &'static str,
    /// Multiplier to the category base unit.
    pub factor: f64,
    /// Added before scaling (temperature only; 0 elsewhere).
    pub offset: f64,
}

const fn u(id: &'static str, name: &'static str, symbol: &'static str, factor: f64) -> Unit {
    Unit { id, name, symbol, factor, offset: 0.0 }
}

#[derive(Debug, Clone, Copy)]
pub struct Category {
    pub id: &'static str,
    pub name: &'static str,
    pub units: &'static [Unit],
    /// (from, to) unit ids selected the first time the
    /// category is opened.
    pub default_pair: (&'static str, &'static str),
}

pub const CATEGORIES: &[Category] = &[
    Category {
        id: "length",
        name: "Length",
        // Base: metre.
        units: &[
            u("mm", "Millimetres", "mm", 0.001),
            u("cm", "Centimetres", "cm", 0.01),
            u("m", "Metres", "m", 1.0),
            u("km", "Kilometres", "km", 1000.0),
            u("in", "Inches", "in", 0.0254),
            u("ft", "Feet", "ft", 0.3048),
            u("yd", "Yards", "yd", 0.9144),
            u("mi", "Miles", "mi", 1609.344),
            u("nmi", "Nautical Miles", "nmi", 1852.0),
        ],
        default_pair: ("mi", "km"),
    },
    Category {
        id: "weight",
        name: "Weight",
        // Base: kilogram.
        units: &[
            u("mg", "Milligrams", "mg", 1e-6),
            u("g", "Grams", "g", 0.001),
            u("kg", "Kilograms", "kg", 1.0),
            u("t", "Tonnes", "t", 1000.0),
            u("oz", "Ounces", "oz", 0.028349523125),
            u("lb", "Pounds", "lb", 0.45359237),
            u("st", "Stone", "st", 6.35029318),
            u("ton-us", "US Tons", "ton", 907.18474),
        ],
        default_pair: ("lb", "kg"),
    },
    Category {
        id: "volume",
        name: "Volume",
        // Base: litre. US customary units derive exactly from
        // the US gallon = 3.785411784 l (231 in³).
        units: &[
            u("ml", "Millilitres", "ml", 0.001),
            u("l", "Litres", "l", 1.0),
            u("m3", "Cubic Metres", "m³", 1000.0),
            u("tsp", "Teaspoons", "tsp", 0.00492892159375),
            u("tbsp", "Tablespoons", "tbsp", 0.01478676478125),
            u("fl-oz", "Fluid Ounces", "fl oz", 0.0295735295625),
            u("cup", "Cups", "cup", 0.2365882365),
            u("pt", "Pints", "pt", 0.473176473),
            u("qt", "Quarts", "qt", 0.946352946),
            u("gal", "Gallons (US)", "gal", 3.785411784),
        ],
        default_pair: ("gal", "l"),
    },
    Category {
        id: "temperature",
        name: "Temperature",
        // Base: degrees Celsius.
        units: &[
            Unit { id: "c", name: "Celsius", symbol: "°C", factor: 1.0, offset: 0.0 },
            Unit { id: "f", name: "Fahrenheit", symbol: "°F", factor: 5.0 / 9.0, offset: -32.0 },
            Unit { id: "k", name: "Kelvin", symbol: "K", factor: 1.0, offset: -273.15 },
        ],
        default_pair: ("f", "c"),
    },
    Category {
        id: "data",
        name: "Data",
        // Base: byte. Decimal (SI) and binary (IEC) both,
        // because confusing GB with GiB is the classic trap.
        units: &[
            u("bit", "Bits", "bit", 0.125),
            u("b", "Bytes", "B", 1.0),
            u("kb", "Kilobytes", "KB", 1e3),
            u("mb", "Megabytes", "MB", 1e6),
            u("gb", "Gigabytes", "GB", 1e9),
            u("tb", "Terabytes", "TB", 1e12),
            u("kib", "Kibibytes", "KiB", 1024.0),
            u("mib", "Mebibytes", "MiB", 1048576.0),
            u("gib", "Gibibytes", "GiB", 1073741824.0),
            u("tib", "Tebibytes", "TiB", 1099511627776.0),
        ],
        default_pair: ("gb", "gib"),
    },
    Category {
        id: "time",
        name: "Time",
        // Base: second. Year = Julian year, 365.25 days.
        units: &[
            u("ms", "Milliseconds", "ms", 0.001),
            u("s", "Seconds", "s", 1.0),
            u("min", "Minutes", "min", 60.0),
            u("h", "Hours", "h", 3600.0),
            u("day", "Days", "day", 86400.0),
            u("week", "Weeks", "week", 604800.0),
            u("year", "Years (365.25 d)", "yr", 31557600.0),
        ],
        default_pair: ("h", "min"),
    },
];

pub fn category_index(id: &str) -> Option<usize> {
    CATEGORIES.iter().position(|c| c.id == id)
}

pub fn unit<'a>(cat: &'a Category, id: &str) -> Option<&'a Unit> {
    cat.units.iter().find(|u| u.id == id)
}

/// Convert `value` between two units of one category.
/// `None` for unknown unit ids or a non-finite result.
pub fn convert(cat: &Category, from_id: &str, to_id: &str, value: f64) -> Option<f64> {
    let from = unit(cat, from_id)?;
    let to = unit(cat, to_id)?;
    let base = (value + from.offset) * from.factor;
    let out = base / to.factor - to.offset;
    out.is_finite().then_some(out)
}

/// Display formatting for conversion results: up to 10 decimal
/// places with trailing zeros trimmed, scientific notation
/// outside [1e-9, 1e15) so tiny/huge results stay honest
/// instead of collapsing to 0.
pub fn fmt_value(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    if !(1e-9..1e15).contains(&a) {
        let s = format!("{:.6e}", v);
        let (mant, exp) = s.split_once('e').unwrap();
        let mant = mant.trim_end_matches('0').trim_end_matches('.');
        return format!("{}e{}", mant, exp);
    }
    if a == a.trunc() {
        return format!("{}", v as i64);
    }
    let s = format!("{:.10}", v);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Currency amounts read as money: two decimals at normal
/// magnitudes, full precision for sub-cent results.
pub fn fmt_money(v: f64) -> String {
    if v != 0.0 && v.abs() < 0.005 {
        fmt_value(v)
    } else {
        format!("{:.2}", v)
    }
}

// --- Currency (ECB via frankfurter.dev + open.er-api fill) ---

/// Rates against EUR (EUR itself is 1.0 and absent from the
/// map). Provenance: `date` is the ECB reference date (empty
/// when the table came from open.er-api alone); `extra_date`
/// is the open.er-api update date when that source contributed
/// at least one currency the ECB list lacks (empty for an
/// ECB-only table, including caches written before the merge
/// existed). Both set = merged table, ECB winning overlaps.
#[derive(Debug, Clone, Default)]
pub struct FxRates {
    pub date: String,
    pub extra_date: String,
    pub rates: BTreeMap<String, f64>,
}

impl FxRates {
    pub fn rate(&self, code: &str) -> Option<f64> {
        if code == "EUR" {
            Some(1.0)
        } else {
            self.rates.get(code).copied().filter(|r| *r > 0.0)
        }
    }
    /// All currency codes with a usable rate, EUR included,
    /// majors first (menu order), the rest alphabetical.
    pub fn codes(&self) -> Vec<String> {
        let mut out: Vec<String> = MAJOR_CURRENCIES
            .iter()
            .filter(|c| self.rate(c).is_some())
            .map(|c| c.to_string())
            .collect();
        let mut rest: Vec<String> = self
            .rates
            .keys()
            .filter(|c| !MAJOR_CURRENCIES.contains(&c.as_str()) && self.rate(c).is_some())
            .cloned()
            .collect();
        rest.sort();
        out.append(&mut rest);
        out
    }
}

/// Menu order for the top section. PKR sits with the other
/// South/East Asian majors; it only appears when a source
/// actually quoted it (the ECB list does not carry it, so an
/// ECB-only table simply has no PKR row — never a fake one).
pub const MAJOR_CURRENCIES: &[&str] = &[
    "USD", "EUR", "GBP", "JPY", "CHF", "CAD", "AUD", "NZD", "CNY", "INR", "PKR", "KRW",
    "BRL", "MXN", "ZAR",
];

pub fn currency_name(code: &str) -> &'static str {
    match code {
        "USD" => "US Dollar",
        "EUR" => "Euro",
        "GBP" => "British Pound",
        "JPY" => "Japanese Yen",
        "CHF" => "Swiss Franc",
        "CAD" => "Canadian Dollar",
        "AUD" => "Australian Dollar",
        "NZD" => "New Zealand Dollar",
        "CNY" => "Chinese Yuan",
        "INR" => "Indian Rupee",
        "PKR" => "Pakistani Rupee",
        "KRW" => "South Korean Won",
        "BRL" => "Brazilian Real",
        "MXN" => "Mexican Peso",
        "ZAR" => "South African Rand",
        "SEK" => "Swedish Krona",
        "NOK" => "Norwegian Krone",
        "DKK" => "Danish Krone",
        "PLN" => "Polish Zloty",
        "CZK" => "Czech Koruna",
        "HUF" => "Hungarian Forint",
        "TRY" => "Turkish Lira",
        "ILS" => "Israeli Shekel",
        "HKD" => "Hong Kong Dollar",
        "SGD" => "Singapore Dollar",
        "THB" => "Thai Baht",
        "MYR" => "Malaysian Ringgit",
        "IDR" => "Indonesian Rupiah",
        "PHP" => "Philippine Peso",
        "ISK" => "Icelandic Krona",
        "RON" => "Romanian Leu",
        // Currencies the ECB list does not carry; these arrive
        // via open.er-api. Anything still unnamed shows its
        // bare code in the menu, which stays honest.
        "AED" => "UAE Dirham",
        "ARS" => "Argentine Peso",
        "BDT" => "Bangladeshi Taka",
        "BGN" => "Bulgarian Lev",
        "CLP" => "Chilean Peso",
        "COP" => "Colombian Peso",
        "EGP" => "Egyptian Pound",
        "GHS" => "Ghanaian Cedi",
        "KES" => "Kenyan Shilling",
        "KWD" => "Kuwaiti Dinar",
        "LKR" => "Sri Lankan Rupee",
        "MAD" => "Moroccan Dirham",
        "NGN" => "Nigerian Naira",
        "NPR" => "Nepalese Rupee",
        "PEN" => "Peruvian Sol",
        "QAR" => "Qatari Riyal",
        "RSD" => "Serbian Dinar",
        "RUB" => "Russian Ruble",
        "SAR" => "Saudi Riyal",
        "TWD" => "Taiwan Dollar",
        "UAH" => "Ukrainian Hryvnia",
        "VND" => "Vietnamese Dong",
        _ => "",
    }
}

/// Shared `rates` extraction for both sources: 3-letter
/// uppercase codes with positive finite rates, EUR dropped
/// (it is the base, rate 1.0 by definition). A table with
/// only a couple of entries is a broken or truncated
/// response, not a usable rate sheet.
fn extract_rates(v: &serde_json::Value) -> Option<BTreeMap<String, f64>> {
    let obj = v.get("rates")?.as_object()?;
    let mut rates = BTreeMap::new();
    for (code, rate) in obj {
        if code == "EUR" {
            continue;
        }
        if let Some(r) = rate.as_f64().filter(|r| *r > 0.0 && r.is_finite()) {
            if code.len() == 3 && code.chars().all(|c| c.is_ascii_uppercase()) {
                rates.insert(code.clone(), r);
            }
        }
    }
    (rates.len() >= 10).then_some(rates)
}

/// Parse a frankfurter.dev `/v1/latest?base=EUR` response
/// (ECB reference rates). Rejects anything not EUR-based.
pub fn parse_frankfurter(text: &str) -> Option<FxRates> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    if v.get("base")?.as_str()? != "EUR" {
        return None;
    }
    let date = v.get("date")?.as_str()?.to_string();
    Some(FxRates { date, extra_date: String::new(), rates: extract_rates(&v)? })
}

/// "Sat, 12 Dec 2026 00:02:31 +0000" -> "2026-12-12", so the
/// open.er-api date reads like the ECB one. Unrecognised
/// shapes pass through raw rather than discarding good rates
/// over a date format — the note still shows what the source
/// claimed.
fn er_api_date(raw: &str) -> String {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    // [weekday, day, month, year, time, zone]
    if parts.len() >= 4 {
        let month = match parts[2] {
            "Jan" => 1, "Feb" => 2, "Mar" => 3, "Apr" => 4,
            "May" => 5, "Jun" => 6, "Jul" => 7, "Aug" => 8,
            "Sep" => 9, "Oct" => 10, "Nov" => 11, "Dec" => 12,
            _ => 0,
        };
        if let (Ok(day), Ok(year)) = (parts[1].parse::<u32>(), parts[3].parse::<i32>()) {
            if month > 0 && (1..=31).contains(&day) {
                return format!("{:04}-{:02}-{:02}", year, month, day);
            }
        }
    }
    raw.trim().to_string()
}

/// Parse an open.er-api.com `/v6/latest/EUR` response.
/// Requires `result: "success"` and an EUR base, so its
/// rates merge with the ECB table without rescaling.
pub fn parse_er_api(text: &str) -> Option<FxRates> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    if v.get("result")?.as_str()? != "success" || v.get("base_code")?.as_str()? != "EUR" {
        return None;
    }
    let extra_date = er_api_date(v.get("time_last_update_utc")?.as_str()?);
    Some(FxRates { date: String::new(), extra_date, rates: extract_rates(&v)? })
}

/// Merge the two EUR-based tables. ECB is primary: every
/// currency it quotes keeps the ECB rate; open.er-api only
/// fills codes the ECB list lacks (PKR and friends).
/// Either source alone is usable and labelled as such via
/// the date fields; `extra_date` is cleared when the fill
/// contributed nothing, so the note never credits a source
/// whose rates are not actually on screen.
pub fn merge_fx(ecb: Option<FxRates>, extra: Option<FxRates>) -> Option<FxRates> {
    match (ecb, extra) {
        (Some(mut ecb), Some(extra)) => {
            let mut filled = 0usize;
            for (code, rate) in extra.rates {
                if !ecb.rates.contains_key(&code) {
                    ecb.rates.insert(code, rate);
                    filled += 1;
                }
            }
            ecb.extra_date = if filled > 0 { extra.extra_date } else { String::new() };
            Some(ecb)
        }
        (Some(ecb), None) => Some(ecb),
        (None, Some(extra)) => Some(extra),
        (None, None) => None,
    }
}

pub fn fx_convert(fx: &FxRates, from: &str, to: &str, value: f64) -> Option<f64> {
    let out = value / fx.rate(from)? * fx.rate(to)?;
    out.is_finite().then_some(out)
}

fn curl_json(url: &str) -> Option<String> {
    let out = std::process::Command::new("curl")
        .args(["-fsS", "--max-time", "10", url])
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Fetch live rates from both sources in parallel (curl
/// subprocesses, 10 s cap each, so ~10 s worst case).
/// Blocking — call from a worker thread. One source failing
/// still yields the other's table; `None` only when both
/// fail (offline), and callers keep any cached table.
pub fn fetch_fx() -> Option<FxRates> {
    let extra = std::thread::spawn(|| {
        curl_json("https://open.er-api.com/v6/latest/EUR")
            .and_then(|t| parse_er_api(&t))
    });
    let ecb = curl_json("https://api.frankfurter.dev/v1/latest?base=EUR")
        .and_then(|t| parse_frankfurter(&t));
    merge_fx(ecb, extra.join().ok().flatten())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cat(id: &str) -> &'static Category {
        &CATEGORIES[category_index(id).unwrap()]
    }
    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-9 * b.abs().max(1.0)
    }
    fn cv(cat_id: &str, from: &str, to: &str, v: f64) -> f64 {
        convert(cat(cat_id), from, to, v).unwrap()
    }

    #[test]
    fn length_exact_definitions() {
        assert!(near(cv("length", "mi", "km", 1.0), 1.609344));
        assert!(near(cv("length", "in", "mm", 1.0), 25.4));
        assert!(near(cv("length", "ft", "in", 1.0), 12.0));
        assert!(near(cv("length", "yd", "ft", 1.0), 3.0));
        assert!(near(cv("length", "mi", "ft", 1.0), 5280.0));
        assert!(near(cv("length", "nmi", "m", 1.0), 1852.0));
        assert!(near(cv("length", "km", "m", 2.5), 2500.0));
    }

    #[test]
    fn weight_exact_definitions() {
        assert!(near(cv("weight", "lb", "kg", 1.0), 0.45359237));
        assert!(near(cv("weight", "oz", "g", 1.0), 28.349523125));
        assert!(near(cv("weight", "lb", "oz", 1.0), 16.0));
        assert!(near(cv("weight", "st", "lb", 1.0), 14.0));
        assert!(near(cv("weight", "ton-us", "lb", 1.0), 2000.0));
        assert!(near(cv("weight", "t", "kg", 1.0), 1000.0));
    }

    #[test]
    fn volume_exact_definitions() {
        assert!(near(cv("volume", "gal", "l", 1.0), 3.785411784));
        assert!(near(cv("volume", "gal", "fl-oz", 1.0), 128.0));
        assert!(near(cv("volume", "cup", "fl-oz", 1.0), 8.0));
        assert!(near(cv("volume", "tbsp", "tsp", 1.0), 3.0));
        assert!(near(cv("volume", "pt", "cup", 1.0), 2.0));
        assert!(near(cv("volume", "m3", "l", 1.0), 1000.0));
        assert!(near(cv("volume", "l", "ml", 0.5), 500.0));
    }

    #[test]
    fn temperature_offsets() {
        assert!(near(cv("temperature", "c", "f", 0.0), 32.0));
        assert!(near(cv("temperature", "c", "k", 0.0), 273.15));
        assert!(near(cv("temperature", "f", "c", 32.0), 0.0));
        assert!(near(cv("temperature", "c", "f", 100.0), 212.0));
        assert!(near(cv("temperature", "c", "f", -40.0), -40.0));
        assert!(near(cv("temperature", "f", "c", -40.0), -40.0));
        assert!(near(cv("temperature", "k", "c", 0.0), -273.15));
        assert!(near(cv("temperature", "f", "k", 212.0), 373.15));
        assert!(near(cv("temperature", "c", "c", 37.0), 37.0));
    }

    #[test]
    fn data_decimal_vs_binary() {
        assert!(near(cv("data", "gb", "b", 1.0), 1e9));
        assert!(near(cv("data", "gib", "b", 1.0), 1073741824.0));
        assert!(near(cv("data", "gib", "gb", 1.0), 1.073741824));
        assert!(near(cv("data", "gb", "gib", 1.0), 0.9313225746154785));
        assert!(near(cv("data", "kib", "b", 1.0), 1024.0));
        assert!(near(cv("data", "mb", "kb", 1.0), 1000.0));
        assert!(near(cv("data", "b", "bit", 1.0), 8.0));
    }

    #[test]
    fn time_units() {
        assert!(near(cv("time", "h", "min", 1.0), 60.0));
        assert!(near(cv("time", "day", "h", 1.0), 24.0));
        assert!(near(cv("time", "week", "day", 1.0), 7.0));
        assert!(near(cv("time", "year", "day", 1.0), 365.25));
        assert!(near(cv("time", "s", "ms", 1.5), 1500.0));
    }

    #[test]
    fn round_trips_every_category() {
        for c in CATEGORIES {
            for a in c.units {
                for b in c.units {
                    let v = 37.5;
                    let there = convert(c, a.id, b.id, v).unwrap();
                    let back = convert(c, b.id, a.id, there).unwrap();
                    assert!(near(back, v), "{} {}->{}->{} gave {}", c.id, a.id, b.id, a.id, back);
                }
            }
        }
    }

    #[test]
    fn unknown_units_rejected() {
        assert!(convert(cat("length"), "mi", "parsec", 1.0).is_none());
        assert!(convert(cat("length"), "kg", "m", 1.0).is_none());
        assert!(category_index("currency").is_none());
    }

    #[test]
    fn default_pairs_are_real_units() {
        for c in CATEGORIES {
            assert!(unit(c, c.default_pair.0).is_some(), "{}", c.id);
            assert!(unit(c, c.default_pair.1).is_some(), "{}", c.id);
        }
    }

    #[test]
    fn formatting() {
        assert_eq!(fmt_value(0.0), "0");
        assert_eq!(fmt_value(1.609344), "1.609344");
        assert_eq!(fmt_value(2500.0), "2500");
        assert_eq!(fmt_value(-40.0), "-40");
        assert_eq!(fmt_value(0.9313225746154785), "0.9313225746");
        assert_eq!(fmt_value(1.6e-11), "1.6e-11");
        assert_eq!(fmt_value(2.5e15), "2.5e15");
        assert_eq!(fmt_money(92.123), "92.12");
        assert_eq!(fmt_money(0.00123), "0.00123");
        assert_eq!(fmt_money(0.0), "0.00");
    }

    // Shape captured from the live frankfurter.dev response
    // (2026-12-11); values are a fixture, not live rates.
    const SAMPLE: &str = r#"{"amount":1.0,"base":"EUR","date":"2026-12-10","rates":{"AUD":1.6486,"BRL":6.2003,"CAD":1.553,"CHF":0.9324,"CNY":7.2427,"CZK":24.474,"DKK":7.474,"GBP":0.83418,"HKD":8.5007,"HUF":367.63,"IDR":19954.1,"ILS":3.5635,"INR":100.7088,"ISK":136.8,"JPY":174.98,"KRW":1435.29,"MXN":21.5146,"MYR":4.5016,"NOK":10.648,"NZD":2.0067,"PHP":69.532,"PLN":4.4595,"RON":5.3495,"SEK":11.2745,"SGD":1.4035,"THB":36.766,"TRY":55.4666,"USD":1.0855,"ZAR":18.9099}}"#;

    #[test]
    fn fx_parse_and_convert() {
        let fx = parse_frankfurter(SAMPLE).unwrap();
        assert_eq!(fx.date, "2026-12-10");
        assert_eq!(fx.rate("EUR"), Some(1.0));
        assert!(near(fx_convert(&fx, "EUR", "USD", 1.0).unwrap(), 1.0855));
        assert!(near(fx_convert(&fx, "USD", "EUR", 1.0855).unwrap(), 1.0));
        // Cross rate through EUR.
        let usd_gbp = fx_convert(&fx, "USD", "GBP", 100.0).unwrap();
        assert!(near(usd_gbp, 100.0 / 1.0855 * 0.83418));
        assert!(fx_convert(&fx, "USD", "PKR", 1.0).is_none());
        let codes = fx.codes();
        assert_eq!(codes[0], "USD");
        assert_eq!(codes.len(), 30);
        assert!(codes.contains(&"EUR".to_string()));
    }

    #[test]
    fn fx_parse_rejects_garbage() {
        assert!(parse_frankfurter("not json").is_none());
        assert!(parse_frankfurter(r#"{"base":"USD","date":"2026-01-01","rates":{"EUR":0.9}}"#).is_none());
        assert!(parse_frankfurter(r#"{"base":"EUR","date":"2026-01-01","rates":{"USD":1.1}}"#).is_none());
        assert!(parse_frankfurter(r#"{"base":"EUR","date":"2026-01-01","rates":{}}"#).is_none());
    }

    // Shape captured from the live open.er-api.com response
    // (2026-12-12); values are a fixture, not live rates.
    // USD deliberately disagrees with the ECB sample so the
    // merge-precedence test can tell the sources apart.
    const ER_SAMPLE: &str = r#"{"result":"success","provider":"https://www.exchangerate-api.com","documentation":"https://www.exchangerate-api.com/docs/free","terms_of_use":"https://www.exchangerate-api.com/terms","time_last_update_unix":1765497751,"time_last_update_utc":"Sat, 12 Dec 2026 00:02:31 +0000","time_next_update_unix":1765584151,"time_next_update_utc":"Sun, 13 Dec 2026 00:02:31 +0000","base_code":"EUR","rates":{"EUR":1,"USD":1.1601,"GBP":0.8771,"JPY":181.2,"CHF":0.934,"CAD":1.621,"AUD":1.751,"CNY":8.19,"INR":103.4,"PKR":327.54,"AED":4.261,"BDT":141.8,"LKR":356.2,"NPR":165.4}}"#;

    #[test]
    fn er_api_parse() {
        let fx = parse_er_api(ER_SAMPLE).unwrap();
        assert_eq!(fx.date, "");
        assert_eq!(fx.extra_date, "2026-12-12");
        assert_eq!(fx.rate("EUR"), Some(1.0));
        assert!(!fx.rates.contains_key("EUR"));
        assert!(near(fx.rate("PKR").unwrap(), 327.54));
        assert_eq!(currency_name("PKR"), "Pakistani Rupee");
    }

    #[test]
    fn er_api_parse_rejects_garbage() {
        assert!(parse_er_api("not json").is_none());
        assert!(parse_er_api(r#"{"result":"error","error-type":"unsupported-code"}"#).is_none());
        assert!(parse_er_api(r#"{"result":"success","base_code":"USD","time_last_update_utc":"Sat, 12 Dec 2026 00:02:31 +0000","rates":{"EUR":0.86,"PKR":282.1}}"#).is_none());
        assert!(parse_er_api(r#"{"result":"success","base_code":"EUR","time_last_update_utc":"Sat, 12 Dec 2026 00:02:31 +0000","rates":{"PKR":327.54}}"#).is_none());
    }

    #[test]
    fn merge_ecb_wins_and_pkr_filled() {
        let merged = merge_fx(parse_frankfurter(SAMPLE), parse_er_api(ER_SAMPLE)).unwrap();
        assert_eq!(merged.date, "2026-12-10");
        assert_eq!(merged.extra_date, "2026-12-12");
        // Overlap keeps the ECB rate, not open.er-api's.
        assert!(near(merged.rate("USD").unwrap(), 1.0855));
        assert!(near(merged.rate("INR").unwrap(), 100.7088));
        // Codes the ECB list lacks are filled, PKR included.
        assert!(near(merged.rate("PKR").unwrap(), 327.54));
        assert!(near(fx_convert(&merged, "USD", "PKR", 100.0).unwrap(),
            100.0 / 1.0855 * 327.54));
        // PKR is a major: 11th menu row, ahead of the
        // alphabetical remainder.
        let codes = merged.codes();
        assert_eq!(codes[10], "PKR");
        assert_eq!(codes.len(), 35);
        assert!(codes.iter().position(|c| c == "AED").unwrap() >= MAJOR_CURRENCIES.len());
    }

    #[test]
    fn merge_single_source_fallbacks() {
        // open.er-api down: ECB-only, PKR honestly absent.
        let ecb_only = merge_fx(parse_frankfurter(SAMPLE), None).unwrap();
        assert_eq!(ecb_only.date, "2026-12-10");
        assert_eq!(ecb_only.extra_date, "");
        assert!(ecb_only.rate("PKR").is_none());
        assert!(!ecb_only.codes().contains(&"PKR".to_string()));
        // ECB down: open.er-api alone, labelled by extra_date.
        let er_only = merge_fx(None, parse_er_api(ER_SAMPLE)).unwrap();
        assert_eq!(er_only.date, "");
        assert_eq!(er_only.extra_date, "2026-12-12");
        assert!(near(er_only.rate("USD").unwrap(), 1.1601));
        assert!(er_only.codes().contains(&"PKR".to_string()));
        // Both down: nothing, never invented.
        assert!(merge_fx(None, None).is_none());
    }

    #[test]
    fn merge_fill_contributing_nothing_not_credited() {
        // Extra table quoting only codes ECB already has:
        // merged table is ECB-only and must say so.
        let subset = FxRates {
            date: String::new(),
            extra_date: "2026-12-12".into(),
            rates: [("USD".to_string(), 9.99)].into_iter().collect(),
        };
        let merged = merge_fx(parse_frankfurter(SAMPLE), Some(subset)).unwrap();
        assert_eq!(merged.extra_date, "");
        assert!(near(merged.rate("USD").unwrap(), 1.0855));
    }
}
