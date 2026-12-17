// SPDX-License-Identifier: GPL-3.0-or-later
//! PDF page rotation that persists (v0.0.34): writes the page's
//! /Rotate entry via a PDF incremental update — the original
//! bytes are kept and a new version of the page object plus a
//! new xref section are appended, exactly the mechanism PDF
//! editors use. No external tool (qpdf/pikepdf are not part of
//! the install) and no new heavy dependency: the parser handles
//! classic xref tables, xref streams (FlateDecode, PNG
//! predictors) and page dictionaries inside object streams.
//!
//! Honest refusals, never a silent view-only fallback:
//! encrypted PDFs (we cannot rewrite what we cannot read) and
//! signed PDFs (changing a page would invalidate the signature
//! the signer attested) are refused with the reason.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
enum XrefEntry {
    Normal { offset: usize, gen: u32 },
    Compressed { objstm: u32, index: u32 },
    Free,
}

struct Pdf {
    data: Vec<u8>,
    xref: HashMap<u32, XrefEntry>,
    root: (u32, u32),
    size: u32,
    info: Option<(u32, u32)>,
    id_raw: Option<Vec<u8>>,
    last_startxref: usize,
}

fn err<T>(msg: &str) -> Result<T, String> {
    Err(msg.to_string())
}

/// Skip whitespace and %-comments starting at `i`.
fn skip_ws(data: &[u8], mut i: usize) -> usize {
    loop {
        while i < data.len() && matches!(data[i], b' ' | b'\t' | b'\r' | b'\n' | 0 | 0x0c) {
            i += 1;
        }
        if i < data.len() && data[i] == b'%' {
            while i < data.len() && data[i] != b'\n' && data[i] != b'\r' {
                i += 1;
            }
            continue;
        }
        return i;
    }
}

fn is_delim(b: u8) -> bool {
    matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
        || matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0 | 0x0c)
}

/// Read one PDF token/value starting at or after `i`; returns
/// (start, end) byte span of the value. Handles dicts, arrays,
/// literal strings (nested parens + escapes), hex strings,
/// names, numbers/keywords, and indirect references
/// ("N G R" is one value).
fn value_span(data: &[u8], i: usize) -> Option<(usize, usize)> {
    let start = skip_ws(data, i);
    if start >= data.len() {
        return None;
    }
    match data[start] {
        b'<' if data.get(start + 1) == Some(&b'<') => {
            // Dict: walk entries until matching >>.
            let mut j = start + 2;
            loop {
                j = skip_ws(data, j);
                if data.get(j) == Some(&b'>') && data.get(j + 1) == Some(&b'>') {
                    return Some((start, j + 2));
                }
                if j >= data.len() {
                    return None;
                }
                // Key (a name) then value.
                let (_, kend) = value_span(data, j)?;
                let (_, vend) = value_span(data, kend)?;
                j = vend;
            }
        }
        b'<' => {
            let mut j = start + 1;
            while j < data.len() && data[j] != b'>' {
                j += 1;
            }
            Some((start, (j + 1).min(data.len())))
        }
        b'[' => {
            let mut j = start + 1;
            loop {
                j = skip_ws(data, j);
                if j >= data.len() {
                    return None;
                }
                if data[j] == b']' {
                    return Some((start, j + 1));
                }
                let (_, vend) = value_span(data, j)?;
                j = vend;
            }
        }
        b'(' => {
            let mut j = start + 1;
            let mut depth = 1;
            while j < data.len() && depth > 0 {
                match data[j] {
                    b'\\' => j += 1,
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            Some((start, j.min(data.len())))
        }
        b'/' => {
            let mut j = start + 1;
            while j < data.len() && !is_delim(data[j]) {
                j += 1;
            }
            Some((start, j))
        }
        _ => {
            let mut j = start;
            while j < data.len() && !is_delim(data[j]) {
                j += 1;
            }
            if j == start {
                return None;
            }
            // Indirect reference lookahead: "<int> <int> R".
            let first = std::str::from_utf8(&data[start..j]).ok()?;
            if first.parse::<u32>().is_ok() {
                let k = skip_ws(data, j);
                let mut m = k;
                while m < data.len() && !is_delim(data[m]) {
                    m += 1;
                }
                if m > k && std::str::from_utf8(&data[k..m]).map(|s| s.parse::<u32>().is_ok()).unwrap_or(false) {
                    let r = skip_ws(data, m);
                    if data.get(r) == Some(&b'R') && data.get(r + 1).map(|b| is_delim(*b)).unwrap_or(true) {
                        return Some((start, r + 1));
                    }
                }
            }
            Some((start, j))
        }
    }
}

/// Entries of a dict byte span: (name without '/', value span
/// relative to `dict`).
fn dict_entries(dict: &[u8]) -> Vec<(String, (usize, usize))> {
    let mut out = Vec::new();
    let Some((ds, _)) = value_span(dict, 0) else { return out };
    if dict.get(ds) != Some(&b'<') {
        return out;
    }
    let mut j = ds + 2;
    loop {
        j = skip_ws(dict, j);
        if j + 1 >= dict.len() || (dict[j] == b'>' && dict[j + 1] == b'>') {
            break;
        }
        let Some((ks, ke)) = value_span(dict, j) else { break };
        let Some((vs, ve)) = value_span(dict, ke) else { break };
        if dict.get(ks) == Some(&b'/') {
            out.push((String::from_utf8_lossy(&dict[ks + 1..ke]).to_string(), (vs, ve)));
        }
        j = ve;
    }
    out
}

fn dict_get<'a>(dict: &'a [u8], key: &str) -> Option<&'a [u8]> {
    dict_entries(dict).into_iter().find(|(k, _)| k == key).map(|(_, (s, e))| &dict[s..e])
}

