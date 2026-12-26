# Secret Service + LightDM greeter

Two formerly-missing pieces, implemented as Markhor's own
code. This file is the design + security review + honest
limits record; `docs/KNOWN-LIMITS.md` carries the short
version.

## markhor-secrets — own Secret Service

`org.freedesktop.secrets` on the session bus, started
first by markhor-session (gnome-keyring autostart stays
suppressed, now because it is *replaced*, and would race
for the bus name).

Implemented API subset (freedesktop Secret Service):
Service `OpenSession` (plain), `SearchItems`, `Unlock`,
`Lock`, `GetSecrets`, `CreateCollection`, `ReadAlias`,
`SetAlias`, `Collections` property, `CollectionCreated/
Deleted/Changed` signals; Collection `SearchItems`,
`CreateItem` (incl. replace-by-attributes), `Delete`,
`Items/Label/Locked/Created/Modified`, `ItemCreated/
Deleted/Changed`; Item `Delete`, `GetSecret`, `SetSecret`,
`Locked/Attributes/Label/Created/Modified/Type` (label,
attributes, type settable); Session `Close`; Prompt
`Prompt`/`Dismiss`/`Completed`. Alias objects
(`/org/freedesktop/secrets/aliases/<name>`) serve the
Collection interface. A default `Login` collection
(aliases `default`, `login`) is created with the keyring.

### Storage and crypto

One file, `~/.local/share/markhor/keyring.json`
(`MARKHOR_SECRETS_FILE` overrides), directory 0700, file
0600, atomic tmp+fsync+rename+dir-fsync writes. A file
found with group/other bits is refused, not silently
used.

- Plaintext **index**: collection/item labels, attributes,
  timestamps, aliases. This is what lets `SearchItems`
  report *locked* matches so clients know to call
  `Unlock` — the same trade-off gnome-keyring makes.
  Labels/attributes are therefore readable by anyone who
  can read the 0600 file. **Secret values are not in the
  index.**
- One AEAD ciphertext holding every secret value:
  Argon2id (32 MiB, t=3, p=1, 16-byte salt; parameters
  stored in the file and capped on load so a crafted file
  cannot DoS unlock) → XChaCha20-Poly1305 (24-byte random
  nonce per save). The index + KDF parameters are the
  AEAD additional data: tampering with the index (e.g.
  re-pointing an item at another service) fails
  decryption instead of silently re-targeting a secret.
- Wrong password and tampered file give the same error
  (`BadPassword`); the file is not an oracle.
- Key and secret values live in memory only while
  unlocked; `Lock` (and drop, and optional idle
  auto-lock via `MARKHOR_SECRETS_AUTOLOCK_SECS`) zeroizes
  them. Passwords are zeroized after use and never appear
  in argv or logs; log lines carry event codes and counts
  only (verified by `scripts/secrets-proof.sh`, which
  greps the keyring file and daemon log for the secret
  and password).
- Password change: `markhor-secrets --change-password`
  (old/new/confirm on stdin, daemon stopped; re-keys with
  a fresh salt). No D-Bus method for it, by design.

### Unlock and PAM integration

First use prompts to create the keyring password
(set + confirm); later unlocks prompt through the Prompt
object with the mac-style password sheet
(`markhor-portal --password`, password returns only
through that child's stdout pipe). Three attempts, then
the prompt completes dismissed.

No PAM module ships. An untested module in the auth stack
can lock a user out of graphical login, and this build
environment has no LightDM seat to prove one on — that
risk is not worth taking silently. The integration point
exists instead: with `MARKHOR_SECRETS_UNLOCK_STDIN=1` the
daemon reads the unlock password as the first stdin line
at startup (never argv), so a future `pam_markhor_keyring`
or a session script fed by `pam_exec expose_authtok` can
unlock at login if the keyring password equals the login
password. `MARKHOR_SECRETS_PASSWORD` (environment) exists
for tests/headless only and logs a warning; environment
is readable via `/proc/<pid>/environ` by the same user.
`MARKHOR_SECRETS_PROMPT_CMD` overrides the prompt command
(tests; stdout last line is the password).

### Limits

- **Plain sessions only.** `dh-ietf1024-sha256-aes128-
  cbc-pkcs7` is refused with an error, not faked. The
  session bus is already same-user, and libsecret
  (secret-tool, most apps) uses plain; clients that
  insist on DH (e.g. python-secretstorage defaults) will
  not connect.
- One password unlocks all collections (no per-collection
  passwords); locking any object locks everything.
- No import/migration from gnome-keyring or KWallet.
  Existing secrets there stay there.
- No system-wide D-Bus activation file: gnome-keyring
  owns that path (dpkg file conflict). Session start
  covers Markhor; an opt-in user-level activation snippet
  ships in `/usr/share/markhor/secrets/`.
- No unlock-on-login until a PAM module is written and
  proven on a real seat; no lock-on-screen-lock hook yet
  (auto-lock timer + explicit `Lock` only).
- Same-user processes can read secrets while unlocked —
  true of every Secret Service implementation; the
  protection boundary is the locked keyring at rest and
  other users/root-less attackers.

## markhor-greeter — own LightDM greeter

Native X11/Rust, theme/render/appkit visual language (no
WebKit, no GTK), speaking the LightDM greeter protocol
through `liblightdm-gobject-1`, **dlopen()ed at runtime**
so builds and non-LightDM installs do not need it. If the
library or daemon is missing it exits non-zero with a
`GREETER_FAIL` line instead of a dead login screen;
`--check` probes the library, `--demo` renders fixture
users/sessions with no daemon (proofs).

Implemented: connect + hints (hide-users, manual login,
guest, select user/guest, default session, autologin),
user list (display name, logged-in mark, per-user
session), session chooser, guest login, manual username,
PAM prompt conversation (password collected up front and
sent as the response to the secret prompt; non-secret
prompts switch the field to answering them), show-message
surfacing, authentication-complete → start-session,
autologin-timer-expired, reset/idle, power buttons
(shutdown/restart/suspend gated on `lightdm_get_can_*`,
two-step confirm). Passwords are zeroized when consumed
and never logged (action payloads are not logged).

Packaging is **opt-in**: the xgreeters entry installs,
`greeter-session` is never changed by the package; an
admin copies `50-markhor-greeter.conf` into
`/etc/lightdm/lightdm.conf.d/` with a fallback greeter
kept installed (see `packaging/greeter/README.md`).

### Limits

- **Not yet proven on a real LightDM seat** (this VM has
  no LightDM/liblightdm): the auth conversation is
  unit-tested as a pure state machine
  (`crates/markhor-greeter/src/lib.rs`) and the UI is
  screenshot-proofed in `--demo`, but the daemon
  conversation, seat/X setup, and session start need a
  real LightDM box before anyone relies on it.
- No avatar images, language/layout chooser, remote-login
  sessions, accessibility menu, or `login.toml` styling
  yet; theme comes from the lightdm user's defaults.
- Multi-monitor: single fullscreen window on the root
  geometry; no per-display handling.

## Verification

- `cargo test -p markhor-secrets` — store round-trip,
  tamper-evidence, permissions refusal, change-password,
  plus a full D-Bus round-trip on a private session bus
  (prompt create/unlock, lock refusal, restart
  persistence, delete).
- `cargo test -p markhor-greeter` — state-machine
  conversation tests.
- `scripts/secrets-proof.sh` — gdbus round-trip +
  no-plaintext/permissions checks; secret-tool too when
  installed (it is not in the build VM).
- `scripts/greeter-proof.sh` — `--check` honesty,
  refuse-without-LightDM, `--demo` render + screenshot
  under Xvfb.
