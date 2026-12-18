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
  the whole batch. Next public release is 0.1.4 after Mehtab's RDP
  playtest.
- **Slow 0.x.x** (Mehtab, 2026-12-18: "it shall go slow with
  0.x.x, don't directly jump a major number because of a few
  updates"): releases go 0.1.4, 0.1.5, 0.1.6, … Do not jump to
  0.2 for a few updates — 0.2 is only for a genuinely big
  milestone, and it is Mehtab's call. 1.0 is far away.
- **Extra digit for small steps** (Mehtab, 2026-12-18: "it shall go
  like 0.1.4, 0.1.41 and so on"): after 0.1.4, small releases go
  0.1.41, 0.1.42, 0.1.43, ...; 0.1.5 only for a bigger batch; 0.2
  only a big milestone, his call.
  **Sorting warning, measured 2026-12-18:** `dpkg --compare-versions`
  says 0.1.41 > 0.1.4 (good) but ALSO 0.1.41 > 0.1.5, because 41 > 5
  as a number. So apt/dpkg would treat a later 0.1.5 as a downgrade
  and refuse it as an upgrade. Same for git/semver tooling. If small
  steps are wanted without breaking upgrades, 0.1.4.1, 0.1.4.2 sort
  correctly between 0.1.4 and 0.1.5 (verified). Scheme recorded as
  Mehtab said it; final choice is his before the first small release.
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
- [ ] Assets attached: `markhor_<version>_amd64.deb`,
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
