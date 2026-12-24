# Contributing to Markhor

Thank you for looking. Markhor started as a hobby project, and it is
developed using AI-assisted coding, directed and tested by a human
(Mehtab / NXTSDEV). That means errors and issues are expected —
finding one and reporting it clearly is a real contribution, not an
annoyance. Issues, fixes, themes, docs and screenshots are all
welcome.

By contributing you agree your contribution is licensed
**GPL-3.0-or-later**, the same licence as the project (see
`LICENSE`).

## Reporting an issue

Please include, as far as you can:

- Markhor version (`markhor --version`), distro and version, X11
  session, and whether the compositor is on or off
  (Settings → Appearance, or `~/.config/markhor/wm.toml`).
- What you did, what you expected, what happened. A screenshot is
  worth a paragraph for anything visual — spacing, overlap, black
  or white broken areas included.
- Whether it also happens with default config (rename
  `~/.config/markhor` aside, test, put it back — never delete it).
- Relevant log lines, with passwords, tokens, IP addresses and
  other private details removed.

## Building and testing

Debian/Ubuntu, X11. You need a Rust toolchain (2021 edition),
cairo/pango development libraries, `librsvg2-bin`, `fonts-inter`
and PAM headers (or the system `libpam` — see `tools/lib/`).

```sh
cargo build                    # CARGO_BUILD_JOBS=2 on small machines
cargo test                     # the full unit suite must stay green
cargo build --examples         # proof helpers live here
sh scripts/package.sh          # builds markhor_<version>_<arch>.deb
```

`cargo test` does not rebuild binary targets — run an explicit
`cargo build` before executing a binary after a test-only run.

Proofs are the definition of done. `scripts/` holds scripted
Xvfb screenshot/interaction gates (a daily-driver session, a
customisation proof, compositor on/off frame checks, and one proof
per release). If you change behaviour, run the nearest proofs and
**look at the screenshots they produce** — a green exit code with
an ugly screenshot is not done. If you fix a defect class, add or
extend a gate that would have caught it.

Useful audits, all expected green:

```sh
sh scripts/audit-hardcoded.sh        # no hard-coded visual values
sh scripts/audit-settings-wiring.sh  # every control really wired
sh scripts/audit-text-scale.sh
python3 scripts/audit-spacing.py
python3 scripts/audit-card-padding.py
python3 scripts/audit-glyphs.py
python3 scripts/audit-icons-per-pack.py
sh scripts/audit-gtk-surfaces.sh
python3 scripts/gen-customisation-guide.py --check
```

(Check each script's header if an invocation differs; the headers
are the authority.)

## Pull requests

- Branch from **`dev`** and open the pull request against **`dev`**.
  `dev` is the only working branch; there is no `main` workflow.
- Keep one change per pull request, and say how you tested it:
  test counts, which proofs you ran, and screenshots for visual
  work (light and dark, compositor on and off if it draws).
- Do not commit build output, `.deb` files, logs, or anything with
  a secret, token, password or private IP address in it.
- Update the docs in the same pull request: `docs/CUSTOMISATION.md`
  for any new token or setting (the guide audit enforces the token
  table), `docs/USER-GUIDE.md` for user-visible behaviour,
  `STATUS.md` for the honest record, including known limits.

## Code style and house rules

These are not decoration; most of them exist because breaking them
shipped a real bug. `docs/DEVELOPMENT.md` has the technical traps.

- **Tokens, not numbers.** Every size, colour, radius, duration and
  spacing value comes from `theme.toml` / `metrics.toml` /
  per-component TOML, live-reloaded. If you need a new value, add a
  token and document it; do not hard-code it in Rust.
- **One balanced spacing system.** Buttons and fields keep a
  consistent inset from borders; elements never touch borders or
  each other, at default text size, large text, and narrow
  windows. Measure spacing in screenshots instead of eyeballing.
- **No dead toggles.** A control that does not change real
  behaviour is a release blocker. If the hardware or service is
  absent, show the honest unavailable reason — never fake a
  toggle, a reading, or a success message.
- **Real controls, not read-only pages.** Multi-value fields open a
  preview modal with Apply/Cancel, and Cancel writes nothing.
  Names shown to users are human-readable, never raw codes.
- **Never ask for permission unless genuinely required**, and then
  through Markhor's own authentication sheet. The GUI never runs
  as root; privileged work goes through polkit/PackageKit.
- **No black or white broken spaces**, in light or dark mode, with
  the compositor on or off. Remote sessions (RDP, compositor off)
  are a first-class path, not an afterthought.
- **Icon packs win.** The selected pack's icon is used where it has
  one, mapped properly per pack; no letter-only icons.
- **Safety in scripts:** never delete a home directory, `~`, or any
  variable that could expand to one. Cleanup paths are explicit,
  quoted, verified temp paths with a guard that refuses
  home/root/empty. Proof scripts in `scripts/` show the pattern —
  copy it.
- Rust: `rustfmt`-shaped, warnings treated as defects, comments
  that name root causes ("why", not "what"), SPDX header
  `GPL-3.0-or-later` on new files. Explain deviations in
  `STATUS.md` rather than hiding them.

## Assets and licences

- **No Apple trademarks or assets.** Markhor is macOS-*inspired*
  and independent: no Apple code, artwork, fonts, sounds, logos or
  product names for our features. Our names are our own (Minder,
  Moonlight, Markpad, Mission Deck, Control Hub, Notice Center,
  Quick Peek, Hot Edges, Places, Magic Lamp, and so on). Apple
  names may appear only in comparison/disclaimer text, to say what
  inspired the design.
- New artwork must be your own, or under a licence that allows
  redistribution and modification, compatible with shipping in a
  GPL-3.0-or-later project. Share-alike assets stay under their
  own licence.
- Every third-party asset gets an entry in `THIRD_PARTY.md` (project,
  author, licence, link, pinned commit/hash) and its licence text
  in `assets/licences/`, in the same pull request. No entry, no
  merge. Sounds and fonts are not bundled; they come from system
  packages.
- Third-party names and icons in credited icon themes belong to
  their owners and are used only to identify the applications they
  launch.

## AI-assisted contributions

AI-assisted coding is how this project is built, so it is welcome
here too — with the same bar as any other code: you are responsible
for what you submit, it must build, the tests and audits must pass,
the screenshots must actually have been looked at, and claims in
the pull request must be things you verified. Please say plainly
if a change is AI-assisted and what you tested yourself. Never
submit invented test results, fake screenshots, or code you have
not run.

## Versioning

Markhor is versioned slowly upward in 0.x.x steps: **0.1, 0.1.1,
0.1.4** (released 2026-12-23), **0.1.4.1** (2026-12-24), then
small 0.1.4.2-style steps;
0.1.5 only for a bigger batch, 0.2 only for a genuinely big
milestone. Work is batched unversioned on `dev` and the version
bumps only when publishing a release. The long 0.0.x series
before 0.1 is development history, recorded version by version
in `STATUS.md`.
