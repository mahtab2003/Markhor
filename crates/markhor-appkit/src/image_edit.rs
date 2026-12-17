// SPDX-License-Identifier: GPL-3.0-or-later
//! In-place image editing shared by Preview and Photos (v0.0.24):
//! rotate / centre-crop to an aspect ratio / brightness+contrast /
//! grayscale, applied to the file itself via ImageMagick `convert`
//! (the project's existing pattern — no image codec is linked in).
//!
//! The original format is preserved: `convert` writes to a temp
//! file in the same directory carrying the SAME extension as the
//! original (so a `.jpg` stays JPEG bytes, never PNG bytes under a
//! `.jpg` name), and the temp file is renamed over the original
//! only on success. On any failure the temp file is removed and
//! the original is left untouched.
//!
//! Animated GIFs: `convert` applies the operations to every frame
//! and writes an animated GIF back; frames are not coalesced, so a
//! heavily optimised GIF (partial frames) may not composite
//! identically after an edit.

use std::path::{Path, PathBuf};

/// One in-place edit. The default (all-zero / `None` / `false`)
/// edit is a no-op and [`apply_image_edit`] rejects it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImageEdit {
    /// Clockwise rotation in degrees; normalised mod 360 and must
    /// be a multiple of 90.
    pub rotate_deg: i32,
    /// Centre-crop to this aspect ratio `(width, height)`, e.g.
    /// `(16, 9)`. Applied after rotation.
    pub crop_aspect: Option<(u32, u32)>,
    /// Brightness shift, clamped to -100..=100.
    pub brightness: i32,
    /// Contrast shift, clamped to -100..=100.
    pub contrast: i32,
    /// Convert to grayscale.
    pub grayscale: bool,
}

const SUPPORTED_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];

/// Normalise a rotation to 0/90/180/270; anything that is not a
/// multiple of 90 degrees is rejected (a free-angle rotate would
/// need a background fill decision this API does not make).
fn normalize_rotate(degrees: i32) -> Result<i32, String> {
    if degrees % 90 != 0 {
        return Err(format!("rotation must be a multiple of 90 degrees (got {})", degrees));
    }
    Ok(degrees.rem_euclid(360))
}

/// Lower-cased extension of `path`, when it has one.
fn extension_lower(path: &Path) -> Option<String> {
    path.extension().map(|e| e.to_string_lossy().to_lowercase())
}

/// Validate the edit itself (before touching the filesystem) and
/// return the normalised rotation. A no-op edit is an error, so
/// callers cannot silently "save" an unchanged file.
fn validate_edit(edit: &ImageEdit) -> Result<i32, String> {
    let rotate = normalize_rotate(edit.rotate_deg)?;
    if let Some((aw, ah)) = edit.crop_aspect {
        if aw == 0 || ah == 0 {
            return Err(format!("invalid crop aspect {}:{}", aw, ah));
        }
    }
    let brightness = edit.brightness.clamp(-100, 100);
    let contrast = edit.contrast.clamp(-100, 100);
    if rotate == 0 && edit.crop_aspect.is_none() && brightness == 0 && contrast == 0 && !edit.grayscale {
        return Err("nothing to apply".to_string());
    }
    Ok(rotate)
}

/// Dimensions after applying the (normalised) rotation: a quarter
/// turn swaps width and height.
fn post_rotation_dims(dims: (u32, u32), normalized_rotate: i32) -> (u32, u32) {
    if normalized_rotate == 90 || normalized_rotate == 270 {
        (dims.1, dims.0)
    } else {
        dims
    }
}

/// Largest centred crop of `w`x`h` with aspect `aw:ah`.
fn centre_crop_dims(w: u32, h: u32, aw: u32, ah: u32) -> (u32, u32) {
    // Compare w/h with aw/ah without floats: w*ah vs h*aw.
    let (cw, ch) = if (w as u64) * (ah as u64) > (h as u64) * (aw as u64) {
        // Image is wider than the target aspect: height is kept.
        (((h as u64) * (aw as u64) / (ah as u64)) as u32, h)
    } else {
        (w, ((w as u64) * (ah as u64) / (aw as u64)) as u32)
    };
    (cw.clamp(1, w.max(1)), ch.clamp(1, h.max(1)))
}

