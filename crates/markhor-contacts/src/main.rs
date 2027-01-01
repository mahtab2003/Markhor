// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-contacts — Contacts for Markhor (v0.0.17 F2-A).
//!
//! Store: ~/.local/share/markhor/contacts.json, extended
//! compatibly from the v0.0.10 shape:
//!   {"groups":[{"name","members":[contact ids]}],
//!    "sort":"first"|"last",
//!    "contacts":[{"id","first","last","name","phones":[],
//!                 "emails":[],"address","birthday","org","notes",
//!                 "phone","email"}]}
//! Legacy `name`/`phone`/`email` are still written (first phone /
//! email) so Moonlight and older readers keep working; legacy
//! files load by splitting `name` into first/last. vCard 3.0
//! import/export covers FN, N, TEL, EMAIL, ORG, ADR, BDAY, NOTE
//! and CATEGORIES (groups); PHOTO (embedded base64, folded)
//! round-trips a contact photo. Photos (v0.0.51): PNG/JPEG
//! validated by magic + decode, stored one file per contact
//! under contact-photos/ beside contacts.json (the store's
//! "photo" field is the basename; old stores without it load
//! unchanged), shown as circular avatars in the list and the
//! detail header with initials fallback. Set/change/remove
//! from the editor buttons, Card menu or contact context
//! menu (path prompt; no file picker in appkit), or headless
//! `--set-photo <substr> <file>` / `--remove-photo <substr>`
//! (unique substring; failure exits nonzero, store untouched).
//! Groups are first-class: sidebar
//! filter + New Group, Group/Card menus, contact and group-row
//! context menus, Cmd/Ctrl+Shift+N (new), +Shift+R (rename
//! current), +Shift+Delete (delete current). Headless hooks:
//! `--import <file>`, `--export <file>` (all),
//! `--export-one <substr> <file>`, `--list`, and group CLI
//! `--group-create <name>`, `--group-rename <old> <new>`,
//! `--group-delete <name>`,
//! `--group-add <group> <contact-substr>`,
//! `--group-remove <group> <contact-substr>` (quote names with
//! spaces; contact substr must match exactly one contact name).
//! Group CLI prints CONTACTS_GROUP_*_OK / *_FAIL and exits
//! nonzero on failure without touching the store.

mod common;

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::ConnectionExt as _;

use common::{draw_dialog, draw_field, shortcut_letter, swatch_hex, Dialog, Field, SWATCHES};
use markhor_appkit::{decode_key, Hits, Key};
use markhor_theme::LiveTheme;

#[derive(Clone, Default, Debug, PartialEq)]
struct Contact {
    id: String,
    first: String,
    last: String,
    phones: Vec<String>,
    emails: Vec<String>,
    address: String,
    birthday: String,
    org: String,
    notes: String,
    photo: Option<Photo>,
}

impl Contact {
    fn full_name(&self) -> String {
        let n = format!("{} {}", self.first, self.last).trim().to_string();
        if n.is_empty() {
            "(no name)".into()
        } else {
            n
        }
    }
    fn display_name(&self, sort_last: bool) -> String {
        if sort_last && !self.last.is_empty() && !self.first.is_empty() {
            format!("{}, {}", self.last, self.first)
        } else {
            self.full_name()
        }
    }
    fn sort_key(&self, sort_last: bool) -> String {
        if sort_last {
            format!("{} {}", self.last, self.first).to_lowercase()
        } else {
            format!("{} {}", self.first, self.last).to_lowercase()
        }
    }
    fn initials(&self) -> String {
        let mut s = String::new();
        if let Some(c) = self.first.chars().next() {
            s.extend(c.to_uppercase());
        }
        if let Some(c) = self.last.chars().next() {
            s.extend(c.to_uppercase());
        }
        if s.is_empty() {
            "?".into()
        } else {
            s
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Group {
    name: String,
    members: Vec<String>,
}

struct Store {
    contacts: Vec<Contact>,
    groups: Vec<Group>,
    sort_last: bool,
}

// ---- Contact photos (v0.0.51) ----
// Storage: the image bytes live in one file per contact under
// ~/.local/share/markhor/contact-photos/, named
// "<contact-id>-<content-hash>.<png|jpg>"; contacts.json
// carries only that basename in a new "photo" field (absent in
// old stores, which load unchanged; legacy name/phone/email
// fields are untouched). Per-contact files mean a duplicate
// contact gets its own copy on save and deleting/replacing/
// removing one contact's photo can never clobber another's;
// save_store prunes photo files no contact references, so
// delete/replace/remove never leak orphans. In memory a
// Contact carries the validated bytes, which keeps vCard
// PHOTO import/export a pure transform.
//
// Accepted: PNG and JPEG (the formats the render stack can
// decode: PNG in-process via cairo, JPEG via ffmpeg — the
// same external decoder family Photos/Preview rely on, a
// package Recommends; without ffmpeg a JPEG is refused
// honestly rather than stored unrenderable). Type is decided
// by magic bytes, never by filename, and the image must
// actually decode. Caps: 2 MiB encoded (an avatar never
// needs more; keeps contacts.json-adjacent storage and vCard
// exports sane) and 4096 px per side (decode-bomb guard).

const MAX_PHOTO_BYTES: usize = 2 * 1024 * 1024;
const MAX_PHOTO_DIM: u32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PhotoKind {
    Png,
    Jpeg,
}

impl PhotoKind {
    fn ext(self) -> &'static str {
        match self {
            PhotoKind::Png => "png",
            PhotoKind::Jpeg => "jpg",
        }
    }
    fn vcard_type(self) -> &'static str {
        match self {
            PhotoKind::Png => "PNG",
            PhotoKind::Jpeg => "JPEG",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Photo {
    kind: PhotoKind,
    bytes: Vec<u8>,
}

impl Photo {
    /// FNV-1a 64 over kind + bytes: file naming and scene
    /// fingerprints (not a security hash).
    fn hash(&self) -> u64 {
        let mut h: u64 = 1469598103934665603;
        for b in std::iter::once(self.kind.ext().as_bytes()[0]).chain(self.bytes.iter().copied()) {
            h ^= b as u64;
            h = h.wrapping_mul(1099511628211);
        }
        h
    }
}

fn b64_encode(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Strict base64: whitespace (vCard folding remnants) is
/// skipped, anything else outside the alphabet, bad padding
/// or a dangling single character is an error.
fn b64_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut vals: Vec<u8> = Vec::with_capacity(text.len() * 3 / 4);
    let mut pad = 0usize;
    for ch in text.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if ch == '=' {
            pad += 1;
            if pad > 2 {
                return Err("bad base64 padding".into());
            }
            continue;
        }
        if pad > 0 {
            return Err("base64 data after padding".into());
        }
        let v = match ch {
            'A'..='Z' => ch as u8 - b'A',
            'a'..='z' => ch as u8 - b'a' + 26,
            '0'..='9' => ch as u8 - b'0' + 52,
            '+' => 62,
            '/' => 63,
            _ => return Err(format!("invalid base64 character: {}", ch)),
        };
        vals.push(v);
    }
    if vals.len() % 4 == 1 {
        return Err("truncated base64".into());
    }
    let mut out = Vec::with_capacity(vals.len() * 3 / 4);
    for chunk in vals.chunks(4) {
        let mut n: u32 = 0;
        for i in 0..4 {
            n = (n << 6) | *chunk.get(i).unwrap_or(&0) as u32;
        }
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    // Padding must agree with the final group size.
    let expect_pad = match vals.len() % 4 {
        0 => 0,
        2 => 2,
        3 => 1,
        _ => unreachable!(),
    };
    if pad != 0 && pad != expect_pad {
        return Err("bad base64 padding".into());
    }
    Ok(out)
}

fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    // Signature (8) + IHDR length/type (8) + width/height.
    if bytes.len() < 24 || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((w, h))
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2usize; // past SOI
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xFF {
            return None;
        }
        let marker = bytes[i + 1];
        if marker == 0xD9 || marker == 0xDA {
            return None; // EOI / SOS before any SOF
        }
        if (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if len < 2 || i + 2 + len > bytes.len() {
            return None;
        }
        // SOF0/1/2 (not DHT C4, JPG C8, DAC CC).
        if matches!(marker, 0xC0 | 0xC1 | 0xC2) && len >= 7 {
            let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
            return Some((w, h));
        }
        i += 2 + len;
    }
    None
}

/// Decode JPEG bytes to PNG bytes via ffmpeg (stdin/stdout,
/// no temp file). None when ffmpeg is absent or refuses.
fn jpeg_to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    use std::io::Write;
    let mut child = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-i", "pipe:0", "-frames:v", "1",
               "-f", "image2pipe", "-vcodec", "png", "pipe:1"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(bytes).ok()?;
    let out = child.wait_with_output().ok()?;
    if out.status.success() && out.stdout.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(out.stdout)
    } else {
        None
    }
}

/// Validate raw image bytes by magic + real decode. The only
/// way a Photo is constructed from untrusted input (file,
/// vCard, store), so a stored photo always renders.
fn validate_photo(bytes: Vec<u8>) -> Result<Photo, String> {
    if bytes.is_empty() {
        return Err("photo file is empty".into());
    }
    if bytes.len() > MAX_PHOTO_BYTES {
        return Err(format!(
            "photo is {} bytes; the limit is {} MiB",
            bytes.len(),
            MAX_PHOTO_BYTES / (1024 * 1024)
        ));
    }
    let check_dims = |dims: Option<(u32, u32)>| -> Result<(), String> {
        match dims {
            Some((w, h)) if w > 0 && h > 0 && w <= MAX_PHOTO_DIM && h <= MAX_PHOTO_DIM => Ok(()),
            Some((w, h)) => Err(format!(
                "photo is {}x{}; the limit is {} px per side",
                w, h, MAX_PHOTO_DIM
            )),
            None => Err("photo header is corrupt".into()),
        }
    };
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        check_dims(png_dimensions(&bytes))?;
        let mut cur = std::io::Cursor::new(&bytes);
        match cairo::ImageSurface::create_from_png(&mut cur) {
            Ok(s) if s.width() > 0 && s.height() > 0 => {
                Ok(Photo { kind: PhotoKind::Png, bytes })
            }
            _ => Err("PNG photo does not decode".into()),
        }
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        check_dims(jpeg_dimensions(&bytes))?;
        if !bytes.ends_with(&[0xFF, 0xD9]) {
            return Err("JPEG photo is truncated (no end marker)".into());
        }
        match jpeg_to_png(&bytes) {
            Some(_) => Ok(Photo { kind: PhotoKind::Jpeg, bytes }),
            None => Err(
                "JPEG photo does not decode (ffmpeg is required for JPEG photos)".into(),
            ),
        }
    } else {
        Err("photo must be a PNG or JPEG image".into())
    }
}

/// Decoded surface for display; None (initials fallback) if
/// decoding somehow fails despite validation.
fn photo_surface(photo: &Photo) -> Option<cairo::ImageSurface> {
    let png = match photo.kind {
        PhotoKind::Png => photo.bytes.clone(),
        PhotoKind::Jpeg => jpeg_to_png(&photo.bytes)?,
    };
    let mut cur = std::io::Cursor::new(png);
    cairo::ImageSurface::create_from_png(&mut cur)
        .ok()
        .filter(|s| s.width() > 0 && s.height() > 0)
}

fn photo_dir() -> std::path::PathBuf {
    markhor_core::data_dir().join("contact-photos")
}

/// On-disk basename for a contact's photo, or None. The id is
/// sanitised so a hand-edited store id can never escape the
/// photo directory.
fn photo_filename(contact: &Contact) -> Option<String> {
    let photo = contact.photo.as_ref()?;
    let id: String = contact
        .id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let id = if id.is_empty() { "contact".to_string() } else { id };
    Some(format!("{}-{:016x}.{}", id, photo.hash(), photo.kind.ext()))
}

/// Write every referenced photo file (only when missing or
/// changed). Returns the referenced basenames.
fn write_photo_files(dir: &std::path::Path, contacts: &[Contact]) -> Vec<String> {
    let mut referenced = Vec::new();
    for c in contacts {
        if let (Some(name), Some(photo)) = (photo_filename(c), &c.photo) {
            referenced.push(name.clone());
            let path = dir.join(&name);
            let current = std::fs::read(&path).ok();
            if current.as_deref() != Some(photo.bytes.as_slice()) {
                let _ = std::fs::create_dir_all(dir);
                let _ = markhor_core::write_atomic_bytes(&path, &photo.bytes);
            }
        }
    }
    referenced
}

/// Delete photo files no contact references (the delete /
/// replace / remove cleanup). Only our own .png/.jpg files in
/// the photo directory are considered.
fn prune_photo_files(dir: &std::path::Path, referenced: &[String]) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let ours = name.ends_with(".png") || name.ends_with(".jpg");
            if ours && !referenced.contains(&name) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Load a referenced photo file: basename only (a store value
/// with path separators is refused), validated like any other
/// untrusted input. Missing/invalid -> None (initials).
fn load_photo_file(dir: &std::path::Path, name: &str) -> Option<Photo> {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || !(name.ends_with(".png") || name.ends_with(".jpg"))
    {
        return None;
    }
    validate_photo(std::fs::read(dir.join(name)).ok()?).ok()
}

// ---- Group logic (pure; shared by GUI, CLI and tests) ----
// Names are exact-match (as the GUI has always been); new names
// are trimmed. Every fallible op validates fully before
// mutating, so a failure never leaves a half-changed store.

fn group_create(groups: &mut Vec<Group>, raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("group needs a name".into());
    }
    if groups.iter().any(|g| g.name == name) {
        return Err(format!("group already exists: {}", name));
    }
    groups.push(Group {
        name: name.to_string(),
        members: Vec::new(),
    });
    Ok(name.to_string())
}

fn group_rename(groups: &mut Vec<Group>, old: &str, raw_new: &str) -> Result<String, String> {
    let new = raw_new.trim();
    if new.is_empty() {
        return Err("group needs a name".into());
    }
    if !groups.iter().any(|g| g.name == old) {
        return Err(format!("no such group: {}", old));
    }
    if new == old {
        return Err(format!("group already has that name: {}", old));
    }
    if groups.iter().any(|g| g.name == new) {
        return Err(format!("group already exists: {}", new));
    }
    for g in groups.iter_mut() {
        if g.name == old {
            g.name = new.to_string();
        }
    }
    Ok(new.to_string())
}

/// Returns the member count the deleted group had (contacts kept).
fn group_delete(groups: &mut Vec<Group>, name: &str) -> Result<usize, String> {
    let Some(pos) = groups.iter().position(|g| g.name == name) else {
        return Err(format!("no such group: {}", name));
    };
    Ok(groups.remove(pos).members.len())
}

/// The one contact whose full name contains `substr`
/// (case-insensitive, like --export-one but refusing ambiguity
/// instead of silently picking the first match).
fn find_contact<'a>(contacts: &'a [Contact], substr: &str) -> Result<&'a Contact, String> {
    let needle = substr.trim().to_lowercase();
    if needle.is_empty() {
        return Err("contact name substring is empty".into());
    }
    let hits: Vec<&Contact> = contacts
        .iter()
        .filter(|c| c.full_name().to_lowercase().contains(&needle))
        .collect();
    match hits.len() {
        0 => Err(format!("no matching contact: {}", substr)),
        1 => Ok(hits[0]),
        n => Err(format!(
            "ambiguous contact substring '{}' matches {} contacts",
            substr, n
        )),
    }
}

/// Add/remove one contact (by unique name substring). Duplicate
/// adds and removing a non-member fail rather than no-op.
/// Returns (contact id, full name).
fn group_set_member(
    groups: &mut Vec<Group>,
    contacts: &[Contact],
    group: &str,
    substr: &str,
    member: bool,
) -> Result<(String, String), String> {
    if !groups.iter().any(|g| g.name == group) {
        return Err(format!("no such group: {}", group));
    }
    let contact = find_contact(contacts, substr)?;
    let (id, name) = (contact.id.clone(), contact.full_name());
    let g = groups.iter_mut().find(|g| g.name == group).unwrap();
    if member {
        if g.members.contains(&id) {
            return Err(format!("{} is already in {}", name, group));
        }
        g.members.push(id.clone());
    } else {
        if !g.members.contains(&id) {
            return Err(format!("{} is not in {}", name, group));
        }
        g.members.retain(|m| m != &id);
    }
    Ok((id, name))
}

/// Drop stale member ids (contact deleted elsewhere / store
/// hand-edited), duplicate members, duplicate-named groups
/// (merged), and nameless groups. Run on load so counts,
/// filters and --list never report ghosts.
fn prune_groups(groups: &mut Vec<Group>, contacts: &[Contact]) {
    let known: std::collections::HashSet<&str> = contacts.iter().map(|c| c.id.as_str()).collect();
    let mut merged: Vec<Group> = Vec::new();
    for g in groups.drain(..) {
        if g.name.is_empty() {
            continue;
        }
        let slot = match merged.iter_mut().find(|m| m.name == g.name) {
            Some(m) => m,
            None => {
                merged.push(Group {
                    name: g.name.clone(),
                    members: Vec::new(),
                });
                merged.last_mut().unwrap()
            }
        };
        for id in g.members {
            if known.contains(id.as_str()) && !slot.members.contains(&id) {
                slot.members.push(id);
            }
        }
    }
    *groups = merged;
}

/// Phase 4 (§6.2 merge duplicates): two contacts are
/// duplicates when they share a non-empty normalised full
/// name, an email, or a phone number (digits only). Merging
/// keeps the first card's id/photo, unions phones/emails,
/// fills blank fields from the duplicate, appends distinct
/// notes, and remaps group memberships to the kept id.
/// Returns how many cards were merged away. Pure for tests.
fn duplicate_pairs(contacts: &[Contact]) -> Vec<(usize, usize)> {
    let norm = |c: &Contact| format!("{} {}", c.first, c.last).trim().to_lowercase();
    let digits = |p: &str| p.chars().filter(|c| c.is_ascii_digit()).collect::<String>();
    let mut pairs = Vec::new();
    for i in 0..contacts.len() {
        for j in (i + 1)..contacts.len() {
            let (a, b) = (&contacts[i], &contacts[j]);
            let same_name = !norm(a).is_empty() && norm(a) == norm(b);
            let same_email = a.emails.iter().any(|e| {
                !e.trim().is_empty()
                    && b.emails.iter().any(|x| x.trim().eq_ignore_ascii_case(e.trim()))
            });
            let same_phone = a.phones.iter().any(|p| {
                digits(p).len() >= 7 && b.phones.iter().any(|x| digits(x) == digits(p))
            });
            if same_name || same_email || same_phone {
                pairs.push((i, j));
            }
        }
    }
    pairs
}

fn merge_duplicates(store: &mut Store) -> usize {
    let mut merged = 0;
    loop {
        let Some(&(i, j)) = duplicate_pairs(&store.contacts).first() else {
            break;
        };
        let dup = store.contacts.remove(j);
        let keep = &mut store.contacts[i];
        for p in dup.phones {
            if !keep.phones.contains(&p) { keep.phones.push(p); }
        }
        for e in dup.emails {
            if !keep.emails.iter().any(|x| x.eq_ignore_ascii_case(&e)) {
                keep.emails.push(e);
            }
        }
        if keep.first.is_empty() { keep.first = dup.first; }
        if keep.last.is_empty() { keep.last = dup.last; }
        if keep.address.is_empty() { keep.address = dup.address; }
        if keep.birthday.is_empty() { keep.birthday = dup.birthday; }
        if keep.org.is_empty() { keep.org = dup.org; }
        if keep.photo.is_none() { keep.photo = dup.photo; }
        if !dup.notes.is_empty() && !keep.notes.contains(&dup.notes) {
            if !keep.notes.is_empty() { keep.notes.push('\n'); }
            keep.notes.push_str(&dup.notes);
        }
        let keep_id = keep.id.clone();
        for g in store.groups.iter_mut() {
            if g.members.contains(&dup.id) && !g.members.contains(&keep_id) {
                g.members.push(keep_id.clone());
            }
            g.members.retain(|m| m != &dup.id);
        }
        merged += 1;
    }
    merged
}

/// Merge freshly imported contacts into the store. A duplicate
/// (same name + phones, the long-standing dedupe rule) is not
/// added twice, but its group memberships transfer to the
/// existing contact instead of leaving a ghost member id
/// behind (from_vcard already recorded them under the new id).
/// Returns how many contacts were actually added.
fn merge_imported_contacts(store: &mut Store, imported: Vec<Contact>) -> usize {
    let mut added = 0;
    for c in imported {
        match store
            .contacts
            .iter()
            .find(|x| x.full_name() == c.full_name() && x.phones == c.phones)
            .map(|x| x.id.clone())
        {
            Some(existing_id) => {
                // A duplicate carrying a photo the existing
                // contact lacks donates it (never overwrites).
                if c.photo.is_some() {
                    if let Some(existing) =
                        store.contacts.iter_mut().find(|x| x.id == existing_id)
                    {
                        if existing.photo.is_none() {
                            existing.photo = c.photo.clone();
                        }
                    }
                }
                for g in store.groups.iter_mut() {
                    if g.members.contains(&c.id) {
                        g.members.retain(|m| m != &c.id);
                        if !g.members.contains(&existing_id) {
                            g.members.push(existing_id.clone());
                        }
                    }
                }
            }
            None => {
                store.contacts.push(c);
                added += 1;
            }
        }
    }
    prune_groups(&mut store.groups, &store.contacts);
    added
}

fn store_path() -> std::path::PathBuf {
    markhor_core::data_dir().join("contacts.json")
}