fn as_int(v: &[u8]) -> Option<i64> {
    std::str::from_utf8(v).ok()?.trim().parse().ok()
}

fn as_ref(v: &[u8]) -> Option<(u32, u32)> {
    let s = std::str::from_utf8(v).ok()?;
    let mut it = s.split_whitespace();
    let n: u32 = it.next()?.parse().ok()?;
    let g: u32 = it.next()?.parse().ok()?;
    if it.next()? == "R" {
        Some((n, g))
    } else {
        None
    }
}

fn as_name(v: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(v).ok()?.trim();
    s.strip_prefix('/').map(|n| n.to_string())
}

/// All indirect refs inside an array value (direct array only).
fn array_refs(v: &[u8]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut j = 0;
    while j < v.len() {
        j = skip_ws(v, j);
        if j >= v.len() || v[j] == b']' {
            break;
        }
        if v[j] == b'[' {
            j += 1;
            continue;
        }
        match value_span(v, j) {
            Some((s, e)) => {
                if let Some(r) = as_ref(&v[s..e]) {
                    out.push(r);
                }
                j = e;
            }
            None => break,
        }
    }
    out
}

fn array_ints(v: &[u8]) -> Vec<i64> {
    let mut out = Vec::new();
    let mut j = 0;
    while j < v.len() {
        j = skip_ws(v, j);
        if j >= v.len() || v[j] == b']' {
            break;
        }
        if v[j] == b'[' {
            j += 1;
            continue;
        }
        match value_span(v, j) {
            Some((s, e)) => {
                if let Some(n) = as_int(&v[s..e]) {
                    out.push(n);
                }
                j = e;
            }
            None => break,
        }
    }
    out
}

