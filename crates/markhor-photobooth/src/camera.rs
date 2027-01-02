// SPDX-License-Identifier: GPL-3.0-or-later
//! Photo Booth camera core: V4L2 capture through ffmpeg
//! (raw RGB24 frames on a pipe), pixel effects (mono, sepia,
//! invert, Sobel edges), a clearly-labelled generated test
//! pattern for the no-camera demo mode, and PNG writing /
//! photo-strip composition. Effects and the test pattern are
//! pure and unit-tested; process handling lives here too so
//! main.rs stays UI.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender};

pub const FRAME_W: usize = 640;
pub const FRAME_H: usize = 480;

#[derive(Clone)]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>, // packed RGB24, w*h*3
}

impl Frame {
    pub fn new(w: usize, h: usize) -> Frame {
        Frame {
            w,
            h,
            rgb: vec![0; w * h * 3],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Effect {
    None,
    Mono,
    Sepia,
    Invert,
    Edges,
}

impl Effect {
    pub fn name(self) -> &'static str {
        match self {
            Effect::None => "Normal",
            Effect::Mono => "Mono",
            Effect::Sepia => "Sepia",
            Effect::Invert => "Invert",
            Effect::Edges => "Edges",
        }
    }
    pub const ALL: [Effect; 5] = [
        Effect::None,
        Effect::Mono,
        Effect::Sepia,
        Effect::Invert,
        Effect::Edges,
    ];
}

fn luma(r: u8, g: u8, b: u8) -> f64 {
    0.299 * r as f64 + 0.587 * g as f64 + 0.114 * b as f64
}

fn clamp8(v: f64) -> u8 {
    v.clamp(0.0, 255.0).round() as u8
}

/// Apply an effect, returning a new frame. Edges runs a
/// Sobel operator on luma and draws white edges on black.
pub fn apply_effect(frame: &Frame, effect: Effect) -> Frame {
    if effect == Effect::None {
        return frame.clone();
    }
    let mut out = Frame::new(frame.w, frame.h);
    if effect == Effect::Edges {
        let gray: Vec<f64> = frame
            .rgb
            .chunks_exact(3)
            .map(|p| luma(p[0], p[1], p[2]))
            .collect();
        let at = |x: i32, y: i32| -> f64 {
            let x = x.clamp(0, frame.w as i32 - 1) as usize;
            let y = y.clamp(0, frame.h as i32 - 1) as usize;
            gray[y * frame.w + x]
        };
        for y in 0..frame.h as i32 {
            for x in 0..frame.w as i32 {
                let gx = -at(x - 1, y - 1) - 2.0 * at(x - 1, y) - at(x - 1, y + 1)
                    + at(x + 1, y - 1)
                    + 2.0 * at(x + 1, y)
                    + at(x + 1, y + 1);
                let gy = -at(x - 1, y - 1) - 2.0 * at(x, y - 1) - at(x + 1, y - 1)
                    + at(x - 1, y + 1)
                    + 2.0 * at(x, y + 1)
                    + at(x + 1, y + 1);
                let mag = clamp8((gx * gx + gy * gy).sqrt());
                let i = (y as usize * frame.w + x as usize) * 3;
                out.rgb[i] = mag;
                out.rgb[i + 1] = mag;
                out.rgb[i + 2] = mag;
            }
        }
        return out;
    }
    for (dst, src) in out.rgb.chunks_exact_mut(3).zip(frame.rgb.chunks_exact(3)) {
        let (r, g, b) = (src[0] as f64, src[1] as f64, src[2] as f64);
        let (nr, ng, nb) = match effect {
            Effect::Mono => {
                let y = luma(src[0], src[1], src[2]);
                (y, y, y)
            }
            Effect::Sepia => (
                0.393 * r + 0.769 * g + 0.189 * b,
                0.349 * r + 0.686 * g + 0.168 * b,
                0.272 * r + 0.534 * g + 0.131 * b,
            ),
            Effect::Invert => (255.0 - r, 255.0 - g, 255.0 - b),
            _ => (r, g, b),
        };
        dst[0] = clamp8(nr);
        dst[1] = clamp8(ng);
        dst[2] = clamp8(nb);
    }
    out
}

/// Generated demo frame: colour bars, a moving disc and a
/// grid — unmistakably a test pattern, never a fake camera
/// image. `tick` animates it so preview liveness is visible.
pub fn test_pattern(w: usize, h: usize, tick: u64) -> Frame {
    let mut frame = Frame::new(w, h);
    let bars: [(u8, u8, u8); 7] = [
        (192, 192, 192),
        (192, 192, 0),
        (0, 192, 192),
        (0, 192, 0),
        (192, 0, 192),
        (192, 0, 0),
        (0, 0, 192),
    ];
    let cx = (tick as f64 * 3.0) % (w as f64 + 160.0) - 80.0;
    let cy = h as f64 * 0.62 + ((tick as f64) * 0.06).sin() * h as f64 * 0.12;
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 3;
            let (mut r, mut g, mut b) = if y < h * 2 / 3 {
                bars[(x * bars.len() / w.max(1)).min(bars.len() - 1)]
            } else {
                // Lower third: grey ramp.
                let v = (x * 255 / w.max(1)) as u8;
                (v, v, v)
            };
            // Grid lines every 40 px.
            if x % 40 == 0 || y % 40 == 0 {
                r = r / 2;
                g = g / 2;
                b = b / 2;
            }
            // Moving white disc with a dark ring.
            let d = ((x as f64 - cx).powi(2) + (y as f64 - cy).powi(2)).sqrt();
            if d < 46.0 {
                (r, g, b) = (245, 245, 245);
            } else if d < 54.0 {
                (r, g, b) = (20, 20, 20);
            }
            frame.rgb[i] = r;
            frame.rgb[i + 1] = g;
            frame.rgb[i + 2] = b;
        }
    }
    frame
}

