// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-books — Bookstand for Markhor.
//!
//! Library from ~/Books and ~/Documents (EPUB, PDF, TXT,
//! Markdown; recursive). EPUB is read by a small built-in
//! ZIP reader (stored + deflate via flate2) with OPF/spine
//! parsing — no external unzip needed. PDF text comes from
//! pdftotext when installed, and says so when it is not.
//! Reader: pagination, font size, table of contents,
//! bookmarks, in-book search, progress persisted under
//! ~/.local/share/markhor/books.json.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

use markhor_appkit::{Hits, Key};
use markhor_render::Weight;
use markhor_theme::{LiveTheme, Rgba};

// ---------------- book model ----------------

#[derive(Clone, Debug, PartialEq)]
enum Format { Epub, Pdf, Text, Markdown, Builtin }

impl Format {
    fn label(&self) -> &'static str {
        match self {
            Format::Epub => "EPUB",
            Format::Pdf => "PDF",
            Format::Text => "Text",
            Format::Markdown => "Markdown",
            Format::Builtin => "Sample",
        }
    }
}

#[derive(Clone, Debug)]
struct Book {
    path: PathBuf,
    title: String,
    author: String,
    format: Format,
}

#[derive(Clone, Debug)]
struct Chapter {
    title: String,
    paragraphs: Vec<String>,
}

fn title_from_path(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let cleaned = stem.replace(['_', '-'], " ");
    let mut out = String::new();
    for (i, word) in cleaned.split_whitespace().enumerate() {
        if !out.is_empty() { out.push(' '); }
        let lower = word.to_lowercase();
        if i > 0 && ["a", "an", "the", "and", "or", "of", "to", "in", "on", "for"].contains(&lower.as_str()) {
            out.push_str(&lower);
            continue;
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() { "Untitled".into() } else { out }
}

fn format_of(path: &Path) -> Option<Format> {
    match path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
        Some("epub") => Some(Format::Epub),
        Some("pdf") => Some(Format::Pdf),
        Some("txt") => Some(Format::Text),
        Some("md") | Some("markdown") => Some(Format::Markdown),
        _ => None,
    }
}

fn scan_dir(dir: &Path, depth: usize, out: &mut Vec<Book>) {
    if depth > 4 { return; }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if !name.starts_with('.') {
                scan_dir(&path, depth + 1, out);
            }
        } else if let Some(format) = format_of(&path) {
            // Cheap metadata: EPUB title/author need the OPF;
            // read it lazily on open, filename until then.
            out.push(Book {
                title: title_from_path(&path),
                author: String::new(),
                path,
                format,
            });
        }
    }
}

fn library_dirs() -> Vec<PathBuf> {
    if let Ok(extra) = std::env::var("MARKHOR_BOOKS_DIR") {
        let dirs: Vec<PathBuf> = extra.split(':').filter(|s| !s.is_empty()).map(PathBuf::from).collect();
        if !dirs.is_empty() { return dirs; }
    }
    let home = markhor_core::home_dir();
    vec![home.join("Books"), home.join("Documents")]
}

fn scan_library() -> Vec<Book> {
    let mut books = vec![Book {
        path: PathBuf::from("builtin://welcome"),
        title: "Welcome to Bookstand".into(),
        author: "Markhor".into(),
        format: Format::Builtin,
    }];
    for dir in library_dirs() {
        scan_dir(&dir, 0, &mut books);
    }
    books.sort_by(|a, b| {
        (a.format == Format::Builtin).cmp(&(b.format == Format::Builtin)).reverse()
            .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    books
}

// ---------------- text / markdown ----------------

fn is_chapter_heading(line: &str) -> Option<String> {
    let t = line.trim();
    if let Some(rest) = t.strip_prefix("# ") {
        return Some(rest.trim().to_string());
    }
    if let Some(rest) = t.strip_prefix("## ") {
        return Some(rest.trim().to_string());
    }
    let lower = t.to_lowercase();
    if (lower.starts_with("chapter ") || lower.starts_with("part "))
        && t.len() < 80
        && t.chars().filter(|c| c.is_alphabetic()).count() >= 3
    {
        return Some(t.to_string());
    }
    None
}

fn parse_text_book(text: &str, fallback_title: &str) -> Vec<Chapter> {
    let mut chapters: Vec<Chapter> = Vec::new();
    let mut current = Chapter { title: fallback_title.to_string(), paragraphs: Vec::new() };
    let mut para = String::new();
    let flush_para = |current: &mut Chapter, para: &mut String| {
        let p = para.trim().to_string();
        if !p.is_empty() {
            current.paragraphs.push(p);
        }
        para.clear();
    };
    for line in text.lines() {
        if let Some(heading) = is_chapter_heading(line) {
            flush_para(&mut current, &mut para);
            if !current.paragraphs.is_empty() || !chapters.is_empty() {
                chapters.push(std::mem::replace(
                    &mut current,
                    Chapter { title: heading, paragraphs: Vec::new() },
                ));
            } else {
                current.title = heading;
            }
            continue;
        }
        let t = line.trim();
        // Markdown emphasis markers read as noise in a reader.
        let t = t.trim_start_matches(['#', '>', ' ']).replace("**", "").replace("__", "");
        if t.is_empty() {
            flush_para(&mut current, &mut para);
        } else {
            if !para.is_empty() { para.push(' '); }
            para.push_str(t.trim());
        }
    }
    flush_para(&mut current, &mut para);
    if !current.paragraphs.is_empty() || chapters.is_empty() {
        chapters.push(current);
    }
    if chapters.iter().all(|c| c.paragraphs.is_empty()) {
        chapters = vec![Chapter {
            title: fallback_title.to_string(),
            paragraphs: vec!["This book appears to be empty.".into()],
        }];
    }
    chapters
}

fn builtin_book() -> Vec<Chapter> {
    parse_text_book(
        "# Welcome to Bookstand\n\
         Hello Alex, and welcome to Bookstand, the Markhor reader. \
         Your books live in the Books and Documents folders in your home directory. \
         Bookstand finds EPUB, PDF, plain text and Markdown files there, including in subfolders.\n\n\
         Open a book from the library shelf. Use the arrow keys, Page Up and Page Down, \
         or the chevrons at the bottom of the page to turn pages. Your place is remembered \
         for every book, so you can close Bookstand and pick up exactly where you left off.\n\n\
         # Reading Comfortably\n\
         The A minus and A plus icons change the reading size. The list icon opens the \
         table of contents, and the bookmark icon marks a page you want to return to. \
         Bookmarks are kept per book and listed beside the contents.\n\n\
         The magnifier searches inside the open book. Type a word and choose a result to \
         jump straight to that page. Search covers the whole book, not just the page on screen.\n\n\
         # About Your Books\n\
         EPUB books are opened directly by Bookstand, with their chapters in spine order. \
         PDF books are read through pdftotext when it is installed; if it is missing, \
         Bookstand tells you plainly instead of showing blank pages.\n\n\
         Nothing here leaves your computer. Reading progress and bookmarks are stored \
         locally under your Markhor data folder. Happy reading.",
        "Welcome to Bookstand",
    )
}

// ---------------- ZIP (EPUB container) ----------------

fn read_u16(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(off)?, *b.get(off + 1)?]))
}
fn read_u32(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes([*b.get(off)?, *b.get(off + 1)?, *b.get(off + 2)?, *b.get(off + 3)?]))
}