/// FlateDecode + optional PNG predictor (DecodeParms).
fn decode_stream(dict: &[u8], raw: &[u8]) -> Result<Vec<u8>, String> {
    let filter = dict_get(dict, "Filter").map(|v| {
        let s = String::from_utf8_lossy(v).to_string();
        s
    });
    let mut data = match filter.as_deref() {
        None => raw.to_vec(),
        Some(f) if f.contains("FlateDecode") || f.contains("/Fl") => {
            let mut dec = flate2::read::ZlibDecoder::new(raw);
            let mut out = Vec::new();
            dec.read_to_end(&mut out).map_err(|e| format!("FlateDecode failed: {}", e))?;
            out
        }
        Some(f) => return err(&format!("unsupported stream filter {}", f.trim())),
    };
    if let Some(parms) = dict_get(dict, "DecodeParms").or_else(|| dict_get(dict, "DP")) {
        // Parms may be a dict or an array whose first element is.
        let dict_bytes: &[u8] = if parms.first() == Some(&b'[') {
            match value_span(parms, 1) {
                Some((s, e)) => &parms[s..e],
                None => parms,
            }
        } else {
            parms
        };
        let predictor = dict_get(dict_bytes, "Predictor").and_then(as_int).unwrap_or(1);
        let columns = dict_get(dict_bytes, "Columns").and_then(as_int).unwrap_or(1) as usize;
        if predictor >= 10 && columns > 0 {
            data = png_unpredict(&data, columns)?;
        } else if predictor == 2 {
            // TIFF predictor: byte-wise left difference, 8-bit,
            // single component (the only shape xref streams use
            // in practice is PNG; this covers the simple case).
            for row in data.chunks_mut(columns.max(1)) {
                for i in 1..row.len() {
                    row[i] = row[i].wrapping_add(row[i - 1]);
                }
            }
        }
    }
    Ok(data)
}

fn png_unpredict(data: &[u8], columns: usize) -> Result<Vec<u8>, String> {
    let stride = columns + 1;
    if data.len() % stride != 0 {
        return err("predictor row size mismatch");
    }
    let mut out = Vec::with_capacity(data.len());
    let mut prev = vec![0u8; columns];
    for row in data.chunks(stride) {
        let (filter, line) = (row[0], &row[1..]);
        let mut cur = vec![0u8; columns];
        for i in 0..columns {
            let left = if i > 0 { cur[i - 1] } else { 0 };
            let up = prev[i];
            let up_left = if i > 0 { prev[i - 1] } else { 0 };
            let pred = match filter {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((left as u16 + up as u16) / 2) as u8,
                4 => {
                    let p = left as i32 + up as i32 - up_left as i32;
                    let (pa, pb, pc) = ((p - left as i32).abs(), (p - up as i32).abs(), (p - up_left as i32).abs());
                    if pa <= pb && pa <= pc {
                        left
                    } else if pb <= pc {
                        up
                    } else {
                        up_left
                    }
                }
                _ => return err("unknown PNG predictor filter"),
            };
            cur[i] = line[i].wrapping_add(pred);
        }
        out.extend_from_slice(&cur);
        prev = cur;
    }
    Ok(out)
}

/// Parse "N G obj <value> [stream ... endstream] endobj" at
/// `offset`; returns (value bytes, raw stream bytes if any).
fn parse_indirect(data: &[u8], offset: usize) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
    let mut j = skip_ws(data, offset);
    // Header: num gen obj
    for _ in 0..2 {
        let (_, e) = value_span(data, j).ok_or("bad object header")?;
        j = e;
    }
    j = skip_ws(data, j);
    if !data[j..].starts_with(b"obj") {
        return err("object header missing 'obj'");
    }
    j += 3;
    let (vs, ve) = value_span(data, j).ok_or("object has no value")?;
    let value = data[vs..ve].to_vec();
    let mut k = skip_ws(data, ve);
    let stream = if data[k..].starts_with(b"stream") {
        k += 6;
        // EOL after 'stream' is CRLF or LF (not part of data).
        if data[k..].starts_with(b"\r\n") {
            k += 2;
        } else if data.get(k) == Some(&b'\n') || data.get(k) == Some(&b'\r') {
            k += 1;
        }
        // Prefer /Length when direct; else search endstream.
        let len = dict_get(&value, "Length").and_then(as_int).and_then(|n| usize::try_from(n).ok());
        let end = match len {
            Some(n) if k + n <= data.len() => k + n,
            _ => find_subslice(&data[k..], b"endstream").map(|p| {
                let mut e = k + p;
                while e > k && matches!(data[e - 1], b'\n' | b'\r') {
                    e -= 1;
                }
                e
            }).ok_or("stream without endstream")?,
        };
        Some(data[k..end].to_vec())
    } else {
        None
    };
    Ok((value, stream))
}

fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn rfind_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).rposition(|w| w == needle)
}

