// SPDX-License-Identifier: GPL-3.0-or-later
//! Code 128 barcode encoder (ISO/IEC 15417), code set B
//! (printable ASCII 32..=126) with mod-103 checksum.
//! A real, scannable symbology — chosen over QR because
//! a correct QR encoder (Reed–Solomon, masking, format
//! info) is a much larger surface to get subtly wrong;
//! passes that only accept QR must keep their code as
//! text here, which the UI states honestly.

/// Bar/space widths for values 0..=106. Each symbol is
/// 11 modules (stop = 13 with the termination bar).
const PATTERNS: [&str; 107] = [
    "212222", "222122", "222221", "121223", "121322", "131222", "122213", "122312",
    "132212", "221213", "221312", "231212", "112232", "122132", "122231", "113222",
    "123122", "123221", "223211", "221132", "221231", "213212", "223112", "312131",
    "311222", "321122", "321221", "312212", "322112", "322211", "212123", "212321",
    "232121", "111323", "131123", "131321", "112313", "132113", "132311", "211313",
    "231113", "231311", "112133", "112331", "132131", "113123", "113321", "133121",
    "313121", "211331", "231131", "213113", "213311", "213131", "311123", "311321",
    "331121", "312113", "312311", "332111", "314111", "221411", "431111", "111224",
    "111422", "121124", "121421", "141122", "141221", "112214", "112412", "122114",
    "122411", "142112", "142211", "241211", "221114", "413111", "241112", "134111",
    "111242", "121142", "121241", "114212", "124112", "124211", "411212", "421112",
    "421211", "212141", "214121", "412121", "111143", "111341", "131141", "114113",
    "114311", "411113", "411311", "113141", "114131", "311141", "411131", "211412",
    "211214", "211232", "2331112",
];

const START_B: usize = 104;
const STOP: usize = 106;

/// Symbol values for `text`: [Start B, data…, checksum,
/// Stop]. None if any char is outside printable ASCII
/// or the text is empty.
pub fn code128_values(text: &str) -> Option<Vec<usize>> {
    if text.is_empty() || !text.chars().all(|c| (' '..='~').contains(&c)) {
        return None;
    }
    let mut values = vec![START_B];
    let mut checksum = START_B;
    for (i, c) in text.chars().enumerate() {
        let v = c as usize - 32;
        checksum += (i + 1) * v;
        values.push(v);
    }
    values.push(checksum % 103);
    values.push(STOP);
    Some(values)
}

/// Module runs (true = bar) including 10-module quiet
/// zones both sides, ready to paint.
pub fn code128_modules(text: &str) -> Option<Vec<bool>> {
    let values = code128_values(text)?;
    let mut modules = vec![false; 10];
    for v in values {
        let mut bar = true;
        for d in PATTERNS[v].chars() {
            let n = d as usize - '0' as usize;
            modules.extend(std::iter::repeat(bar).take(n));
            bar = !bar;
        }
    }
    modules.extend(std::iter::repeat(false).take(10));
    Some(modules)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pattern_table_is_well_formed() {
        assert_eq!(PATTERNS.len(), 107);
        for (i, p) in PATTERNS.iter().enumerate() {
            let sum: usize = p.chars().map(|c| c as usize - '0' as usize).sum();
            if i == STOP {
                assert_eq!(sum, 13, "stop pattern");
                assert_eq!(p.len(), 7);
            } else {
                assert_eq!(sum, 11, "pattern {} = {}", i, p);
                assert_eq!(p.len(), 6);
            }
            assert!(p.chars().all(|c| ('1'..='4').contains(&c)));
        }
        // All patterns distinct (a duplicate would be a
        // transcription error making two values identical).
        let mut sorted = PATTERNS.to_vec();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), 107);
    }

    #[test]
    fn checksum_and_framing() {
        // "A" = value 33; checksum (104 + 1*33) % 103 = 34.
        assert_eq!(code128_values("A").unwrap(), vec![104, 33, 34, 106]);
        // "123456": 104+17+36+57+80+105+132 = 531; 531%103=16.
        let v = code128_values("123456").unwrap();
        assert_eq!(v, vec![104, 17, 18, 19, 20, 21, 22, 16, 106]);
        let modules = code128_modules("A").unwrap();
        // quiet 10 + start 11 + data 11 + check 11 + stop 13 + quiet 10
        assert_eq!(modules.len(), 66);
        assert!(modules[..10].iter().all(|b| !b));
        assert!(modules[modules.len() - 10..].iter().all(|b| !b));
        assert!(modules[10]); // start pattern begins with a bar
    }

    #[test]
    fn rejects_unencodable() {
        assert!(code128_values("").is_none());
        assert!(code128_values("café").is_none());
        assert!(code128_values("tab\there").is_none());
        assert!(code128_values("ALEX-4821 PASS").is_some());
    }
}