/// Minimal ZIP reader: central directory + local headers,
/// stored (0) and deflate (8) entries. Enough for EPUB,
/// which forbids encryption and multi-disk archives.
fn unzip_entries(data: &[u8]) -> Result<HashMap<String, Vec<u8>>, String> {
    // Find End Of Central Directory (scan the last 64 KiB).
    let start = data.len().saturating_sub(65557);
    let mut eocd = None;
    for i in (start..data.len().saturating_sub(21)).rev() {
        if read_u32(data, i) == Some(0x06054b50) {
            eocd = Some(i);
            break;
        }
    }
    let eocd = eocd.ok_or("not a ZIP/EPUB file (no central directory)")?;
    let count = read_u16(data, eocd + 10).unwrap_or(0) as usize;
    let mut off = read_u32(data, eocd + 16).ok_or("corrupt ZIP directory")? as usize;
    let mut out = HashMap::new();
    for _ in 0..count {
        if read_u32(data, off) != Some(0x02014b50) {
            break;
        }
        let method = read_u16(data, off + 10).unwrap_or(0);
        let comp_size = read_u32(data, off + 20).unwrap_or(0) as usize;
        let name_len = read_u16(data, off + 28).unwrap_or(0) as usize;
        let extra_len = read_u16(data, off + 30).unwrap_or(0) as usize;
        let comment_len = read_u16(data, off + 32).unwrap_or(0) as usize;
        let local_off = read_u32(data, off + 42).unwrap_or(0) as usize;
        let name_bytes = data.get(off + 46..off + 46 + name_len).unwrap_or(&[]);
        let name = String::from_utf8_lossy(name_bytes).to_string();
        off += 46 + name_len + extra_len + comment_len;
        if name.ends_with('/') || comp_size == 0 && name.is_empty() {
            continue;
        }
        // Local header: data follows its own name/extra.
        if read_u32(data, local_off) != Some(0x04034b50) {
            continue;
        }
        let lname = read_u16(data, local_off + 26).unwrap_or(0) as usize;
        let lextra = read_u16(data, local_off + 28).unwrap_or(0) as usize;
        let data_start = local_off + 30 + lname + lextra;
        let Some(comp) = data.get(data_start..data_start + comp_size) else {
            continue;
        };
        let bytes = match method {
            0 => comp.to_vec(),
            8 => {
                let mut decoder = flate2::read::DeflateDecoder::new(comp);
                let mut buf = Vec::new();
                match decoder.read_to_end(&mut buf) {
                    Ok(_) => buf,
                    Err(_) => continue,
                }
            }
            _ => continue,
        };
        out.insert(name, bytes);
    }
    if out.is_empty() {
        return Err("EPUB archive contained no readable entries".into());
    }
    Ok(out)
}

// ---------------- EPUB / XHTML ----------------

fn xml_attr(tag: &str, attr: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let needle = format!("{}={}", attr, quote);
        if let Some(pos) = tag.find(&needle) {
            let rest = &tag[pos + needle.len()..];
            if let Some(end) = rest.find(quote) {
                return Some(decode_entities(&rest[..end]));
            }
        }
    }
    None
}

fn xml_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{}", tag);
    let pos = xml.find(&open)?;
    let gt = xml[pos..].find('>')? + pos;
    let close = format!("</{}>", tag);
    let end = xml[gt..].find(&close)? + gt;
    let inner = strip_tags(&xml[gt + 1..end]);
    let inner = inner.trim().to_string();
    if inner.is_empty() { None } else { Some(inner) }
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        let Some(semi) = tail.find(';').filter(|i| *i <= 10) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let entity = &tail[1..semi];
        let decoded: Option<String> = match entity {
            "amp" => Some("&".into()),
            "lt" => Some("<".into()),
            "gt" => Some(">".into()),
            "quot" => Some("\"".into()),
            "apos" => Some("'".into()),
            "nbsp" => Some(" ".into()),
            "mdash" => Some("\u{2014}".into()),
            "ndash" => Some("\u{2013}".into()),
            "hellip" => Some("\u{2026}".into()),
            "rsquo" => Some("\u{2019}".into()),
            "lsquo" => Some("\u{2018}".into()),
            "rdquo" => Some("\u{201d}".into()),
            "ldquo" => Some("\u{201c}".into()),
            _ => {
                if let Some(hex) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32).map(|c| c.to_string())
                } else if let Some(dec) = entity.strip_prefix('#') {
                    dec.parse::<u32>().ok().and_then(char::from_u32).map(|c| c.to_string())
                } else {
                    None
                }
            }
        };
        match decoded {
            Some(d) => out.push_str(&d),
            None => out.push_str(&tail[..semi + 1]),
        }
        rest = &tail[semi + 1..];
    }
    out.push_str(rest);
    out
}

fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    // Drop script/style bodies wholesale.
    let mut owned = html.to_string();
    for tag in ["script", "style", "head"] {
        loop {
            let lower = owned.to_lowercase();
            let Some(start) = lower.find(&format!("<{}", tag)) else { break };
            let Some(end_rel) = lower[start..].find(&format!("</{}>", tag)) else { break };
            let end = (start + end_rel + tag.len() + 3).min(owned.len());
            owned.replace_range(start..end, "");
        }
    }
    let mut chars = owned.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            let mut tag = String::new();
            for tc in chars.by_ref() {
                if tc == '>' { break; }
                tag.push(tc);
            }
            let name = tag.trim().trim_start_matches('/').split_whitespace().next()
                .unwrap_or("").to_lowercase();
            let closing = tag.trim_start().starts_with('/');
            match name.as_str() {
                "p" | "div" | "h1" | "h2" | "h3" | "h4" | "li" | "blockquote" | "tr" => {
                    if closing { out.push_str("\n\n"); }
                }
                "br" => out.push('\n'),
                _ => {}
            }
        } else {
            out.push(c);
        }
    }
    decode_entities(&out)
}

fn html_to_chapter(html: &str, fallback: &str) -> Chapter {
    // Chapter title: first h1/h2, else <title>.
    let lower = html.to_lowercase();
    let mut title = None;
    for tag in ["h1", "h2", "title"] {
        if let Some(pos) = lower.find(&format!("<{}", tag)) {
            if let Some(gt) = html[pos..].find('>') {
                let start = pos + gt + 1;
                if let Some(end_rel) = lower[start..].find(&format!("</{}>", tag)) {
                    let text = strip_tags(&html[start..start + end_rel]);
                    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !text.is_empty() {
                        title = Some(text);
                        break;
                    }
                }
            }
        }
    }
    let text = strip_tags(html);
    let mut paragraphs: Vec<String> = text
        .split("\n\n")
        .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|p| !p.is_empty())
        .collect();
    // The heading that named the chapter is not body text.
    if let Some(t) = &title {
        if paragraphs.first().map(|p| p == t).unwrap_or(false) {
            paragraphs.remove(0);
        }
    }
    Chapter {
        title: title.unwrap_or_else(|| fallback.to_string()),
        paragraphs,
    }
}

fn resolve_href(base_dir: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or("");
    // Percent-decode the common cases.
    let mut decoded = String::new();
    let bytes = href.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&href[i + 1..i + 3], 16) {
                decoded.push(v as char);
                i += 3;
                continue;
            }
        }
        decoded.push(bytes[i] as char);
        i += 1;
    }
    let joined = if base_dir.is_empty() {
        decoded.clone()
    } else {
        format!("{}/{}", base_dir, decoded)
    };
    // Normalise . and ..
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => { parts.pop(); }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

struct EpubBook {
    title: String,
    author: String,
    chapters: Vec<Chapter>,
}