fn load_store() -> Store {
    let v = markhor_appkit::load_json(&store_path());
    let mut contacts = Vec::new();
    if let Some(arr) = v.get("contacts").and_then(|c| c.as_array()) {
        for c in arr {
            let g = |k: &str| c.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            let gv = |k: &str, legacy: &str| -> Vec<String> {
                let mut out: Vec<String> = c
                    .get(k)
                    .and_then(|x| x.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .filter(|s| !s.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                if out.is_empty() && !g(legacy).is_empty() {
                    out.push(g(legacy));
                }
                out
            };
            let (mut first, mut last) = (g("first"), g("last"));
            if first.is_empty() && last.is_empty() && !g("name").is_empty() {
                let name = g("name");
                match name.rsplit_once(' ') {
                    Some((f, l)) => {
                        first = f.to_string();
                        last = l.to_string();
                    }
                    None => first = name,
                }
            }
            contacts.push(Contact {
                id: g("id"),
                first,
                last,
                phones: gv("phones", "phone"),
                emails: gv("emails", "email"),
                address: g("address"),
                birthday: g("birthday"),
                org: g("org"),
                notes: g("notes"),
                // Absent in pre-v0.0.51 stores; a missing or
                // invalid file loads as no photo (initials).
                photo: load_photo_file(&photo_dir(), &g("photo")),
            });
        }
    }
    let mut groups = Vec::new();
    if let Some(arr) = v.get("groups").and_then(|c| c.as_array()) {
        for gr in arr {
            let name = gr
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("")
                .to_string();
            if !name.is_empty() {
                groups.push(Group {
                    name,
                    members: gr
                        .get("members")
                        .and_then(|m| m.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default(),
                });
            }
        }
    }
    let sort_last = v.get("sort").and_then(|s| s.as_str()) == Some("last");
    contacts.sort_by(|a, b| a.sort_key(sort_last).cmp(&b.sort_key(sort_last)));
    prune_groups(&mut groups, &contacts);
    Store {
        contacts,
        groups,
        sort_last,
    }
}

fn save_store(store: &Store) {
    // Photo files first (so the JSON never references a file
    // that does not exist yet), JSON, then prune orphans
    // (deleted/replaced/removed photos).
    let referenced = write_photo_files(&photo_dir(), &store.contacts);
    let arr: Vec<serde_json::Value> = store
        .contacts
        .iter()
        .map(|c| {
            let mut v = serde_json::json!({
                "id": c.id, "first": c.first, "last": c.last,
                "name": c.full_name(),
                "phones": c.phones, "emails": c.emails,
                "phone": c.phones.first().cloned().unwrap_or_default(),
                "email": c.emails.first().cloned().unwrap_or_default(),
                "address": c.address, "birthday": c.birthday,
                "org": c.org, "notes": c.notes,
            });
            if let Some(name) = photo_filename(c) {
                v["photo"] = serde_json::Value::String(name);
            }
            v
        })
        .collect();
    let groups: Vec<serde_json::Value> = store
        .groups
        .iter()
        .map(|g| serde_json::json!({"name": g.name, "members": g.members}))
        .collect();
    markhor_appkit::save_json(
        &store_path(),
        &serde_json::json!({
            "contacts": arr, "groups": groups,
            "sort": if store.sort_last { "last" } else { "first" },
        }),
    );
    prune_photo_files(&photo_dir(), &referenced);
}

fn vesc(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace("\r\n", "\\n")
        .replace('\n', "\\n")
        .replace('\r', "\\n")
        .replace(',', "\\,")
        .replace(';', "\\;")
}
fn vunesc(s: &str) -> String {
    // Sequential: chained replaces turned a literal
    // backslash-n (escaped as \\n) into backslash+newline.
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Split a structured vCard value (N, ADR) on UNESCAPED
/// semicolons only, unescaping each component.
fn split_vcard_structured(val: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut chars = val.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                cur.push(ch);
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            }
            ';' => parts.push(std::mem::take(&mut cur)),
            _ => cur.push(ch),
        }
    }
    parts.push(cur);
    parts.iter().map(|s| vunesc(s)).collect()
}

/// R194: RFC 2426 line folding for every vCard line
/// (only PHOTO was folded): physical lines <=75 octets,
/// continuation starts with one space, never split a
/// UTF-8 char. Long NOTE/FN truncated in strict parsers.
fn fold_vcard_line(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    let mut first = true;
    loop {
        let budget = if first { 75 } else { 74 };
        if rest.len() <= budget {
            if !first { out.push(' '); }
            out.push_str(rest);
            out.push_str("\r\n");
            return out;
        }
        let mut cut = budget;
        while !rest.is_char_boundary(cut) { cut -= 1; }
        if !first { out.push(' '); }
        out.push_str(&rest[..cut]);
        out.push_str("\r\n");
        rest = &rest[cut..];
        first = false;
    }
}

fn to_vcard(contacts: &[Contact], groups: &[Group]) -> String {
    let mut out = String::new();
    for c in contacts {
        out.push_str("BEGIN:VCARD\r\nVERSION:3.0\r\n");
        out.push_str(&fold_vcard_line(&format!("FN:{}", vesc(&c.full_name()))));
        out.push_str(&fold_vcard_line(&format!("N:{};{};;;", vesc(&c.last), vesc(&c.first))));
        for p in &c.phones {
            out.push_str(&fold_vcard_line(&format!("TEL:{}", vesc(p))));
        }
        for e in &c.emails {
            out.push_str(&fold_vcard_line(&format!("EMAIL:{}", vesc(e))));
        }
        if !c.org.is_empty() {
            out.push_str(&fold_vcard_line(&format!("ORG:{}", vesc(&c.org))));
        }
        if !c.address.is_empty() {
            out.push_str(&fold_vcard_line(&format!("ADR:;;{};;;;", vesc(&c.address))));
        }
        if !c.birthday.is_empty() {
            out.push_str(&format!("BDAY:{}\r\n", vesc(&c.birthday)));
        }
        if !c.notes.is_empty() {
            out.push_str(&fold_vcard_line(&format!("NOTE:{}", vesc(&c.notes))));
        }
        if let Some(photo) = &c.photo {
            // RFC 6350/2426 folding: physical lines <= 75
            // octets, continuations start with one space.
            let line = format!(
                "PHOTO;ENCODING=b;TYPE={}:{}",
                photo.kind.vcard_type(),
                b64_encode(&photo.bytes)
            );
            let mut rest = line.as_str();
            let mut first = true;
            loop {
                let budget = if first { 75 } else { 74 };
                if rest.len() <= budget {
                    if !first {
                        out.push(' ');
                    }
                    out.push_str(rest);
                    out.push_str("\r\n");
                    break;
                }
                if !first {
                    out.push(' ');
                }
                out.push_str(&rest[..budget]);
                out.push_str("\r\n");
                rest = &rest[budget..];
                first = false;
            }
        }
        let cats: Vec<String> = groups
            .iter()
            .filter(|g| g.members.contains(&c.id))
            .map(|g| vesc(&g.name))
            .collect();
        if !cats.is_empty() {
            out.push_str(&fold_vcard_line(&format!("CATEGORIES:{}", cats.join(","))));
        }
        out.push_str("END:VCARD\r\n");
    }
    out
}

/// Split a CATEGORIES value on unescaped commas, so a group
/// named "Family, Friends" (exported as `Family\, Friends`)
/// round-trips as one group instead of two.
fn split_categories(val: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut chars = val.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                cur.push(ch);
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            }
            ',' => parts.push(std::mem::take(&mut cur)),
            _ => cur.push(ch),
        }
    }
    parts.push(cur);
    parts
        .iter()
        .map(|s| vunesc(s.trim()))
        .filter(|s| !s.is_empty())
        .collect()
}