/// Video devices present, lowest first (/dev/video0, …).
pub fn video_devices() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/dev") {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if let Some(rest) = name.strip_prefix("video") {
                if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                    out.push(entry.path());
                }
            }
        }
    }
    out.sort();
    out
}

pub fn ffmpeg_available() -> bool {
    markhor_core::which("ffmpeg")
}

/// A running ffmpeg capture. Frames arrive on the receiver;
/// dropping the handle kills the child.
pub struct Capture {
    pub device: PathBuf,
    pub frames: Receiver<Frame>,
    child: std::process::Child,
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Start capturing `device` at 640x480 via ffmpeg's v4l2
/// input, raw RGB24 to a pipe. The reader thread forwards
/// frames with a bounded channel (capacity 2): a slow UI
/// drops frames instead of building latency.
pub fn start_capture(device: &Path) -> std::io::Result<Capture> {
    let mut child = std::process::Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "v4l2",
            "-framerate",
            "30",
            "-video_size",
            &format!("{FRAME_W}x{FRAME_H}"),
            "-i",
        ])
        .arg(device)
        .args([
            "-vf",
            "format=rgb24",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .stdin(std::process::Stdio::null())
        .spawn()?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let (tx, rx): (SyncSender<Frame>, Receiver<Frame>) = std::sync::mpsc::sync_channel(2);
    std::thread::spawn(move || {
        let frame_bytes = FRAME_W * FRAME_H * 3;
        let mut buf = vec![0u8; frame_bytes];
        loop {
            if stdout.read_exact(&mut buf).is_err() {
                break;
            }
            let frame = Frame {
                w: FRAME_W,
                h: FRAME_H,
                rgb: buf.clone(),
            };
            // try_send: drop when the UI is behind.
            match tx.try_send(frame) {
                Ok(()) => {}
                Err(std::sync::mpsc::TrySendError::Full(_)) => {}
                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => break,
            }
        }
    });
    Ok(Capture {
        device: device.to_path_buf(),
        frames: rx,
        child,
    })
}

/// Convert a frame to a cairo ARGB32 surface (premultiplied,
/// opaque). Cairo's ARGB32 in memory on little-endian is
/// B,G,R,A bytes.
pub fn frame_surface(frame: &Frame) -> cairo::ImageSurface {
    let stride = cairo::Format::ARgb32
        .stride_for_width(frame.w as u32)
        .unwrap_or(frame.w as i32 * 4);
    let mut data = vec![0u8; stride as usize * frame.h];
    for y in 0..frame.h {
        for x in 0..frame.w {
            let src = (y * frame.w + x) * 3;
            let dst = y * stride as usize + x * 4;
            data[dst] = frame.rgb[src + 2];
            data[dst + 1] = frame.rgb[src + 1];
            data[dst + 2] = frame.rgb[src];
            data[dst + 3] = 255;
        }
    }
    cairo::ImageSurface::create_for_data(
        data,
        cairo::Format::ARgb32,
        frame.w as i32,
        frame.h as i32,
        stride,
    )
    .expect("frame surface")
}

/// Write a frame as PNG.
pub fn save_png(frame: &Frame, path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let surf = frame_surface(frame);
    let mut file = std::fs::File::create(path)?;
    surf.write_to_png(&mut file).map_err(std::io::Error::other)
}

/// Compose the classic 4-shot strip: frames stacked with a
/// white border and gaps. Frames are scaled to a common
/// width (the first frame's, capped at 480).
pub fn compose_strip(frames: &[Frame]) -> Frame {
    let border = 24usize;
    let gap = 16usize;
    let width = frames.first().map(|f| f.w.min(480)).unwrap_or(480);
    let scaled: Vec<Frame> = frames.iter().map(|f| scale_to_width(f, width)).collect();
    let height: usize = border * 2
        + scaled.iter().map(|f| f.h).sum::<usize>()
        + gap * scaled.len().saturating_sub(1);
    let mut out = Frame::new(width + border * 2, height);
    for px in out.rgb.iter_mut() {
        *px = 250;
    }
    let mut y = border;
    for frame in &scaled {
        for row in 0..frame.h {
            let src = row * frame.w * 3;
            let dst = ((y + row) * out.w + border) * 3;
            out.rgb[dst..dst + frame.w * 3].copy_from_slice(&frame.rgb[src..src + frame.w * 3]);
        }
        y += frame.h + gap;
    }
    out
}

/// Nearest-neighbour scale to a target width (aspect kept).
pub fn scale_to_width(frame: &Frame, width: usize) -> Frame {
    if frame.w == width {
        return frame.clone();
    }
    let height = (frame.h * width / frame.w.max(1)).max(1);
    let mut out = Frame::new(width, height);
    for y in 0..height {
        let sy = y * frame.h / height;
        for x in 0..width {
            let sx = x * frame.w / width;
            let src = (sy * frame.w + sx) * 3;
            let dst = (y * width + x) * 3;
            out.rgb[dst..dst + 3].copy_from_slice(&frame.rgb[src..src + 3]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(frame: &Frame, x: usize, y: usize) -> (u8, u8, u8) {
        let i = (y * frame.w + x) * 3;
        (frame.rgb[i], frame.rgb[i + 1], frame.rgb[i + 2])
    }

    #[test]
    fn effects_are_exact() {
        let mut f = Frame::new(2, 1);
        f.rgb = vec![255, 0, 0, 10, 20, 30];
        let mono = apply_effect(&f, Effect::Mono);
        let (r, g, b) = pixel(&mono, 0, 0);
        assert_eq!(r, g);
        assert_eq!(g, b);
        assert_eq!(r, 76); // 0.299*255
        let inv = apply_effect(&f, Effect::Invert);
        assert_eq!(pixel(&inv, 1, 0), (245, 235, 225));
        let sepia = apply_effect(&f, Effect::Sepia);
        let (r, g, b) = pixel(&sepia, 0, 0);
        assert!(r > g && g > b, "sepia warms: {r} {g} {b}");
        assert_eq!(apply_effect(&f, Effect::None).rgb, f.rgb);
    }

    #[test]
    fn edges_find_a_step() {
        // Left half black, right half white: Sobel fires at
        // the boundary, quiet in the flat regions.
        let mut f = Frame::new(16, 16);
        for y in 0..16 {
            for x in 8..16 {
                let i = (y * 16 + x) * 3;
                f.rgb[i] = 255;
                f.rgb[i + 1] = 255;
                f.rgb[i + 2] = 255;
            }
        }
        let e = apply_effect(&f, Effect::Edges);
        assert!(pixel(&e, 7, 8).0 > 200 || pixel(&e, 8, 8).0 > 200);
        assert_eq!(pixel(&e, 2, 8).0, 0);
        assert_eq!(pixel(&e, 13, 8).0, 0);
    }

    #[test]
    fn test_pattern_is_a_pattern_and_animates() {
        let a = test_pattern(320, 240, 0);
        let b = test_pattern(320, 240, 40);
        assert_ne!(a.rgb, b.rgb, "disc moves between ticks");
        // Colour bars: first bar grey, second yellow-ish.
        let (r, g, bl) = pixel(&a, 10, 10);
        assert!(r > 150 && g > 150 && bl > 150);
        let (r, g, bl) = pixel(&a, 60, 10);
        assert!(r > 150 && g > 150 && bl < 80);
    }

    #[test]
    fn strip_geometry_and_scale() {
        let frames: Vec<Frame> = (0..4).map(|_| test_pattern(640, 480, 0)).collect();
        let strip = compose_strip(&frames);
        // width 480 + 2*24 border; height 2*24 + 4*360 + 3*16.
        assert_eq!(strip.w, 528);
        assert_eq!(strip.h, 48 + 1440 + 48);
        assert_eq!(pixel(&strip, 0, 0), (250, 250, 250));
        let scaled = scale_to_width(&frames[0], 320);
        assert_eq!((scaled.w, scaled.h), (320, 240));
    }

    #[test]
    fn png_round_trip_via_cairo() {
        let dir = std::env::temp_dir().join("markhor-photobooth-test");
        let path = dir.join("shot.png");
        let frame = apply_effect(&test_pattern(64, 48, 3), Effect::Sepia);
        save_png(&frame, &path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[1..4], b"PNG");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