/// Build the `convert` operation arguments (everything between the
/// input and output paths). Pure: `dims` is the image size AFTER
/// rotation, needed only when a crop is requested.
fn build_args(edit: &ImageEdit, ext: &str, dims: Option<(u32, u32)>) -> Result<Vec<String>, String> {
    let rotate = validate_edit(edit)?;
    let mut args: Vec<String> = Vec::new();
    if rotate != 0 {
        args.push("-rotate".to_string());
        args.push(rotate.to_string());
    }
    if let Some((aw, ah)) = edit.crop_aspect {
        let (w, h) = dims.ok_or_else(|| "could not read image dimensions for crop".to_string())?;
        let (cw, ch) = centre_crop_dims(w, h, aw, ah);
        args.push("-gravity".to_string());
        args.push("center".to_string());
        args.push("-crop".to_string());
        args.push(format!("{}x{}+0+0", cw, ch));
        args.push("+repage".to_string());
    }
    let brightness = edit.brightness.clamp(-100, 100);
    let contrast = edit.contrast.clamp(-100, 100);
    if brightness != 0 || contrast != 0 {
        args.push("-brightness-contrast".to_string());
        args.push(format!("{}x{}", brightness, contrast));
    }
    if edit.grayscale {
        args.push("-colorspace".to_string());
        args.push("Gray".to_string());
    }
    if ext == "jpg" || ext == "jpeg" {
        args.push("-quality".to_string());
        args.push("92".to_string());
    }
    Ok(args)
}

/// Temp output path next to `path`, carrying the original
/// extension verbatim (case included) so `convert` writes the
/// same format the original name promises.
fn temp_path_for(path: &Path, unique: &str) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "image".to_string());
    let ext = path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
    let name = if ext.is_empty() {
        format!(".{}.nxedit-{}", stem, unique)
    } else {
        format!(".{}.nxedit-{}.{}", stem, unique, ext)
    };
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(name),
        _ => PathBuf::from(name),
    }
}

/// A temp path that does not currently exist.
fn fresh_temp_path(path: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    for _ in 0..100 {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let candidate = temp_path_for(path, &format!("{}-{}-{}", std::process::id(), nanos, n));
        if !candidate.exists() {
            return candidate;
        }
    }
    temp_path_for(path, &format!("{}", std::process::id()))
}

/// Pixel dimensions via ImageMagick `identify` (first frame only
/// for multi-frame files).
fn identify_dimensions(path: &Path) -> Option<(u32, u32)> {
    let out = std::process::Command::new("identify")
        .args(["-format", "%w %h\n"])
        .arg(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut parts = text.split_whitespace();
    let w: u32 = parts.next()?.parse().ok()?;
    let h: u32 = parts.next()?.parse().ok()?;
    if w == 0 || h == 0 {
        None
    } else {
        Some((w, h))
    }
}

/// Apply `edit` to the image at `path`, in place, preserving its
/// format (see module docs). Supported extensions (case-
/// insensitive): png, jpg, jpeg, webp, bmp, gif. A no-op edit is
/// `Err("nothing to apply")`.
pub fn apply_image_edit(path: &Path, edit: &ImageEdit) -> Result<(), String> {
    let rotate = validate_edit(edit)?;
    let ext = extension_lower(path).unwrap_or_default();
    if !SUPPORTED_EXTS.contains(&ext.as_str()) {
        return Err(format!(
            "unsupported image format{} (supported: {})",
            if ext.is_empty() { String::new() } else { format!(" .{}", ext) },
            SUPPORTED_EXTS.join(", ")
        ));
    }
    let dims = if edit.crop_aspect.is_some() {
        let raw = identify_dimensions(path)
            .ok_or_else(|| "could not read image dimensions for crop (ImageMagick identify needed)".to_string())?;
        Some(post_rotation_dims(raw, rotate))
    } else {
        None
    };
    let args = build_args(edit, &ext, dims)?;
    let tmp = fresh_temp_path(path);
    let output = std::process::Command::new("convert").arg(path).args(&args).arg(&tmp).output();
    let output = match output {
        Ok(o) => o,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("could not run ImageMagick convert: {}", e));
        }
    };
    if !output.status.success() {
        let _ = std::fs::remove_file(&tmp);
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("ImageMagick convert failed ({})", output.status)
        } else {
            format!("ImageMagick convert failed: {}", stderr.chars().take(300).collect::<String>())
        });
    }
    if std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0) == 0 {
        let _ = std::fs::remove_file(&tmp);
        return Err("ImageMagick convert produced no output".to_string());
    }
    // Keep the original's permissions across the rename (the temp
    // file otherwise lands with default umask permissions).
    if let Ok(meta) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("could not replace {}: {}", path.display(), e));
    }
    Ok(())
}