/// Parse vCards; CATEGORIES become groups (created as needed).
fn from_vcard(text: &str, groups: &mut Vec<Group>) -> Vec<Contact> {
    // Unfold first (RFC 6350 §3.2): a line starting with a
    // space/tab continues the previous line (folded PHOTO
    // base64 from other exporters depends on this).
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        let raw = raw.trim_end_matches('\r');
        if (raw.starts_with(' ') || raw.starts_with('\t')) && !lines.is_empty() {
            lines.last_mut().unwrap().push_str(&raw[1..]);
        } else {
            lines.push(raw.to_string());
        }
    }
    let mut out = Vec::new();
    let mut cur: Option<Contact> = None;
    let mut cur_cats: Vec<String> = Vec::new();
    for line in &lines {
        let line = line.as_str();
        if line.eq_ignore_ascii_case("BEGIN:VCARD") {
            cur = Some(Contact::default());
            cur_cats = Vec::new();
        } else if line.eq_ignore_ascii_case("END:VCARD") {
            if let Some(mut c) = cur.take() {
                if c.id.is_empty() {
                    c.id = format!("vcf-{}-{}", markhor_appkit::now_unix(), out.len());
                }
                // R129: an org-only business card (ORG+TEL,
                // no FN/N) was silently dropped on import.
                // The company is its display name (macOS
                // does the same); a card with only a phone
                // or email is still a contact.
                if c.first.trim().is_empty() && c.last.trim().is_empty() && !c.org.trim().is_empty() {
                    c.first = c.org.trim().to_string();
                }
                if c.full_name() != "(no name)" || !c.phones.is_empty() || !c.emails.is_empty() {
                    for cat in &cur_cats {
                        if let Some(g) = groups.iter_mut().find(|g| &g.name == cat) {
                            if !g.members.contains(&c.id) {
                                g.members.push(c.id.clone());
                            }
                        } else {
                            groups.push(Group {
                                name: cat.clone(),
                                members: vec![c.id.clone()],
                            });
                        }
                    }
                    out.push(c);
                }
            }
        } else if let Some(c) = cur.as_mut() {
            let (key, params, val) = match line.split_once(':') {
                Some((k, v)) => {
                    let mut parts = k.split(';');
                    // Apple/Google group prefixes: item1.EMAIL
                    let raw_key = parts.next().unwrap_or(k);
                    let key = raw_key
                        .rsplit('.')
                        .next()
                        .unwrap_or(raw_key)
                        .to_uppercase();
                    let params: Vec<String> =
                        parts.map(|p| p.to_uppercase()).collect();
                    (key, params, v)
                }
                None => continue,
            };
            match key.as_str() {
                "FN" => {
                    if c.first.is_empty() && c.last.is_empty() {
                        let name = vunesc(val);
                        match name.rsplit_once(' ') {
                            Some((f, l)) => {
                                c.first = f.to_string();
                                c.last = l.to_string();
                            }
                            None => c.first = name,
                        }
                    }
                }
                "N" => {
                    let parts = split_vcard_structured(val);
                    // An empty N (N:;;;;) must not wipe a
                    // name already read from FN.
                    if parts.iter().any(|s| !s.trim().is_empty()) {
                        c.last = parts.first().cloned().unwrap_or_default();
                        c.first = parts.get(1).cloned().unwrap_or_default();
                    }
                }
                "TEL" => c.phones.push(
                    vunesc(val.trim())
                        .strip_prefix("tel:")
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| vunesc(val.trim())),
                ),
                "EMAIL" => c.emails.push(vunesc(val)),
                "ORG" => c.org = vunesc(val),
                "ADR" => {
                    let parts = split_vcard_structured(val);
                    let street = parts.get(2).cloned().unwrap_or_default();
                    let rest: Vec<String> = parts
                        .iter()
                        .skip(3)
                        .cloned()
                        .filter(|s| !s.is_empty())
                        .collect();
                    c.address = if rest.is_empty() {
                        street
                    } else if street.is_empty() {
                        rest.join(", ")
                    } else {
                        format!("{}, {}", street, rest.join(", "))
                    };
                }
                "BDAY" => c.birthday = val.trim().to_string(),
                "NOTE" => c.notes = vunesc(val),
                "CATEGORIES" => {
                    cur_cats = split_categories(val);
                }
                "PHOTO" => {
                    // Embedded only: ENCODING=b/BASE64 base64
                    // (TYPE=PNG/JPEG advisory — magic bytes
                    // decide), or a vCard 4 data: URI. A URI
                    // photo is never fetched. Malformed or
                    // oversized data is ignored; the contact
                    // itself still imports.
                    let b64 = if let Some(uri) = val.strip_prefix("data:") {
                        uri.split_once(";base64,").map(|(_, d)| d.to_string())
                    } else if params.iter().any(|p| p.starts_with("VALUE=URI")) {
                        None
                    } else {
                        Some(val.to_string())
                    };
                    if let Some(b64) = b64 {
                        if let Ok(bytes) = b64_decode(&b64) {
                            if let Ok(photo) = validate_photo(bytes) {
                                c.photo = Some(photo);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// v0.0.50: the editor (which is also the detail view — there
/// is no separate read-only pane) exposes four phone and four
/// email slots. Field order is the editor index order used by
/// load_editor, save, focus and the scene hash, so address /
/// birthday / notes sit at 11 / 12 / 13.
const PHONE_EMAIL_SLOTS: usize = 4;
const FIELDS: [(&str, &str); 14] = [
    ("first", "First name"),
    ("last", "Last name"),
    ("org", "Company"),
    ("phone", "Phone"),
    ("phone2", "Phone 2"),
    ("phone3", "Phone 3"),
    ("phone4", "Phone 4"),
    ("email", "Email"),
    ("email2", "Email 2"),
    ("email3", "Email 3"),
    ("email4", "Email 4"),
    ("address", "Address"),
    ("birthday", "Birthday"),
    ("notes", "Notes"),
];

/// Editor field values for a contact, in FIELDS order. Slots
/// beyond the stored count load empty; stored values beyond
/// the four shown slots are not loaded (and not lost: see
/// merge_slots).
fn editor_values(c: &Contact) -> [String; 14] {
    let slot = |v: &[String], i: usize| v.get(i).cloned().unwrap_or_default();
    [
        c.first.clone(),
        c.last.clone(),
        c.org.clone(),
        slot(&c.phones, 0),
        slot(&c.phones, 1),
        slot(&c.phones, 2),
        slot(&c.phones, 3),
        slot(&c.emails, 0),
        slot(&c.emails, 1),
        slot(&c.emails, 2),
        slot(&c.emails, 3),
        c.address.clone(),
        c.birthday.clone(),
        c.notes.clone(),
    ]
}

/// Merge the four edited slots back over the stored values:
/// non-empty edited slots in order, then any stored values
/// beyond the four shown slots, preserved untouched (an
/// imported 5th phone/email survives an editor save). Clearing
/// a shown slot compacts the rest up, extras included.
fn merge_slots(existing: &[String], edited: [String; PHONE_EMAIL_SLOTS]) -> Vec<String> {
    edited
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .chain(existing.iter().skip(PHONE_EMAIL_SLOTS).cloned())
        .collect()
}

struct Contacts {
    conn: markhor_appkit::Conn,
    win: x11rb::protocol::xproto::Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    scroll: i32,
    /// v0.0.73 contacts-list scrollbar thumb drag:
    /// (grab offset, track_y, track_h, thumb_h, max_off),
    /// plus the last scroll instant for the
    /// scrollbar_visibility=when-scrolling token.
    sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_scroll: std::time::Instant,
    /// v0.0.171 groups-list scroll state (px offset,
    /// thumb drag tuple, last-scroll instant for the
    /// scrollbar_visibility token, deduped geometry log).
    group_scroll: i32,
    group_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_group_scroll: std::time::Instant,
    group_log: String,
    /// v0.0.172 deduped editor-heading geometry log.
    heading_log: String,
    /// v0.0.174 editor-form scroll state (px offset,
    /// thumb drag tuple, last-scroll instant for the
    /// scrollbar_visibility token, deduped geometry log).
    editor_scroll: i32,
    editor_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_editor_scroll: std::time::Instant,
    editor_log: String,
    /// v0.0.175 deduped label-column geometry log.
    label_log: String,
    /// v0.0.176 deduped bounded-footer geometry logs
    /// (sidebar row + editor row).
    sidebar_footer_log: String,
    footer_log: String,
    /// v0.0.192 deduped empty-state geometry log.
    empty_log: String,
    store: Store,
    selected: Option<String>, // contact id
    group_filter: Option<String>,
    query: Field,
    edit: [Field; 14],
    focus: Option<usize>, // field index; 99 = search
    status: String,
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    menu_id: Option<String>,
    menu_group: Option<String>,
    dialog: Option<Dialog>,
    /// r100fix1 birthday date-picker modal.
    picker: Option<markhor_appkit::Picker>,
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
    /// Decoded avatar surfaces by contact id, keyed also by
    /// photo hash so a replace re-decodes and a remove drops.
    avatar_cache: std::collections::HashMap<String, (u64, Option<cairo::ImageSurface>)>,
}

/// v0.0.73 contacts-list scrollbar. Audit: the sidebar
/// contact list offset was wheel-only (ButtonPress detail
/// 4/5, +-3 rows, clamped only at the top — scrolling down
/// ran past the end into a blank list, and the sidebar
/// boundary was a literal 292) with no painted thumb, no
/// thumb drag and no track click. Every other list got
/// this in v0.0.65-v0.0.72; the Contacts list is next. The
/// offset stays in row units (the draw loop skips that
/// many contacts), so the shared appkit scrollbar math
/// runs with view = visible rows and max = hidden rows;
/// the track spans the list viewport in the sidebar. One
/// geometry helper shared by painting and the press
/// hit-test.
fn list_row_pitch(m: &markhor_theme::Metrics) -> i32 { m.large_row_height }
const LIST_BOTTOM_GAP: i32 = 104;

/// v0.0.171 groups-list scroll. Audit: the sidebar
/// group rows (All Contacts + one per group) painted
/// unbounded from y=36 at list_row_height pitch and
/// pushed the search field and contact list down with
/// them, so at client h~572 twelve groups put the
/// first contact row at 470 (zero contact rows fit
/// above h-104) and fifteen ran the search field over
/// the New/Import/Export buttons; their hits followed.
/// The group-name label was also drawn unbounded from
/// x=18, running over the member count and past the
/// sidebar. Now the rows scroll in px inside a capped
/// viewport (group_geom, the v0.0.166-v0.0.170 sidebar
/// pattern): the viewport takes at most half the space
/// between the rows top and the bottom buttons after
/// the search block, so the search field and contact
/// list always keep the other half and never move or
/// overlap; shared appkit scrollbar math, gutter thumb
/// per scrollbar_visibility, thumb drag (grab offset
/// preserved), track click per scrollbar_click, wheel
/// over the rows scrolls them only (3 row pitches per
/// notch via scroll_factor, natural default; wheel
/// elsewhere in the sidebar keeps scrolling the contact
/// list), PageUp/PageDown page them (dialog/editor/
/// search own keys first), creating or selecting a
/// group reveals its row, hits register only the
/// visible part of a row, clamped at both ends, the
/// retained-scene fingerprint carries the offset + bar
/// visibility. Row pitch is list_row_height and the row
/// height button_height (both the old advances); the
/// name label is ellipsised to the width left of the
/// count column. Default geometry is unchanged when
/// the rows fit the cap (no thumb, search/list where
/// they were). CONTACTS_GROUPS logs the geometry.
fn group_pitch(m: &markhor_theme::Metrics) -> i32 { m.list_row_height }
/// Groups header + New Group button (existing geometry).
const GROUP_TOP: i32 = 36;
/// Search field block below the rows (existing advance).
const GROUP_SEARCH_H: i32 = 40;
/// Bottom buttons top is h - this (existing).
const GROUP_FOOT_INSET: i32 = 40;

#[derive(Clone, Copy)]
struct GroupGeom {
    top: i32,
    view_h: i32,
    content_h: i32,
    max_off: i32,
    track_x: i32,
    thumb_y: i32,
    thumb_h: i32,
    page: i32,
    search_y: i32,
    list_top: i32,
    rows: usize,
}

fn group_geom(sw: i32, h: i32, groups: usize, off: i32, m: &markhor_theme::Metrics) -> GroupGeom {
    let top = GROUP_TOP;
    let rows = groups + 1; // All Contacts + one per group
    let content_h = rows as i32 * group_pitch(m);
    // Cap: at most half the space to the bottom buttons
    // after the search block; the contact list keeps
    // the other half.
    let space = (h - GROUP_FOOT_INSET) - top - m.spacing_xs.max(0) - GROUP_SEARCH_H;
    let cap = (space / 2).max(group_pitch(m).min(content_h));
    let view_h = content_h.min(cap).max(0);
    let max_off = (content_h - view_h).max(0);
    let (thumb_y, thumb_h) = if max_off > 0 && view_h > 0 {
        markhor_appkit::scrollbar_thumb(top, view_h, view_h, max_off, off.clamp(0, max_off))
    } else {
        (top, 0)
    };
    let search_y = top + view_h + m.spacing_xs;
    GroupGeom {
        top,
        view_h,
        content_h,
        max_off,
        // Thumb painted 6 px wide at the sidebar's
        // right edge, clear of the count column.
        track_x: (sw - 10).max(0),
        thumb_y,
        thumb_h,
        page: view_h,
        search_y,
        list_top: search_y + GROUP_SEARCH_H,
        rows,
    }
}

/// Offset that reveals group row `idx` (0 = All
/// Contacts): scrolls the minimum amount, clamped.
fn group_reveal(idx: usize, groups: usize, h: i32, off: i32, m: &markhor_theme::Metrics) -> i32 {
    let g = group_geom(0, h, groups, off, m);
    let row_top = idx as i32 * group_pitch(m);
    let row_bottom = row_top + group_pitch(m);
    let mut next = off.clamp(0, g.max_off);
    if row_top < next {
        next = row_top;
    } else if row_bottom > next + g.view_h {
        next = row_bottom - g.view_h;
    }
    next.clamp(0, g.max_off)
}

/// v0.0.172 editor heading bound. Audit: the heading
/// (the selected contact's display name) was drawn with
/// the unbounded appkit heading(), so a long name ran
/// past the editor pane's right pad and off the window.
/// The heading now ellipsises inside the width left of
/// the pane edge beside the detail avatar — the same
/// width the Groups label below it already used — via
/// appkit heading_box. Returns (heading x, max width);
/// the right edge is x + max_w = w - pad whenever the
/// pane has room, and max_w clamps at 0 (no heading ink)
/// in a pane too narrow for the avatar + a heading.
/// CONTACTS_HEADING logs the geometry + width used.
fn editor_heading_geom(w: i32, m: &markhor_theme::Metrics) -> (i32, i32) {
    let eg = contacts_empty_geom(w, sidebar_w(w, m), m);
    let hx = (eg.ex + m.contacts_avatar_detail_size + m.spacing_md)
        .min(w.max(0));
    let max_w = (eg.ew - m.contacts_avatar_detail_size - m.spacing_md)
        .max(0)
        .min((w.max(0) - hx).max(0));
    (hx, max_w)
}

/// v0.0.192 bounded Contacts geometry. Audit: the
/// No Contacts state used the fixed 600 px box
/// centred at (sw+w)/2, so at narrow 700 it
/// clipped over the sidebar and past the window
/// edge (box 196..796 against the 320..672 editor
/// pane; at the default 980 width the old centre
/// already was the pane centre, cx 636, box
/// 336..936 inside 320..952). Neighbour audit at
/// font_size 17 / narrow: the sidebar token was
/// unclamped in the paint path (a token wider
/// than the window painted past the edge and
/// made the editor width negative) and its
/// widths (sw-16, sw-24, sw-32) could go negative
/// under a small token, the Groups heading was
/// unbounded against the New Group button (whose
/// measured width could push it off the sidebar's
/// left edge), the group count column sat at a
/// fixed sw-58, contact-row text width
/// (sw-tx-12) could go negative, the scrollbar
/// thumbs painted 6 px past a tiny sidebar, the
/// sidebar/editor footer rows kept spacing_sm
/// gaps past a degenerate pane, and the editor
/// Groups line width (ew-avd-spacing_md) could go
/// negative. Now the empty box is capped at
/// contacts_empty_max_width and centred on the
/// editor pane (320..952 at 980, cx 636, 600 box
/// exact; 320..672 at narrow 700, cx 496, 352
/// box), the header button shrinks inside the
/// sidebar with the heading ellipsising clear of
/// it, footer gaps shrink with a degenerate pane,
/// and neighbour widths clamp at 0. Pure;
/// CONTACTS_EMPTY logs it (shown=1 only in the
/// No Contacts state).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyGeom { ex: i32, ew: i32, cx: i32, w: i32 }

/// v0.0.209: the single Contacts sidebar width
/// (paint, hits, scrollbars, wheel all take this
/// fn). The sidebar was fixed 292 everywhere, so
/// at narrow 480 the editor pane was ew=132: the
/// label column collapsed to col=0 (all fourteen
/// field labels invisible), the heading
/// ellipsised at max_w=64 and the footer buttons
/// shrank to dots. Now the sidebar shrinks 1:1
/// below the editor-pane reserve
/// (contacts_editor_min_width plus the two
/// editor pads) to contacts_sidebar_min_width:
/// sw=120, ex=148, ew=304 at 480; exact 292 at
/// w >= 652 (wide 980 exact ex=320, ew=632). A
/// sidebar minimum above the reserve wins
/// (explicit user floor); editor_min 0 restores
/// the fixed sidebar.
fn sidebar_w(w: i32, m: &markhor_theme::Metrics) -> i32 {
    let w = w.max(0);
    let pad = m.spacing_xl + m.spacing_xs;
    let reserve = w - 2 * pad - m.contacts_editor_min_width.max(0);
    let floor = m.contacts_sidebar_min_width.max(0).min(w);
    (m.contacts_sidebar_width + (m.font_size-11.0).max(0.0) as i32 * 10).max(0)
        .min(reserve.max(floor))
        .min(w)
}

fn contacts_empty_geom(w: i32, sw: i32,
                       m: &markhor_theme::Metrics) -> EmptyGeom {
    let pad = m.spacing_xl + m.spacing_xs;
    let ex = (sw + pad).min(w.max(0));
    let ew = (w - pad - ex).max(0);
    EmptyGeom {
        ex,
        ew,
        cx: ex + ew / 2,
        w: m.contacts_empty_max_width.max(0).min(ew),
    }
}

/// Pane text width past a fixed inset, clamped
/// at 0 (was sw/ew-inset, negative at degenerate
/// widths / small sidebar tokens).
fn pane_text_w(pw: i32, inset: i32) -> i32 {
    (pw - inset).max(0)
}

/// Groups heading + New Group button (pure): the
/// button keeps its measured width and right
/// edge (sw-14) while it fits the sidebar pads,
/// shrinks inside them below that, and the
/// heading ellipsises clear of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeaderGeom { label_max: i32, bx: i32, bw: i32 }

fn header_geom(sw: i32, natural: i32,
               m: &markhor_theme::Metrics) -> HeaderGeom {
    let bw = natural.max(0).min(pane_text_w(sw, 28));
    let bx = (sw - 14 - bw).max(0);
    HeaderGeom {
        label_max: (bx - 14 - m.spacing_sm).max(0),
        bx,
        bw,
    }
}

/// Bounded footer row (pure): measured widths
/// shrunk inside avail (bounded_button_row_gap),
/// with the gaps shrinking too so a degenerate
/// pane never places a button past its edge.
/// Exact (spacing_sm gaps) while avail affords
/// them, as at every real width.
fn bounded_row_geom(avail: i32, naturals: &[i32],
                    m: &markhor_theme::Metrics) -> (i32, Vec<i32>) {
    let n = naturals.len() as i32;
    let gap = if n > 1 {
        m.spacing_sm.max(0).min(avail.max(0) / (n - 1))
    } else {
        0
    };
    let widths = markhor_appkit::bounded_button_row_gap(
        naturals, avail.max(0), gap, m);
    (gap, widths)
}

/// v0.0.174 editor layout pass. Audit: the fourteen
/// field rows flowed from the header (76 + 14*32 = 524
/// at defaults) and the Save/Delete row followed them
/// at 532..558, while the status line was pinned at
/// h-24 — at client h~572 the status text (548..562)
/// sat partly under the buttons, and moving it below
/// them clipped it at the window foot. Now the footer
/// is pinned instead: the status line sits one
/// spacing_sm above the window foot (its height is the
/// small-text line height), the button row one
/// spacing_sm above the status line, and the field
/// form scrolls in px in the viewport between the
/// header and the buttons (the v0.0.166-v0.0.173
/// capped-viewport pattern: shared appkit scrollbar
/// math, gutter thumb per scrollbar_visibility, thumb
/// drag, track click per scrollbar_click, wheel over
/// the form scrolls it only, PageUp/PageDown page it
/// while an editor field has focus, Tab/focus reveals
/// the field, hits register only the visible part of
/// a row). Every offset is a token (spacing_sm gaps,
/// button_height, field_height + spacing_xs row step,
/// line_height(small_font_size) status height), so
/// font_size 17 grows the footer instead of colliding
/// with it. At the 980x620 default the form fits
/// (content 444 in a 480 viewport, no thumb) and the
/// buttons/status sit in the pinned footer; at h 572
/// the form scrolls 12 px instead of overlapping.
/// CONTACTS_EDITOR logs the geometry.
#[derive(Clone, Copy)]
struct EditorGeom {
    fields_top: i32,
    view_h: i32,
    content_h: i32,
    max_off: i32,
    button_y: i32,
    status_y: i32,
    status_h: i32,
    track_x: i32,
    thumb_y: i32,
    thumb_h: i32,
    page: i32,
}

fn editor_row_step(m: &markhor_theme::Metrics) -> i32 {
    m.field_height + m.spacing_sm
}

/// r100fix1 grouped editor layout (owner: new-contact
/// items had no spacing, no field-type data): section
/// headers (Name / Phone / Email / Details), spacing_sm
/// between fields, spacing_md between groups. Returns
/// (field y offsets, (header y, title) list, content_h).
/// Pure; paint, reveal and geometry share it.
fn editor_layout(m: &markhor_theme::Metrics)
    -> ([i32; 14], Vec<(i32, &'static str)>, i32)
{
    const GROUPS: [(usize, &str); 4] = [
        (0, "Name"), (3, "Phone"), (7, "Email"), (11, "Details"),
    ];
    let header_h = 18 + m.spacing_xs;
    let mut offsets = [0i32; 14];
    let mut headers = Vec::new();
    let mut y = 0;
    for (gi, (start, title)) in GROUPS.iter().enumerate() {
        if gi > 0 {
            y += m.spacing_md;
        }
        headers.push((y, *title));
        y += header_h;
        let end = GROUPS.get(gi + 1).map(|g| g.0).unwrap_or(14);
        for fi in *start..end {
            offsets[fi] = y;
            y += m.field_height;
            if fi + 1 < end {
                y += m.spacing_sm;
            }
        }
    }
    (offsets, headers, y)
}

/// Typed-field validation (r100fix1): phone/email/
/// birthday values are checked by type on save, with
/// the offending field named. Empty is always allowed.
/// Pure.
fn validate_editor(values: &[String; 14]) -> Option<String> {
    for i in 3..7 {
        let v = values[i].trim();
        if !v.is_empty()
            && !v.chars().all(|c| c.is_ascii_digit()
                || "+()-. ".contains(c))
        {
            return Some(format!(
                "{} looks invalid — digits, +, spaces and                  ( ) - . only", FIELDS[i].1));
        }
    }
    for i in 7..11 {
        let v = values[i].trim();
        if !v.is_empty() {
            let ok = v.split_once('@').map(|(a, b)| {
                !a.is_empty() && b.contains('.')
                    && !b.starts_with('.') && !b.ends_with('.')
                    && !v.contains(char::is_whitespace)
            }).unwrap_or(false);
            if !ok {
                return Some(format!(
                    "{} looks invalid — expected name@example.com",
                    FIELDS[i].1));
            }
        }
    }
    let b = values[12].trim();
    if !b.is_empty() && markhor_appkit::parse_iso_date(b).is_none() {
        return Some(
            "Birthday looks invalid — pick a date or use              YYYY-MM-DD".into());
    }
    None
}

/// Typed placeholder per field (r100fix1).
fn field_placeholder(fi: usize) -> &'static str {
    match fi {
        0 => "First name",
        1 => "Last name",
        2 => "Company",
        3..=6 => "+92 300 0000000",
        7..=10 => "name@example.com",
        11 => "Street, City",
        12 => "Pick a date",
        _ => "Notes",
    }
}

fn editor_geom(w: i32, h: i32, off: i32, m: &markhor_theme::Metrics) -> EditorGeom {
    let status_h = markhor_render::line_height(m, m.small_font_size).ceil() as i32;
    let status_y = h - m.spacing_sm - status_h;
    let button_y = status_y - m.spacing_sm - m.button_height;
    let fields_top = (m.spacing_md + m.contacts_avatar_detail_size + m.spacing_sm).max(72);
    let view_h = (button_y - m.spacing_sm - fields_top).max(0);
    let content_h = editor_layout(m).2;
    let max_off = (content_h - view_h).max(0);
    let (thumb_y, thumb_h) = if max_off > 0 && view_h > 0 {
        markhor_appkit::scrollbar_thumb(fields_top, view_h, view_h, max_off, off.clamp(0, max_off))
    } else {
        (fields_top, 0)
    };
    EditorGeom {
        fields_top,
        view_h,
        content_h,
        max_off,
        button_y,
        status_y,
        status_h,
        // Thumb painted 6 px wide in the editor's right
        // pad, clear of the fields (which end at w - pad).
        track_x: (w - m.spacing_md - 6).clamp(0, w.max(0)),
        thumb_y,
        thumb_h,
        page: view_h,
    }
}

/// Offset that reveals editor field `fi`: scrolls the
/// minimum amount, clamped.
fn editor_reveal(fi: usize, h: i32, off: i32, m: &markhor_theme::Metrics) -> i32 {
    let g = editor_geom(0, h, off, m);
    let (offsets, headers, _) = editor_layout(m);
    // First field of a group reveals its header too.
    let row_top = match fi {
        0 => headers[0].0,
        3 => headers[1].0,
        7 => headers[2].0,
        11 => headers[3].0,
        _ => offsets[fi.min(13)],
    };
    let row_bottom = row_top + m.field_height;
    let mut next = off.clamp(0, g.max_off);
    if row_top < next {
        next = row_top;
    } else if row_bottom > next + g.view_h {
        next = row_bottom - g.view_h;
    }
    next.clamp(0, g.max_off)
}

/// First contact row top: below the (capped) groups
/// viewport and the search field. 110 with no groups,
/// exactly as before when the rows fit.
fn list_top(groups: usize, h: i32, m: &markhor_theme::Metrics) -> i32 {
    group_geom(0, h, groups, 0, m).list_top
}

/// Rows the draw loop paints: rows start at list_top and
/// stop once y passes h - LIST_BOTTOM_GAP.
fn list_visible_rows(h: i32, groups: usize, m: &markhor_theme::Metrics) -> i32 {
    let top = list_top(groups, h, m);
    if top > h - LIST_BOTTOM_GAP {
        0
    } else {
        (h - LIST_BOTTOM_GAP - top) / list_row_pitch(&m) + 1
    }
}

#[derive(Clone, Copy)]
struct ListScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn list_scrollbar(sw: i32, h: i32, groups: usize, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<ListScrollbar> {
    let visible = list_visible_rows(h, groups, &m);
    let max_off = total as i32 - visible;
    // Track spans the list viewport: first row top down
    // to just above the New/Import/Export buttons (h - 40).
    let track_y = list_top(groups, h, m);
    let track_h = h - 52 - track_y;
    if visible <= 0 || max_off <= 0 || track_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide at the sidebar's right edge,
    // clear of the row text; the press is checked before
    // the row hits it overlaps.
    Some(ListScrollbar {
        track_x: (sw - 10).max(0), track_y, track_h, thumb_y, thumb_h,
        max_off, page: visible,
    })
}

impl Contacts {
    fn scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.sb_drag.is_some()
                    || self.last_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    fn group_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.group_sb_drag.is_some()
                    || self.last_group_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    fn group_geom_now(&self) -> GroupGeom {
        let m = &self.theme.metrics;
        group_geom(
            sidebar_w(self.w, m),
            self.h,
            self.store.groups.len(),
            self.group_scroll,
            m,
        )
    }

    /// Scroll the groups list by `delta` px, clamped;
    /// logs the offset so proofs can assert reachability.
    fn group_scroll_by(&mut self, delta: i32) {
        let g = self.group_geom_now();
        self.group_scroll = (self.group_scroll + delta).clamp(0, g.max_off);
        self.last_group_scroll = std::time::Instant::now();
        println!("CONTACTS_GROUPS_SCROLL offset={} max={}", self.group_scroll, g.max_off);
    }

    /// v0.0.171 groups-list scrollbar press: thumb press
    /// drags (grab offset preserved), track click
    /// pages/jumps per scrollbar_click, only while
    /// shown, checked before the row hits; a dialog owns
    /// the whole window.
    fn group_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.dialog.is_some() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.group_scrollbar_shown(&m) {
            return false;
        }
        let sw = sidebar_w(self.w, &m);
        let g = self.group_geom_now();
        if g.max_off <= 0
            || x < g.track_x - m.spacing_xs
            || x >= sw
            || y < g.top
            || y >= g.top + g.view_h
        {
            return false;
        }
        self.last_group_scroll = std::time::Instant::now();
        if y >= g.thumb_y && y < g.thumb_y + g.thumb_h {
            self.group_sb_drag =
                Some((y - g.thumb_y, g.top, g.view_h, g.thumb_h, g.max_off));
            println!(
                "CONTACTS_GROUPS_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.group_scroll.clamp(0, g.max_off),
                g.max_off,
                y - g.thumb_y
            );
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y,
                g.top,
                g.view_h,
                self.group_scroll.clamp(0, g.max_off),
                g.max_off,
                g.page,
                m.scrollbar_click == "position",
            );
            self.group_scroll = next;
            println!("CONTACTS_GROUPS_SB_TRACK offset={} max={}", next, g.max_off);
        }
        self.draw();
        true
    }

    /// Reveal a group row (0 = All Contacts; create/
    /// select can land past the fold).
    fn reveal_group_row(&mut self, idx: usize) {
        let m = self.theme.metrics.clone();
        let next = group_reveal(idx, self.store.groups.len(), self.h, self.group_scroll, &m);
        if next != self.group_scroll {
            self.group_scroll = next;
            self.last_group_scroll = std::time::Instant::now();
            println!("CONTACTS_GROUPS_REVEAL index={} offset={}", idx, next);
        }
    }

    fn reveal_group(&mut self, name: Option<&str>) {
        let idx = match name {
            None => 0,
            Some(n) => match self.store.groups.iter().position(|g| g.name == n) {
                Some(i) => i + 1,
                None => return,
            },
        };
        self.reveal_group_row(idx);
    }

    fn editor_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.editor_sb_drag.is_some()
                    || self.last_editor_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    fn editor_geom_now(&self) -> EditorGeom {
        editor_geom(self.w, self.h, self.editor_scroll, &self.theme.metrics)
    }

    /// Scroll the editor form by `delta` px, clamped;
    /// logs the offset so proofs can assert reachability.
    fn editor_scroll_by(&mut self, delta: i32) {
        let g = self.editor_geom_now();
        self.editor_scroll = (self.editor_scroll + delta).clamp(0, g.max_off);
        self.last_editor_scroll = std::time::Instant::now();
        println!("CONTACTS_EDITOR_SCROLL offset={} max={}", self.editor_scroll, g.max_off);
    }

    /// v0.0.174 editor-form scrollbar press: thumb press
    /// drags (grab offset preserved), track click
    /// pages/jumps per scrollbar_click, only while
    /// shown, checked before the field hits; a dialog
    /// owns the whole window.
    fn editor_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.dialog.is_some() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.editor_scrollbar_shown(&m) {
            return false;
        }
        let g = self.editor_geom_now();
        if g.max_off <= 0
            || x < g.track_x - m.spacing_xs
            || x >= self.w - m.spacing_xs
            || y < g.fields_top
            || y >= g.fields_top + g.view_h
        {
            return false;
        }
        self.last_editor_scroll = std::time::Instant::now();
        if y >= g.thumb_y && y < g.thumb_y + g.thumb_h {
            self.editor_sb_drag =
                Some((y - g.thumb_y, g.fields_top, g.view_h, g.thumb_h, g.max_off));
            println!(
                "CONTACTS_EDITOR_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.editor_scroll.clamp(0, g.max_off),
                g.max_off,
                y - g.thumb_y
            );
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y,
                g.fields_top,
                g.view_h,
                self.editor_scroll.clamp(0, g.max_off),
                g.max_off,
                g.page,
                m.scrollbar_click == "position",
            );
            self.editor_scroll = next;
            println!("CONTACTS_EDITOR_SB_TRACK offset={} max={}", next, g.max_off);
        }
        self.draw();
        true
    }

    /// Reveal an editor field (Tab/focus can land past
    /// the fold at small heights).
    fn reveal_editor_field(&mut self, fi: usize) {
        let m = self.theme.metrics.clone();
        let next = editor_reveal(fi, self.h, self.editor_scroll, &m);
        if next != self.editor_scroll {
            self.editor_scroll = next;
            self.last_editor_scroll = std::time::Instant::now();
            println!("CONTACTS_EDITOR_REVEAL index={} offset={}", fi, next);
        }
    }

    /// v0.0.73 contacts-list scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown,
    /// checked before the contact row hits. A modal dialog
    /// owns the whole window, so no scrollbar press then.
    fn list_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.dialog.is_some() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.scrollbar_shown(&m) {
            return false;
        }
        let sw = sidebar_w(self.w, &m);
        let Some(sb) = list_scrollbar(
            sw, self.h, self.store.groups.len(),
            self.visible().len(), self.scroll, &self.theme.metrics)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sw
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("CONTACTS_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.scroll = next;
            println!("CONTACTS_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn save(&self) {
        save_store(&self.store);
    }

    fn resort(&mut self) {
        let sl = self.store.sort_last;
        self.store
            .contacts
            .sort_by(|a, b| a.sort_key(sl).cmp(&b.sort_key(sl)));
    }

    fn visible(&self) -> Vec<Contact> {
        let q = self.query.text.to_lowercase();
        self.store
            .contacts
            .iter()
            .filter(|c| {
                let in_group = match &self.group_filter {
                    None => true,
                    Some(g) => self
                        .store
                        .groups
                        .iter()
                        .find(|gr| &gr.name == g)
                        .map(|gr| gr.members.contains(&c.id))
                        .unwrap_or(false),
                };
                // Phone digits as a field too: searching
                // 0300123 finds "+92 300 123..." formatted.
                let phone_digits: String = c.phones.iter()
                    .map(|p| p.chars().filter(|ch| ch.is_ascii_digit())
                        .collect::<String>())
                    .collect::<Vec<_>>().join(" ");
                let matches = markhor_core::multi_term_match(
                    &[&c.full_name(), &c.phones.join(" "), &phone_digits,
                      &c.emails.join(" "), &c.org, &c.address, &c.notes],
                    &self.query.text);
                // Search is global; group filter applies when
                // not searching.
                if q.is_empty() {
                    in_group
                } else {
                    matches
                }
            })
            .cloned()
            .collect()
    }

    fn load_editor(&mut self) {
        let c = self
            .selected
            .as_ref()
            .and_then(|id| self.store.contacts.iter().find(|c| &c.id == id))
            .cloned()
            .unwrap_or_default();
        let vals = editor_values(&c);
        for (i, v) in vals.iter().enumerate() {
            self.edit[i].set(v);
        }
    }

    fn groups_of(&self, id: &str) -> Vec<String> {
        self.store
            .groups
            .iter()
            .filter(|g| g.members.contains(&id.to_string()))
            .map(|g| g.name.clone())
            .collect()
    }

    /// v0.0.45: retained-scene draw. Nodes: backdrop /
    /// sidebar (groups + search + contact list + New/Import/
    /// Export) / editor form / status strip / dialog overlay.
    /// Typing in the editor repaints the editor node only;
    /// typing in search repaints the sidebar only; selecting
    /// a contact repaints sidebar + editor; an unchanged
    /// frame paints/presents 0. Store load/save, vCard
    /// import/export and group logic are untouched.
    fn draw(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        let gen = self.theme.generation;
        let sw = sidebar_w(w, &m);
        // v0.0.73: clamp the list offset so deletions,
        // filtering or resizing cannot strand it past the
        // end (the wheel used to run it unbounded).
        let max_off = (self.visible().len() as i32
            - list_visible_rows(h, self.store.groups.len(), &self.theme.metrics)).max(0);
        self.scroll = self.scroll.clamp(0, max_off);
        // v0.0.171: deletions/resizing cannot strand
        // the groups-list offset past the end.
        let group_max = group_geom(sw, h, self.store.groups.len(), self.group_scroll, &m).max_off;
        self.group_scroll = self.group_scroll.clamp(0, group_max);
        // v0.0.174: resizing cannot strand the editor
        // form offset past the end.
        let editor_max = editor_geom(w, h, self.editor_scroll, &m).max_off;
        self.editor_scroll = self.editor_scroll.clamp(0, editor_max);
        let field_fp = |f: &Field| format!("{}|{}|{:?}", f.text, f.cursor, f.sel());
        let caret = markhor_appkit::caret_visible(&m, markhor_appkit::monotonic_ms());
        let base = |id: u64, b: Bounds, extra: &dyn Fn(&mut VersionBuilder)| -> NodeSpec {
            let mut v = VersionBuilder::new();
            v.u64(gen).str(&t.mode).u64(id);
            extra(&mut v);
            NodeSpec::new(id, b, v.finish())
        };
        let mut specs: Vec<NodeSpec> = Vec::new();
        specs.push(base(1, Bounds::new(0, 0, w, h), &|_| {}));
        {
            let b = Bounds::new(0, 0, sw, h);
            let ctl = self.ctl_fp(b);
            // Sidebar pixels: group rows (name + member count),
            // the active filter, the search field, and the
            // visible contact rows. With no query the rows show
            // only id/display-name/org/first phone/first email,
            // so hash that projection (an unsaved editor edit
            // or a notes-only save must not repaint the list);
            // while searching, visible() also matches phones,
            // emails, address and notes, so hash the contacts
            // in full.
            let contacts_fp = if self.query.text.is_empty() {
                self.store
                    .contacts
                    .iter()
                    .map(|c| {
                        format!(
                            "{}|{}|{}|{}|{}|{:x}",
                            c.id,
                            c.display_name(self.store.sort_last),
                            c.org,
                            c.phones.first().cloned().unwrap_or_default(),
                            c.emails.first().cloned().unwrap_or_default(),
                            c.photo.as_ref().map(|p| p.hash()).unwrap_or(0)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(";")
            } else {
                // Full match-relevant projection (Debug would
                // embed photo bytes); photo hash included so
                // an avatar change repaints the list.
                self.store
                    .contacts
                    .iter()
                    .map(|c| {
                        format!(
                            "{}|{}|{:?}|{:?}|{}|{}|{}|{:x}",
                            c.id, c.full_name(), c.phones, c.emails,
                            c.org, c.address, c.notes,
                            c.photo.as_ref().map(|p| p.hash()).unwrap_or(0)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(";")
            };
            let side = (
                format!("{:?}", self.store.groups),
                self.group_filter.clone().unwrap_or_default(),
                self.group_filter.is_some(),
                field_fp(&self.query),
                self.focus == Some(99),
                contacts_fp,
                self.selected.clone().unwrap_or_default(),
                self.scroll,
                self.store.sort_last,
                self.scrollbar_shown(&m),
                self.group_scroll,
                self.group_scrollbar_shown(&m),
            );
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&side.0).str(&side.1).bool(side.2)
                    .str(&side.3).bool(side.4).bool(caret && side.4)
                    .str(&side.5).str(&side.6).i32(side.7).bool(side.8)
                    .bool(side.9).i32(side.10).bool(side.11);
            }));
        }
        {
            // v0.0.174: the editor node ends where the
            // pinned footer (button row + status line)
            // begins, so neither node straddles a control.
            let footer_top = editor_geom(w, h, self.editor_scroll, &m).button_y - m.spacing_xs;
            let b = Bounds::new(sw, 0, (w - sw).max(0), footer_top.max(0));
            let ctl = self.ctl_fp(b);
            // Editor pixels: the empty state, or heading +
            // groups label + the fourteen edit fields + Save/Delete/
            // Export presence. Search focus (99) is a sidebar
            // pixel, so only editor-field focus is hashed here.
            let empty_shown = self.store.contacts.is_empty()
                && self.selected.is_none()
                && self.focus.is_none();
            let focus_ed = match self.focus {
                Some(fi) if fi < FIELDS.len() => fi as i64,
                _ => -1,
            };
            let (heading, groups_label, fields_fp) = if empty_shown {
                (String::new(), String::new(), String::new())
            } else {
                let heading = if self.selected.is_some() {
                    self.store
                        .contacts
                        .iter()
                        .find(|c| Some(&c.id) == self.selected.as_ref())
                        .map(|c| c.display_name(self.store.sort_last))
                        .unwrap_or_else(|| "Contact".into())
                } else {
                    "New Contact".into()
                };
                let groups_label = match &self.selected {
                    Some(id) => {
                        let gs = self.groups_of(id);
                        if gs.is_empty() {
                            "Groups: none — right-click the contact to add it to a group"
                                .to_string()
                        } else {
                            format!("Groups: {}", gs.join(", "))
                        }
                    }
                    None => String::new(),
                };
                let fields_fp = self
                    .edit
                    .iter()
                    .map(&field_fp)
                    .collect::<Vec<_>>()
                    .join(";");
                (heading, groups_label, fields_fp)
            };
            let photo_hash = self
                .selected
                .as_ref()
                .and_then(|id| self.store.contacts.iter().find(|c| &c.id == id))
                .and_then(|c| c.photo.as_ref().map(|p| p.hash()))
                .unwrap_or(0);
            let form = (
                empty_shown,
                heading,
                groups_label,
                fields_fp,
                self.selected.is_some(),
                focus_ed,
                photo_hash,
                self.editor_scroll,
                self.editor_scrollbar_shown(&m),
            );
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).bool(form.0).str(&form.1).str(&form.2)
                    .str(&form.3).bool(form.4).i64(form.5)
                    .bool(caret && form.5 >= 0).u64(form.6)
                    .i32(form.7).bool(form.8);
            }));
        }
        {
            let footer_top = editor_geom(w, h, self.editor_scroll, &m).button_y - m.spacing_xs;
            let b = Bounds::new(
                sw,
                footer_top.max(0),
                (w - sw).max(0),
                (h - footer_top).clamp(0, h),
            );
            let ctl = self.ctl_fp(b);
            // Footer pixels: the button row (Save always;
            // Delete/Export/Photo with a selection, Remove
            // Photo with a photo) + the status line.
            let footer_photo = self
                .selected
                .as_ref()
                .and_then(|id| self.store.contacts.iter().find(|c| &c.id == id))
                .map(|c| c.photo.is_some())
                .unwrap_or(false);
            let status = (
                self.store.contacts.len(),
                self.store.sort_last,
                self.status.clone(),
                self.selected.is_some(),
                footer_photo,
                self.store.contacts.is_empty()
                    && self.selected.is_none()
                    && self.focus.is_none(),
            );
            specs.push(base(4, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).u64(status.0 as u64).bool(status.1).str(&status.2)
                    .bool(status.3).bool(status.4).bool(status.5);
            }));
        }
        if let Some(dlg) = &self.dialog {
            let b = Bounds::new(0, 0, w, h);
            let ctl = self.ctl_fp(b);
            let d = (
                dlg.title.clone(),
                dlg.message.clone(),
                dlg.kind.clone(),
                dlg.ok_label.clone(),
                dlg.field.as_ref().map(&field_fp).unwrap_or_default(),
                dlg.field.is_some(),
            );
            specs.push(base(5, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&d.0).str(&d.1).str(&d.2).str(&d.3)
                    .str(&d.4).bool(caret && d.5);
            }));
        }
        if let Some(picker) = &self.picker {
            let b = Bounds::new(0, 0, w, h);
            let pfp = picker.fingerprint();
            let fp = self.edit[12].text.clone();
            specs.push(base(6, b, &move |v: &mut VersionBuilder| {
                v.u64(pfp).str(&fp);
            }));
        }
        self.hits_painted = false;
        let bounds: std::collections::HashMap<u64, Bounds> =
            specs.iter().map(|s| (s.id, s.bounds)).collect();
        let mut scene = std::mem::take(&mut self.scene);
        // Present via changed-block diff (v0.0.38 pattern):
        // adjacent node damage would otherwise merge into
        // one bounding present.
        scene.frame_present_changed_begin();
        let mut stats = scene.frame_to_surface(w, h, &specs, &mut |id, ctx, _nw, _nh| {
            self.paint_node(id, ctx, bounds[&id], &m, &t);
        });
        scene.frame_present_changed_finish(&self.conn, self.win, w, h, m.repaint_block_px, &mut stats);
        self.scene = scene;
    }

    /// Paint one scene node: run the original full-body
    /// painter clipped to the node's bounds (the v0.0.40
    /// Settings band pattern). The first node painted in a
    /// frame captures the hit list the body rebuilds; later
    /// nodes discard theirs. An unchanged frame paints no
    /// node and keeps the previous hits. Named delta: text
    /// grayscale AA on transparent retained rasters.
    fn paint_node(&mut self, id: u64, ctx: &cairo::Context, b: markhor_render::scene::Bounds, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        if id == 1 {
            markhor_render::set(ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, b.w as f64, b.h as f64);
            let _ = ctx.fill();
            return;
        }
        let mut fo = cairo::FontOptions::new().unwrap();
        fo.set_antialias(cairo::Antialias::Gray);
        ctx.set_font_options(&fo);
        ctx.save().unwrap();
        ctx.rectangle(0.0, 0.0, b.w as f64, b.h as f64);
        ctx.clip();
        ctx.translate(-b.x as f64, -b.y as f64);
        let saved = std::mem::take(&mut self.hits);
        self.draw_body(ctx.clone(), m.clone(), t.clone());
        if self.hits_painted {
            self.hits = saved;
        } else {
            self.hits_painted = true;
        }
        ctx.restore().unwrap();
    }

    /// v0.0.45 scene: fingerprint of the keyboard-focus
    /// ring for hit regions from the previous frame
    /// intersecting `b`, so a focus change repaints only
    /// the node(s) containing that control. Hover/pressed
    /// are not hashed: this app's controls are the plain
    /// appkit button/field, which render no hover or
    /// pressed state (measured: hashing them repainted
    /// nodes whose pixels never change).
    fn ctl_fp(&self, b: markhor_render::scene::Bounds) -> u64 {
        use markhor_render::scene::VersionBuilder;
        let mut v = VersionBuilder::new();
        for (x, y, w, h, action) in &self.hits.list {
            if *x < b.x + b.w && b.x < x + w && *y < b.y + b.h && b.y < y + h {
                let st = self.tracker.state(&self.hits, action);
                if st.focused {
                    v.str(action).bool(st.focused);
                }
            }
        }
        v.finish()
    }


    /// Circular avatar: the contact photo cover-fitted and
    /// clipped to a circle, or the coloured initials disc
    /// when there is no (decodable) photo — never a broken
    /// or black space. Diameter from the avatar tokens.
    fn draw_avatar(
        &mut self,
        ctx: &cairo::Context,
        c: &Contact,
        cx: f64,
        cy: f64,
        d: i32,
        font_size: f64,
        _active: bool,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        let r = d as f64 / 2.0;
        let surface = match &c.photo {
            Some(photo) => {
                let hash = photo.hash();
                let entry = self
                    .avatar_cache
                    .entry(c.id.clone())
                    .or_insert_with(|| (hash, photo_surface(photo)));
                if entry.0 != hash {
                    *entry = (hash, photo_surface(photo));
                }
                entry.1.clone()
            }
            None => None,
        };
        match surface {
            Some(surf) => {
                ctx.save().unwrap();
                ctx.new_path();
                ctx.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
                ctx.clip();
                let (iw, ih) = (surf.width() as f64, surf.height() as f64);
                let scale = (d as f64) / iw.min(ih);
                ctx.translate(cx - iw * scale / 2.0, cy - ih * scale / 2.0);
                ctx.scale(scale, scale);
                let _ = ctx.set_source_surface(&surf, 0.0, 0.0);
                let _ = ctx.paint();
                ctx.restore().unwrap();
                ctx.new_path();
                ctx.arc(cx, cy, r - 0.5, 0.0, std::f64::consts::TAU);
                markhor_render::set(ctx, t.colors.c(&t.colors.border).with_alpha(0.6));
                ctx.set_line_width(1.0);
                let _ = ctx.stroke();
            }
            None => {
                let hue = SWATCHES[(c.full_name().bytes().map(|b| b as usize).sum::<usize>())
                    % SWATCHES.len()]
                .0;
                // Initials on the hue: the filled pair at
                // full strength. The old raw swatch at
                // 0.85 (0.55 on the selected row) + white
                // measured 1.4:1 on yellow, ~2:1 on
                // orange/green, and the alpha let the row
                // behind it eat what contrast was left —
                // so `active` no longer dims the disc.
                let (disc_fill, disc_ink) =
                    markhor_theme::filled_pair(swatch_hex(hue));
                ctx.new_path();
                ctx.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
                markhor_render::set(ctx, disc_fill);
                let _ = ctx.fill();
                markhor_render::draw_text_box_vcenter(
                    ctx,
                    cx - r,
                    cy - r,
                    d as f64,
                    d as f64,
                    &m.font_family,
                    font_size,
                    markhor_render::Weight::Bold,
                    disc_ink,
                    &c.initials(),
                    true,
                );
            }
        }
    }

    fn draw_body(&mut self, ctx: cairo::Context, m: markhor_theme::Metrics, t: markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        self.hits.clear();
        {
            markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            // Sidebar: groups + search + list.
            let sw = sidebar_w(w, &m);
            markhor_render::set(&ctx, t.colors.c(&t.colors.surface));
            ctx.rectangle(0.0, 0.0, sw as f64, h as f64);
            let _ = ctx.fill();
            let ng_w = markhor_appkit::button_width(&ctx, "New Group", &m);
            let hg = header_geom(sw, ng_w, &m);
            markhor_render::draw_text_box(
                &ctx,
                14.0_f64.min(sw as f64),
                12.0,
                hg.label_max as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text_secondary),
                "Groups",
                false,
            );
            markhor_appkit::button(
                &ctx,
                &mut self.hits,
                hg.bx,
                6,
                hg.bw,
                "New Group",
                false,
                "group:new",
                &m,
                &t,
            );
            // v0.0.171: the group rows scroll in px
            // inside their capped viewport (group_geom),
            // clipped; rows outside are skipped, partial
            // rows at the edges clip, and hits register
            // only the visible part. When the rows fit
            // the cap every row paints exactly where it
            // did before (no thumb). The name label is
            // ellipsised to the width left of the count
            // column (it used to run over the count and
            // past the sidebar).
            let gg = group_geom(sw, h, self.store.groups.len(), self.group_scroll, &m);
            let group_off = self.group_scroll.clamp(0, gg.max_off);
            let log = format!(
                "groups={} rows={} top={} view_h={} content_h={} max_off={} offset={} thumb_y={} thumb_h={} track_x={} search_y={} list_top={}",
                self.store.groups.len(), gg.rows, gg.top, gg.view_h, gg.content_h,
                gg.max_off, group_off, gg.thumb_y, gg.thumb_h, gg.track_x,
                gg.search_y, gg.list_top);
            if log != self.group_log {
                println!("CONTACTS_GROUPS {}", log);
                self.group_log = log;
            }
            let mut group_rows: Vec<(Option<String>, String, usize)> =
                vec![(None, "All Contacts".into(), self.store.contacts.len())];
            for g in &self.store.groups {
                group_rows.push((Some(g.name.clone()), g.name.clone(), g.members.len()));
            }
            ctx.save().unwrap();
            ctx.rectangle(0.0, gg.top as f64, sw as f64, gg.view_h as f64);
            ctx.clip();
            for (i, (id, label, count)) in group_rows.iter().enumerate() {
                let y = gg.top - group_off + i as i32 * group_pitch(&m);
                if y + m.button_height <= gg.top || y >= gg.top + gg.view_h {
                    continue;
                }
                let active = &self.group_filter == id;
                if active {
                    markhor_render::fill_rounded(
                        &ctx,
                        8.0,
                        y as f64,
                        pane_text_w(sw, 16) as f64,
                        m.button_height as f64,
                        m.selection_radius,
                        t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA),
                    );
                }
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    18.0,
                    y as f64,
                    ((sw - 58).max(0) - 18 - m.spacing_sm).max(0) as f64,
                    m.button_height as f64,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text),
                    label,
                    false,
                );
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    (sw - 58).max(0) as f64,
                    y as f64,
                    pane_text_w(sw, (sw - 58).max(0) + 18).min(40) as f64,
                    m.button_height as f64,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    &count.to_string(),
                    true,
                );
                // Visible-part hits only.
                let hy = y.max(gg.top);
                let vh = (y + m.button_height).min(gg.top + gg.view_h) - hy;
                if vh >= m.spacing_sm {
                    self.hits.push(
                        8.min(sw),
                        hy,
                        pane_text_w(sw, 16),
                        vh,
                        &format!("group:{}", id.clone().unwrap_or_default()),
                    );
                }
            }
            ctx.restore().unwrap();
            // v0.0.171 groups-list scrollbar thumb
            // (shared geometry with the press hit-test).
            if gg.max_off > 0 && self.group_scrollbar_shown(&m) {
                markhor_render::fill_rounded(
                    &ctx,
                    gg.track_x as f64,
                    gg.thumb_y as f64,
                    6.0_f64.min(pane_text_w(sw, gg.track_x) as f64),
                    gg.thumb_h as f64,
                    m.radius_xs,
                    t.colors.c(&t.colors.text_secondary).with_alpha(0.7),
                );
            }
            markhor_appkit::search_field(
                &ctx, &mut self.hits, 12.min(sw), gg.search_y,
                pane_text_w(sw, 24),
                &self.query.text, self.query.cursor,
                self.focus == Some(99), "Search",
                "field:search", Some("field:search:clear"), &m, &t);
            let mut y = gg.list_top;
            let vis = self.visible();
            if vis.is_empty() {
                let (title, hint) = if !self.query.text.is_empty() {
                    ("No Results", "No contact matches your search.")
                } else if self.group_filter.is_some() {
                    (
                        "Empty Group",
                        "Right-click a contact to add it to this group.",
                    )
                } else {
                    ("No Contacts", "Your contacts will appear here.")
                };
                markhor_render::draw_text_multiline(
                    &ctx,
                    16.0_f64.min(sw as f64),
                    (y + 8) as f64,
                    pane_text_w(sw, 32) as f64,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Semibold,
                    t.colors.c(&t.colors.text_secondary),
                    title,
                    1,
                    false,
                );
                markhor_render::draw_text_multiline(
                    &ctx,
                    16.0_f64.min(sw as f64),
                    (y + 32) as f64,
                    pane_text_w(sw, 32) as f64,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    hint,
                    3,
                    false,
                );
            }
            // Selected row carries name + sub-line:
            // filled pair, never raw accent + white
            // (dark blue 3.65:1, yellow 1.4:1). The
            // sub-line takes the full ink too — white
            // at 0.75 alpha over a 4.6:1 fill drops
            // back under 4.5:1; size/weight keep the
            // hierarchy.
            let (row_fill, row_ink) = t.colors.accent_pair();
            for (idx, c) in vis.iter().enumerate() {
                if idx < self.scroll.max(0) as usize {
                    continue;
                }
                if y > h - LIST_BOTTOM_GAP {
                    break;
                }
                let active = self.selected.as_deref() == Some(c.id.as_str());
                if active {
                    markhor_render::fill_rounded(
                        &ctx,
                        8.0,
                        y as f64,
                        pane_text_w(sw, 16) as f64,
                        (list_row_pitch(&m) - 4) as f64,
                        m.selection_radius,
                        row_fill,
                    );
                }
                // Avatar: photo or initials (token size).
                let av = m.contacts_avatar_size
                    .clamp(0, pane_text_w(sw, m.spacing_md + 12));
                let av_cx = (m.spacing_md + av / 2) as f64;
                self.draw_avatar(
                    &ctx, c, av_cx, (y + 23) as f64, av,
                    m.caption_font_size, active, &m, &t,
                );
                let col = if active {
                    row_ink
                } else {
                    t.colors.c(&t.colors.text)
                };
                let sub_col = if active {
                    row_ink
                } else {
                    t.colors.c(&t.colors.text_secondary)
                };
                let tx = (m.spacing_md + av + m.spacing_sm) as f64;
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    tx,
                    (y + 2) as f64,
                    (sw as f64 - tx - 12.0).max(0.0),
                    m.font_size * m.line_height_factor,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Semibold,
                    col,
                    &c.display_name(self.store.sort_last),
                    false,
                );
                let subline = if !c.org.is_empty() {
                    c.org.clone()
                } else {
                    c.phones
                        .first()
                        .cloned()
                        .unwrap_or_else(|| c.emails.first().cloned().unwrap_or_default())
                };
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    tx,
                    (y + 2 + (m.font_size * m.line_height_factor).ceil() as i32) as f64,
                    (sw as f64 - tx - 12.0).max(0.0),
                    m.small_font_size * m.line_height_factor,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    sub_col,
                    &subline,
                    false,
                );
                self.hits.push(8.min(sw), y, pane_text_w(sw, 16), 46, &format!("sel:{}", c.id));
                y += list_row_pitch(&m);
            }
            // v0.0.73 contacts-list scrollbar thumb (shared
            // geometry with the press hit-test), painted
            // over the rows only while shown.
            if self.scrollbar_shown(&m) {
                if let Some(sb) = list_scrollbar(
                    sw, h, self.store.groups.len(), vis.len(), self.scroll, &self.theme.metrics)
                {
                    markhor_render::fill_rounded(
                        &ctx,
                        sb.track_x as f64,
                        sb.thumb_y as f64,
                        6.0_f64.min(pane_text_w(sw, sb.track_x) as f64),
                        sb.thumb_h as f64,
                        m.radius_xs,
                        t.colors.c(&t.colors.text_secondary).with_alpha(0.7),
                    );
                }
            }
            // v0.0.49: measured widths ("Export All"
            // ellipsised at the guessed 84). v0.0.176:
            // the row is bounded to the sidebar (12 px
            // pads) — at font_size 17 the measured row
            // ran past the sidebar edge; bounded, it
            // shrinks proportionally and every button
            // stays inside and clickable.
            let side_labels = ["New", "Import", "Export All"];
            let side_actions = ["new", "import", "export-all"];
            let side_natural: Vec<i32> = side_labels
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    let w = markhor_appkit::button_width(&ctx, l, &m);
                    if i < 2 { w.max(64) } else { w }
                })
                .collect();
            let side_avail = pane_text_w(sw, 24);
            let side_x0 = 12.min(sw);
            let (side_gap, side_widths) =
                bounded_row_geom(side_avail, &side_natural, &m);
            let slog = format!(
                "buttons={} avail={} natural={} total={} right={} gap={} w0={} w1={} w2={} font_size_x10={}",
                side_widths.len(), side_avail,
                side_natural.iter().sum::<i32>(),
                side_widths.iter().sum::<i32>(),
                side_x0 + side_widths.iter().sum::<i32>() + 2 * side_gap,
                side_gap,
                side_widths[0], side_widths[1], side_widths[2],
                (m.font_size * 10.0).round() as i32);
            if slog != self.sidebar_footer_log {
                println!("CONTACTS_SIDEBAR_FOOTER {}", slog);
                self.sidebar_footer_log = slog;
            }
            let mut sbx = side_x0;
            for (i, label) in side_labels.iter().enumerate() {
                // R72: New is the primary; Export All
                // disabled with no contacts to export.
                markhor_appkit::button_state(
                    &ctx,
                    &mut self.hits,
                    sbx,
                    h - 40,
                    side_widths[i],
                    label,
                    i == 0,
                    side_actions[i],
                    markhor_appkit::ControlState {
                        disabled: i == 2 && self.store.contacts.is_empty(),
                        ..Default::default()
                    },
                    &m,
                    &t,
                );
                sbx += side_widths[i] + side_gap;
            }
            // Editor (also the detail view).
            // v0.0.192: pane-bounded empty geometry;
            // CONTACTS_EMPTY logs it deduped, shown=1
            // only in the No Contacts state.
            let eg0 = contacts_empty_geom(w, sw, &m);
            let (ex, ew) = (eg0.ex, eg0.ew);
            {
                let log = format!(
                    "shown={} ex={} ew={} cx={} w={} ng_x={} ng_w={} label_max={} side_avail={} side_right={} side_gap={}",
                    if self.store.contacts.is_empty()
                        && self.selected.is_none()
                        && self.focus.is_none() { 1 } else { 0 },
                    eg0.ex, eg0.ew, eg0.cx, eg0.w,
                    hg.bx, hg.bw, hg.label_max, side_avail,
                    side_x0 + side_widths.iter().sum::<i32>()
                        + 2 * side_gap,
                    side_gap);
                if log != self.empty_log {
                    println!("CONTACTS_EMPTY {}", log);
                    self.empty_log = log;
                }
            }
            if self.store.contacts.is_empty() && self.selected.is_none() && self.focus.is_none() {
                let hint_bottom = markhor_appkit::empty_state_w(
                    &ctx,
                    &mut self.icons,
                    "address-book",
                    "No Contacts",
                    "Add your first contact, or import a .vcf file.",
                    eg0.cx as f64,
                    h as f64 / 2.0 - 44.0,
                    eg0.w as f64,
                    &m,
                    &t,
                );
                // Empty-state CTAs (same wired actions as
                // the sidebar footer).
                // R68 measured (fixed 148 truncated at 17pt).
                let bw = markhor_appkit::button_width(&ctx, "+  New Contact", &m)
                    .max(markhor_appkit::button_width(&ctx, "Import .vcf", &m)).max(148);
                markhor_appkit::button(&ctx, &mut self.hits, eg0.cx - bw - 6, (hint_bottom + m.spacing_md as f64) as i32, bw, "+  New Contact", true, "new", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, eg0.cx + 6, (hint_bottom + m.spacing_md as f64) as i32, bw, "Import .vcf", false, "import", &m, &t);
            } else {
                let heading_text = if self.selected.is_some() {
                    self.store
                        .contacts
                        .iter()
                        .find(|c| Some(&c.id) == self.selected.as_ref())
                        .map(|c| c.display_name(self.store.sort_last))
                        .unwrap_or_else(|| "Contact".into())
                } else {
                    "New Contact".into()
                };
                // Detail header: large circular avatar (photo
                // or initials; for a new contact the initials
                // follow the name fields) beside the heading.
                let avd = m.contacts_avatar_detail_size.clamp(0, ew);
                let header_contact = self
                    .selected
                    .as_ref()
                    .and_then(|id| self.store.contacts.iter().find(|c| &c.id == id))
                    .cloned()
                    .unwrap_or_else(|| Contact {
                        first: self.edit[0].text.clone(),
                        last: self.edit[1].text.clone(),
                        ..Default::default()
                    });
                self.draw_avatar(
                    &ctx,
                    &header_contact,
                    (ex + avd / 2) as f64,
                    (m.spacing_md + avd / 2) as f64,
                    avd,
                    m.title_font_size,
                    false,
                    &m,
                    &t,
                );
                let (hx, heading_max_w) = editor_heading_geom(w, &m);
                debug_assert_eq!(hx, (ex + m.contacts_avatar_detail_size
                    + m.spacing_md).min(w));
                let heading_used = markhor_appkit::heading_box(&ctx, hx, m.spacing_md, heading_max_w, &m, &t, &heading_text);
                let hlog = format!(
                    "x={} max_w={} used={} right={} win_w={}",
                    hx, heading_max_w, heading_used.round() as i32,
                    hx + heading_used.round() as i32, w);
                if hlog != self.heading_log {
                    println!("CONTACTS_HEADING {}", hlog);
                    self.heading_log = hlog;
                }
                if let Some(id) = &self.selected {
                    let gs = self.groups_of(id);
                    let label = if gs.is_empty() {
                        "Groups: none \u{2014} right-click the contact to add it to a group".to_string()
                    } else {
                        format!("Groups: {}", gs.join(", "))
                    };
                    markhor_render::draw_text_box(
                        &ctx,
                        hx as f64,
                        (m.spacing_md + m.title_font_size as i32 + m.spacing_sm) as f64,
                        pane_text_w(ew, avd + m.spacing_md) as f64,
                        &m.font_family,
                        m.small_font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.text_secondary),
                        &label,
                        false,
                    );
                }
                // v0.0.174 editor layout pass: the
                // fourteen rows scroll in px inside the
                // viewport above the pinned footer
                // (editor_geom), clipped; rows outside
                // are skipped, partial rows at the edges
                // clip, and hits register only the
                // visible part of a field. The button
                // row and status line below are pinned,
                // so they can never overlap the form or
                // each other at any height.
                let eg = editor_geom(w, h, self.editor_scroll, &m);
                let editor_off = self.editor_scroll.clamp(0, eg.max_off);
                let elog = format!(
                    "win_h={} fields_top={} view_h={} content_h={} max_off={} offset={} button_y={} button_h={} status_y={} status_h={} thumb_y={} thumb_h={} track_x={}",
                    h, eg.fields_top, eg.view_h, eg.content_h,
                    eg.max_off, editor_off, eg.button_y,
                    m.button_height, eg.status_y, eg.status_h,
                    eg.thumb_y, eg.thumb_h, eg.track_x);
                if elog != self.editor_log {
                    println!("CONTACTS_EDITOR {}", elog);
                    self.editor_log = elog;
                }
                // v0.0.175 measured label column: the
                // fields sat at a fixed ex + 110 with the
                // labels drawn unbounded, so at
                // font_size 17 "First name" touched the
                // field box. The column is now the
                // widest measured label + spacing_md,
                // floored at contacts_label_column_min_
                // width (110, so default geometry is
                // exact) and clamped to keep
                // form_field_min_width of field in a
                // narrow pane, labels ellipsising into
                // label_max. CONTACTS_LABEL_COL logs it.
                let field_labels: Vec<&str> = FIELDS.iter().map(|(_, l)| *l).collect();
                let lc = markhor_appkit::form_label_column(
                    &ctx,
                    &field_labels,
                    ew,
                    m.contacts_label_column_min_width,
                    &m,
                );
                let llog = format!(
                    "widest={} col={} label_max={} field_w={} ew={} font_size_x10={}",
                    lc.widest, lc.col, lc.label_max, lc.field_w, ew,
                    (m.font_size * 10.0).round() as i32);
                if llog != self.label_log {
                    println!("CONTACTS_LABEL_COL {}", llog);
                    self.label_log = llog;
                }
                let (field_offsets, group_headers, _) =
                    editor_layout(&m);
                ctx.save().unwrap();
                ctx.rectangle(
                    sw as f64,
                    eg.fields_top as f64,
                    (w - sw).max(0) as f64,
                    eg.view_h as f64,
                );
                ctx.clip();
                for (hy_off, title) in &group_headers {
                    let hy = eg.fields_top - editor_off + hy_off;
                    if hy + 18 > eg.fields_top
                        && hy < eg.fields_top + eg.view_h
                    {
                        markhor_render::draw_text_box(
                            &ctx, ex as f64, hy as f64,
                            ew as f64, &m.font_family,
                            m.small_font_size,
                            markhor_render::Weight::Semibold,
                            t.colors.c(&t.colors.text_secondary),
                            &title.to_uppercase(), false);
                    }
                }
                for (fi, (_, label)) in FIELDS.iter().enumerate() {
                    let fy = eg.fields_top - editor_off
                        + field_offsets[fi];
                    if fy + m.field_height <= eg.fields_top
                        || fy >= eg.fields_top + eg.view_h
                    {
                        continue;
                    }
                    markhor_render::draw_text_box_vcenter(
                        &ctx,
                        ex as f64,
                        fy as f64,
                        lc.label_max as f64,
                        m.field_height as f64,
                        &m.font_family,
                        m.font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.text_secondary),
                        label,
                        false,
                    );
                    let placeholder = field_placeholder(fi);
                    // Draw into a scratch hit list, then
                    // register only the visible part.
                    let mut scratch = Hits::default();
                    draw_field(
                        &ctx,
                        &mut scratch,
                        ex + lc.col,
                        fy,
                        lc.field_w,
                        &self.edit[fi],
                        self.focus == Some(fi),
                        placeholder,
                        &format!("field:{}", fi),
                        &m,
                        &t,
                    );
                    let hy = fy.max(eg.fields_top);
                    let vh = (fy + m.field_height).min(eg.fields_top + eg.view_h) - hy;
                    if vh >= m.spacing_sm {
                        self.hits.push_kind(
                            ex + lc.col,
                            hy,
                            lc.field_w,
                            vh,
                            &format!("field:{}", fi),
                            markhor_appkit::HitKind::TextField,
                        );
                    }
                    // r100fix1: birthday gets a date-picker
                    // button (typed entry still works).
                    if fi == 12 && vh >= m.spacing_sm {
                        let bw = 92;
                        let bx = ex + lc.col + lc.field_w - bw;
                        let mut scratch2 = Hits::default();
                        markhor_appkit::button(
                            &ctx, &mut scratch2, bx, fy, bw,
                            "Pick date\u{2026}", false,
                            "birthday:pick", &m, &t);
                        self.hits.push(bx, hy, bw, vh,
                                       "birthday:pick");
                    }
                }
                ctx.restore().unwrap();
                // v0.0.174 editor-form scrollbar thumb
                // (shared geometry with the press
                // hit-test), in the right pad gutter.
                if eg.max_off > 0 && self.editor_scrollbar_shown(&m) {
                    markhor_render::fill_rounded(
                        &ctx,
                        eg.track_x as f64,
                        eg.thumb_y as f64,
                        6.0_f64.min(pane_text_w(w, eg.track_x) as f64),
                        eg.thumb_h as f64,
                        m.radius_xs,
                        t.colors.c(&t.colors.text_secondary).with_alpha(0.7),
                    );
                }
                // Measured widths (v0.0.49 pattern): no label
                // ellipsises. Photo controls sit with the
                // other card actions; Remove only when a
                // photo exists. Pinned footer row
                // (v0.0.174): always clear of the form
                // above and the status line below.
                let has_photo = header_contact.photo.is_some();
                let photo_label = if has_photo { "Change Photo" } else { "Add Photo" };
                // v0.0.176 bounded footer row: the
                // measured buttons were placed unbounded,
                // so at 560 wide / font_size 17
                // "Export vCard" ran half off the window
                // edge and Add Photo entirely off it
                // (unreachable). The row now shrinks
                // proportionally inside the editor pane
                // (labels ellipsise in-button); a row
                // that fits keeps its exact measured
                // widths. CONTACTS_FOOTER logs it.
                let mut foot: Vec<(&str, bool, &str)> = vec![("Save", true, "save")];
                if self.selected.is_some() {
                    foot.push(("Delete", false, "delete"));
                    foot.push(("Export vCard", false, "export-one"));
                    foot.push((photo_label, false, "photo:set"));
                    if has_photo {
                        foot.push(("Remove Photo", false, "photo:remove"));
                    }
                }
                let foot_natural: Vec<i32> = foot
                    .iter()
                    .map(|(label, _, _)| markhor_appkit::button_width(&ctx, label, &m))
                    .collect();
                let (foot_gap, foot_widths) =
                    bounded_row_geom(ew, &foot_natural, &m);
                let flog = format!(
                    "buttons={} avail={} natural={} total={} right={} gap={} ew={} font_size_x10={}{}",
                    foot_widths.len(), ew,
                    foot_natural.iter().sum::<i32>(),
                    foot_widths.iter().sum::<i32>(),
                    ex + foot_widths.iter().sum::<i32>()
                        + foot_gap * (foot_widths.len() as i32 - 1).max(0),
                    foot_gap,
                    ew, (m.font_size * 10.0).round() as i32,
                    foot_widths.iter().enumerate()
                        .map(|(i, w)| format!(" w{}={}", i, w))
                        .collect::<String>());
                if flog != self.footer_log {
                    println!("CONTACTS_FOOTER {}", flog);
                    self.footer_log = flog;
                }
                let mut bx = ex;
                for (i, (label, primary, action)) in foot.iter().enumerate() {
                    markhor_appkit::button(
                        &ctx, &mut self.hits, bx, eg.button_y,
                        foot_widths[i], label, *primary, action, &m, &t,
                    );
                    bx += foot_widths[i] + foot_gap;
                }
            }
            // v0.0.174: pinned status line — one
            // spacing_sm above the window foot, one
            // spacing_sm below the button row; the text
            // ellipsises inside the editor width.
            let status_y = editor_geom(w, h, self.editor_scroll, &m).status_y;
            markhor_render::draw_text_box(
                &ctx,
                ex as f64,
                status_y as f64,
                ew as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                &format!(
                    "{} · sorted by {} name · {}",
                    markhor_core::count_noun(self.store.contacts.len(), "contact", "contacts"),
                    if self.store.sort_last {
                        "last"
                    } else {
                        "first"
                    },
                    self.status
                ),
                false,
            );
            if let Some(dlg) = &self.dialog {
                draw_dialog(&ctx, &mut self.hits, w, h, dlg, &m, &t);
            }
            if let Some(picker) = &self.picker {
                picker.paint(&ctx, w, h, &m, &t);
            }
            markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        }
    }
}

