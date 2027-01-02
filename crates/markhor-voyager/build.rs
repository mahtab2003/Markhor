// Link GTK3 + WebKit2GTK 4.1 via pkg-config (no gtk/webkit
// crates — they are not vendored for offline builds).
// Runtime Depends for packaging (Debian bookworm floor):
//   libwebkit2gtk-4.1-0, libgtk-3-0
// Build Depends: libwebkit2gtk-4.1-dev, libgtk-3-dev, pkg-config.
// Bookworm ships libwebkit2gtk-4.1-0 (2.50.x backport line);
// the 4.1 API used here is stable since WebKitGTK 2.40.
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out = Command::new("pkg-config")
        .args(["--libs", "webkit2gtk-4.1", "gtk+-3.0"])
        .output()
        .expect("pkg-config not found — install pkg-config, libwebkit2gtk-4.1-dev, libgtk-3-dev");
    assert!(
        out.status.success(),
        "pkg-config webkit2gtk-4.1 gtk+-3.0 failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let libs = String::from_utf8_lossy(&out.stdout);
    for tok in libs.split_whitespace() {
        if let Some(l) = tok.strip_prefix("-l") {
            println!("cargo:rustc-link-lib={}", l);
        } else if let Some(p) = tok.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={}", p);
        }
    }
}