fn parse_epub(data: &[u8]) -> Result<EpubBook, String> {
    let entries = unzip_entries(data)?;
    let container = entries.get("META-INF/container.xml")
        .ok_or("EPUB has no META-INF/container.xml")?;
    let container = String::from_utf8_lossy(container);
    let opf_path = container.split("<rootfile ").nth(1)
        .and_then(|tag| xml_attr(tag, "full-path"))
        .ok_or("EPUB container names no OPF file")?;
    let opf = entries.get(&opf_path).ok_or("EPUB OPF file missing from archive")?;
    let opf = String::from_utf8_lossy(opf).to_string();
    let base_dir = match opf_path.rfind('/') {
        Some(pos) => opf_path[..pos].to_string(),
        None => String::new(),
    };
    let title = xml_text(&opf, "dc:title").unwrap_or_else(|| "Untitled".into());
    let author = xml_text(&opf, "dc:creator").unwrap_or_default();

    // Manifest: id -> href.
    let mut manifest: HashMap<String, String> = HashMap::new();
    for chunk in opf.split("<item ").skip(1) {
        let tag = chunk.split('>').next().unwrap_or("");
        if let (Some(id), Some(href)) = (xml_attr(tag, "id"), xml_attr(tag, "href")) {
            manifest.insert(id, resolve_href(&base_dir, &href));
        }
    }
    // Spine order.
    let mut spine: Vec<String> = Vec::new();
    if let Some(spine_start) = opf.find("<spine") {
        for chunk in opf[spine_start..].split("<itemref").skip(1) {
            let tag = chunk.split('>').next().unwrap_or("");
            if let Some(idref) = xml_attr(tag, "idref") {
                if let Some(href) = manifest.get(&idref) {
                    spine.push(href.clone());
                }
            }
        }
    }
    if spine.is_empty() {
        // Fall back to every XHTML entry in name order.
        let mut names: Vec<String> = entries.keys()
            .filter(|n| n.ends_with(".xhtml") || n.ends_with(".html") || n.ends_with(".htm"))
            .cloned().collect();
        names.sort();
        spine = names;
    }
    let mut chapters = Vec::new();
    for (i, href) in spine.iter().enumerate() {
        let Some(bytes) = entries.get(href) else { continue };
        let html = String::from_utf8_lossy(bytes);
        let chapter = html_to_chapter(&html, &format!("Chapter {}", i + 1));
        if !chapter.paragraphs.is_empty() {
            chapters.push(chapter);
        }
    }
    if chapters.is_empty() {
        return Err("EPUB contained no readable chapters".into());
    }
    Ok(EpubBook { title, author, chapters })
}

// ---------------- PDF ----------------