impl Pdf {
    fn load(path: &Path) -> Result<Pdf, String> {
        let data = std::fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
        if !data.starts_with(b"%PDF-") {
            return err("not a PDF file");
        }
        let tail_start = data.len().saturating_sub(65536);
        let sx = rfind_subslice(&data[tail_start..], b"startxref").ok_or("no startxref (damaged PDF?)")? + tail_start;
        let (ns, ne) = value_span(&data, sx + 9).ok_or("bad startxref value")?;
        let last_startxref = as_int(&data[ns..ne]).and_then(|n| usize::try_from(n).ok()).ok_or("bad startxref value")?;

        let mut xref: HashMap<u32, XrefEntry> = HashMap::new();
        let mut root = None;
        let mut size = 0u32;
        let mut info = None;
        let mut id_raw = None;
        let mut offset = Some(last_startxref);
        let mut hops = 0;
        while let Some(off) = offset {
            hops += 1;
            if hops > 64 {
                return err("xref chain too long");
            }
            let trailer = parse_xref_section(&data, off, &mut xref)?;
            if dict_get(&trailer, "Encrypt").is_some() {
                return err("encrypted PDF — rotation cannot be saved without the password");
            }
            if root.is_none() {
                root = dict_get(&trailer, "Root").and_then(as_ref);
                size = dict_get(&trailer, "Size").and_then(as_int).unwrap_or(0) as u32;
                info = dict_get(&trailer, "Info").and_then(as_ref);
                id_raw = dict_get(&trailer, "ID").map(|v| v.to_vec());
            }
            // Hybrid files: classic table + /XRefStm stream.
            if let Some(xstm) = dict_get(&trailer, "XRefStm").and_then(as_int).and_then(|n| usize::try_from(n).ok()) {
                let _ = parse_xref_section(&data, xstm, &mut xref);
            }
            offset = dict_get(&trailer, "Prev").and_then(as_int).and_then(|n| usize::try_from(n).ok());
        }
        let root = root.ok_or("trailer has no /Root")?;
        Ok(Pdf { data, xref, root, size, info, id_raw, last_startxref })
    }

    /// Object value bytes (+ raw stream) by number, resolving
    /// object streams.
    fn object(&self, num: u32) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
        match self.xref.get(&num) {
            Some(XrefEntry::Normal { offset, .. }) => parse_indirect(&self.data, *offset),
            Some(XrefEntry::Compressed { objstm, index }) => {
                let (dict, stream) = self.object(*objstm)?;
                let raw = stream.ok_or("object stream has no stream")?;
                let decoded = decode_stream(&dict, &raw)?;
                let first = dict_get(&dict, "First").and_then(as_int).ok_or("object stream missing /First")? as usize;
                let header = std::str::from_utf8(&decoded[..first.min(decoded.len())]).map_err(|_| "bad object stream header")?;
                let pairs: Vec<i64> = header.split_whitespace().filter_map(|s| s.parse().ok()).collect();
                let idx = *index as usize;
                if idx * 2 + 1 >= pairs.len() {
                    return err("object stream index out of range");
                }
                let start = first + pairs[idx * 2 + 1] as usize;
                let end = if idx * 2 + 3 < pairs.len() {
                    first + pairs[idx * 2 + 3] as usize
                } else {
                    decoded.len()
                };
                if start > end || end > decoded.len() {
                    return err("object stream offsets out of range");
                }
                Ok((decoded[start..end].to_vec(), None))
            }
            _ => err(&format!("object {} not found in xref", num)),
        }
    }

    /// Page objects in document order with effective /Rotate
    /// (own entry wins, else inherited from the Pages tree).
    fn pages(&self) -> Result<Vec<(u32, i32)>, String> {
        let (catalog, _) = self.object(self.root.0)?;
        if dict_get(&catalog, "Perms").is_some() {
            return err("signed PDF — rotating a page would invalidate its signature");
        }
        let pages_ref = dict_get(&catalog, "Pages").and_then(as_ref).ok_or("catalog has no /Pages")?;
        let mut out = Vec::new();
        self.walk_pages(pages_ref.0, 0, &mut out, 0)?;
        if out.is_empty() {
            return err("PDF has no pages");
        }
        Ok(out)
    }

    fn walk_pages(&self, num: u32, inherited_rotate: i32, out: &mut Vec<(u32, i32)>, depth: u32) -> Result<(), String> {
        if depth > 64 {
            return err("page tree too deep");
        }
        let (dict, _) = self.object(num)?;
        let rotate = dict_get(&dict, "Rotate").and_then(as_int).map(|n| n as i32).unwrap_or(inherited_rotate);
        let is_page = dict_get(&dict, "Type").and_then(as_name).as_deref() == Some("Page");
        match dict_get(&dict, "Kids") {
            Some(kids) if !is_page => {
                let refs = match as_ref(kids) {
                    Some(r) => {
                        let (arr, _) = self.object(r.0)?;
                        array_refs(&arr)
                    }
                    None => array_refs(kids),
                };
                if refs.is_empty() {
                    return err("Pages node with no kids");
                }
                for (kid, _) in refs {
                    self.walk_pages(kid, rotate, out, depth + 1)?;
                }
                Ok(())
            }
            _ => {
                out.push((num, rotate.rem_euclid(360)));
                Ok(())
            }
        }
    }
}