impl Contacts {
    fn menubar(&self) -> markhor_appkit::appmenu::Menus {
        let sel_photo = self
            .selected
            .as_ref()
            .and_then(|id| self.store.contacts.iter().find(|c| &c.id == id))
            .map(|c| c.photo.is_some())
            .unwrap_or(false);
        let mut card = vec![
            ("New Contact".into(), "new".into()),
            ("Duplicate Contact".into(), "duplicate".into()),
            ("Look for Duplicates\u{2026}".into(), "merge-duplicates".into()),
            ("-".into(), "".into()),
            (
                if sel_photo { "Change Photo\u{2026}" } else { "Add Photo\u{2026}" }.into(),
                "photo:set".into(),
            ),
        ];
        if sel_photo {
            card.push(("Remove Photo".into(), "photo:remove".into()));
        }
        card.push(("-".into(), "".into()));
        card.push(("Export vCard".into(), "export-one".into()));
        card.push(("Delete Contact".into(), "delete".into()));
        // Only the membership action that would actually do
        // something for the selected contact (both used to be
        // listed always, and silently no-op with no selection).
        if let Some(id) = &self.selected {
            let member_of = self.groups_of(id);
            for g in &self.store.groups {
                if member_of.contains(&g.name) {
                    card.push((
                        format!("Remove from {}", g.name),
                        format!("group-remove:{}", g.name),
                    ));
                } else {
                    card.push((
                        format!("Add to {}", g.name),
                        format!("group-add:{}", g.name),
                    ));
                }
            }
        }
        // Group management discoverable without right-clicking
        // a sidebar row; rename/delete act on the filtered
        // group and say so in the status line if none is.
        let mut group_menu = vec![
            ("New Group".into(), "group:new".into()),
            (
                "Rename Current Group…".into(),
                "group:rename-current".into(),
            ),
            (
                "Delete Current Group…".into(),
                "group:delete-current".into(),
            ),
            ("-".into(), "".into()),
            ("All Contacts".into(), "group:".into()),
        ];
        for g in &self.store.groups {
            group_menu.push((g.name.clone(), format!("group:{}", g.name)));
        }
        vec![
            (
                "File".into(),
                vec![
                    ("New Contact".into(), "new".into()),
                    ("New Group".into(), "group:new".into()),
                    ("-".into(), "".into()),
                    ("Import vCard…".into(), "import".into()),
                    ("Export All vCards".into(), "export-all".into()),
                    ("-".into(), "".into()),
                    ("Save".into(), "save".into()),
                ],
            ),
            (
                "Edit".into(),
                vec![
                    ("Undo".into(), "edit:undo".into()),
                    ("Redo".into(), "edit:redo".into()),
                    ("-".into(), "".into()),
                    ("Cut".into(), "edit:cut".into()),
                    ("Copy".into(), "edit:copy".into()),
                    ("Paste".into(), "edit:paste".into()),
                    ("Select All".into(), "edit:select-all".into()),
                    ("-".into(), "".into()),
                    ("Find".into(), "find".into()),
                ],
            ),
            ("Card".into(), card),
            ("Group".into(), group_menu),
            (
                "View".into(),
                vec![
                    ("Sort by First Name".into(), "sort:first".into()),
                    ("Sort by Last Name".into(), "sort:last".into()),
                    ("-".into(), "".into()),
                    ("All Contacts".into(), "group:".into()),
                ],
            ),
            (
                "Help".into(),
                vec![("About Contacts".into(), "about".into())],
            ),
        ]
    }