/// Rotate the image at `path` in place by `degrees` clockwise
/// (multiple of 90, normalised mod 360), preserving its format.
/// For an animated GIF every frame is rotated.
pub fn rotate_image_file(path: &Path, degrees: i32) -> Result<(), String> {
    apply_image_edit(path, &ImageEdit { rotate_deg: degrees, ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotate_normalises_and_rejects_non_quarter_turns() {
        assert_eq!(normalize_rotate(0), Ok(0));
        assert_eq!(normalize_rotate(90), Ok(90));
        assert_eq!(normalize_rotate(-90), Ok(270));
        assert_eq!(normalize_rotate(450), Ok(90));
        assert_eq!(normalize_rotate(-360), Ok(0));
        assert!(normalize_rotate(45).is_err());
        assert!(normalize_rotate(1).is_err());
    }

    #[test]
    fn noop_edit_is_rejected() {
        assert_eq!(validate_edit(&ImageEdit::default()), Err("nothing to apply".to_string()));
        // A full turn is still a no-op.
        let full = ImageEdit { rotate_deg: 360, ..Default::default() };
        assert_eq!(validate_edit(&full), Err("nothing to apply".to_string()));
        assert!(validate_edit(&ImageEdit { grayscale: true, ..Default::default() }).is_ok());
        assert!(validate_edit(&ImageEdit { crop_aspect: Some((0, 9)), ..Default::default() }).is_err());
    }

    #[test]
    fn centre_crop_geometry() {
        // Landscape into 16:9 keeps width, trims height.
        assert_eq!(centre_crop_dims(1600, 1200, 16, 9), (1600, 900));
        // Portrait into 16:9 keeps height? No: width is the limit.
        assert_eq!(centre_crop_dims(900, 1600, 16, 9), (900, 506));
        // Wide into square keeps height.
        assert_eq!(centre_crop_dims(1600, 900, 1, 1), (900, 900));
        // Already the target aspect: unchanged.
        assert_eq!(centre_crop_dims(1920, 1080, 16, 9), (1920, 1080));
        // Never zero, never larger than the source.
        assert_eq!(centre_crop_dims(3, 1000, 16, 9), (3, 1));
    }

    #[test]
    fn post_rotation_dims_swap_on_quarter_turns() {
        assert_eq!(post_rotation_dims((1600, 900), 0), (1600, 900));
        assert_eq!(post_rotation_dims((1600, 900), 90), (900, 1600));
        assert_eq!(post_rotation_dims((1600, 900), 180), (1600, 900));
        assert_eq!(post_rotation_dims((1600, 900), 270), (900, 1600));
    }

    #[test]
    fn build_args_full_edit_in_order() {
        let edit = ImageEdit {
            rotate_deg: -90,
            crop_aspect: Some((1, 1)),
            brightness: 10,
            contrast: -5,
            grayscale: true,
        };
        // dims are post-rotation (900x1600 after the quarter turn).
        let args = build_args(&edit, "jpg", Some((900, 1600))).unwrap();
        assert_eq!(
            args,
            vec![
                "-rotate", "270",
                "-gravity", "center", "-crop", "900x900+0+0", "+repage",
                "-brightness-contrast", "10x-5",
                "-colorspace", "Gray",
                "-quality", "92",
            ]
        );
    }

    #[test]
    fn build_args_clamps_and_jpeg_quality_only_for_jpeg() {
        let edit = ImageEdit { brightness: 500, contrast: -500, ..Default::default() };
        assert_eq!(
            build_args(&edit, "png", None).unwrap(),
            vec!["-brightness-contrast", "100x-100"]
        );
        let rot = ImageEdit { rotate_deg: 90, ..Default::default() };
        assert_eq!(build_args(&rot, "jpeg", None).unwrap(), vec!["-rotate", "90", "-quality", "92"]);
        assert_eq!(build_args(&rot, "webp", None).unwrap(), vec!["-rotate", "90"]);
        // Crop without dimensions is an honest error, not a guess.
        let crop = ImageEdit { crop_aspect: Some((4, 3)), ..Default::default() };
        assert!(build_args(&crop, "png", None).is_err());
    }

    #[test]
    fn temp_path_keeps_dir_and_extension() {
        let p = Path::new("/home/u/Pictures/Photo.JPG");
        assert_eq!(temp_path_for(p, "42"), PathBuf::from("/home/u/Pictures/.Photo.nxedit-42.JPG"));
        let bare = Path::new("scan.png");
        assert_eq!(temp_path_for(bare, "42"), PathBuf::from(".scan.nxedit-42.png"));
    }

    #[test]
    fn unsupported_extension_is_rejected_without_convert() {
        let rot = ImageEdit { rotate_deg: 90, ..Default::default() };
        let err = apply_image_edit(Path::new("/tmp/does-not-matter.tiff"), &rot).unwrap_err();
        assert!(err.contains("unsupported image format .tiff"), "{}", err);
        let err = apply_image_edit(Path::new("/tmp/no-extension"), &rot).unwrap_err();
        assert!(err.contains("unsupported image format"), "{}", err);
    }
}