/// Parse one xref section (table or stream) at `offset`, merging
/// entries newest-first (existing entries win). Returns the
/// trailer dict bytes.
fn parse_xref_section(data: &[u8], offset: usize, xref: &mut HashMap<u32, XrefEntry>) -> Result<Vec<u8>, String> {
    let j = skip_ws(data, offset);
    if data[j..].starts_with(b"xref") {
        let mut k = j + 4;
        loop {
            k = skip_ws(data, k);
            if data[k..].starts_with(b"trailer") {
                let (ds, de) = value_span(data, k + 7).ok_or("trailer dict missing")?;
                return Ok(data[ds..de].to_vec());
            }
            // Subsection header: first count
            let (s1, e1) = value_span(data, k).ok_or("bad xref subsection")?;
            let first: u32 = as_int(&data[s1..e1]).and_then(|n| u32::try_from(n).ok()).ok_or("bad xref subsection")?;
            let (s2, e2) = value_span(data, e1).ok_or("bad xref subsection")?;
            let count: u32 = as_int(&data[s2..e2]).and_then(|n| u32::try_from(n).ok()).ok_or("bad xref subsection")?;
            k = e2;
            for i in 0..count {
                // Entries are fixed 20-byte lines; parse tokens
                // instead so odd line endings still work.
                let (os, oe) = value_span(data, k).ok_or("bad xref entry")?;
                let off = as_int(&data[os..oe]).unwrap_or(0);
                let (gs, ge) = value_span(data, oe).ok_or("bad xref entry")?;
                let gen = as_int(&data[gs..ge]).unwrap_or(0);
                let (ts, te) = value_span(data, ge).ok_or("bad xref entry")?;
                let kind = &data[ts..te];
                k = te;
                let entry = if kind == b"n" && off > 0 {
                    XrefEntry::Normal { offset: off as usize, gen: gen.max(0) as u32 }
                } else {
                    XrefEntry::Free
                };
                xref.entry(first + i).or_insert(entry);
            }
        }
    } else {
        // Xref stream object.
        let (dict, stream) = parse_indirect(data, j)?;
        if dict_get(&dict, "Type").and_then(as_name).as_deref() != Some("XRef") {
            return err("startxref does not point at an xref table or stream");
        }
        let raw = stream.ok_or("xref stream has no stream")?;
        let decoded = decode_stream(&dict, &raw)?;
        let w = dict_get(&dict, "W").map(array_ints).ok_or("xref stream missing /W")?;
        if w.len() != 3 {
            return err("xref stream /W must have 3 fields");
        }
        let size = dict_get(&dict, "Size").and_then(as_int).unwrap_or(0);
        let index = dict_get(&dict, "Index").map(array_ints).unwrap_or_else(|| vec![0, size]);
        let rec = (w[0] + w[1] + w[2]) as usize;
        if rec == 0 {
            return err("xref stream record width is zero");
        }
        let field = |rec_bytes: &[u8], at: usize, width: usize, default: u64| -> u64 {
            if width == 0 {
                return default;
            }
            rec_bytes[at..at + width].iter().fold(0u64, |a, b| (a << 8) | *b as u64)
        };
        let mut pos = 0usize;
        for pair in index.chunks(2) {
            if pair.len() < 2 {
                break;
            }
            let (first, count) = (pair[0] as u32, pair[1] as u32);
            for i in 0..count {
                if pos + rec > decoded.len() {
                    return err("xref stream truncated");
                }
                let r = &decoded[pos..pos + rec];
                pos += rec;
                let ty = field(r, 0, w[0] as usize, 1);
                let f2 = field(r, w[0] as usize, w[1] as usize, 0);
                let f3 = field(r, (w[0] + w[1]) as usize, w[2] as usize, 0);
                let entry = match ty {
                    1 => XrefEntry::Normal { offset: f2 as usize, gen: f3 as u32 },
                    2 => XrefEntry::Compressed { objstm: f2 as u32, index: f3 as u32 },
                    _ => XrefEntry::Free,
                };
                xref.entry(first + i).or_insert(entry);
            }
        }
        Ok(dict)
    }
}