    fn publish_menus(&self) {
        // S5-013 real enabled state. Called every loop tick;
        // appkit dedupes unchanged trees.
        let sel = self.selected.is_some();
        let any = !self.store.contacts.is_empty();
        let in_group = self.group_filter.is_some();
        let field = match self.focus {
            Some(99) => Some(&self.query),
            Some(i) => self.edit.get(i),
            None => None,
        };
        let (can_undo, can_redo, has_sel, has_text, has_field) = match field {
            Some(f) => (f.can_undo(), f.can_redo(), f.sel().is_some(),
                        !f.text.is_empty(), true),
            None => (false, false, false, false, false),
        };
        markhor_appkit::appmenu::publish_state(&self.conn, self.win,
            &self.menubar(), &|a| match a {
                "duplicate" | "photo:set" | "photo:remove"
                | "export-one" | "delete" | "save" => sel,
                "export-all" | "merge-duplicates" => any,
                "group:rename-current" | "group:delete-current" => in_group,
                "edit:undo" => can_undo,
                "edit:redo" => can_redo,
                "edit:cut" | "edit:copy" => has_sel,
                "edit:paste" => has_field,
                "edit:select-all" => has_text,
                a if a.starts_with("group-add:") || a.starts_with("group-remove:") => sel,
                _ => true,
            });
    }

    fn dialog_ok(&mut self) {
        let Some(dlg) = self.dialog.take() else {
            return;
        };
        let value = dlg
            .field
            .as_ref()
            .map(|f| f.text.trim().to_string())
            .unwrap_or_default();
        match dlg.kind.as_str() {
            "contact:merge-duplicates" => {
                let n = merge_duplicates(&mut self.store);
                self.resort();
                self.save();
                self.load_editor();
                self.status = format!(
                    "Merged {} duplicate card{}",
                    n,
                    if n == 1 { "" } else { "s" }
                );
                println!("CONTACTS_MERGE_DUPLICATES merged={}", n);
                self.publish_menus();
            }
            "group:new" => match group_create(&mut self.store.groups, &value) {
                Ok(name) => {
                    self.group_filter = Some(name.clone());
                    self.save();
                    // v0.0.171: the new group lands at
                    // the end, possibly past the fold.
                    self.reveal_group(Some(&name));
                    self.status = format!("Group {} created", name);
                    println!("CONTACTS_GROUP_NEW name={}", name);
                    self.publish_menus();
                }
                Err(e) => self.status = e,
            },
            "group:rename" => {
                if let Some(old) = self.menu_group.clone() {
                    match group_rename(&mut self.store.groups, &old, &value) {
                        Ok(new) => {
                            if self.group_filter.as_deref() == Some(old.as_str()) {
                                self.group_filter = Some(new.clone());
                            }
                            self.menu_group = Some(new.clone());
                            self.save();
                            self.status = format!("Group renamed to {}", new);
                            println!("CONTACTS_GROUP_RENAME old={} new={}", old, new);
                            self.publish_menus();
                        }
                        Err(e) => self.status = e,
                    }
                }
            }
            "group:delete" => {
                if let Some(name) = self.menu_group.clone() {
                    match group_delete(&mut self.store.groups, &name) {
                        Ok(_) => {
                            if self.group_filter.as_deref() == Some(name.as_str()) {
                                self.group_filter = None;
                            }
                            self.menu_group = None;
                            self.save();
                            self.status = format!("Group {} deleted (contacts kept)", name);
                            println!("CONTACTS_GROUP_DELETE name={}", name);
                            self.publish_menus();
                        }
                        Err(e) => self.status = e,
                    }
                }
            }
            "contact:photo" => {
                if let Some(id) = self.selected.clone() {
                    let expanded = if let Some(rest) = value.strip_prefix("~/") {
                        markhor_core::home_dir().join(rest)
                    } else {
                        std::path::PathBuf::from(&value)
                    };
                    match std::fs::read(&expanded)
                        .map_err(|e| format!("Cannot read {}: {}", expanded.display(), e))
                        .and_then(validate_photo)
                    {
                        Ok(photo) => {
                            let (kind, bytes) = (photo.kind, photo.bytes.len());
                            if let Some(c) =
                                self.store.contacts.iter_mut().find(|c| c.id == id)
                            {
                                c.photo = Some(photo);
                            }
                            self.save();
                            self.status = format!(
                                "Photo set ({}, {} bytes)",
                                kind.vcard_type(),
                                bytes
                            );
                            println!(
                                "CONTACTS_PHOTO_SET id={} type={} bytes={}",
                                id,
                                kind.vcard_type(),
                                bytes
                            );
                        }
                        Err(e) => {
                            self.status = e.clone();
                            println!("CONTACTS_PHOTO_SET_FAIL {}", e);
                        }
                    }
                }
            }
            "contact:delete" => {
                if let Some(id) = self.selected.take() {
                    if let Some(pos) = self.store.contacts.iter().position(|c| c.id == id) {
                        let gone = self.store.contacts.remove(pos);
                        for g in self.store.groups.iter_mut() {
                            g.members.retain(|m| m != &id);
                        }
                        self.save();
                        self.status = format!("Deleted {}", gone.full_name());
                        println!("CONTACTS_DELETE id={}", id);
                    }
                    self.selected = self.visible().first().map(|c| c.id.clone());
                    self.load_editor();
                }
            }
            _ => {}
        }
        self.draw();
    }

    fn set_membership(&mut self, contact_id: &str, group: &str, member: bool) {
        if let Some(g) = self.store.groups.iter_mut().find(|g| g.name == group) {
            if member {
                if !g.members.contains(&contact_id.to_string()) {
                    g.members.push(contact_id.to_string());
                }
            } else {
                g.members.retain(|m| m != contact_id);
            }
            self.save();
            self.status = if member {
                format!("Added to {}", group)
            } else {
                format!("Removed from {}", group)
            };
            println!(
                "CONTACTS_GROUP_MEMBER group={} contact={} member={}",
                group, contact_id, member
            );
        } else {
            self.status = format!("No such group: {}", group);
        }
    }

    fn prompt_rename_group(&mut self, name: &str) {
        self.menu_group = Some(name.to_string());
        self.dialog = Some(Dialog::prompt(
            "Rename Group",
            "Group name:",
            name,
            "group:rename",
        ));
    }

    fn confirm_delete_group(&mut self, name: &str) {
        self.menu_group = Some(name.to_string());
        self.dialog = Some(Dialog::confirm(
            "Delete Group?",
            &format!("Group \"{}\" will be deleted. Its contacts are kept.", name),
            "group:delete",
            "Delete",
        ));
    }

