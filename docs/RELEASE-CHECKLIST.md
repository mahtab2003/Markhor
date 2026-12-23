# Markhor release checklist — every release, every surface

Standing owner expectation (Mehtab, 2026-12-17): *"so you are gonna
update news, downloads, release, and other areas of the website,
readme and other areas required, right?"* Yes — a release is not done
when the .deb builds. It is done when every surface below agrees.
Never report a release complete with a box unchecked; state the
unchecked box plainly instead.

## Rules that apply to every step

- **Branch:** `dev` only, in every repo. Never push to `main`.
- **Privacy gate:** every public screenshot uses the demo identity
  only — **Alex / alex / markhor-demo**. No real names, IPs, emails,
  home paths or typed passwords in any public image, PDF or page.
  `scripts/audit-privacy.sh` must pass, and a human/agent must
  actually look at each new image before it goes public.
- **Truthful only:** no invented dates, links, donation methods,
  test counts or "stable" claims. In-development versions are
  labelled in development, never presented as downloads.
- **No-warranty / no-liability notice** stays on the release notes,
  README, downloads page and manual (GPL-3.0 §§15–16 aligned).
- **Hobby + AI-assisted coding, human-directed** note stays visible.
- Versioning upward from 0.1, slowly, in 0.x.x steps.
- **Batch changes, version only on release** (Mehtab, 2026-12-18):
  work stays unversioned in dev, no bump per fix round; the version
  bumps only when publishing a release, with one real changelog for
  the whole batch. 0.1.4 released 2026-12-23 on the owner's
  conditional order after verification PASS; next small steps are
  0.1.4.1-style.
