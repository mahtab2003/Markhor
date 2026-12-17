# Third-party assets

Markhor itself is GPL-3.0-or-later.  The bundled visual assets below are
redistributed under their own licences.  Markhor's own artwork contains
no Apple logo, proprietary font or Apple asset.  The vendored GPL icon
themes, like every Linux icon theme, also carry upstream icons that
identify third-party applications and services by name; those names and
marks belong to their respective owners, are used only to identify the
apps they launch, and are never Markhor's own branding.

First-party artwork note (v0.0.31): `assets/icons/hicolor/scalable/apps/markhor-files.svg` (Files face icon) is original Markhor artwork, GPL-3.0-or-later, drawn for v0.0.31; not derived from any Apple or third-party asset.

First-party artwork note (2026-12-11 icon round): the `markhor-*.svg` app
icons in `assets/icons/hicolor/scalable/apps/` are original Markhor
artwork, GPL-3.0-or-later, restyled onto a shared squircle template
(420px tile on a 512 canvas, ~22% corner radius, gradient, gloss,
inner highlight, soft shadow) matching the vendored WhiteSur/MacTahoe
neighbours; the Files face icon is unchanged. `assets/icons/markhor-extra/`
holds original Markhor-drawn mac-style tiles for brands neither
vendored theme ships a usable glyph for — `claude-desktop.svg`
(cream sunburst on clay; the vendored `claude.svg` reads as a generic
"AI" tile), `byobu.svg` (folding-screen panels with a terminal
prompt) and `qemu.svg` (processor chip with a play mark). All three
are original drawings for nominative identification of the apps they
launch, in the manner of open icon themes; no vendor logo artwork,
Apple asset or trademarked glyph was copied or traced.

## Lucide icons (UI glyphs)

- Project: Lucide (lucide-icons), the `lucide-static` package
- Pinned version: **0.469.0** (fetched from jsdelivr, 2026-12-09)
- Source: https://github.com/lucide-icons/lucide
- Licence: **ISC** (plus MIT for the derived Feather subset) — full
  texts ship at `assets/licences/Lucide-ISC.txt` and
  `assets/licences/MIT-Feather-and-Bootstrap-Icons.txt`
- Use: a curated subset (61 glyphs) in `assets/glyphs/lucide/`,
  drawn by markhor-render's GlyphCache where the mac-style app-icon
  themes ship no UI glyph (Settings sidebar, Files toolbar,
  Control Hub fallback). Colour is baked from theme tokens at
  rasterise time (the set draws with `currentColor`).

## Bootstrap Icons (UI glyphs)

- Project: Bootstrap Icons (The Bootstrap Authors)
- Pinned version: **1.11.3** (fetched from jsdelivr, 2026-12-09)
- Source: https://github.com/twbs/icons
- Licence: **MIT**
- Use: a curated subset (32 glyphs) in `assets/glyphs/bootstrap/`,
  available to the same GlyphCache as alternate glyphs.

## WhiteSur icon theme