    fn act(&mut self, action: &str) {
        if self.dialog.is_some() {
            match action {
                "dlg:ok" => self.dialog_ok(),
                "dlg:cancel" => {
                    self.dialog = None;
                    self.draw();
                }
                _ => {}
            }
            return;
        }
        match action {
            "about" => {
                markhor_core::apps::launch(&[
                    "markhor-settings".into(),
                    "--about-app".into(),
                    "markhor-contacts".into(),
                ]);
                return;
            }
            "new" => {
                self.selected = None;
                self.load_editor();
                self.focus = Some(0);
                self.status = "New contact — fill in and Save".into();
                self.editor_scroll = 0;
                println!("CONTACTS_NEW focus=0");
            }
            "group:new" => {
                self.dialog = Some(Dialog::prompt("New Group", "Group name:", "", "group:new"));
            }
            "group:rename-current" => match self.group_filter.clone() {
                Some(name) => self.prompt_rename_group(&name),
                None => {
                    self.status =
                        "Select a group in the sidebar first — All Contacts is not a group".into()
                }
            },
            "group:delete-current" => match self.group_filter.clone() {
                Some(name) => self.confirm_delete_group(&name),
                None => {
                    self.status =
                        "Select a group in the sidebar first — All Contacts is not a group".into()
                }
            },
            "field:search:clear" => {
                self.query.text.clear();
                self.query.cursor = 0;
                self.query.anchor = None;
                self.focus = Some(99);
            }
            "find" | "field:search" => {
                self.focus = Some(99);
                if action == "find" {
                    self.query.select_all();
                }
            }
            "birthday:pick" => {
                let initial = markhor_appkit::parse_iso_date(
                    self.edit[12].text.trim());
                self.picker = Some(markhor_appkit::Picker::date(
                    "Birthday", initial, true));
                println!("CONTACTS_PICKER {}",
                    self.picker.as_ref().unwrap()
                        .log_line(self.w, self.h,
                                  &self.theme.metrics));
            }
            "save" => {
                let values: [String; 14] = std::array::from_fn(
                    |i| self.edit[i].text.trim().to_string());
                if let Some(problem) = validate_editor(&values) {
                    self.status = problem;
                    self.draw();
                    return;
                }
                let v = |i: usize| self.edit[i].text.trim().to_string();
                let mut c = self
                    .selected
                    .as_ref()
                    .and_then(|id| self.store.contacts.iter().find(|c| &c.id == id))
                    .cloned()
                    .unwrap_or_default();
                if c.id.is_empty() {
                    c.id = format!(
                        "c{}",
                        markhor_appkit::now_unix() * 1000 + self.store.contacts.len() as i64
                    );
                }
                c.first = v(0);
                c.last = v(1);
                c.org = v(2);
                // Editor shows four slots each; imported
                // extras beyond them are preserved, not
                // dropped on save (merge_slots).
                c.phones = merge_slots(&c.phones, [v(3), v(4), v(5), v(6)]);
                c.emails = merge_slots(&c.emails, [v(7), v(8), v(9), v(10)]);
                c.address = v(11);
                c.birthday = v(12);
                c.notes = v(13);
                if c.first.is_empty() && c.last.is_empty() && c.org.is_empty() {
                    self.status = "A contact needs a name or company".into();
                    self.draw();
                    return;
                }
                let id = c.id.clone();
                if let Some(pos) = self.store.contacts.iter().position(|x| x.id == id) {
                    self.store.contacts[pos] = c;
                } else {
                    self.store.contacts.push(c);
                    // New contacts join the filtered group.
                    if let Some(g) = self.group_filter.clone() {
                        self.set_membership(&id, &g, true);
                    }
                }
                self.resort();
                self.save();
                self.selected = Some(id);
                self.load_editor();
                self.status = "Saved".into();
                println!(
                    "CONTACTS_SAVE id={}",
                    self.selected.as_deref().unwrap_or("")
                );
            }
            "photo:set" => {
                if self.selected.is_some() {
                    self.dialog = Some(Dialog::prompt(
                        "Contact Photo",
                        "Path to a PNG or JPEG image:",
                        "~/Pictures/",
                        "contact:photo",
                    ));
                } else {
                    self.status = "Save the contact first, then add a photo".into();
                }
            }
            "photo:remove" => {
                if let Some(id) = self.selected.clone() {
                    let removed = match self.store.contacts.iter_mut().find(|c| c.id == id) {
                        Some(c) if c.photo.is_some() => {
                            c.photo = None;
                            true
                        }
                        _ => false,
                    };
                    if removed {
                        self.save();
                        self.status = "Photo removed".into();
                        println!("CONTACTS_PHOTO_REMOVE id={}", id);
                    } else {
                        self.status = "This contact has no photo".into();
                    }
                } else {
                    self.status = "Select a contact first".into();
                }
            }
            "delete" => {
                if let Some(id) = &self.selected {
                    let name = self
                        .store
                        .contacts
                        .iter()
                        .find(|c| &c.id == id)
                        .map(|c| c.full_name())
                        .unwrap_or_default();
                    self.dialog = Some(Dialog::confirm(
                        "Delete Contact?",
                        &format!("\"{}\" will be permanently deleted.", name),
                        "contact:delete",
                        "Delete",
                    ));
                }
            }
            "duplicate" => {
                if let Some(id) = self.selected.clone() {
                    if let Some(mut c) = self.store.contacts.iter().find(|c| c.id == id).cloned() {
                        c.id = format!(
                            "c{}-copy",
                            markhor_appkit::now_unix() * 1000 + self.store.contacts.len() as i64
                        );
                        let new_id = c.id.clone();
                        self.store.contacts.push(c);
                        self.resort();
                        self.save();
                        self.selected = Some(new_id);
                        self.load_editor();
                        self.status = "Contact duplicated".into();
                    }
                }
            }
            "merge-duplicates" => {
                let n = duplicate_pairs(&self.store.contacts).len();
                if n == 0 {
                    self.status = "No duplicates found".into();
                } else {
                    self.dialog = Some(Dialog::confirm(
                        "Merge Duplicates?",
                        &format!(
                            "{} duplicate pair{} found (same name, email or phone).                              Cards will be combined, keeping every phone, email and note.",
                            n,
                            if n == 1 { "" } else { "s" }
                        ),
                        "contact:merge-duplicates",
                        "Merge",
                    ));
                }
            }
            "import" => {
                let path = markhor_core::home_dir().join("Documents/contacts.vcf");
                match std::fs::read_to_string(&path) {
                    Ok(text) => {
                        let imported = from_vcard(&text, &mut self.store.groups);
                        let n = merge_imported_contacts(&mut self.store, imported);
                        self.resort();
                        self.save();
                        self.status =
                            format!("Imported {} from ~/Documents/contacts.vcf", markhor_core::count_noun(n, "contact", "contacts"));
                        println!("CONTACTS_IMPORT added={}", n);
                        self.publish_menus();
                    }
                    Err(_) => {
                        self.status = "No ~/Documents/contacts.vcf to import".into();
                    }
                }
            }
            "export-all" => {
                let dir = markhor_core::home_dir().join("Documents");
                let _ = std::fs::create_dir_all(&dir);
                let path = dir.join("contacts.vcf");
                match markhor_core::write_atomic(&path, &to_vcard(&self.store.contacts, &self.store.groups)) {
                    Ok(_) => {
                        self.status = format!(
                            "Exported {} to ~/Documents/contacts.vcf",
                            markhor_core::count_noun(self.store.contacts.len(), "contact", "contacts")
                        );
                        println!("CONTACTS_EXPORT_ALL count={}", self.store.contacts.len());
                    }
                    Err(e) => self.status = format!("Export failed: {}", e),
                }
            }
            "export-one" => {
                if let Some(id) = self.selected.clone() {
                    if let Some(c) = self.store.contacts.iter().find(|c| c.id == id).cloned() {
                        let dir = markhor_core::home_dir().join("Documents");
                        let _ = std::fs::create_dir_all(&dir);
                        let path = dir.join(format!("{}.vcf", common::slug(&c.full_name())));
                        match markhor_core::write_atomic(&path, &to_vcard(&[c], &self.store.groups)) {
                            Ok(_) => {
                                self.status = format!("Exported vCard to {}", path.display());
                                println!("CONTACTS_EXPORT_ONE path={}", path.display());
                            }
                            Err(e) => self.status = format!("Export failed: {}", e),
                        }
                    }
                } else {
                    self.status = "Select a contact first".into();
                }
            }
            "sort:first" => {
                self.store.sort_last = false;
                self.resort();
                self.save();
                self.status = "Sorted by first name".into();
            }
            "sort:last" => {
                self.store.sort_last = true;
                self.resort();
                self.save();
                self.status = "Sorted by last name".into();
            }
            _ => {
                if let Some(id) = action.strip_prefix("sel:") {
                    self.selected = Some(id.to_string());
                    self.focus = None;
                    self.load_editor();
                } else if let Some(g) = action.strip_prefix("group-add:") {
                    match self.selected.clone() {
                        Some(id) => self.set_membership(&id, g, true),
                        None => self.status = "Select a contact first".into(),
                    }
                } else if let Some(g) = action.strip_prefix("group-remove:") {
                    match self.selected.clone() {
                        Some(id) => self.set_membership(&id, g, false),
                        None => self.status = "Select a contact first".into(),
                    }
                } else if let Some(g) = action.strip_prefix("group:") {
                    self.group_filter = if g.is_empty() {
                        None
                    } else {
                        Some(g.to_string())
                    };
                    // v0.0.171: selecting a group (sidebar
                    // row, Group/View menu) reveals its row.
                    let sel = self.group_filter.clone();
                    self.reveal_group(sel.as_deref());
                    self.scroll = 0;
                    println!("CONTACTS_GROUP_SELECT name={}", g);
                    self.selected = self.visible().first().map(|c| c.id.clone());
                    self.load_editor();
                } else if let Some(fi) = action.strip_prefix("field:") {
                    self.focus = fi.parse().ok();
                    if let Some(fi) = self.focus {
                        if fi < FIELDS.len() {
                            self.reveal_editor_field(fi);
                        }
                    }
                } else if action.starts_with("edit:") {
                    match self.focus {
                        Some(99) => {
                            self.query.edit_action(action, &self.clip, &self.conn);
                        }
                        Some(fi) if fi < FIELDS.len() => {
                            self.edit[fi].edit_action(action, &self.clip, &self.conn);
                        }
                        _ => {}
                    }
                }
            }
        }
        self.draw();
    }

    fn open_contact_menu(&mut self, id: &str, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        self.selected = Some(id.to_string());
        self.load_editor();
        self.menu_id = Some(id.to_string());
        let member_of = self.groups_of(id);
        let add_items: Vec<MenuItem> = self
            .store
            .groups
            .iter()
            .map(|g| {
                MenuItem::checked(
                    &g.name,
                    &format!("ctx:group-toggle:{}", g.name),
                    member_of.contains(&g.name),
                )
            })
            .collect();
        let has_photo = self
            .store
            .contacts
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.photo.is_some())
            .unwrap_or(false);
        let mut items = vec![
            MenuItem::new("Edit", "ctx:edit"),
            MenuItem::new("Duplicate", "ctx:duplicate"),
            MenuItem::new(
                if has_photo { "Change Photo\u{2026}" } else { "Add Photo\u{2026}" },
                "ctx:photo-set",
            ),
        ];
        if has_photo {
            items.push(MenuItem::new("Remove Photo", "ctx:photo-remove"));
        }
        items.push(MenuItem::new("Export vCard", "ctx:export-one"));
        if !add_items.is_empty() {
            items.push(MenuItem::submenu("Groups", add_items));
        }
        items.push(MenuItem::new("New Group", "ctx:group-new"));
        items.push(MenuItem::new("New Contact", "ctx:new"));
        items.push(MenuItem::separator());
        items.push(MenuItem::new("Delete", "ctx:delete"));
        self.menu.open(&self.conn, x, y, items);
        println!("CONTACTS_MENU id={}", id);
    }

    fn open_group_menu(&mut self, name: &str, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        self.menu_group = Some(name.to_string());
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                MenuItem::new("Show Only This Group", "ctx:group-show"),
                MenuItem::new("Rename Group", "ctx:group-rename"),
                MenuItem::separator(),
                MenuItem::new("Delete Group", "ctx:group-delete"),
            ],
        );
        println!("CONTACTS_MENU_GROUP name={}", name);
    }

    fn open_all_contacts_menu(&mut self, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        self.menu_group = None;
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                MenuItem::new("Show All Contacts", "ctx:group-show-all"),
                MenuItem::new("New Group", "ctx:group-new"),
            ],
        );
        println!("CONTACTS_MENU_GROUP name=");
    }

    fn menu_action(&mut self, action: &str) {
        match action {
            "ctx:edit" => {
                self.focus = Some(0);
                self.draw();
            }
            "ctx:new" => self.act("new"),
            "ctx:duplicate" => self.act("duplicate"),
            "ctx:photo-set" => self.act("photo:set"),
            "ctx:photo-remove" => self.act("photo:remove"),
            "ctx:export-one" => self.act("export-one"),
            "ctx:delete" => self.act("delete"),
            "ctx:group-new" => self.act("group:new"),
            "ctx:group-show" => {
                let name = self.menu_group.clone().unwrap_or_default();
                self.act(&format!("group:{}", name));
            }
            "ctx:group-show-all" => self.act("group:"),
            "ctx:group-rename" => {
                let name = self.menu_group.clone().unwrap_or_default();
                self.prompt_rename_group(&name);
                self.draw();
            }
            "ctx:group-delete" => {
                let name = self.menu_group.clone().unwrap_or_default();
                self.confirm_delete_group(&name);
                self.draw();
            }
            _ => {
                if let Some(g) = action.strip_prefix("ctx:group-toggle:") {
                    if let Some(id) = self.menu_id.clone() {
                        let is_member = self.groups_of(&id).contains(&g.to_string());
                        self.set_membership(&id, g, !is_member);
                    }
                    self.draw();
                } else {
                    self.act(action);
                }
            }
        }
    }

    fn key(&mut self, detail: u8, state: u16) {
        if self.picker.is_some() {
            if let Some(key) = decode_key(detail, state) {
                let outcome = self.picker.as_mut()
                    .and_then(|p| p.key(&key));
                match outcome {
                    Some(markhor_appkit::PickerOutcome::Date(y2, mo, d)) => {
                        self.edit[12].set(&format!(
                            "{:04}-{:02}-{:02}", y2, mo, d));
                        self.picker = None;
                    }
                    Some(markhor_appkit::PickerOutcome::Clear) => {
                        self.edit[12].set("");
                        self.picker = None;
                    }
                    Some(markhor_appkit::PickerOutcome::Cancelled) => {
                        self.picker = None;
                    }
                    _ => {}
                }
                self.draw();
            }
            return;
        }
        // v0.0.171: PageUp/PageDown page the groups
        // list by one viewport. They had no meaning in
        // Contacts before (decode_key does not map
        // them); dialog/editor/search own keys first.
        if self.dialog.is_none() && self.focus.is_none()
            && (detail == 112 || detail == 117) {
            let page = self.group_geom_now().page;
            self.group_scroll_by(if detail == 117 { page } else { -page });
            self.draw();
            return;
        }
        // v0.0.174: PageUp/PageDown page the editor form
        // by one viewport while an editor field has focus.
        if self.dialog.is_none()
            && matches!(self.focus, Some(fi) if fi < FIELDS.len())
            && (detail == 112 || detail == 117) {
            let page = self.editor_geom_now().page;
            self.editor_scroll_by(if detail == 117 { page } else { -page });
            self.draw();
            return;
        }
        // v0.0.20 Tab traversal across appkit controls.
        // 2026-12-20 audit S13-136: while an editor/search
        // field has focus the FIELD owns Tab/Enter/Space.
        // The tracker used to intercept Tab first, cycle
        // the sidebar groups and throw the half-typed new
        // contact away; Space could likewise activate a
        // stale focused button mid-word. Own Tab handling
        // is below (next/previous editor field, revealed).
        if self.dialog.is_none() && self.focus.is_none() {
            if let Some(fk) = self.tracker.focus_key(&self.hits, detail, state) {
                match fk {
                    markhor_appkit::FocusKey::Moved(a, kind) => {
                        println!("FOCUS app=contacts action={}", a);
                        if kind == markhor_appkit::HitKind::TextField {
                            self.act(&a);
                        } else {
                            self.focus = None;
                            self.draw();
                        }
                    }
                    markhor_appkit::FocusKey::Activate(a) => {
                        println!("CONTROL_ACTIVATE app=contacts action={}", a);
                        self.act(&a);
                    }
                }
                return;
            }
        }
        let Some(key) = decode_key(detail, state) else {
            return;
        };
        if self.dialog.is_some() {
            match key {
                Key::Enter => self.dialog_ok(),
                Key::Escape => {
                    self.dialog = None;
                    self.draw();
                }
                _ => {
                    if let Some(letter) = shortcut_letter(state, &key) {
                        if let Some(dlg) = &mut self.dialog {
                            if let Some(f) = &mut dlg.field {
                                f.edit_action(&edit_name(letter, state), &self.clip, &self.conn);
                            }
                        }
                    } else if let Some(dlg) = &mut self.dialog {
                        if let Some(f) = &mut dlg.field {
                            f.key(&key, common::shift_held(state));
                        }
                    }
                    self.draw();
                }
            }
            return;
        }
        if let Some(letter) = shortcut_letter(state, &key) {
            match (letter, common::shift_held(state)) {
                ('n', false) => self.act("new"),
                ('n', true) => self.act("group:new"),
                ('r', true) => self.act("group:rename-current"),
                ('f', _) => self.act("find"),
                ('s', _) => self.act("save"),
                ('x', _) | ('c', _) | ('v', _) | ('a', _) | ('z', _) => {
                    self.act(&edit_name(letter, state));
                }
                _ => {}
            }
            return;
        }
        if state & (4 | 64) != 0 && key == Key::Delete {
            // Shift = delete the current group (with confirm);
            // plain = delete the selected contact. Shift used
            // to fall through to contact delete.
            if common::shift_held(state) {
                self.act("group:delete-current");
            } else {
                self.act("delete");
            }
            return;
        }
        match key {
            Key::Enter => {
                if self.focus == Some(99) {
                    if let Some(first) = self.visible().first() {
                        self.selected = Some(first.id.clone());
                        self.load_editor();
                        self.focus = Some(0);
                    }
                    self.draw();
                } else {
                    self.act("save");
                }
            }
            Key::Escape => {
                if self.focus == Some(99) {
                    self.query.set("");
                }
                self.focus = None;
                self.draw();
            }
            Key::Tab => {
                // Field-to-field, wrapping; Shift+Tab goes
                // back. Search (99) enters the form at the
                // first field. The draft is never touched.
                let n = FIELDS.len();
                self.focus = Some(match self.focus {
                    Some(fi) if fi < n && common::shift_held(state) => (fi + n - 1) % n,
                    Some(fi) if fi < n => (fi + 1) % n,
                    _ => 0,
                });
                if let Some(fi) = self.focus {
                    self.reveal_editor_field(fi);
                    println!("CONTACTS_TAB field={}", fi);
                }
                self.draw();
            }
            _ => {
                match self.focus {
                    Some(99) => {
                        self.query.key(&key, common::shift_held(state));
                    }
                    Some(fi) if fi < FIELDS.len() => {
                        self.edit[fi].key(&key, common::shift_held(state));
                    }
                    _ => {}
                }
                self.draw();
            }
        }
    }
}

fn edit_name(letter: char, state: u16) -> String {
    format!(
        "edit:{}",
        match letter {
            'x' => "cut",
            'c' => "copy",
            'v' => "paste",
            'a' => "select-all",
            'z' =>
                if common::shift_held(state) {
                    "redo"
                } else {
                    "undo"
                },
            _ => "copy",
        }
    )
}


/// 2026-12-20 audit S13-145: at 520x380 (and 640x420) with
/// the largest text this window clipped and overlapped its
/// own controls. The minimum is now a size the layout is
/// actually engineered and screenshot-tested for, and it
/// GROWS with the user's text size -- 20 pt text in a
/// window sized for 11 pt cannot be made honest by
/// ellipsising every label. The WM clamps resize/restore
/// to these hints (and a screen smaller than the minimum
/// still wins, wmcore::clamp_size); a live text-size
/// change re-publishes them and grows the window.
fn window_min() -> (i32, i32) {
    let f = markhor_theme::Theme::load().metrics().font_size;
    let t = ((f - 11.0) / 9.0).clamp(0.0, 1.0);
    let mix = |a: i32, b: i32| a + ((b - a) as f64 * t).round() as i32;
    (mix(760, 1100), mix(520, 650))
}