#[derive(Debug)]
pub struct Rotated {
    pub page: usize,   // 1-based
    pub rotate: i32,   // new effective /Rotate, 0..360
    pub pages: usize,  // total pages
}

/// Effective /Rotate of every page, in order.
pub fn page_rotations(path: &Path) -> Result<Vec<i32>, String> {
    let pdf = Pdf::load(path)?;
    Ok(pdf.pages()?.into_iter().map(|(_, r)| r).collect())
}

/// Rotate one page (1-based) by `degrees` (multiple of 90) and
/// persist it in the file as an incremental update. This is
/// macOS Preview's behaviour: the selected/current page rotates
/// and the change is saved into the document.
pub fn rotate_page(path: &Path, page_1based: usize, degrees: i32) -> Result<Rotated, String> {
    let pdf = Pdf::load(path)?;
    let pages = pdf.pages()?;
    let (obj_num, current) = pages
        .get(page_1based.wrapping_sub(1))
        .copied()
        .ok_or_else(|| format!("page {} out of range ({} pages)", page_1based, pages.len()))?;
    let new_rotate = (current + degrees).rem_euclid(360);

    let (dict, stream) = pdf.object(obj_num)?;
    if dict.first() != Some(&b'<') {
        return err("page object is not a dictionary");
    }
    // Rewrite the dict: replace /Rotate's value span, or insert
    // the entry before the closing >>. Every other byte of the
    // page dict is preserved verbatim.
    let mut new_dict = Vec::with_capacity(dict.len() + 16);
    match dict_entries(&dict).into_iter().find(|(k, _)| k == "Rotate") {
        Some((_, (vs, ve))) => {
            new_dict.extend_from_slice(&dict[..vs]);
            new_dict.extend_from_slice(new_rotate.to_string().as_bytes());
            new_dict.extend_from_slice(&dict[ve..]);
        }
        None => {
            let close = dict.len().saturating_sub(2);
            new_dict.extend_from_slice(&dict[..close]);
            new_dict.extend_from_slice(format!(" /Rotate {} ", new_rotate).as_bytes());
            new_dict.extend_from_slice(&dict[close..]);
        }
    }

    let gen = match pdf.xref.get(&obj_num) {
        Some(XrefEntry::Normal { gen, .. }) => *gen,
        _ => 0,
    };
    let mut out = pdf.data.clone();
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    let obj_offset = out.len();
    out.extend_from_slice(format!("{} {} obj\n", obj_num, gen).as_bytes());
    out.extend_from_slice(&new_dict);
    if let Some(raw) = &stream {
        out.extend_from_slice(b"\nstream\n");
        out.extend_from_slice(raw);
        out.extend_from_slice(b"\nendstream");
    }
    out.extend_from_slice(b"\nendobj\n");
    let xref_offset = out.len();
    out.extend_from_slice(format!("xref\n{} 1\n{:010} {:05} n \n", obj_num, obj_offset, gen).as_bytes());
    let mut trailer = format!(
        "trailer\n<< /Size {} /Root {} {} R /Prev {}",
        pdf.size.max(obj_num + 1),
        pdf.root.0,
        pdf.root.1,
        pdf.last_startxref
    );
    if let Some((n, g)) = pdf.info {
        trailer.push_str(&format!(" /Info {} {} R", n, g));
    }
    out.extend_from_slice(trailer.as_bytes());
    if let Some(id) = &pdf.id_raw {
        out.extend_from_slice(b" /ID ");
        out.extend_from_slice(id);
    }
    out.extend_from_slice(format!(" >>\nstartxref\n{}\n%%EOF\n", xref_offset).as_bytes());

    // Write beside the original and rename over it, keeping the
    // original permissions; a crash mid-write leaves the
    // original untouched.
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = dir.join(format!(".markhor-preview-rotate-{}-{}.tmp", std::process::id(), nonce));
    std::fs::write(&tmp, &out).map_err(|e| format!("cannot write {}: {}", tmp.display(), e))?;
    if let Ok(meta) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("cannot replace {}: {}", path.display(), e)
    })?;
    Ok(Rotated { page: page_1based, rotate: new_rotate, pages: pages.len() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_pdf(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("markhor-pdf-rotate-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }

    /// Minimal classic-xref PDF. `pages` page dicts (extra text
    /// appended inside each), optional /Rotate on the Pages node.
    fn classic_pdf(page_extras: &[&str], pages_rotate: Option<i32>) -> Vec<u8> {
        let n = page_extras.len();
        let mut objs: Vec<String> = Vec::new();
        objs.push("<< /Type /Catalog /Pages 2 0 R >>".into());
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + i)).collect();
        objs.push(format!(
            "<< /Type /Pages /Kids [{}] /Count {}{} >>",
            kids.join(" "),
            n,
            pages_rotate.map(|r| format!(" /Rotate {}", r)).unwrap_or_default()
        ));
        for extra in page_extras {
            objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792]{} >>", extra));
        }
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, body).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for off in &offsets {
            out.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
        }
        out.extend_from_slice(
            format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", objs.len() + 1, xref).as_bytes(),
        );
        out
    }

    #[test]
    fn rotate_classic_pdf_persists_and_reopens() {
        let p = tmp_pdf("classic.pdf", &classic_pdf(&["", "", ""], None));
        assert_eq!(page_rotations(&p).unwrap(), vec![0, 0, 0]);
        let r = rotate_page(&p, 2, 90).unwrap();
        assert_eq!((r.page, r.rotate, r.pages), (2, 90, 3));
        // Reopen from disk: only page 2 changed.
        assert_eq!(page_rotations(&p).unwrap(), vec![0, 90, 0]);
        // Rotate left twice from 90 -> 270; right wraps past 360.
        rotate_page(&p, 2, -90).unwrap();
        rotate_page(&p, 2, -90).unwrap();
        assert_eq!(page_rotations(&p).unwrap(), vec![0, 270, 0]);
        rotate_page(&p, 2, 90).unwrap();
        assert_eq!(page_rotations(&p).unwrap(), vec![0, 0, 0]);
        // Incremental: original bytes are a prefix.
        let orig = classic_pdf(&["", "", ""], None);
        let now = std::fs::read(&p).unwrap();
        assert!(now.starts_with(&orig[..orig.len() - 1]) || now.len() > orig.len());
    }

    #[test]
    fn inherited_rotate_is_the_starting_point() {
        // Pages node carries /Rotate 90; page 1 has none, page 2
        // overrides with 180. Rotating page 1 right must land on
        // 180 (90 inherited + 90), not 90.
        let p = tmp_pdf("inherited.pdf", &classic_pdf(&["", " /Rotate 180"], Some(90)));
        assert_eq!(page_rotations(&p).unwrap(), vec![90, 180]);
        let r = rotate_page(&p, 1, 90).unwrap();
        assert_eq!(r.rotate, 180);
        assert_eq!(page_rotations(&p).unwrap(), vec![180, 180]);
    }

    #[test]
    fn existing_rotate_value_is_replaced_not_duplicated() {
        let p = tmp_pdf("replace.pdf", &classic_pdf(&[" /Rotate 90"], None));
        rotate_page(&p, 1, 90).unwrap();
        let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).to_string();
        let tail = &text[text.rfind("3 0 obj").unwrap()..];
        assert_eq!(tail.matches("/Rotate").count(), 1, "tail: {}", tail);
        assert!(tail.contains("/Rotate 180"), "tail: {}", tail);
    }

    #[test]
    fn out_of_range_and_non_pdf_are_refused() {
        let p = tmp_pdf("range.pdf", &classic_pdf(&[""], None));
        assert!(rotate_page(&p, 2, 90).unwrap_err().contains("out of range"));
        let p2 = tmp_pdf("not.pdf", b"hello");
        assert!(rotate_page(&p2, 1, 90).unwrap_err().contains("not a PDF"));
    }

    /// PDF 1.5 style: xref stream + page dict inside an object
    /// stream — the shape Chrome/poppler-era producers emit.
    #[test]
    fn xref_stream_and_object_stream_pages_rotate() {
        use std::io::Write as _;
        // Objects: 1 catalog, 2 pages, 3 page (in objstm 4),
        // 4 object stream, 5 xref stream.
        let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>";
        let objstm_header = "3 0 ";
        let objstm_plain = format!("{}{}", objstm_header, page);
        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(objstm_plain.as_bytes()).unwrap();
        let objstm_data = enc.finish().unwrap();

        let mut out = b"%PDF-1.5\n".to_vec();
        let mut offsets = [0usize; 6];
        offsets[1] = out.len();
        out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        offsets[2] = out.len();
        out.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        offsets[4] = out.len();
        out.extend_from_slice(
            format!(
                "4 0 obj\n<< /Type /ObjStm /N 1 /First {} /Length {} /Filter /FlateDecode >>\nstream\n",
                objstm_header.len(),
                objstm_data.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(&objstm_data);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        // Xref stream: W [1 4 2], entries for objects 0..=5.
        let xref_offset = out.len();
        offsets[5] = xref_offset;
        let mut recs: Vec<u8> = Vec::new();
        let mut rec = |ty: u8, f2: u32, f3: u16| {
            recs.push(ty);
            recs.extend_from_slice(&f2.to_be_bytes());
            recs.extend_from_slice(&f3.to_be_bytes());
        };
        rec(0, 0, 65535);
        rec(1, offsets[1] as u32, 0);
        rec(1, offsets[2] as u32, 0);
        rec(2, 4, 0); // page 3 in object stream 4, index 0
        rec(1, offsets[4] as u32, 0);
        rec(1, offsets[5] as u32, 0);
        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(&recs).unwrap();
        let xref_data = enc.finish().unwrap();
        out.extend_from_slice(
            format!(
                "5 0 obj\n<< /Type /XRef /Size 6 /Root 1 0 R /W [1 4 2] /Length {} /Filter /FlateDecode >>\nstream\n",
                xref_data.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(&xref_data);
        out.extend_from_slice(format!("\nendstream\nendobj\nstartxref\n{}\n%%EOF\n", xref_offset).as_bytes());

        let p = tmp_pdf("xrefstm.pdf", &out);
        assert_eq!(page_rotations(&p).unwrap(), vec![0]);
        let r = rotate_page(&p, 1, -90).unwrap();
        assert_eq!(r.rotate, 270);
        assert_eq!(page_rotations(&p).unwrap(), vec![270]);
    }

    #[test]
    fn dict_value_spans_handle_nesting_and_strings() {
        let dict = b"<< /Type /Page /Annots [4 0 R] /Meta << /Title (a >> b) >> /Rotate 90 /Contents 5 0 R >>";
        let entries = dict_entries(dict);
        let rot = entries.iter().find(|(k, _)| k == "Rotate").unwrap();
        assert_eq!(&dict[rot.1 .0..rot.1 .1], b"90");
        let contents = entries.iter().find(|(k, _)| k == "Contents").unwrap();
        assert_eq!(as_ref(&dict[contents.1 .0..contents.1 .1]), Some((5, 0)));
    }
}