- **Slow 0.x.x** (Mehtab, 2026-12-18: "it shall go slow with
  0.x.x, don't directly jump a major number because of a few
  updates"): releases go 0.1.4, 0.1.5, 0.1.6, … Do not jump to
  0.2 for a few updates — 0.2 is only for a genuinely big
  milestone, and it is Mehtab's call. 1.0 is far away.
- **Extra digit for small steps, 0.1.4.1 style** (Mehtab chose
  this 2026-12-18): after 0.1.4, small releases go 0.1.4.1,
  0.1.4.2, 0.1.4.3, ...; 0.1.5 only for a bigger batch; 0.2 only
  a genuinely big milestone, his call. 1.0 is far away. Verified
  2026-12-18 with `dpkg --compare-versions`: 0.1.4 < 0.1.4.1 <
  0.1.4.2 < 0.1.5, so apt upgrades sort correctly.
- Local full history is never copied
  public blind: scrub IPs/server details first.

## 1. Build and prove

- [ ] Tests and audits green; counts recorded (unit tests, V151=0,
      privacy, spacing/card-padding, broken-spaces).
- [ ] `.deb` built; exact byte size and SHA-256 recorded;
      `SHA256SUMS-<version>` generated.
- [ ] Fresh-install check: dependencies installable on current
      Debian *and* Ubuntu (the 0.1 `libgobject-2.0-0` lesson).
- [ ] Installed and verified on the test server — only if no
      live owner RDP session; existing services
      identical before/after; comp-off path screenshot-checked.
- [ ] `STATUS.md` entry: what changed, proofs, known limits carried
      forward. Owner playtest remains the acceptance gate — a
      release never claims acceptance.

## 1A. MANDATORY GATE — full one-by-one audit before any release

Owner order (Mehtab, 2026-12-19): *"test all apps and features one
by one before publishing a release."* No exceptions, no "only what
changed", no sampling. Sections 2–6 do not start until every box
here is checked. Unit tests, proof scripts and screenshot gates are
necessary but **not** a substitute: a person/agent must launch and
actually use everything, the way the owner will re-test it.

The inventory is **`docs/FULL-AUDIT-CHECKLIST.md`** (885 rows when
written 2026-12-19, derived from code: 21 `.desktop` apps, 41
crates, 33 Settings pages, 18 keybinding actions, shell menus/IPC/
sheets). Item | Test steps | Pass/Fail | Evidence, per row.

- [ ] **Inventory re-derived from current code** before the run:
      new/removed `.desktop` files, crates, Settings `PAGES` and
      controls, keybinding `ACTIONS`, menu items, shell surfaces.
      A shipped feature with no audit row is itself a defect.
- [ ] **Exact artifact:** the audit runs on the precise .deb (and
      ISO, when in scope) that will be published — filename,
      version, byte size, SHA-256 and commit recorded. Any rebuild
      is a new artifact (see retest rule below).
- [ ] **Low-spec QEMU conditions:** 2 vCPU / 4 GB RAM, software
      rendering, no GPU passthrough; fresh demo profile
      (Alex / markhor-demo) with seeded demo data, plus an
      upgraded-profile smoke path; compositor-off for the full
      run, compositor-on spot-check; Light, Dark and High
      Contrast; 1280×720 and 1920×1080; text-size extremes;
      network present **and** absent; missing hardware shown
      honestly, never faked. Full QEMU command recorded.
- [ ] **Every app launched and used, one by one:** cold launch
      timed, then real work — create, edit, delete, save, reopen,
      import/export, search, context menus, keyboard shortcuts —
      for Minder, Settings, Store, Terminal, Notes, Calendar,
      Reminders, Clock, Calculator, Contacts, Music, Photos,
      Preview, Weather, Maps, Podcasts, Voice Notes, Fonts,
      Player, Sticky Notes, Screenshot. Opened-and-screenshotted
      is not tested.
- [ ] **Every feature exercised:** WM and windows, Mission Deck,
      Places, Dock, menu bar and every menu item, Markpad,
      Moonlight, Control Hub, Notice Center, widgets, lock screen,
      screen saver, screenshot and annotation, hot edges, desktop
      icons/menus, shared sheets (open/save/print/colour/password),
      portals, polkit, clipboard/XDND, foreign GTK/Qt/browser
      apps, session crash-restart, login/logout, `markhorctl`.
- [ ] **Every Settings page and control area:** all 33 pages;
      every toggle, slider, segmented control, stepper and
      selection modal flipped/dragged both ways, with the **real
      effect verified** (not just the control moving) and
      persistence after relogin. A dead toggle is a release
      blocker. Host/destructive actions (format, LUKS, remove
      user, update all) only in QEMU on throwaway
      disks/users/snapshots — never on a real server, laptop or
      home directory.
- [ ] **Every shortcut pressed:** all global keybindings on the
      desktop, in a Markhor app and in a foreign app; rebinding
      live and Restore Defaults; in-app shortcuts too.
- [ ] **Pass/fail recorded per row, with screenshots:** a filled
      copy of the checklist (`FULL-AUDIT-<version>.md` in the
      release record) plus screenshots actually looked at (broken
      spaces, contrast, spacing, icons, truncation), timings and
      logs. Blank is not a result; `N/A` needs a written reason
      (e.g. no Bluetooth adapter in QEMU). A clean screenshot with
      a crash in the log is a FAIL. Demo identity only — no real
      names, IPs, home paths or typed passwords in evidence.
- [ ] **Performance on the low-spec profile measured:** boot,
      login, idle CPU/RAM, app cold launches, Dock magnification,
      drag/resize, Markpad/Moonlight/Deck, heavy pages and large
      libraries, 10 apps at once on 4 GB, soak. Numbers recorded,
      freezes named — never "feels fast".
- [ ] **Every failure fixed and retested:** root cause and fix
      commit per FAIL; the same row and its neighbours re-run on
      the rebuilt artifact. If shell, session or WM changed, the
      audit **restarts in full**. No known FAIL ships silently;
      a failure the owner accepts is recorded as his decision,
      with the known-issues text to match.
- [ ] **Owner test after the audit:** Mehtab tests the audited
      artifact himself (RDP, QEMU or hardware, his choice); his
      verdict recorded verbatim. Publishing waits for it — the
      audit passing is not acceptance, and praise is not
      acceptance either.
- [ ] Audit record filed with the release: filled checklist,
      screenshots, logs, timings, failures/fixes/retests, owner
      verdict. Release notes claim nothing the audit did not prove.

## 2. GitHub repository (mahtab2003/Markhor, public scrubbed tree)

- [ ] Scrubbed tree pushed to `dev`; tag `v<version>` pushed;
      `ls-remote` verified.
- [ ] `README.md` current: current released version (not the old
      one), in-development version labelled, download/install
      commands name the real .deb and checksums file, release and
      website links real, known-issues heading/version current,
      manual pages/size current, screenshots current and demo-only.
- [ ] `docs/screenshots/v<version>/` demo-only shots; old dirty
      shots never reintroduced.
- [ ] THIRD_PARTY.md / credits updated if assets or crates changed.

## 3. GitHub Release

Check for an existing draft/release first — never duplicate.

- [ ] Release for the existing tag, marked Latest when it is.
- [ ] Assets attached: `markhor_<version>_<arch>.deb` for every
      shipped architecture (amd64/arm64/armhf/i386 since 0.1.4),
      `SHA256SUMS-<version>`, `markhor-manual.pdf` (clean, current).
- [ ] Notes: what changed, install commands, size + SHA-256, known
      issues, hobby/AI-assisted note, no-warranty/no-liability,
      credits/licences, website + manual links, not-affiliated
      disclaimer.
- [ ] Assets read back on the published page (names, sizes, hashes).

## 4. Website (mahtab2003/markhor-website, live on GitHub Pages)

One spacing system, one max-width, off-canvas mobile menu — do not
regress. Edit `build.py`, rebuild, screenshot-gate desktop/mobile,
light/dark, zero overflow.

- [ ] **Home:** version badge/pill, download button, hero copy.
- [ ] **News/Blog:** a post for the release (or a clearly dated
      update); in-development work labelled as such.
- [ ] **Downloads:** current .deb, size, SHA-256, checksums, manual,
      real release asset links, "why not the old one" when a release
      is superseded for a bug, no-liability notice.
- [ ] **Releases:** new entry on top, fixes, known issues, package
      facts; in-development section accurate.
- [ ] **Archives:** superseded release listed with its real tag/
      release link and checksum where one exists; never fake links
      for builds that were never published.
- [ ] **Preview:** images current, demo Alex only, captions state
      the version each shot came from.
- [ ] **Guides/FAQ/About/Contributing:** version numbers, install
      commands and links swept for staleness
      (`grep -n "<old version>" build.py` and read every hit).
- [ ] Manual PDF replaced on the site if it changed.
- [ ] Pushed to `dev`; live site fetched and verified (home,
      downloads, releases, blog, preview all 200 and current).

## 5. Manual

- [ ] Rebuilt when features/settings/tokens/screenshots changed:
      all five books, demo-only figures, page count/size recorded.
- [ ] Same clean PDF in all three places: website assets, GitHub
      Release asset, README link. Replace the release asset too —
      a stale or dirty PDF on the release is a defect.

## 6. Final consistency sweep

- [ ] One grep for the old version across README, website `build.py`
      and release notes; every remaining hit is intentional history.
- [ ] Version, .deb name, size and SHA-256 identical on release,
      downloads, releases page and README.
- [ ] Report to Mehtab: links, what was updated, what is still
      unproven (playtest, hardware), any owner decision left.