- Project: WhiteSur-icon-theme by Vince Liuice
- Source: https://github.com/vinceliuice/WhiteSur-icon-theme
- Pinned commit: `73d8040da51a9ed74e47c7366e7e9ff437601a5c`
- Archive: https://github.com/vinceliuice/WhiteSur-icon-theme/archive/73d8040da51a9ed74e47c7366e7e9ff437601a5c.tar.gz
- Archive SHA-256: `96661649071d8a9664b40d42abea75286175234473106156e9a4b25f54e6cb0c`
- Licence: GPL-3.0 (see the project's `COPYING` file)
- Use in Markhor: selected application/place SVGs were rendered at
  96×96 to PNG with `rsvg-convert` by `tools/build-assets.sh`.  The
  source-to-output mapping is printed by that script.  Two icons in the
  set (Markpad grid and the generic document) are original Markhor
  drawings, not WhiteSur files, and are identified as such in the
  script.
- v0.0.8: the theme's SVG files are ALSO vendored directly by
  `tools/vendor-icons.py` (the shell's icon resolver prefers SVG and
  rasterises on demand): 2,966 SVGs flattened by icon name into
  `assets/icons/WhiteSur/`, from the categories apps/scalable,
  places/scalable, devices/scalable, mimes/scalable, preferences/32,
  status/symbolic, status/32, actions/32, categories/32 of the same
  pinned archive above (name collisions across categories resolve to
  the first category in that list and are printed by the tool).

## MacTahoe icon theme

- Project: MacTahoe-icon-theme by Vince Liuice
- Source: https://github.com/vinceliuice/MacTahoe-icon-theme
- Pinned commit: `839848b9a8a38a92a6936e30c4abe35cc6f2546d`
- Archive: https://github.com/vinceliuice/MacTahoe-icon-theme/archive/839848b9a8a38a92a6936e30c4abe35cc6f2546d.tar.gz
- Archive SHA-256: `00cb36a3883e40687ade9f57a0c1dd3e14fda84b73efc69aa86e2be67f32ab0a`
- Licence: GPL-3.0 (see the project's `COPYING` file)
- Use in Markhor: 2,931 SVGs vendored by `tools/vendor-icons.py`,
  flattened by icon name into `assets/icons/MacTahoe/`, from the
  same category list as the WhiteSur subset above. Selectable as
  the `icon_theme` token value "MacTahoe" in Settings.

## WhiteSur cursors

- Project: WhiteSur-cursors by Vince Liuice
- Source: https://github.com/vinceliuice/WhiteSur-cursors
- Pinned commit: `e190baf618ed95ee217d2fd45589bd309b37672b`
- Archive: https://github.com/vinceliuice/WhiteSur-cursors/archive/e190baf618ed95ee217d2fd45589bd309b37672b.tar.gz
- Archive SHA-256: `35c817c2c26bc4d2c06801cfe6c924a068ad771d3846c5203b04d1c893dd5664`
- Licence: GPL-3.0 (see the project's `LICENSE` file)
- Use in Markhor: the project's prebuilt `dist/cursors` Xcursor files
  and `index.theme` are bundled unchanged under
  `assets/cursors/WhiteSur/` and installed as an Xcursor theme.

## Inter

- Project: Inter by Rasmus Andersson
- Source: https://github.com/rsms/inter
- Licence: SIL Open Font License 1.1
- Use in Markhor: Inter is **not bundled**.  The Debian/Ubuntu package
  declares a dependency on `fonts-inter` (the local test system has
  package version `4.0+ds-1`).  Inter is the legal user-interface font
  substitute for Apple's proprietary SF fonts.

## Markhor wallpapers

The Aurora wallpapers in `assets/wallpapers/` are original Markhor
artwork generated by `tools/make_wallpapers.py` using only the Python
standard library.  The six logo wallpapers beside them
(`markhor-onyx`, `markhor-porcelain`, `markhor-highlands`,
`markhor-aurora`, `markhor-topography`, `markhor-crimson`, 0.1.3) are
likewise original: vector art drawn by `tools/make_logo_wallpapers.py`
around the shipped circle logo in `assets/logo/`, rendered with
rsvg-convert -- no stock photos, no third-party assets.  All are
covered by Markhor's GPL-3.0-or-later licence.

## Licence audit (v0.0.247, before first public release)

Rule applied (owner order): every asset must allow **redistribution
and modification**; share-alike / same-licence conditions are
honoured by keeping those assets under their own licence.  Nothing
was removed.  Licence texts ship in `assets/licences/` (and in the
.deb under `/usr/share/doc/markhor/licences/`).

| Asset | Author / source | Licence | Redistribute + modify | Notes |
|---|---|---|---|---|
| WhiteSur icons (2,966 SVG + PNG renders) | Vince Liuice, github.com/vinceliuice/WhiteSur-icon-theme, pinned commit above | GPL-3.0 | Yes, share-alike | Kept under GPL-3.0; full text `assets/licences/GPL-3.0.txt`; modifications are selection/flattening/rasterising by `tools/vendor-icons.py` + `tools/build-assets.sh` |
| MacTahoe icons (2,931 SVG) | Vince Liuice, github.com/vinceliuice/MacTahoe-icon-theme, pinned commit above | GPL-3.0 | Yes, share-alike | Same treatment |
| WhiteSur cursors | Vince Liuice, github.com/vinceliuice/WhiteSur-cursors (based on capitaine-cursors) | GPL-3.0 | Yes, share-alike | Prebuilt Xcursors bundled unchanged |
| Lucide glyphs (61) | Lucide Contributors, lucide-static 0.469.0 | ISC | Yes | `assets/licences/Lucide-ISC.txt` |
| Feather-derived Lucide glyphs | Cole Bemis | MIT | Yes | `assets/licences/MIT-Feather-and-Bootstrap-Icons.txt` |
| Bootstrap Icons (32) | The Bootstrap Authors, 1.11.3 | MIT | Yes | Same file |
| Inter font | Rasmus Andersson / Inter Project Authors | SIL OFL 1.1 | Yes | **Not bundled** — system `fonts-inter` dependency |
| Noto / other system fonts | system packages | OFL etc. | — | **Not bundled**; only referenced by family name if installed |
| Sounds | freedesktop sound theme on the system | system package | — | **None bundled**; played from `/usr/share/sounds` if present |
| Aurora + logo wallpapers | Markhor / NXTSDEV, `tools/make_wallpapers.py`, `tools/make_logo_wallpapers.py` | GPL-3.0-or-later | Yes | Original generated art, no third-party input |
| App icons `markhor-*.svg`, `markhor-extra/` | Markhor / NXTSDEV | GPL-3.0-or-later | Yes | Original drawings (notes above) |
| Markhor logo (`assets/logo/`, circle + mono) | NXTSDEV, original artwork | GPL-3.0-or-later | Yes | Leaping markhor as transparent negative space; black/white circles + mono head |
| Theme presets, terminal/shell profiles, icon-remap.json | Markhor / NXTSDEV | GPL-3.0-or-later | Yes | Own token/config data |
| Screenshots in `docs/` | Markhor's own UI, captured by its proof scripts | GPL-3.0-or-later | Yes | May incidentally show the credited icon themes above |
| Vendored code | — | — | — | **None.** `tools/lib/libpam.so` is only a symlink to the system PAM library; no third-party source is copied into the crates |
| Rust dependencies (131 built crates) | crates.io, see `assets/licences/RUST-DEPENDENCIES.md` | MIT / Apache-2.0 / BSD / Zlib / Unlicense / Unicode-3.0 etc. | Yes | Fetched at build time, none vendored; all GPL-3.0-compatible |
| System libraries linked (cairo, pango, PAM, X11) | system packages | LGPL / BSD-style / MIT-X11 | Yes | Linked, not bundled |

Flagged for the owner, kept by owner order: the vendored WhiteSur /
MacTahoe sets include upstream GPL icons named for third-party
products (for example `safari.svg`, `icloud.svg`,
`phone-apple-iphone.svg`, distro and app logos).  Their *copyright*
licence is GPL-3.0 and allows redistribution and modification;
*trademark* rights in the depicted names/marks stay with their
owners.  Markhor uses them only the way Linux icon themes do — to
identify an installed app — and its own name, logo, feature names
and default first-party icons are its own.