fn window_size() -> markhor_appkit::WindowSize {
    let (mw, mh) = window_min();
    markhor_appkit::WindowSize::new(mw, mh)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 3 && args[1] == "--import" {
        let text = std::fs::read_to_string(&args[2]).unwrap_or_default();
        let mut store = load_store();
        let imported = from_vcard(&text, &mut store.groups);
        let added = merge_imported_contacts(&mut store, imported);
        let sl = store.sort_last;
        store
            .contacts
            .sort_by(|a, b| a.sort_key(sl).cmp(&b.sort_key(sl)));
        save_store(&store);
        println!(
            "CONTACTS_IMPORT_OK added={} total={}",
            added,
            store.contacts.len()
        );
        return;
    }
    if args.len() == 3 && args[1] == "--export" {
        let store = load_store();
        match markhor_core::write_atomic(std::path::Path::new(&args[2]), &to_vcard(&store.contacts, &store.groups)) {
            Ok(_) => println!("CONTACTS_EXPORT_OK count={}", store.contacts.len()),
            Err(e) => println!("CONTACTS_EXPORT_FAIL {}", e),
        }
        return;
    }
    if args.len() == 4 && args[1] == "--export-one" {
        let store = load_store();
        let substr = args[2].to_lowercase();
        match store
            .contacts
            .iter()
            .find(|c| c.full_name().to_lowercase().contains(&substr))
        {
            Some(c) => {
                match markhor_core::write_atomic(std::path::Path::new(&args[3]), &to_vcard(std::slice::from_ref(c), &store.groups)) {
                    Ok(_) => println!("CONTACTS_EXPORT_ONE_OK name={}", c.full_name()),
                    Err(e) => println!("CONTACTS_EXPORT_FAIL {}", e),
                }
            }
            None => println!("CONTACTS_EXPORT_FAIL no matching contact"),
        }
        return;
    }
    if args.len() == 2 && args[1] == "--list" {
        let store = load_store();
        for g in &store.groups {
            println!("GROUP {} members={}", g.name, g.members.len());
        }
        for c in &store.contacts {
            println!(
                "{} | {} | {} | photo={}",
                c.display_name(store.sort_last),
                c.phones.first().cloned().unwrap_or_default(),
                c.emails.first().cloned().unwrap_or_default(),
                if c.photo.is_some() { "yes" } else { "no" }
            );
        }
        println!("CONTACTS_LIST_OK count={}", store.contacts.len());
        return;
    }
    // Photo CLI (v0.0.51): unique substring like the group
    // CLI; every failure exits nonzero with the store (JSON
    // and photo files) untouched — validation happens before
    // any mutation or save.
    if args.len() >= 2 && (args[1] == "--set-photo" || args[1] == "--remove-photo") {
        let verb = if args[1] == "--set-photo" { "SET" } else { "REMOVE" };
        let fail = |reason: &str| -> ! {
            println!("CONTACTS_{}_PHOTO_FAIL {}", verb, reason);
            std::process::exit(1);
        };
        let mut store = load_store();
        if verb == "SET" {
            if args.len() != 4 {
                fail("usage: --set-photo <contact-substr> <image-file>");
            }
            let id = match find_contact(&store.contacts, &args[2]) {
                Ok(c) => c.id.clone(),
                Err(e) => fail(&e),
            };
            let photo = match std::fs::read(&args[3])
                .map_err(|e| format!("cannot read {}: {}", args[3], e))
                .and_then(validate_photo)
            {
                Ok(p) => p,
                Err(e) => fail(&e),
            };
            let (kind, bytes) = (photo.kind, photo.bytes.len());
            let name = {
                let c = store.contacts.iter_mut().find(|c| c.id == id).unwrap();
                c.photo = Some(photo);
                c.full_name()
            };
            save_store(&store);
            println!(
                "CONTACTS_SET_PHOTO_OK name={} type={} bytes={}",
                name,
                kind.vcard_type(),
                bytes
            );
        } else {
            if args.len() != 3 {
                fail("usage: --remove-photo <contact-substr>");
            }
            let id = match find_contact(&store.contacts, &args[2]) {
                Ok(c) => c.id.clone(),
                Err(e) => fail(&e),
            };
            let name = {
                let c = store.contacts.iter_mut().find(|c| c.id == id).unwrap();
                if c.photo.is_none() {
                    fail(&format!("{} has no photo", c.full_name()));
                }
                c.photo = None;
                c.full_name()
            };
            save_store(&store);
            println!("CONTACTS_REMOVE_PHOTO_OK name={}", name);
        }
        return;
    }
    // Group CLI. Unlike the older hooks (which print *_FAIL
    // but exit 0), failures here also exit nonzero; the store
    // is only saved after a fully validated change.
    if args.len() >= 2 && args[1].starts_with("--group-") {
        let fail = |marker: &str, reason: &str| -> ! {
            println!("{} {}", marker, reason);
            std::process::exit(1);
        };
        let mut store = load_store();
        match (args[1].as_str(), args.len()) {
            ("--group-create", 3) => match group_create(&mut store.groups, &args[2]) {
                Ok(name) => {
                    save_store(&store);
                    println!("CONTACTS_GROUP_CREATE_OK name={}", name);
                }
                Err(e) => fail("CONTACTS_GROUP_CREATE_FAIL", &e),
            },
            ("--group-rename", 4) => match group_rename(&mut store.groups, &args[2], &args[3]) {
                Ok(new) => {
                    save_store(&store);
                    println!("CONTACTS_GROUP_RENAME_OK old={} new={}", args[2], new);
                }
                Err(e) => fail("CONTACTS_GROUP_RENAME_FAIL", &e),
            },
            ("--group-delete", 3) => match group_delete(&mut store.groups, &args[2]) {
                Ok(members) => {
                    save_store(&store);
                    println!(
                        "CONTACTS_GROUP_DELETE_OK name={} members={}",
                        args[2], members
                    );
                }
                Err(e) => fail("CONTACTS_GROUP_DELETE_FAIL", &e),
            },
            ("--group-add", 4) | ("--group-remove", 4) => {
                let member = args[1] == "--group-add";
                let verb = if member { "ADD" } else { "REMOVE" };
                match group_set_member(
                    &mut store.groups,
                    &store.contacts,
                    &args[2],
                    &args[3],
                    member,
                ) {
                    Ok((id, name)) => {
                        save_store(&store);
                        println!(
                            "CONTACTS_GROUP_{}_OK group={} contact={} id={}",
                            verb, args[2], name, id
                        );
                    }
                    Err(e) => fail(&format!("CONTACTS_GROUP_{}_FAIL", verb), &e),
                }
            }
            _ => fail(
                "CONTACTS_GROUP_FAIL",
                "usage: --group-create <name> | --group-rename <old> <new> | \
                 --group-delete <name> | --group-add <group> <contact-substr> | \
                 --group-remove <group> <contact-substr>",
            ),
        }
        return;
    }
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-contacts",
        "Contacts",
        "MARKHOR_CONTACTS_GEOMETRY",
        (120, 70, 880, 600),
        window_size(),
    );
    let theme = LiveTheme::new();
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let store = load_store();
    let count = store.contacts.len();
    let mut app = Contacts {
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        scroll: 0,
        sb_drag: None,
        last_scroll: std::time::Instant::now(),
        group_scroll: 0,
        group_sb_drag: None,
        last_group_scroll: std::time::Instant::now(),
        group_log: String::new(),
        heading_log: String::new(),
        editor_scroll: 0,
        editor_sb_drag: None,
        last_editor_scroll: std::time::Instant::now(),
        editor_log: String::new(),
        label_log: String::new(),
        sidebar_footer_log: String::new(),
        footer_log: String::new(),
        empty_log: String::new(),
        store,
        selected: None,
        group_filter: None,
        query: Field::default(),
        edit: Default::default(),
        focus: None,
        status: String::new(),
        menu,
        clip,
        menu_id: None,
        menu_group: None,
        dialog: None,
        picker: None,
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
        avatar_cache: std::collections::HashMap::new(),
    };
    app.selected = app.store.contacts.first().map(|c| c.id.clone());
    app.load_editor();
    app.draw();
    app.publish_menus();
    println!(
        "CONTACTS_READY count={} groups={}",
        count,
        app.store.groups.len()
    );
    markhor_core::log("markhor-contacts", "CONTACTS_READY");
    loop {
        app.publish_menus(); // state-fresh; appkit dedupes
        if app.theme.poll() {
            { let (mw, mh) = window_min();
              markhor_appkit::set_size_hints(&app.conn, app.win, window_size());
              if app.w < mw || app.h < mh { let _ = app.conn.configure_window(app.win, &x11rb::protocol::xproto::ConfigureWindowAux::new().width(app.w.max(mw) as u32).height(app.h.max(mh) as u32)); } }
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        if app.theme.metrics.scrollbar_visibility == "when-scrolling"
            && app.editor_geom_now().max_off > 0
            && app.editor_sb_drag.is_none()
            && app.last_editor_scroll.elapsed().as_millis() >= 1200
            && app.last_editor_scroll.elapsed().as_millis() < 1500
        {
            app.draw(); // Editor bar fades out
        }
        if app.theme.metrics.scrollbar_visibility == "when-scrolling"
            && app.group_geom_now().max_off > 0
            && app.group_sb_drag.is_none()
            && app.last_group_scroll.elapsed().as_millis() >= 1200
            && app.last_group_scroll.elapsed().as_millis() < 1500
        {
            app.draw(); // Groups bar fades out
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else {
            continue;
        };
        app.clip.handle_event(&app.conn, &event);
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.menu_action(&a);
                    let _ = app.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Closed | markhor_appkit::menu::Outcome::Consumed => {
                    app.draw();
                    let _ = app.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Ignored => {}
            }
        }
        let menubar = app.menubar();
        if let Some(action) = markhor_appkit::appmenu::action_for(&app.conn, &menubar, &event) {
            app.act(&action);
            let _ = app.conn.flush();
            continue;
        }
        match event {
            Event::Expose(e) => {
                if e.window == app.win {
                    app.scene.note_expose(e.x as i32, e.y as i32, e.width as i32, e.height as i32);
                    if e.count == 0 {
                        app.draw();
                    }
                }
            }
            Event::ConfigureNotify(e) => {
                if e.window == app.win {
                    // v0.0.59: NW bit-gravity means a shrink sends no
                    // expose; redraw on the size change itself (the
                    // block diff presents only what moved).
                    let resized = app.w != e.width as i32 || app.h != e.height as i32;
                    app.w = e.width as i32;
                    app.h = e.height as i32;
                    if resized {
                        app.draw();
                    }
                }
            }
            Event::MotionNotify(e) => {
                app.tracker.pointer = Some((e.event_x as i32, e.event_y as i32));
                app.tracker
                    .apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                // v0.0.73: scrollbar thumb drag scrolls live
                // 1:1 (grab offset preserved, no jump).
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.group_sb_drag {
                    // v0.0.171 groups thumb drag: 1:1
                    // along the travel, grab preserved.
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off,
                    );
                    if next != app.group_scroll {
                        app.group_scroll = next;
                        app.last_group_scroll = std::time::Instant::now();
                        println!("CONTACTS_GROUPS_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.editor_sb_drag {
                    // v0.0.174 editor thumb drag: 1:1
                    // along the travel, grab preserved.
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off,
                    );
                    if next != app.editor_scroll {
                        app.editor_scroll = next;
                        app.last_editor_scroll = std::time::Instant::now();
                        println!("CONTACTS_EDITOR_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_scroll = std::time::Instant::now();
                    if next != app.scroll {
                        app.scroll = next;
                        println!("CONTACTS_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 {
                    if app.group_sb_drag.take().is_some() {
                        app.last_group_scroll = std::time::Instant::now();
                        println!("CONTACTS_GROUPS_SB_DRAG_END offset={} max={}",
                            app.group_scroll, app.group_geom_now().max_off);
                        app.draw();
                    }
                    if app.editor_sb_drag.take().is_some() {
                        app.last_editor_scroll = std::time::Instant::now();
                        println!("CONTACTS_EDITOR_SB_DRAG_END offset={} max={}",
                            app.editor_scroll, app.editor_geom_now().max_off);
                        app.draw();
                    }
                    if let Some((_, _, _, _, max_off)) = app.sb_drag.take() {
                        app.last_scroll = std::time::Instant::now();
                        println!("CONTACTS_SB_DRAG_END offset={} max={}", app.scroll, max_off);
                        app.draw();
                    }
                }
            }
            Event::ButtonPress(e) => {
                app.tracker.focused = None;
                let (x, y) = (e.event_x as i32, e.event_y as i32);
                if e.detail == 4 || e.detail == 5 {
                    // v0.0.171: wheel over the group rows
                    // scrolls them only (3 row pitches
                    // per notch via scroll_factor, natural
                    // default: button 4 down, 5 up).
                    let gg = app.group_geom_now();
                    let eg = app.editor_geom_now();
                    if app.dialog.is_none()
                        && x >= sidebar_w(app.w, &app.theme.metrics)
                        && y >= eg.fields_top && y < eg.fields_top + eg.view_h
                        && eg.max_off > 0 {
                        // v0.0.174: wheel over the editor
                        // form scrolls it only (3 row
                        // steps per notch via scroll_factor,
                        // natural default).
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * editor_row_step(&app.theme.metrics) as f64
                            * app.theme.metrics.scroll_factor()) as i32;
                        app.editor_scroll_by(delta);
                        app.draw();
                    } else if app.dialog.is_none()
                        && x < sidebar_w(app.w, &app.theme.metrics)
                        && y >= gg.top && y < gg.top + gg.view_h
                        && gg.max_off > 0 {
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * group_pitch(&app.theme.metrics) as f64
                            * app.theme.metrics.scroll_factor()) as i32;
                        app.group_scroll_by(delta);
                        app.draw();
                    } else {
                    let d = markhor_appkit::wheel_delta(e.detail, 3.0, app.theme.metrics.scroll_factor());
                    if x < sidebar_w(app.w, &app.theme.metrics) {
                        // v0.0.73: clamped at both ends (was
                        // clamped only at the top, so wheeling
                        // down ran past the end; the sidebar
                        // boundary was a literal 292).
                        let max_off = (app.visible().len() as i32
                            - list_visible_rows(app.h, app.store.groups.len(), &app.theme.metrics)).max(0);
                        app.scroll = (app.scroll + d).clamp(0, max_off);
                        app.last_scroll = std::time::Instant::now();
                        println!("CONTACTS_SCROLL offset={} max={}", app.scroll, max_off);
                    }
                    app.draw();
                    }
                } else if e.detail == 3 {
                    if let Some(action) = app.hits.at(x, y) {
                        if let Some(id) = action.strip_prefix("sel:") {
                            let id = id.to_string();
                            app.open_contact_menu(&id, e.root_x as i32, e.root_y as i32);
                        } else if let Some(g) = action.strip_prefix("group:") {
                            if g.is_empty() {
                                app.open_all_contacts_menu(e.root_x as i32, e.root_y as i32);
                            } else {
                                let g = g.to_string();
                                app.open_group_menu(&g, e.root_x as i32, e.root_y as i32);
                            }
                        }
                    }
                    app.draw();
                } else if e.detail == 1 && app.picker.is_some() {
                    let m = app.theme.metrics.clone();
                    let outcome = app.picker.as_mut()
                        .and_then(|p| p.press(x, y, app.w, app.h, &m));
                    match outcome {
                        Some(markhor_appkit::PickerOutcome::Date(y2, mo, d)) => {
                            app.edit[12].set(&format!(
                                "{:04}-{:02}-{:02}", y2, mo, d));
                            app.picker = None;
                            app.status = "Birthday set".into();
                            println!("CONTACTS_BIRTHDAY_PICKED {:04}-{:02}-{:02}", y2, mo, d);
                        }
                        Some(markhor_appkit::PickerOutcome::Clear) => {
                            app.edit[12].set("");
                            app.picker = None;
                        }
                        Some(markhor_appkit::PickerOutcome::Cancelled) => {
                            app.picker = None;
                        }
                        _ => {}
                    }
                    app.draw();
                } else if e.detail == 1 && app.group_scrollbar_press(x, y) {
                    // v0.0.171: groups gutter before row hits.
                } else if e.detail == 1 && app.list_scrollbar_press(x, y) {
                    // v0.0.73: scrollbar gutter before row hits.
                } else if e.detail == 1 && app.editor_scrollbar_press(x, y) {
                    // v0.0.174: editor gutter before field hits.
                } else if e.detail == 1 {
                    if let Some(action) = app.hits.at(x, y) {
                        app.act(&action);
                    } else {
                        app.focus = None;
                        app.draw();
                    }
                }
            }
            Event::KeyPress(e) => app.key(e.detail, u16::from(e.state)),
            _ => {}
        }
        let _ = app.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r129_org_only_card_imports() {
        let vcf = "BEGIN:VCARD\r\nVERSION:3.0\r\nORG:Acme Studio\r\nTEL:+1 555 0100\r\nEND:VCARD\r\nBEGIN:VCARD\r\nVERSION:3.0\r\nEMAIL:only@example.com\r\nEND:VCARD\r\nBEGIN:VCARD\r\nVERSION:3.0\r\nEND:VCARD\r\n";
        let mut groups = Vec::new();
        let out = from_vcard(vcf, &mut groups);
        assert_eq!(out.len(), 2, "org-only and email-only cards kept, empty card dropped");
        assert_eq!(out[0].full_name(), "Acme Studio");
        assert_eq!(out[0].phones.len(), 1);
        let mut c = Contact::default();
        c.first = "émile".into();
        assert_eq!(c.initials(), "É", "non-ASCII initials uppercase properly");
    }

    #[test]
    fn vcard_escapes_grouped_props_and_empty_n() {
        // Literal backslash-n must survive a round trip.
        assert_eq!(vunesc(&vesc("a\\nb;c,d")), "a\\nb;c,d");
        assert_eq!(vunesc(&vesc("x\r\nFN:Injected")), "x\nFN:Injected");
        let text = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Alex Demo\r\nN:;;;;\r\nitem1.EMAIL;TYPE=HOME:alex@example.com\r\nitem2.TEL;VALUE=uri:tel:+92-300-0000000\r\nN2:x\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:Sam\r\nN:Demo\\;Jr;Sam;;;\r\nADR:;;1 Main\\; Apt 2;City;;;;\r\nEND:VCARD\r\n";
        let mut groups = Vec::new();
        let back = from_vcard(text, &mut groups);
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].full_name(), "Alex Demo");
        assert_eq!(back[0].emails, ["alex@example.com"]);
        assert_eq!(back[0].phones, ["+92-300-0000000"]);
        assert_eq!(back[1].last, "Demo;Jr");
        assert!(back[1].address.contains("1 Main; Apt 2"), "{}", back[1].address);
    }

    #[test]
    fn vcard_roundtrip_full_fields_and_groups() {
        let c = Contact {
            id: "c1".into(),
            first: "Ada".into(),
            last: "Lovelace".into(),
            phones: vec!["+44 20 111".into(), "+44 20 222".into()],
            emails: vec!["ada@example.com".into()],
            address: "12 Analytical Way, London".into(),
            birthday: "1815-12-10".into(),
            org: "Engines Ltd".into(),
            notes: "First programmer".into(),
            photo: None,
        };
        let groups = vec![Group {
            name: "Family".into(),
            members: vec!["c1".into()],
        }];
        let text = to_vcard(&[c], &groups);
        assert!(text.contains("N:Lovelace;Ada"));
        assert!(text.contains("BDAY:1815-12-10"));
        assert!(text.contains("CATEGORIES:Family"));
        let mut groups2 = Vec::new();
        let back = from_vcard(&text, &mut groups2);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].first, "Ada");
        assert_eq!(back[0].phones.len(), 2);
        assert_eq!(back[0].address, "12 Analytical Way, London");
        assert_eq!(groups2.len(), 1);
        assert_eq!(groups2[0].members, vec![back[0].id.clone()]);
    }

    #[test]
    fn sort_by_last_name() {
        let mk = |f: &str, l: &str| Contact {
            first: f.into(),
            last: l.into(),
            ..Default::default()
        };
        let mut v = vec![mk("Zoe", "Adams"), mk("Amy", "Zimmer")];
        v.sort_by(|a, b| a.sort_key(true).cmp(&b.sort_key(true)));
        assert_eq!(v[0].first, "Zoe");
        v.sort_by(|a, b| a.sort_key(false).cmp(&b.sort_key(false)));
        assert_eq!(v[0].first, "Amy");
        assert_eq!(mk("Ada", "Lovelace").display_name(true), "Lovelace, Ada");
    }

    fn person(id: &str, first: &str, last: &str) -> Contact {
        Contact {
            id: id.into(),
            first: first.into(),
            last: last.into(),
            phones: vec!["111".into()],
            ..Default::default()
        }
    }

    #[test]
    fn group_create_rename_delete_validation() {
        let mut groups = Vec::new();
        assert_eq!(group_create(&mut groups, "  Family ").unwrap(), "Family");
        assert!(group_create(&mut groups, "Family")
            .unwrap_err()
            .contains("already exists"));
        assert!(group_create(&mut groups, "  ").is_err());
        group_create(&mut groups, "Work").unwrap();
        assert!(group_rename(&mut groups, "Nope", "X")
            .unwrap_err()
            .contains("no such group"));
        assert!(group_rename(&mut groups, "Family", "Work")
            .unwrap_err()
            .contains("already exists"));
        assert!(group_rename(&mut groups, "Family", "Family").is_err());
        assert!(group_rename(&mut groups, "Family", " ").is_err());
        // Failed renames changed nothing.
        assert_eq!(groups[0].name, "Family");
        assert_eq!(group_rename(&mut groups, "Family", "Kin").unwrap(), "Kin");
        groups[0].members = vec!["c1".into(), "c2".into()];
        assert_eq!(group_delete(&mut groups, "Kin").unwrap(), 2);
        assert!(group_delete(&mut groups, "Kin").is_err());
        assert_eq!(groups.len(), 1);
    }

    #[test]
    fn group_membership_validation() {
        let contacts = vec![
            person("c1", "Ada", "Lovelace"),
            person("c2", "Ada", "Wong"),
            person("c3", "Grace", "Hopper"),
        ];
        let mut groups = Vec::new();
        group_create(&mut groups, "Family").unwrap();
        // Missing group / contact / ambiguous substring all fail.
        assert!(
            group_set_member(&mut groups, &contacts, "Nope", "grace", true)
                .unwrap_err()
                .contains("no such group")
        );
        assert!(
            group_set_member(&mut groups, &contacts, "Family", "nobody", true)
                .unwrap_err()
                .contains("no matching contact")
        );
        assert!(
            group_set_member(&mut groups, &contacts, "Family", "ada", true)
                .unwrap_err()
                .contains("ambiguous")
        );
        assert!(groups[0].members.is_empty());
        let (id, name) =
            group_set_member(&mut groups, &contacts, "Family", "hopper", true).unwrap();
        assert_eq!((id.as_str(), name.as_str()), ("c3", "Grace Hopper"));
        assert!(
            group_set_member(&mut groups, &contacts, "Family", "Grace", true)
                .unwrap_err()
                .contains("already in")
        );
        assert!(
            group_set_member(&mut groups, &contacts, "Family", "Lovelace", false)
                .unwrap_err()
                .contains("not in")
        );
        group_set_member(&mut groups, &contacts, "Family", "GRACE", false).unwrap();
        assert!(groups[0].members.is_empty());
    }

    #[test]
    fn prune_groups_drops_ghosts_and_merges_duplicates() {
        let contacts = vec![person("c1", "Ada", "Lovelace")];
        let mut groups = vec![
            Group {
                name: "Family".into(),
                members: vec!["c1".into(), "ghost".into(), "c1".into()],
            },
            Group {
                name: "Family".into(),
                members: vec!["also-ghost".into()],
            },
            Group {
                name: String::new(),
                members: vec!["c1".into()],
            },
        ];
        prune_groups(&mut groups, &contacts);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].members, vec!["c1".to_string()]);
    }

    #[test]
    fn import_duplicate_transfers_membership_without_ghost() {
        let mut store = Store {
            contacts: vec![person("c1", "Ada", "Lovelace")],
            groups: Vec::new(),
            sort_last: false,
        };
        let vcf = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Ada Lovelace\r\n\
                   TEL:111\r\nCATEGORIES:Family\r\nEND:VCARD\r\n\
                   BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Grace Hopper\r\n\
                   TEL:222\r\nCATEGORIES:Family\r\nEND:VCARD\r\n";
        let imported = from_vcard(vcf, &mut store.groups);
        assert_eq!(merge_imported_contacts(&mut store, imported), 1);
        assert_eq!(store.contacts.len(), 2);
        // Existing Ada (c1) and new Grace are members; the
        // skipped duplicate's fresh id is nowhere.
        let members = &store.groups[0].members;
        assert_eq!(members.len(), 2);
        assert!(members.contains(&"c1".to_string()));
        assert!(members
            .iter()
            .all(|m| store.contacts.iter().any(|c| &c.id == m)));
    }

    #[test]
    fn group_name_with_comma_roundtrips_categories() {
        let c = person("c1", "Ada", "Lovelace");
        let groups = vec![Group {
            name: "Family, Friends".into(),
            members: vec!["c1".into()],
        }];
        let text = to_vcard(&[c], &groups);
        let mut groups2 = Vec::new();
        let back = from_vcard(&text, &mut groups2);
        assert_eq!(back.len(), 1);
        assert_eq!(groups2.len(), 1);
        assert_eq!(groups2[0].name, "Family, Friends");
    }

    #[test]
    fn editor_values_expose_four_phone_and_email_slots() {
        let labels: Vec<&str> = FIELDS.iter().map(|(_, l)| *l).collect();
        assert_eq!(
            labels,
            [
                "First name", "Last name", "Company", "Phone", "Phone 2", "Phone 3",
                "Phone 4", "Email", "Email 2", "Email 3", "Email 4", "Address",
                "Birthday", "Notes",
            ]
        );
        let c = Contact {
            first: "Ada".into(),
            phones: (1..=6).map(|i| format!("p{}", i)).collect(),
            emails: (1..=5).map(|i| format!("e{}@x", i)).collect(),
            address: "addr".into(),
            birthday: "1815-12-10".into(),
            notes: "note".into(),
            ..Default::default()
        };
        let v = editor_values(&c);
        // Phone 3/4 at 5/6, Email 3/4 at 9/10; the tail
        // fields shifted to 11/12/13; p5/p6/e5 not shown.
        assert_eq!(&v[3..7], ["p1", "p2", "p3", "p4"]);
        assert_eq!(&v[7..11], ["e1@x", "e2@x", "e3@x", "e4@x"]);
        assert_eq!(&v[11..], ["addr", "1815-12-10", "note"]);
        // Sparse contact: missing slots load empty.
        let v = editor_values(&person("c1", "Ada", "Lovelace"));
        assert_eq!(v[3], "111");
        assert!(v[4..11].iter().all(|s| s.is_empty()));
    }

    #[test]
    fn merge_slots_preserves_values_beyond_four() {
        let existing: Vec<String> = (1..=6).map(|i| format!("p{}", i)).collect();
        let edited = ["n1".into(), "p2".into(), "n3".into(), "p4".into()];
        assert_eq!(
            merge_slots(&existing, edited),
            ["n1", "p2", "n3", "p4", "p5", "p6"]
        );
        // Exactly four / fewer stored: nothing extra appended.
        assert_eq!(
            merge_slots(&existing[..4], ["a".into(), "b".into(), "c".into(), "d".into()]),
            ["a", "b", "c", "d"]
        );
        assert_eq!(
            merge_slots(&[], ["a".into(), String::new(), "c".into(), String::new()]),
            ["a", "c"]
        );
    }

    #[test]
    fn merge_slots_clearing_a_slot_compacts_extras_up() {
        let existing: Vec<String> = (1..=5).map(|i| format!("p{}", i)).collect();
        // Slot 1 cleared, slot 3 blank/whitespace: the rest
        // compact and the preserved 5th value moves up, it is
        // not dropped.
        let edited = [String::new(), " p2 ".into(), "  ".into(), "p4".into()];
        assert_eq!(merge_slots(&existing, edited), ["p2", "p4", "p5"]);
        // Clearing every shown slot still keeps the extras.
        let edited = [String::new(), String::new(), String::new(), String::new()];
        assert_eq!(merge_slots(&existing, edited), ["p5"]);
    }
    // ---- v0.0.51 contact photos ----

    const PNG_B64: &str =
        "iVBORw0KGgoAAAANSUhEUgAAABAAAAAMCAIAAADkharWAAAAF0lEQVR4nGM8o+TCQApgIkn1qIYRpAEA2vYBSt2fLfsAAAAASUVORK5CYII=";
    const JPEG_B64: &str = "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDRgyIRwhMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjL/wAARCAAMABADASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwDiKKKK/Qjxj//Z";

    fn png_photo() -> Photo {
        validate_photo(b64_decode(PNG_B64).unwrap()).unwrap()
    }

    #[test]
    fn photo_validation_by_magic_and_decode() {
        assert_eq!(png_photo().kind, PhotoKind::Png);
        // JPEG fixture decodes via ffmpeg (package Recommends;
        // present wherever the proofs run).
        let jpg = validate_photo(b64_decode(JPEG_B64).unwrap()).unwrap();
        assert_eq!(jpg.kind, PhotoKind::Jpeg);
        // Magic decides, not a name: text, GIF, truncated PNG,
        // truncated JPEG and empty are all refused.
        assert!(validate_photo(b"not an image".to_vec()).is_err());
        assert!(validate_photo(b"GIF89a....".to_vec()).is_err());
        let mut trunc = b64_decode(PNG_B64).unwrap();
        trunc.truncate(40);
        assert!(validate_photo(trunc).is_err());
        let mut trunc_j = b64_decode(JPEG_B64).unwrap();
        trunc_j.truncate(200);
        assert!(validate_photo(trunc_j).is_err());
        assert!(validate_photo(Vec::new()).is_err());
        // Oversized is refused before any decode attempt.
        let mut big = b64_decode(PNG_B64).unwrap();
        big.resize(MAX_PHOTO_BYTES + 1, 0);
        assert!(validate_photo(big).unwrap_err().contains("limit"));
    }

    #[test]
    fn base64_roundtrip_and_strictness() {
        for data in [&b""[..], b"a", b"ab", b"abc", b"abcd", &[0u8, 255, 128, 7, 9][..]] {
            assert_eq!(b64_decode(&b64_encode(data)).unwrap(), data);
        }
        assert_eq!(b64_encode(b"Man"), "TWFu");
        assert!(b64_decode("TWFu!").is_err());
        assert!(b64_decode("T").is_err());
        assert!(b64_decode("TW=u").is_err());
        assert!(b64_decode("TWE===").is_err());
        // Whitespace (folding remnants) is tolerated.
        assert_eq!(b64_decode("TW\n Fu").unwrap(), b"Man");
    }

    #[test]
    fn vcard_photo_roundtrip_folded() {
        // A photo big enough to force several folded lines:
        // repeat the PNG bytes (still one valid image? no —
        // use the JPEG, 633 bytes -> ~844 b64 chars).
        let photo = validate_photo(b64_decode(JPEG_B64).unwrap()).unwrap();
        let mut c = person("c1", "Ada", "Lovelace");
        c.photo = Some(photo.clone());
        let text = to_vcard(&[c], &[]);
        assert!(text.contains("PHOTO;ENCODING=b;TYPE=JPEG:"));
        for line in text.split("\r\n") {
            assert!(line.len() <= 75, "unfolded line {} bytes", line.len());
        }
        assert!(text.contains("\r\n "), "expected folded continuation");
        let mut groups = Vec::new();
        let back = from_vcard(&text, &mut groups);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].photo, Some(photo));
    }

    #[test]
    fn vcard_long_note_folded_and_roundtrips() {
        let mut c = person("c1", "Ada", "Lovelace");
        c.notes = "é".repeat(80); // 160 bytes, multibyte fold
        let text = to_vcard(&[c], &[]);
        for line in text.split("\r\n") {
            assert!(line.len() <= 75, "line {} bytes", line.len());
        }
        let mut groups = Vec::new();
        let back = from_vcard(&text, &mut groups);
        assert_eq!(back[0].notes, "é".repeat(80));
    }

    #[test]
    fn vcard_photo_import_variants_and_malformed() {
        // TYPE/ENCODING params in another order + lowercase,
        // folded by hand; data: URI; URI photo ignored;
        // malformed base64 and oversized ignored, contact kept.
        let vcf = format!(
            "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Ada Lovelace\r\n\
             PHOTO;type=png;encoding=BASE64:{}\r\n {}\r\nEND:VCARD\r\n\
             BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Grace Hopper\r\n\
             PHOTO:data:image/png;base64,{}\r\nEND:VCARD\r\n\
             BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Uri Person\r\n\
             PHOTO;VALUE=URI:https://example.com/x.png\r\nEND:VCARD\r\n\
             BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Bad Data\r\n\
             PHOTO;ENCODING=b;TYPE=PNG:not!!base64\r\nEND:VCARD\r\n",
            &PNG_B64[..40],
            &PNG_B64[40..],
            PNG_B64
        );
        let mut groups = Vec::new();
        let back = from_vcard(&vcf, &mut groups);
        assert_eq!(back.len(), 4);
        assert_eq!(back[0].photo, Some(png_photo()));
        assert_eq!(back[1].photo, Some(png_photo()));
        assert_eq!(back[2].photo, None);
        assert_eq!(back[3].photo, None);
        assert_eq!(back[3].full_name(), "Bad Data");
    }

    #[test]
    fn photo_files_replace_remove_duplicate_no_orphans() {
        let dir = std::env::temp_dir().join(format!(
            "markhor-contacts-photo-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut a = person("c1", "Ada", "Lovelace");
        a.photo = Some(png_photo());
        // Duplicate: same bytes, different id -> own file.
        let mut dup = a.clone();
        dup.id = "c1-copy".into();
        let mut contacts = vec![a.clone(), dup];
        let refs = write_photo_files(&dir, &contacts);
        prune_photo_files(&dir, &refs);
        assert_eq!(refs.len(), 2);
        assert_ne!(refs[0], refs[1]);
        for r in &refs {
            assert!(dir.join(r).exists());
            assert_eq!(load_photo_file(&dir, r), Some(png_photo()));
        }
        // Replace Ada's photo: new file, old pruned, the
        // duplicate's file untouched.
        contacts[0].photo =
            Some(validate_photo(b64_decode(JPEG_B64).unwrap()).unwrap());
        let refs2 = write_photo_files(&dir, &contacts);
        prune_photo_files(&dir, &refs2);
        assert!(!dir.join(&refs[0]).exists(), "replaced photo leaked");
        assert!(dir.join(&refs[1]).exists(), "duplicate photo clobbered");
        assert!(dir.join(&refs2[0]).exists());
        // Remove + delete: nothing referenced, dir empties.
        contacts[0].photo = None;
        contacts.remove(1);
        let refs3 = write_photo_files(&dir, &contacts);
        prune_photo_files(&dir, &refs3);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        // Path escape / wrong ext refused on load.
        assert_eq!(load_photo_file(&dir, "../contacts.json"), None);
        assert_eq!(load_photo_file(&dir, "x.gif"), None);
        assert_eq!(load_photo_file(&dir, "missing.png"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_duplicate_adopts_photo_never_overwrites() {
        let mut store = Store {
            contacts: vec![person("c1", "Ada", "Lovelace")],
            groups: Vec::new(),
            sort_last: false,
        };
        let mut imported = person("vcf-1", "Ada", "Lovelace");
        imported.photo = Some(png_photo());
        assert_eq!(merge_imported_contacts(&mut store, vec![imported]), 0);
        assert_eq!(store.contacts[0].photo, Some(png_photo()));
        // Second import with a different photo: existing kept.
        let mut imported2 = person("vcf-2", "Ada", "Lovelace");
        imported2.photo =
            Some(validate_photo(b64_decode(JPEG_B64).unwrap()).unwrap());
        merge_imported_contacts(&mut store, vec![imported2]);
        assert_eq!(store.contacts[0].photo, Some(png_photo()));
    }

    #[test]
    fn list_scrollbar_geometry_and_drag_math() {
        // 980x620 window, sidebar 292, no groups: list top
        // 110, 8 rows visible at 52 px pitch, 28 contacts
        // -> max offset 20 rows, track 110..568, thumb
        // h=130, page = 8 rows.
        assert_eq!(list_top(0, 620, &markhor_theme::Metrics::default()), 110);
        assert_eq!(list_visible_rows(620, 0, &markhor_theme::Metrics::default()), 8);
        assert!(list_scrollbar(292, 620, 0, 8, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(list_scrollbar(292, 620, 0, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = list_scrollbar(292, 620, 0, 28, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (282, 110, 458));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (110, 130, 20, 8));
        // Two groups push the list down 60 px: 7 visible
        // rows, max offset 21.
        let sb2 = list_scrollbar(292, 620, 2, 28, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb2.track_y, sb2.max_off, sb2.page), (170, 21, 7));
        // Grab at thumb centre (grab=65): no jump, half
        // travel (+164) lands at half the offset, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(175, 65, 110, 458, 130, 20), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(339, 65, 110, 458, 130, 20), 10);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 65, 110, 458, 130, 20), 20);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 65, 110, 458, 130, 20), 0);
        let end = list_scrollbar(292, 620, 0, 28, 20, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 110 + 458);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(end.thumb_y + 65, 65, 110, 458, end.thumb_h, 20), 20);
        // Track click pages one viewport of rows, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(540, 110, 458, 0, 20, 8, false), 8);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(120, 110, 458, 10, 20, 8, false), 2);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(339, 110, 458, 0, 20, 8, true), 10);
    }

    #[test]
    fn groups_list_scroll_geometry() {
        let m = markhor_theme::Metrics::default();
        // 14 groups (+ All Contacts = 15 rows) at client
        // h 572: content 450, viewport capped at half the
        // space (226) so search (266) and the contact
        // list (306) keep the other half.
        let g = group_geom(292, 572, 14, 0, &m);
        assert_eq!((g.top, g.view_h, g.content_h, g.max_off), (36, 226, 450, 224));
        assert_eq!((g.rows, g.search_y, g.list_top, g.track_x, g.page), (15, 266, 306, 282, 226));
        assert_eq!(g.thumb_y, 36);
        assert_eq!(g.thumb_h, 113);
        let end = group_geom(292, 572, 14, 224, &m);
        assert_eq!(end.thumb_y + end.thumb_h, 36 + 226);
        // Last row bottom lands exactly at viewport foot.
        assert_eq!(14 * group_pitch(&m) + group_pitch(&m) - 224, 226);
        // Offsets clamp for the thumb.
        assert_eq!(group_geom(292, 572, 14, 9999, &m).thumb_y, end.thumb_y);
        assert_eq!(group_geom(292, 572, 14, -50, &m).thumb_y, 36);
        // 12 groups used to leave zero contact rows
        // (list top 470); now capped, list top 306.
        let twelve = group_geom(292, 572, 12, 0, &m);
        assert_eq!((twelve.view_h, twelve.max_off, twelve.list_top), (226, 164, 306));
        assert!(list_visible_rows(572, 12, &m) > 0);
        // Fits (3 groups): no overflow, no thumb, search
        // and list exactly where they were (110 + 90).
        let fit = group_geom(292, 572, 3, 0, &m);
        assert_eq!((fit.view_h, fit.max_off, fit.thumb_h, fit.list_top), (120, 0, 0, 200));
        assert_eq!(list_top(3, 572, &m), 200);
        // Shared drag/track math reaches both ends and
        // pages one viewport.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 10, 36, 226, g.thumb_h, 224), 224);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 10, 36, 226, g.thumb_h, 224), 0);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(250, 36, 226, 0, 224, 226, false), 224);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(40, 36, 226, 224, 224, 226, false), 0);
    }

    #[test]
    fn groups_reveal_clamp() {
        let m = markhor_theme::Metrics::default();
        // Last group row from the top: revealed at max
        // offset (the create case); All Contacts back to 0.
        assert_eq!(group_reveal(14, 14, 572, 0, &m), 224);
        assert_eq!(group_reveal(0, 14, 572, 224, &m), 0);
        // Minimum scroll for rows just past the fold.
        assert_eq!(group_reveal(8, 14, 572, 0, &m), 44);
        assert_eq!(group_reveal(7, 14, 572, 0, &m), 14);
        // Already visible: offset unchanged.
        assert_eq!(group_reveal(5, 14, 572, 0, &m), 0);
        assert_eq!(group_reveal(5, 14, 572, 40, &m), 40);
        // Creating a 15th group reveals row 15 at the
        // new max offset.
        assert_eq!(group_reveal(15, 15, 572, 224, &m), 254);
        // Fits: always 0.
        assert_eq!(group_reveal(3, 3, 572, 0, &m), 0);
    }

    #[test]
    fn editor_heading_bound_geometry() {
        let m = markhor_theme::Metrics::default();
        // Proof geometry 900 wide: sidebar 292 + pad 28
        // -> editor x 320, avatar 56 + spacing_md 12 ->
        // heading x 388, max width 484, right edge 872
        // = 900 - pad (28). A long name ellipsises
        // inside that instead of leaving the window.
        assert_eq!(editor_heading_geom(900, &m), (356, 516)); // R110 sidebar 260
        assert_eq!(356 + 516, 900 - 28);
        // Default 980 wide: right edge still w - pad.
        let (hx, max_w) = editor_heading_geom(980, &m);
        assert_eq!((hx, max_w, hx + max_w), (356, 596, 980 - 28));
        // Narrow 500 (v0.0.209 reserve): sidebar
        // shrinks to 140 so ew stays 304, heading
        // x 236, max_w 236 (was x 388, max_w 84
        // against the fixed 292 sidebar), edge
        // still w-pad.
        let (hx, max_w) = editor_heading_geom(500, &m);
        assert_eq!((hx, max_w, hx + max_w), (236, 236, 500 - 28));
        // Narrow 480/400: sidebar floor 120,
        // heading max_w 236/156 (was 64/0).
        assert_eq!(editor_heading_geom(480, &m), (216, 236));
        assert_eq!(editor_heading_geom(400, &m), (216, 156));
        // Degenerate 300: max_w still positive but
        // bounded, edge w-pad, never negative.
        assert_eq!(editor_heading_geom(300, &m), (216, 56));
    }

    #[test]
    fn contacts_empty_and_neighbour_geometry() {
        let m = markhor_theme::Metrics::default();
        // Default 980 wide, sidebar 292: editor pane
        // 320..952, cx 636, 600 box exact (centre and
        // width both exact; the old (sw+w)/2 centre
        // already was the pane centre).
        let g = contacts_empty_geom(980, 292, &m);
        assert_eq!((g.ex, g.ew, g.cx, g.w), (320, 632, 636, 600));
        assert_eq!((g.cx - g.w / 2, g.cx + g.w / 2), (336, 936));
        // Narrow 700: pane-bounded 352 box (was
        // 196..796, over the sidebar and the edge).
        let g = contacts_empty_geom(700, 292, &m);
        assert_eq!((g.ex, g.ew, g.cx, g.w), (320, 352, 496, 352));
        assert_eq!((g.cx - g.w / 2, g.cx + g.w / 2), (320, 672));
        // Header exact while New Group fits (natural
        // 100: bx 178, right edge sw-14, label clear);
        // an oversized measured button shrinks inside
        // the sidebar pads instead of leaving it.
        let hg = header_geom(292, 100, &m);
        assert_eq!((hg.bx, hg.bw, hg.bx + hg.bw), (178, 100, 278));
        assert_eq!(hg.label_max, 178 - 14 - m.spacing_sm);
        let hg = header_geom(292, 400, &m);
        assert_eq!((hg.bx, hg.bw, hg.label_max), (14, 264, 0));
        let hg = header_geom(20, 100, &m);
        assert!(hg.bx >= 0 && hg.bx + hg.bw <= 20 && hg.label_max >= 0);
        // Footer rows exact while the pane affords
        // spacing_sm gaps; degenerate panes shrink
        // gaps and widths inside avail.
        let (gap, widths) = bounded_row_geom(268, &[64, 64, 90], &m);
        assert_eq!((gap, widths), (8, vec![64, 64, 90]));
        let (gap, widths) = bounded_row_geom(352, &[70, 80, 130, 110], &m);
        assert_eq!(gap, 8);
        assert!(widths.iter().sum::<i32>() + 3 * gap <= 352);
        let (gap, widths) = bounded_row_geom(10, &[64, 64, 90], &m);
        assert!(widths.iter().sum::<i32>() + 2 * gap <= 10);
        let (gap, widths) = bounded_row_geom(-50, &[64, 64, 90], &m);
        assert_eq!((gap, widths), (0, vec![0, 0, 0]));
        // Invariant sweep: empty box inside the pane,
        // header/footer inside the sidebar/pane.
        for w in (200..=1200).step_by(37) {
            let sw = sidebar_w(w, &m);
            let g = contacts_empty_geom(w, sw, &m);
            assert!(g.w <= g.ew && g.cx - g.w / 2 >= g.ex
                && g.cx + g.w / 2 <= g.ex + g.ew, "w={w}");
            let hg = header_geom(sw, 400, &m);
            assert!(hg.bx >= 0 && hg.bx + hg.bw <= sw.max(14).min(sw + 14)
                && hg.bx + hg.bw <= sw, "w={w}");
            let (gap, widths) =
                bounded_row_geom(pane_text_w(sw, 24), &[64, 64, 90], &m);
            assert!(12.min(sw) + widths.iter().sum::<i32>() + 2 * gap
                <= sw, "w={w}");
            let (gap, widths) =
                bounded_row_geom(g.ew, &[70, 80, 130, 110], &m);
            assert!(g.ex + widths.iter().sum::<i32>() + 3 * gap
                <= g.ex + g.ew, "w={w}");
        }
        assert_eq!(sidebar_w(980, &m), 260); // R110
        assert_eq!(sidebar_w(100, &m), 100);
        assert_eq!(pane_text_w(292, 32), 260);
        assert_eq!(pane_text_w(10, 32), 0);
    }


    #[test]
    fn contacts_narrow_sidebar_reserve() {
        let m = markhor_theme::Metrics::default();
        // v0.0.209 narrow reserve: exact 292 at
        // and above w=652 (ew=304), shrinks 1:1
        // below it keeping ew=304, floor 120
        // reached exactly at narrow 480
        // (ex=148, ew=304; was sw=292, ew=132,
        // label col=0). Wide 980 exact.
        assert_eq!(sidebar_w(620, &m), 260); // R110: exact at w>=620
        assert_eq!(sidebar_w(619, &m), 259);
        assert_eq!(sidebar_w(560, &m), 200);
        assert_eq!(sidebar_w(480, &m), 120);
        let g = contacts_empty_geom(480, sidebar_w(480, &m), &m);
        assert_eq!((g.ex, g.ew), (148, 304));
        let g = contacts_empty_geom(980, sidebar_w(980, &m), &m);
        assert_eq!((g.ex, g.ew), (288, 664)); // R110 sidebar 260
        // Degenerate widths clamp; an explicit
        // sidebar floor above the reserve wins;
        // editor_min 0 restores the fixed 292.
        assert_eq!(sidebar_w(200, &m), 120);
        assert_eq!(sidebar_w(0, &m), 0);
        let mut m2 = m.clone();
        m2.contacts_sidebar_min_width = 400;
        assert_eq!(sidebar_w(480, &m2), 260); // R110
        let mut m3 = m.clone();
        m3.contacts_editor_min_width = 0;
        assert_eq!(sidebar_w(480, &m3), 260); // R110
    }

    #[test]
    fn editor_layout_pinned_footer_geometry() {
        let m = markhor_theme::Metrics::default();
        // Default 980x620: status_h = ceil(10*1.35) = 14,
        // status pinned at 598 (8 above the foot), button
        // row at 564 (8 above the status line), form
        // viewport 76..556 = 480 tall, content 444 fits
        // with no scroll and no thumb.
        let g = editor_geom(980, 620, 0, &m);
        assert_eq!((g.fields_top, g.view_h, g.content_h, g.max_off), (76, 480, 596, 116)); // r100fix1 grouped+spaced
        assert_eq!((g.button_y, g.status_y, g.status_h, g.thumb_h), (564, 598, 14, 386));
        assert_eq!(g.track_x, 980 - 18);
        // The reported overlap height, h 572: previously
        // buttons 532..558 under status text at 548; now
        // buttons 516..542, status 550..564, and the form
        // scrolls the 12 px that no longer fit.
        let g = editor_geom(900, 572, 0, &m);
        assert_eq!((g.view_h, g.max_off, g.button_y, g.status_y), (432, 164, 516, 550));
        assert!(g.button_y + m.button_height + m.spacing_sm <= g.status_y);
        assert_eq!(g.status_y + g.status_h + m.spacing_sm, 572);
        assert_eq!(g.thumb_y, 76);
        let end = editor_geom(900, 572, 164, &m);
        assert_eq!(end.thumb_y + end.thumb_h, 76 + 432);
        // Last field bottom lands exactly at the
        // viewport foot at max offset.
        assert_eq!(g.content_h - g.max_off, g.view_h);
        // Smaller still: h 480 scrolls 104, h 400 184;
        // the footer never moves relative to the foot.
        assert_eq!(editor_geom(900, 480, 0, &m).max_off, 256);
        assert_eq!(editor_geom(900, 400, 0, &m).max_off, 336);
        // font_size 17 (small 15): status_h grows to 21,
        // footer grows with it, form scrolls 19 at 572.
        let mut big = m.clone();
        big.font_size = 17.0;
        big.small_font_size = 15.0;
        let g = editor_geom(900, 572, 0, &big);
        assert_eq!((g.status_h, g.status_y, g.button_y, g.view_h, g.max_off), (21, 543, 509, 425, 171));
        // No-overlap invariant at every height: form
        // viewport, button row and status line stack
        // with spacing_sm gaps and the status line ends
        // spacing_sm above the foot.
        for h in (320..=900).step_by(7) {
            for mm in [&m, &big] {
                let g = editor_geom(900, h, 0, mm);
                assert_eq!(g.status_y + g.status_h + mm.spacing_sm, h);
                assert_eq!(g.button_y + mm.button_height + mm.spacing_sm, g.status_y);
                assert_eq!(g.fields_top + g.view_h + mm.spacing_sm, g.button_y);
                assert_eq!(g.max_off, (g.content_h - g.view_h).max(0));
            }
        }
        // Shared drag/track math reaches both ends and
        // pages one viewport (h 480: view 340, max 104).
        let g = editor_geom(900, 480, 0, &m);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 10, g.fields_top, g.view_h, g.thumb_h, g.max_off), 256);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 10, g.fields_top, g.view_h, g.thumb_h, g.max_off), 0);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(400, g.fields_top, g.view_h, 0, g.max_off, g.page, false), 256);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(80, g.fields_top, g.view_h, 256, g.max_off, g.page, false), 0);
    }

    #[test]
    fn editor_typed_validation() {
        let mut v: [String; 14] = Default::default();
        assert_eq!(validate_editor(&v), None);
        v[3] = "+92 300 1234567".into();
        v[7] = "alex@example.com".into();
        v[12] = "1990-05-17".into();
        assert_eq!(validate_editor(&v), None);
        v[7] = "not-an-email".into();
        assert!(validate_editor(&v).unwrap().contains("Email"));
        v[7] = String::new();
        v[12] = "17/05/1990".into();
        assert!(validate_editor(&v).unwrap().contains("Birthday"));
        v[12] = String::new();
        v[4] = "call me".into();
        assert!(validate_editor(&v).unwrap().contains("Phone 2"));
        // Grouped layout: headers in order, fields spaced.
        let m = markhor_theme::Metrics::default();
        let (offsets, headers, content_h) = editor_layout(&m);
        assert_eq!(headers.iter().map(|h| h.1).collect::<Vec<_>>(),
                   vec!["Name", "Phone", "Email", "Details"]);
        assert!(offsets[1] - offsets[0] >= m.field_height + 8);
        assert_eq!(content_h, 596, "offsets={offsets:?} headers={headers:?} fh={} xs={} sm={} md={}", m.field_height, m.spacing_xs, m.spacing_sm, m.spacing_md);
    }

    #[test]
    fn editor_reveal_clamp() {
        let m = markhor_theme::Metrics::default();
        // h 480 (view 340, max 104): last field reveals
        // at max offset, first field back to 0.
        assert_eq!(editor_reveal(13, 480, 0, &m), 256);
        assert_eq!(editor_reveal(0, 480, 256, &m), 0);
        // Minimum scroll for a field just past the fold
        // (field 10: 320..348 in a 340 viewport).
        assert_eq!(editor_reveal(10, 480, 0, &m), 122);
        // Already visible: offset unchanged.
        assert_eq!(editor_reveal(5, 480, 0, &m), 0);
        assert_eq!(editor_reveal(5, 480, 40, &m), 40);
        // Default height scrolls the grouped form.
        assert_eq!(editor_reveal(13, 620, 0, &m), 116);
    }

    #[test]
    fn merge_duplicates_unions_fields() {
        let mk = |id: &str, first: &str, last: &str| Contact {
            id: id.into(),
            first: first.into(),
            last: last.into(),
            ..Default::default()
        };
        let mut a = mk("a", "Alex", "Demo");
        a.phones = vec!["+92 300 1234567".into()];
        a.notes = "first".into();
        let mut b = mk("b", "alex", "demo");
        b.emails = vec!["alex@example.com".into()];
        b.org = "NXTSDEV".into();
        b.notes = "second".into();
        // Same phone (digits) under a different name also merges.
        let mut c = mk("c", "A.", "D.");
        c.phones = vec!["923001234567".into()];
        let d = mk("d", "Sam", "Other");
        let mut store = Store {
            contacts: vec![a, b, c, d],
            groups: vec![Group { name: "Team".into(), members: vec!["b".into()] }],
            sort_last: false,
        };
        assert_eq!(merge_duplicates(&mut store), 2);
        assert_eq!(store.contacts.len(), 2);
        let keep = &store.contacts[0];
        assert_eq!(keep.id, "a");
        assert_eq!(keep.emails, vec!["alex@example.com".to_string()]);
        assert_eq!(keep.org, "NXTSDEV");
        assert!(keep.notes.contains("first") && keep.notes.contains("second"));
        // Group membership remapped to the kept card.
        assert_eq!(store.groups[0].members, vec!["a".to_string()]);
        // Idempotent: nothing left to merge.
        assert_eq!(merge_duplicates(&mut store), 0);
    }
}
