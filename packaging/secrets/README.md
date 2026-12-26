# Markhor Secret Service (markhor-secrets)

Markhor's own `org.freedesktop.secrets` daemon replaces
gnome-keyring inside a Markhor session: markhor-session
starts it first, and gnome-keyring autostart is suppressed
so the two never race for the bus name.

No D-Bus activation file is installed system-wide:
gnome-keyring owns
`/usr/share/dbus-1/services/org.freedesktop.secrets.service`,
and shipping the same path would be a dpkg file conflict
for anyone with both installed. If you want activation
outside a Markhor session too, copy the snippet here to
`~/.local/share/dbus-1/services/org.freedesktop.secrets.service`
(user services shadow system ones). That is your choice to
make; the package does not do it for you.

Keyring file: `~/.local/share/markhor/keyring.json`
(0600, Argon2id + XChaCha20-Poly1305; see
`docs/SECRET-SERVICE-AND-GREETER.md` in the source repo).
First use asks you to create a keyring password; there is
no import of an existing gnome-keyring/KWallet store yet.