fn load_pdf(path: &Path, fallback_title: &str) -> Result<Vec<Chapter>, String> {
    let output = std::process::Command::new("pdftotext")
        .arg("-enc").arg("UTF-8")
        .arg(path).arg("-")
        .output();
    match output {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            if text.trim().is_empty() {
                return Err("pdftotext extracted no text — this PDF may be scanned images.".into());
            }
            // Form feeds separate PDF pages; keep them as
            // chapters so the contents list mirrors the PDF.
            let pages: Vec<&str> = text.split('\u{c}').filter(|p| !p.trim().is_empty()).collect();
            if pages.len() > 1 {
                let chapters = pages.iter().enumerate().map(|(i, page)| {
                    let mut ch = parse_text_book(page, &format!("Page {}", i + 1));
                    if ch.len() == 1 {
                        ch[0].title = format!("Page {}", i + 1);
                        ch.into_iter().next().unwrap()
                    } else {
                        Chapter {
                            title: format!("Page {}", i + 1),
                            paragraphs: ch.into_iter().flat_map(|c| c.paragraphs).collect(),
                        }
                    }
                }).collect();
                Ok(chapters)
            } else {
                Ok(parse_text_book(&text, fallback_title))
            }
        }
        Ok(out) => Err(format!(
            "pdftotext could not read this PDF ({})",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        Err(_) => Err(
            "PDF reading needs pdftotext (poppler-utils), which is not installed.".into(),
        ),
    }
}

fn load_book(book: &Book) -> Result<(String, String, Vec<Chapter>), String> {
    match book.format {
        Format::Builtin => Ok((book.title.clone(), book.author.clone(), builtin_book())),
        Format::Epub => {
            let data = std::fs::read(&book.path)
                .map_err(|e| format!("Could not read {}: {}", book.path.display(), e))?;
            let epub = parse_epub(&data)?;
            Ok((epub.title, epub.author, epub.chapters))
        }
        Format::Pdf => Ok((
            book.title.clone(),
            book.author.clone(),
            load_pdf(&book.path, &book.title)?,
        )),
        Format::Text | Format::Markdown => {
            let text = std::fs::read_to_string(&book.path)
                .map_err(|e| format!("Could not read {}: {}", book.path.display(), e))?;
            Ok((book.title.clone(), book.author.clone(), parse_text_book(&text, &book.title)))
        }
    }
}

// ---------------- pagination ----------------

fn wrap_paragraph(text: &str, width: usize) -> Vec<String> {
    let width = width.max(4);
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let mut word = word.to_string();
        // Split words longer than a line.
        while word.chars().count() > width {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            let head: String = word.chars().take(width).collect();
            lines.push(head);
            word = word.chars().skip(width).collect();
        }
        if line.is_empty() {
            line = word;
        } else if line.chars().count() + 1 + word.chars().count() <= width {
            line.push(' ');
            line.push_str(&word);
        } else {
            lines.push(std::mem::take(&mut line));
            line = word;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[derive(Clone, Debug)]
struct Page {
    chapter: usize,
    /// (line text, is_first_line_of_paragraph)
    lines: Vec<(String, bool)>,
}

fn paginate(chapters: &[Chapter], chars_per_line: usize, lines_per_page: usize) -> Vec<Page> {
    let lines_per_page = lines_per_page.max(4);
    let mut pages = Vec::new();
    for (ci, chapter) in chapters.iter().enumerate() {
        let mut page = Page { chapter: ci, lines: Vec::new() };
        // Chapter title takes the first two line slots.
        page.lines.push((chapter.title.clone(), true));
        page.lines.push((String::new(), false));
        for para in &chapter.paragraphs {
            let wrapped = wrap_paragraph(para, chars_per_line);
            for (li, line) in wrapped.into_iter().enumerate() {
                if page.lines.len() >= lines_per_page {
                    pages.push(std::mem::replace(&mut page, Page { chapter: ci, lines: Vec::new() }));
                }
                page.lines.push((line, li == 0));
            }
            // Blank line between paragraphs.
            if page.lines.len() < lines_per_page {
                page.lines.push((String::new(), false));
            }
        }
        pages.push(page);
    }
    if pages.is_empty() {
        pages.push(Page { chapter: 0, lines: vec![("Empty book".into(), true)] });
    }
    pages
}

fn search_pages(pages: &[Page], query: &str) -> Vec<(usize, String)> {
    let q = query.trim().to_lowercase();
    if q.len() < 2 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        for (line, _) in &page.lines {
            if line.to_lowercase().contains(&q) {
                out.push((i, line.trim().to_string()));
                break;
            }
        }
        if out.len() >= 60 {
            break;
        }
    }
    out
}

// ---------------- app ----------------

#[derive(Clone, Copy, PartialEq)]
enum View { Library, Reader }

#[derive(Clone, Copy, PartialEq)]
enum SideTab { Contents, Bookmarks }

fn store_path() -> std::path::PathBuf {
    markhor_core::data_dir().join("books.json")
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    view: View,
    books: Vec<Book>,
    lib_scroll: usize,
    lib_query: String,
    lib_query_c: usize,
    lib_focus: bool,
    // Reader state.
    current: Option<usize>,
    chapters: Vec<Chapter>,
    pages: Vec<Page>,
    page: usize,
    font_size: f64,
    page_sig: (usize, i32, i32, i32),
    side_open: bool,
    side_tab: SideTab,
    side_scroll: usize,
    search_open: bool,
    search: String,
    search_c: usize,
    search_focus: bool,
    // Persisted: path -> (page, font_size, total_pages)
    progress: HashMap<String, (usize, f64, usize)>,
    bookmarks: HashMap<String, Vec<usize>>,
    status: String,
    dirty: bool,
}

impl App {
    fn save(&self) {
        let progress: serde_json::Map<String, serde_json::Value> = self.progress.iter()
            .map(|(k, (p, f, total))| (k.clone(), serde_json::json!({
                "page": p, "font": f, "total": total,
            }))).collect();
        let bookmarks: serde_json::Map<String, serde_json::Value> = self.bookmarks.iter()
            .map(|(k, v)| (k.clone(), serde_json::json!(v))).collect();
        let v = serde_json::json!({ "progress": progress, "bookmarks": bookmarks });
        markhor_appkit::save_json(&store_path(), &v);
    }

    fn current_key(&self) -> Option<String> {
        self.current.map(|i| self.books[i].path.to_string_lossy().to_string())
    }

    fn remember_place(&mut self) {
        if let Some(key) = self.current_key() {
            self.progress.insert(key, (self.page, self.font_size, self.pages.len()));
            self.save();
        }
    }

    fn open_book(&mut self, idx: usize) {
        let Some(book) = self.books.get(idx).cloned() else { return };
        match load_book(&book) {
            Ok((title, author, chapters)) => {
                self.books[idx].title = title;
                if !author.is_empty() {
                    self.books[idx].author = author;
                }
                self.current = Some(idx);
                self.chapters = chapters;
                self.pages = Vec::new();
                self.page_sig = (usize::MAX, 0, 0, 0);
                let key = book.path.to_string_lossy().to_string();
                if let Some((page, font, _)) = self.progress.get(&key).copied() {
                    self.page = page;
                    self.font_size = font.clamp(12.0, 28.0);
                } else {
                    self.page = 0;
                }
                self.view = View::Reader;
                self.search_open = false;
                self.side_scroll = 0;
                self.status = format!("Opened {}", self.books[idx].title);
                println!("BOOKS_OPEN title={} chapters={}", self.books[idx].title, self.chapters.len());
            }
            Err(e) => {
                self.status = e;
                println!("BOOKS_OPEN_ERROR {}", self.status);
            }
        }
        self.dirty = true;
    }

    fn ensure_pages(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, text_w: i32, text_h: i32) {
        // Measure the real average glyph width instead of
        // guessing an em fraction (guesses ellipsised lines).
        let sample = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 ";
        let (sample_w, _) = markhor_render::text_size(
            ctx, &m.font_family, self.font_size, Weight::Normal, sample);
        let char_w = (sample_w / sample.len() as f64).max(1.0);
        let chars = ((text_w as f64) / char_w).floor() as i32;
        let lines = ((text_h as f64) / (self.font_size * 1.55)).floor() as i32;
        let sig = (self.current.unwrap_or(usize::MAX), chars, lines, (self.font_size * 10.0) as i32);
        if sig == self.page_sig && !self.pages.is_empty() {
            return;
        }
        let fraction = if self.pages.is_empty() {
            None
        } else {
            Some(self.page as f64 / self.pages.len().max(1) as f64)
        };
        self.pages = paginate(&self.chapters, chars.max(20) as usize, lines.max(6) as usize);
        if let Some(f) = fraction {
            self.page = ((f * self.pages.len() as f64) as usize).min(self.pages.len() - 1);
        }
        self.page = self.page.min(self.pages.len().saturating_sub(1));
        self.page_sig = sig;
    }

    fn goto_page(&mut self, page: usize) {
        self.page = page.min(self.pages.len().saturating_sub(1));
        self.remember_place();
        self.dirty = true;
    }

    fn act(&mut self, action: &str) {
        match action {
            "lib:back" => {
                self.remember_place();
                self.view = View::Library;
                self.books = scan_library();
            }
            "lib:refresh" => {
                self.books = scan_library();
                self.status = format!("{} books in your library", self.books.len());
            }
            "field:lib" => self.lib_focus = true,
            "lib:clear" => {
                self.lib_query.clear();
                self.lib_query_c = 0;
                self.lib_focus = true;
                self.lib_scroll = 0;
            }
            "page:prev" => {
                if self.page > 0 { self.goto_page(self.page - 1); }
            }
            "page:next" => {
                if self.page + 1 < self.pages.len() { self.goto_page(self.page + 1); }
            }
            "font:-" => {
                self.font_size = (self.font_size - 1.0).max(12.0);
                self.remember_place();
            }
            "font:+" => {
                self.font_size = (self.font_size + 1.0).min(28.0);
                self.remember_place();
            }
            "side:toggle" => self.side_open = !self.side_open,
            "side:contents" => { self.side_tab = SideTab::Contents; self.side_scroll = 0; }
            "side:bookmarks" => { self.side_tab = SideTab::Bookmarks; self.side_scroll = 0; }
            "bookmark:toggle" => {
                if let Some(key) = self.current_key() {
                    let list = self.bookmarks.entry(key).or_default();
                    if let Some(pos) = list.iter().position(|p| *p == self.page) {
                        list.remove(pos);
                        self.status = format!("Bookmark removed from page {}", self.page + 1);
                    } else {
                        list.push(self.page);
                        list.sort_unstable();
                        self.status = format!("Bookmarked page {}", self.page + 1);
                    }
                    self.save();
                }
            }
            "search:toggle" => {
                self.search_open = !self.search_open;
                self.search_focus = self.search_open;
            }
            "field:search" => self.search_focus = true,
            "search:clear" => {
                self.search.clear();
                self.search_c = 0;
                self.search_focus = true;
            }
            a if a.starts_with("book:") => {
                if let Ok(i) = a[5..].parse::<usize>() {
                    self.open_book(i);
                }
            }
            a if a.starts_with("chapter:") => {
                if let Ok(ci) = a[8..].parse::<usize>() {
                    if let Some(p) = self.pages.iter().position(|p| p.chapter == ci) {
                        self.goto_page(p);
                    }
                }
            }
            a if a.starts_with("goto:") => {
                if let Ok(p) = a[5..].parse::<usize>() {
                    self.goto_page(p);
                    self.search_open = false;
                }
            }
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
        match self.view {
            View::Library => self.draw_library(&ctx, w, h, &m, &t),
            View::Reader => self.draw_reader(&ctx, w, h, &m, &t),
        }
        markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        let pad = m.spacing_lg;
        markhor_appkit::draw_status_line(
            &ctx, pad as f64, (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64,
            (w - pad * 2) as f64, &self.status, &m, &t,
        );
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }

    fn draw_library(
        &mut self, ctx: &cairo::Context, w: i32, h: i32,
        m: &markhor_theme::Metrics, t: &markhor_theme::Theme,
    ) {
        let pad = m.spacing_lg;
        let ink = t.colors.c(&t.colors.text);
        let secondary = t.colors.c(&t.colors.text_secondary);
        markhor_appkit::heading_box(ctx, pad, 14, 260, m, t, "Bookstand");
        let search_w = 300.min(w - 340).max(160);
        markhor_appkit::search_field(
            ctx, &mut self.hits, w - pad - search_w - 36, 12, search_w,
            &self.lib_query, self.lib_query_c, self.lib_focus,
            "Search library", "field:lib", Some("lib:clear"), m, t,
        );
        icon_button(ctx, &mut self.hits, w - pad - 28, 12, "lib:refresh", t, |c, cx, cy, col| {
            draw_refresh(c, cx, cy, col);
        });
        markhor_render::draw_text_box(
            ctx, pad as f64, 48.0, (w - pad * 2) as f64, &m.font_family,
            m.small_font_size, Weight::Normal, secondary,
            "Books from ~/Books and ~/Documents — EPUB, PDF, text and Markdown.",
            false,
        );

        let q = self.lib_query.trim().to_lowercase();
        let visible: Vec<usize> = self.books.iter().enumerate()
            .filter(|(_, b)| q.is_empty()
                || b.title.to_lowercase().contains(&q)
                || b.author.to_lowercase().contains(&q))
            .map(|(i, _)| i)
            .collect();

        let top = 78;
        let card_w = 168;
        let card_h = 252;
        let cols = ((w - pad * 2 + m.spacing_lg) / (card_w + m.spacing_lg)).max(1) as usize;
        let rows_visible = ((h - top - 36) / (card_h + m.spacing_lg)).max(1) as usize;
        let max_scroll = visible.len().div_ceil(cols).saturating_sub(rows_visible);
        self.lib_scroll = self.lib_scroll.min(max_scroll);
        if visible.is_empty() {
            markhor_render::draw_text_multiline(
                ctx, pad as f64, (top + 30) as f64, (w - pad * 2) as f64,
                &m.font_family, m.heading_font_size, Weight::Semibold, ink,
                "No books match.", 1, false,
            );
            markhor_render::draw_text_multiline(
                ctx, pad as f64, (top + 62) as f64, (w - pad * 2).min(560) as f64,
                &m.font_family, m.font_size, Weight::Normal, secondary,
                "Add EPUB, PDF, text or Markdown files to ~/Books or ~/Documents, then tap refresh.",
                3, false,
            );
        }
        for (vi, &bi) in visible.iter().skip(self.lib_scroll * cols).take(cols * rows_visible).enumerate() {
            let book = self.books[bi].clone();
            let cx = pad + (vi % cols) as i32 * (card_w + m.spacing_lg);
            let cy = top + (vi / cols) as i32 * (card_h + m.spacing_lg);
            // Cover.
            let (cover, cover_ink) = cover_colours(&book.title);
            markhor_render::fill_rounded(ctx, cx as f64, cy as f64, card_w as f64, 196.0, 10.0, cover);
            // Spine shading + a rule under the title block.
            markhor_render::fill_rounded(ctx, cx as f64, cy as f64, 12.0, 196.0, 6.0, Rgba(0.0, 0.0, 0.0, 0.20));
            markhor_render::set(ctx, cover_ink.with_alpha(0.55));
            ctx.rectangle((cx + 24) as f64, (cy + 150) as f64, 34.0, 3.0);
            let _ = ctx.fill();
            markhor_render::draw_text_multiline(
                ctx, (cx + 24) as f64, (cy + 18) as f64, (card_w - 40) as f64,
                &m.font_family, m.font_size + 3.0, Weight::Bold, cover_ink,
                &book.title, 5, false,
            );
            if !book.author.is_empty() {
                markhor_render::draw_text_box(
                    ctx, (cx + 24) as f64, (cy + 196 - 30) as f64, (card_w - 40) as f64,
                    &m.font_family, m.small_font_size, Weight::Semibold,
                    cover_ink.with_alpha(0.85), &book.author, false,
                );
            }
            // Title + format under the cover.
            markhor_render::draw_text_box(
                ctx, cx as f64, (cy + 204) as f64, card_w as f64, &m.font_family,
                m.font_size, Weight::Semibold, ink, &book.title, false,
            );
            let key = book.path.to_string_lossy().to_string();
            let progress_text = match self.progress.get(&key) {
                Some((page, _, total)) if *total > 0 => {
                    format!("{} · {}% read", book.format.label(), (page + 1) * 100 / total.max(&1))
                }
                _ => book.format.label().to_string(),
            };
            markhor_render::draw_text_box(
                ctx, cx as f64, (cy + 226) as f64, card_w as f64, &m.font_family,
                m.small_font_size, Weight::Normal, secondary, &progress_text, false,
            );
            if let Some((page, _, total)) = self.progress.get(&key).copied() {
                if total > 0 {
                    markhor_appkit::draw_progress_bar(
                        ctx, cx as f64, (cy + 244) as f64, card_w as f64,
                        (page + 1) as f64 / total as f64, t,
                    );
                }
            }
            self.hits.push(cx, cy, card_w, card_h, &format!("book:{}", bi));
        }
        if self.status.is_empty() {
            self.status = format!("{} book{} in your library", self.books.len(),
                if self.books.len() == 1 { "" } else { "s" });
        }
    }

    fn draw_reader(
        &mut self, ctx: &cairo::Context, w: i32, h: i32,
        m: &markhor_theme::Metrics, t: &markhor_theme::Theme,
    ) {
        let pad = m.spacing_lg;
        let ink = t.colors.c(&t.colors.text);
        let secondary = t.colors.c(&t.colors.text_secondary);
        let accent = t.colors.c(&t.colors.accent);
        let Some(current) = self.current else { return };
        let book = self.books[current].clone();

        // Top bar: back, title, icons.
        icon_button(ctx, &mut self.hits, pad, 10, "lib:back", t, |c, cx, cy, col| {
            draw_chevron(c, cx, cy, col, false);
        });
        markhor_render::draw_text_box_vcenter(
            ctx, (pad + 38) as f64, 8.0, (w - pad * 2 - 320) as f64, 32.0,
            &m.font_family, m.font_size + 1.0, Weight::Semibold, ink, &book.title, false,
        );
        let key = book.path.to_string_lossy().to_string();
        let bookmarked = self.bookmarks.get(&key)
            .map(|list| list.contains(&self.page)).unwrap_or(false);
        let mut ix = w - pad - 28;
        icon_button(ctx, &mut self.hits, ix, 10, "search:toggle", t, |c, cx, cy, col| {
            draw_magnifier(c, cx, cy, col);
        });
        ix -= 36;
        let bookmark_col = if bookmarked { accent } else { secondary };
        icon_button(ctx, &mut self.hits, ix, 10, "bookmark:toggle", t, |c, cx, cy, _col| {
            draw_bookmark(c, cx, cy, bookmarked, bookmark_col);
        });
        ix -= 36;
        icon_button(ctx, &mut self.hits, ix, 10, "side:toggle", t, |c, cx, cy, col| {
            draw_list(c, cx, cy, col);
        });
        ix -= 36;
        icon_button(ctx, &mut self.hits, ix, 10, "font:+", t, |c, cx, cy, col| {
            draw_text_size(c, cx, cy, col, true);
        });
        ix -= 36;
        icon_button(ctx, &mut self.hits, ix, 10, "font:-", t, |c, cx, cy, col| {
            draw_text_size(c, cx, cy, col, false);
        });

        let mut top = 52;
        // In-book search row + results.
        if self.search_open {
            let field_w = (w - pad * 2).min(560);
            markhor_appkit::search_field(
                ctx, &mut self.hits, pad, top, field_w,
                &self.search, self.search_c, self.search_focus,
                "Search in this book", "field:search", Some("search:clear"), m, t,
            );
            top += m.field_height + m.spacing_sm;
        }

        // Layout: optional sidebar, centred page card.
        let side_w = if self.side_open { 250.min(w / 3).max(190) } else { 0 };
        let page_area_x = side_w;
        let page_area_w = w - side_w;
        let card_w = (page_area_w - pad * 2).min(760).max(280);
        let card_x = page_area_x + (page_area_w - card_w) / 2;
        let card_y = top;
        let card_h = (h - card_y - 64).max(160);
        let text_x = card_x + 44;
        let text_w = card_w - 88;
        let text_y = card_y + 34;
        let text_h = card_h - 68;
        self.ensure_pages(ctx, m, text_w, text_h);

        if self.side_open {
            markhor_render::set(ctx, t.colors.c(&t.colors.surface).with_alpha(0.55));
            ctx.rectangle(0.0, top as f64, side_w as f64, (h - top) as f64);
            let _ = ctx.fill();
            markhor_appkit::draw_hairline_v(ctx, side_w as f64, top as f64, (h - top) as f64, t);
            // Tabs.
            let tab_w = (side_w - pad * 2 - m.spacing_sm) / 2;
            for (i, (label, action, active)) in [
                ("Contents", "side:contents", self.side_tab == SideTab::Contents),
                ("Bookmarks", "side:bookmarks", self.side_tab == SideTab::Bookmarks),
            ].iter().enumerate() {
                let tx = pad + i as i32 * (tab_w + m.spacing_sm);
                markhor_render::fill_rounded(
                    ctx, tx as f64, (top + 4) as f64, tab_w as f64, 26.0, 13.0,
                    if *active { accent.with_alpha(0.22) }
                    else { t.colors.c(&t.colors.surface).with_alpha(0.7) },
                );
                markhor_render::draw_text_box_vcenter(
                    ctx, tx as f64, (top + 4) as f64, tab_w as f64, 26.0,
                    &m.font_family, m.font_size,
                    if *active { Weight::Semibold } else { Weight::Normal },
                    ink, label, true,
                );
                self.hits.push(tx, top + 4, tab_w, 26, action);
            }
            let list_top = top + 42;
            let row_h = 30;
            let rows = ((h - list_top - 40) / row_h).max(1) as usize;
            match self.side_tab {
                SideTab::Contents => {
                    self.side_scroll = self.side_scroll.min(self.chapters.len().saturating_sub(1));
                    let current_chapter = self.pages.get(self.page).map(|p| p.chapter).unwrap_or(0);
                    for (vi, chapter) in self.chapters.iter().skip(self.side_scroll).take(rows).enumerate() {
                        let ci = self.side_scroll + vi;
                        let ry = list_top + vi as i32 * row_h;
                        if ci == current_chapter {
                            let (fill, _) = t.colors.accent_pair();
                            markhor_render::fill_rounded(
                                ctx, m.spacing_sm as f64, ry as f64,
                                (side_w - m.spacing_sm * 2) as f64, (row_h - 2) as f64,
                                m.selection_radius, fill.with_alpha(0.24),
                            );
                        }
                        markhor_render::draw_text_box_vcenter(
                            ctx, pad as f64, ry as f64, (side_w - pad * 2 - 44) as f64,
                            row_h as f64, &m.font_family, m.font_size,
                            if ci == current_chapter { Weight::Semibold } else { Weight::Normal },
                            ink, &chapter.title, false,
                        );
                        if let Some(p) = self.pages.iter().position(|p| p.chapter == ci) {
                            markhor_render::draw_text_box_vcenter(
                                ctx, (side_w - pad - 44) as f64, ry as f64, 44.0, row_h as f64,
                                &m.font_family, m.small_font_size, Weight::Normal,
                                secondary, &format!("{}", p + 1), false,
                            );
                        }
                        self.hits.push(m.spacing_sm, ry, side_w - m.spacing_sm * 2, row_h - 2,
                            &format!("chapter:{}", ci));
                    }
                }
                SideTab::Bookmarks => {
                    let list = self.bookmarks.get(&key).cloned().unwrap_or_default();
                    if list.is_empty() {
                        markhor_render::draw_text_multiline(
                            ctx, pad as f64, (list_top + 8) as f64, (side_w - pad * 2) as f64,
                            &m.font_family, m.small_font_size, Weight::Normal, secondary,
                            "No bookmarks yet.\nTap the bookmark icon on a page.", 3, false,
                        );
                    }
                    for (vi, page) in list.iter().skip(self.side_scroll).take(rows).enumerate() {
                        let ry = list_top + vi as i32 * row_h;
                        draw_bookmark(ctx, (pad + 8) as f64, (ry + row_h / 2) as f64, true, accent);
                        let chapter_title = self.pages.get(*page)
                            .and_then(|p| self.chapters.get(p.chapter))
                            .map(|c| c.title.clone()).unwrap_or_default();
                        markhor_render::draw_text_box_vcenter(
                            ctx, (pad + 24) as f64, ry as f64, (side_w - pad * 2 - 24) as f64,
                            row_h as f64, &m.font_family, m.font_size, Weight::Normal, ink,
                            &format!("Page {} · {}", page + 1, chapter_title), false,
                        );
                        self.hits.push(m.spacing_sm, ry, side_w - m.spacing_sm * 2, row_h - 2,
                            &format!("goto:{}", page));
                    }
                }
            }
        }

        // Page card.
        markhor_render::fill_rounded(
            ctx, card_x as f64, card_y as f64, card_w as f64, card_h as f64,
            m.card_radius, t.colors.c(&t.colors.surface).with_alpha(0.85),
        );
        if let Some(page) = self.pages.get(self.page).cloned() {
            let line_h = self.font_size * 1.55;
            for (li, (line, para_start)) in page.lines.iter().enumerate() {
                let ly = text_y as f64 + li as f64 * line_h;
                if ly + line_h > (card_y + card_h - 20) as f64 {
                    break;
                }
                if li == 0 {
                    // Chapter title line.
                    markhor_render::draw_text_box(
                        ctx, text_x as f64, ly, text_w as f64, &m.font_family,
                        self.font_size + 5.0, Weight::Bold, ink, line, false,
                    );
                } else if !line.is_empty() {
                    let indent = if *para_start { 0.0 } else { 0.0 };
                    markhor_render::draw_text_box(
                        ctx, text_x as f64 + indent, ly, text_w as f64, &m.font_family,
                        self.font_size, Weight::Normal, ink, line, false,
                    );
                }
            }
        }

        // Search results panel over the page's right side.
        if self.search_open && self.search.trim().len() >= 2 {
            let search_results = search_pages(&self.pages, &self.search);
            let panel_w = 380.min(w - pad * 2);
            let panel_x = w - pad - panel_w;
            let panel_y = top;
            let row_h = 44;
            let shown = search_results.len().min(8);
            let panel_h = 34 + shown as i32 * row_h;
            markhor_render::fill_rounded(
                ctx, panel_x as f64, panel_y as f64, panel_w as f64, panel_h as f64,
                m.card_radius, t.colors.c(&t.colors.background),
            );
            markhor_render::stroke_rounded(
                ctx, panel_x as f64, panel_y as f64, panel_w as f64, panel_h as f64,
                m.card_radius, t.colors.c(&t.colors.border), 1.0,
            );
            markhor_appkit::draw_section_header(
                ctx, (panel_x + 14) as f64, (panel_y + 8) as f64, (panel_w - 28) as f64,
                &format!("{} MATCH{}", search_results.len(),
                    if search_results.len() == 1 { "" } else { "ES" }),
                m, t,
            );
            for (vi, (page, snippet)) in search_results.iter().take(shown).enumerate() {
                let ry = panel_y + 32 + vi as i32 * row_h;
                markhor_render::draw_text_box(
                    ctx, (panel_x + 14) as f64, ry as f64, (panel_w - 28) as f64,
                    &m.font_family, m.small_font_size, Weight::Semibold, accent,
                    &format!("Page {}", page + 1), false,
                );
                markhor_render::draw_text_box(
                    ctx, (panel_x + 14) as f64, (ry + 18) as f64, (panel_w - 28) as f64,
                    &m.font_family, m.font_size, Weight::Normal, ink, snippet, false,
                );
                self.hits.push(panel_x, ry, panel_w, row_h, &format!("goto:{}", page));
            }
        }

        // Bottom bar: prev/next chevrons + progress.
        let by = h - 52;
        icon_button(ctx, &mut self.hits, card_x, by, "page:prev", t, |c, cx, cy, col| {
            draw_chevron(c, cx, cy, col, false);
        });
        icon_button(ctx, &mut self.hits, card_x + card_w - 28, by, "page:next", t, |c, cx, cy, col| {
            draw_chevron(c, cx, cy, col, true);
        });
        let total = self.pages.len().max(1);
        let chapter_title = self.pages.get(self.page)
            .and_then(|p| self.chapters.get(p.chapter))
            .map(|c| c.title.clone()).unwrap_or_default();
        markhor_render::draw_text_box_vcenter(
            ctx, (card_x + 40) as f64, by as f64, (card_w - 80) as f64, 28.0,
            &m.font_family, m.small_font_size, Weight::Normal, secondary,
            &format!("{} · Page {} of {} · {}%", chapter_title, self.page + 1, total,
                (self.page + 1) * 100 / total),
            true,
        );
        markhor_appkit::draw_progress_bar(
            ctx, (card_x + 40) as f64, (by + 30) as f64, (card_w - 80) as f64,
            (self.page + 1) as f64 / total as f64, t,
        );
    }
}

fn cover_colours(title: &str) -> (Rgba, Rgba) {
    const COVERS: &[&str] = &[
        "#2f6fed", "#e4572e", "#2a9d8f", "#7d3ff2",
        "#c2185b", "#1565c0", "#6d4c41", "#00838f",
        "#ad1457", "#4527a0", "#2e7d32", "#ef6c00",
    ];
    let hash = title.bytes().fold(0u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
    (Rgba::rgb(COVERS[(hash as usize) % COVERS.len()]), Rgba(1.0, 1.0, 1.0, 1.0))
}

fn icon_button<F: FnOnce(&cairo::Context, f64, f64, Rgba)>(
    ctx: &cairo::Context, hits: &mut Hits, x: i32, y: i32, action: &str,
    t: &markhor_theme::Theme, draw: F,
) {
    let ink = t.colors.c(&t.colors.text_secondary);
    markhor_render::fill_rounded(ctx, x as f64, y as f64, 28.0, 28.0, 14.0,
        t.colors.c(&t.colors.surface).with_alpha(0.85));
    draw(ctx, x as f64 + 14.0, y as f64 + 14.0, ink);
    hits.push(x, y, 28, 28, action);
}

fn stroke_icon(ctx: &cairo::Context, col: Rgba) {
    markhor_render::set(ctx, col);
    ctx.set_line_width(1.9);
    ctx.set_line_cap(cairo::LineCap::Round);
    ctx.set_line_join(cairo::LineJoin::Round);
}

fn draw_chevron(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba, right: bool) {
    stroke_icon(ctx, col);
    let dir = if right { 1.0 } else { -1.0 };
    ctx.new_path();
    ctx.move_to(cx - dir * 4.0, cy - 8.0);
    ctx.line_to(cx + dir * 5.0, cy);
    ctx.line_to(cx - dir * 4.0, cy + 8.0);
    let _ = ctx.stroke();
}

fn draw_refresh(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba) {
    stroke_icon(ctx, col);
    ctx.new_path();
    ctx.arc(cx, cy, 8.0, -0.6, 4.4);
    let _ = ctx.stroke();
    ctx.new_path();
    ctx.move_to(cx + 8.5, cy - 7.0);
    ctx.line_to(cx + 5.0, cy - 1.5);
    ctx.line_to(cx + 1.0, cy - 5.5);
    let _ = ctx.stroke();
}

fn draw_magnifier(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba) {
    stroke_icon(ctx, col);
    ctx.new_path();
    ctx.arc(cx - 2.0, cy - 2.0, 6.5, 0.0, std::f64::consts::TAU);
    let _ = ctx.stroke();
    ctx.new_path();
    ctx.move_to(cx + 3.0, cy + 3.0);
    ctx.line_to(cx + 8.5, cy + 8.5);
    let _ = ctx.stroke();
}

fn draw_bookmark(ctx: &cairo::Context, cx: f64, cy: f64, filled: bool, col: Rgba) {
    ctx.new_path();
    ctx.move_to(cx - 6.0, cy - 9.0);
    ctx.line_to(cx + 6.0, cy - 9.0);
    ctx.line_to(cx + 6.0, cy + 9.0);
    ctx.line_to(cx, cy + 4.0);
    ctx.line_to(cx - 6.0, cy + 9.0);
    ctx.close_path();
    if filled {
        markhor_render::set(ctx, col);
        let _ = ctx.fill();
    } else {
        stroke_icon(ctx, col);
        let _ = ctx.stroke();
    }
}

fn draw_list(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba) {
    stroke_icon(ctx, col);
    for dy in [-6.0, 0.0, 6.0] {
        markhor_render::set(ctx, col);
        ctx.new_path();
        ctx.arc(cx - 8.0, cy + dy, 1.8, 0.0, std::f64::consts::TAU);
        let _ = ctx.fill();
        stroke_icon(ctx, col);
        ctx.new_path();
        ctx.move_to(cx - 3.0, cy + dy);
        ctx.line_to(cx + 9.0, cy + dy);
        let _ = ctx.stroke();
    }
}

fn draw_text_size(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba, bigger: bool) {
    stroke_icon(ctx, col);
    let s = if bigger { 1.0 } else { 0.72 };
    ctx.new_path();
    ctx.move_to(cx - 8.0 * s - 2.0, cy + 7.0 * s);
    ctx.line_to(cx - 2.0, cy - 8.0 * s);
    ctx.line_to(cx + 4.0 * s - 2.0, cy + 7.0 * s);
    ctx.move_to(cx - 5.5 * s - 2.0, cy + 2.0 * s);
    ctx.line_to(cx + 1.5 * s - 2.0, cy + 2.0 * s);
    let _ = ctx.stroke();
    // Plus / minus badge.
    ctx.new_path();
    ctx.move_to(cx + 5.0, cy - 6.0);
    ctx.line_to(cx + 10.0, cy - 6.0);
    if bigger {
        ctx.move_to(cx + 7.5, cy - 8.5);
        ctx.line_to(cx + 7.5, cy - 3.5);
    }
    let _ = ctx.stroke();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-books [book-path]");
        return;
    }
    let store = markhor_appkit::load_json(&store_path());
    let mut progress: HashMap<String, (usize, f64, usize)> = HashMap::new();
    if let Some(obj) = store.get("progress").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            let page = v.get("page").and_then(|p| p.as_u64()).unwrap_or(0) as usize;
            let font = v.get("font").and_then(|p| p.as_f64()).unwrap_or(16.0);
            let total = v.get("total").and_then(|p| p.as_u64()).unwrap_or(0) as usize;
            progress.insert(k.clone(), (page, font, total));
        }
    }
    let mut bookmarks: HashMap<String, Vec<usize>> = HashMap::new();
    if let Some(obj) = store.get("bookmarks").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            let list: Vec<usize> = v.as_array()
                .map(|a| a.iter().filter_map(|p| p.as_u64().map(|n| n as usize)).collect())
                .unwrap_or_default();
            bookmarks.insert(k.clone(), list);
        }
    }
    let mut books = scan_library();
    // A path argument opens directly, library member or not.
    let mut open_idx: Option<usize> = None;
    if let Some(arg) = args.get(1) {
        let path = PathBuf::from(arg);
        if let Some(pos) = books.iter().position(|b| b.path == path) {
            open_idx = Some(pos);
        } else if let Some(format) = format_of(&path) {
            books.push(Book {
                title: title_from_path(&path),
                author: String::new(),
                path,
                format,
            });
            open_idx = Some(books.len() - 1);
        }
    }
    println!("BOOKS_LIBRARY count={}", books.len());

    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-books", "Bookstand", "MARKHOR_BOOKS_GEOMETRY",
        (160, 70, 980, 680),
        markhor_appkit::WindowSize { min: (760, 500), max: None },
    );
    let mut app = App {
        conn, win, w, h,
        theme: LiveTheme::new(),
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        view: View::Library,
        books,
        lib_scroll: 0,
        lib_query: String::new(),
        lib_query_c: 0,
        lib_focus: false,
        current: None,
        chapters: Vec::new(),
        pages: Vec::new(),
        page: 0,
        font_size: 16.0,
        page_sig: (usize::MAX, 0, 0, 0),
        side_open: true,
        side_tab: SideTab::Contents,
        side_scroll: 0,
        search_open: false,
        search: String::new(),
        search_c: 0,
        search_focus: false,
        progress,
        bookmarks,
        status: String::new(),
        dirty: true,
    };
    if let Some(idx) = open_idx {
        app.open_book(idx);
    }
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("Library".into(), vec![
            ("Back to Library".into(), "lib:back".into()),
            ("Refresh Library".into(), "lib:refresh".into()),
        ]),
        ("Reader".into(), vec![
            ("Next Page".into(), "page:next".into()),
            ("Previous Page".into(), "page:prev".into()),
            ("Bigger Text".into(), "font:+".into()),
            ("Smaller Text".into(), "font:-".into()),
            ("Toggle Bookmark".into(), "bookmark:toggle".into()),
            ("Contents".into(), "side:toggle".into()),
            ("Search in Book".into(), "search:toggle".into()),
        ]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("BOOKS_READY view={}", if app.view == View::Reader { "reader" } else { "library" });
    markhor_core::log("markhor-books", "BOOKS_READY");
    app.draw();
    loop {
        if app.theme.poll() { app.dirty = true; }
        if let Some(event) = markhor_appkit::poll_event(&app.conn) {
            if let Some(action) = markhor_appkit::appmenu::action_for(&app.conn, &menubar, &event) {
                app.act(&action);
            }
            match event {
                Event::Expose(e) => {
                    if e.window == app.win && e.count == 0 { app.dirty = true; }
                }
                Event::ConfigureNotify(e) => {
                    if e.window == app.win && (app.w != e.width as i32 || app.h != e.height as i32) {
                        app.w = e.width as i32;
                        app.h = e.height as i32;
                        app.dirty = true;
                    }
                }
                Event::MotionNotify(e) => {
                    app.tracker.pointer = Some((e.event_x as i32, e.event_y as i32));
                    app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                }
                Event::ButtonPress(e) => {
                    if e.detail == 4 || e.detail == 5 {
                        let down = e.detail == 5;
                        match app.view {
                            View::Library => {
                                if down { app.lib_scroll += 1; }
                                else { app.lib_scroll = app.lib_scroll.saturating_sub(1); }
                            }
                            View::Reader => {
                                if app.side_open && (e.event_x as i32) < 260 {
                                    if down { app.side_scroll += 3; }
                                    else { app.side_scroll = app.side_scroll.saturating_sub(3); }
                                } else if down {
                                    app.act("page:next");
                                } else {
                                    app.act("page:prev");
                                }
                            }
                        }
                        app.dirty = true;
                    } else if e.detail == 1 {
                        if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                            if !action.starts_with("field:") {
                                app.lib_focus = false;
                                app.search_focus = false;
                            }
                            app.act(&action);
                        }
                    }
                }
                Event::KeyPress(e) => {
                    let ctrl = u16::from(e.state) & 4 != 0;
                    if let Some(fk) = app.tracker.focus_key(&app.hits, e.detail, u16::from(e.state)) {
                        match fk {
                            markhor_appkit::FocusKey::Moved(a, kind) => {
                                let is_field = kind == markhor_appkit::HitKind::TextField;
                                app.lib_focus = is_field && a == "field:lib";
                                app.search_focus = is_field && a == "field:search";
                                println!("BOOKS_FOCUS {}", a);
                            }
                            markhor_appkit::FocusKey::Activate(a) => app.act(&a),
                        }
                        app.dirty = true;
                    } else if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                        match key {
                            Key::Char('f') if ctrl && app.view == View::Reader => app.act("search:toggle"),
                            Key::Char('b') if ctrl && app.view == View::Reader => app.act("bookmark:toggle"),
                            Key::Escape => {
                                if app.search_open {
                                    app.search_open = false;
                                    app.search_focus = false;
                                } else if app.view == View::Reader {
                                    app.act("lib:back");
                                }
                                app.dirty = true;
                            }
                            Key::Right | Key::PageDown
                                if app.view == View::Reader && !app.search_focus =>
                            {
                                app.act("page:next");
                            }
                            Key::Left | Key::PageUp
                                if app.view == View::Reader && !app.search_focus =>
                            {
                                app.act("page:prev");
                            }
                            Key::Char(' ')
                                if app.view == View::Reader && !app.search_focus =>
                            {
                                app.act("page:next");
                            }
                            Key::Down if app.view == View::Library && !app.lib_focus => {
                                app.lib_scroll += 1;
                                app.dirty = true;
                            }
                            Key::Up if app.view == View::Library && !app.lib_focus => {
                                app.lib_scroll = app.lib_scroll.saturating_sub(1);
                                app.dirty = true;
                            }
                            _ if app.lib_focus => {
                                markhor_appkit::edit_line(&mut app.lib_query, &mut app.lib_query_c, &key);
                                app.lib_scroll = 0;
                                app.dirty = true;
                            }
                            _ if app.search_focus => {
                                markhor_appkit::edit_line(&mut app.search, &mut app.search_c, &key);
                                app.dirty = true;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        if app.dirty { app.draw(); }
        let _ = app.conn.flush();
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    /// Build a minimal ZIP with stored + deflate entries.
    fn make_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        let mut central: Vec<u8> = Vec::new();
        for (name, data, deflate) in entries {
            let local_off = out.len() as u32;
            let (method, comp): (u16, Vec<u8>) = if *deflate {
                let mut enc = flate2::write::DeflateEncoder::new(
                    Vec::new(), flate2::Compression::default());
                enc.write_all(data).unwrap();
                (8, enc.finish().unwrap())
            } else {
                (0, data.to_vec())
            };
            out.extend_from_slice(&0x04034b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // crc (reader ignores)
            out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&comp);

            central.extend_from_slice(&0x02014b50u32.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes()); // extra
            central.extend_from_slice(&0u16.to_le_bytes()); // comment
            central.extend_from_slice(&0u16.to_le_bytes()); // disk
            central.extend_from_slice(&0u16.to_le_bytes()); // int attrs
            central.extend_from_slice(&0u32.to_le_bytes()); // ext attrs
            central.extend_from_slice(&local_off.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        let cd_size = central.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x06054b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn zip_reader_stored_and_deflate() {
        let zip = make_zip(&[
            ("mimetype", b"application/epub+zip", false),
            ("OEBPS/ch1.xhtml", b"<html><body><p>Hello deflated world, hello.</p></body></html>", true),
        ]);
        let entries = unzip_entries(&zip).unwrap();
        assert_eq!(entries["mimetype"], b"application/epub+zip");
        assert!(String::from_utf8_lossy(&entries["OEBPS/ch1.xhtml"]).contains("deflated"));
        assert!(unzip_entries(b"not a zip at all").is_err());
    }

    #[test]
    fn epub_parse_metadata_spine_and_entities() {
        let container = r#"<?xml version="1.0"?><container><rootfiles>
            <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
            </rootfiles></container>"#;
        let opf = r#"<?xml version="1.0"?><package><metadata>
            <dc:title>The Test &amp; Tale</dc:title><dc:creator>Alex Author</dc:creator>
            </metadata><manifest>
            <item id="c2" href="ch2.xhtml" media-type="application/xhtml+xml"/>
            <item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/>
            </manifest><spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#;
        let ch1 = "<html><body><h1>Chapter One</h1><p>It was a bright &amp; cold day.</p><p>Second paragraph here.</p></body></html>";
        let ch2 = "<html><body><h1>Chapter Two</h1><p>The end &#8212; almost.</p></body></html>";
        let zip = make_zip(&[
            ("mimetype", b"application/epub+zip", false),
            ("META-INF/container.xml", container.as_bytes(), true),
            ("OEBPS/content.opf", opf.as_bytes(), true),
            ("OEBPS/ch1.xhtml", ch1.as_bytes(), true),
            ("OEBPS/ch2.xhtml", ch2.as_bytes(), false),
        ]);
        let book = parse_epub(&zip).unwrap();
        assert_eq!(book.title, "The Test & Tale");
        assert_eq!(book.author, "Alex Author");
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(book.chapters[0].title, "Chapter One");
        assert!(book.chapters[0].paragraphs[0].contains("bright & cold"));
        assert!(book.chapters[1].paragraphs[0].contains('\u{2014}'));
    }

    #[test]
    fn text_chapters_and_pagination() {
        let chapters = parse_text_book(
            "# One\nFirst para with several words in it to wrap around nicely.\n\nSecond para.\n\n# Two\nAnother chapter body.",
            "Fallback",
        );
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].title, "One");
        assert_eq!(chapters[0].paragraphs.len(), 2);
        let pages = paginate(&chapters, 20, 8);
        assert!(pages.len() >= 2);
        assert!(pages.iter().all(|p| p.lines.len() <= 8));
        assert!(pages.iter().flat_map(|p| &p.lines).all(|(l, _)| l.chars().count() <= 20));
        // Search finds the page holding a phrase.
        let hits = search_pages(&pages, "several words");
        assert!(!hits.is_empty());
        assert!(search_pages(&pages, "z").is_empty());
    }

    #[test]
    fn wrap_and_href_resolution() {
        let lines = wrap_paragraph("aaa bbb ccc ddd", 7);
        assert_eq!(lines, vec!["aaa bbb", "ccc ddd"]);
        let lines = wrap_paragraph("supercalifragilistic", 6);
        assert!(lines.iter().all(|l| l.chars().count() <= 6));
        assert_eq!(resolve_href("OEBPS", "ch1.xhtml"), "OEBPS/ch1.xhtml");
        assert_eq!(resolve_href("OEBPS/text", "../ch1.xhtml"), "OEBPS/ch1.xhtml");
        assert_eq!(resolve_href("", "a%20b.xhtml#frag"), "a b.xhtml");
        assert_eq!(title_from_path(Path::new("/x/the-great_book.epub")), "The Great Book");
    }

    #[test]
    fn scan_finds_books_recursively() {
        let dir = std::env::temp_dir().join(format!("markhor-books-test-{}", std::process::id()));
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(dir.join("a.epub"), b"x").unwrap();
        std::fs::write(sub.join("b.md"), b"# Hi").unwrap();
        std::fs::write(dir.join("ignore.png"), b"x").unwrap();
        let mut books = Vec::new();
        scan_dir(&dir, 0, &mut books);
        assert_eq!(books.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
