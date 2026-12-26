# Login screens before the session

Markhor's own lock screen is fully customisable in
Settings -> Login Screen (`login.toml`). Before a session
starts there are two other login screens:

- **LightDM — Markhor's own greeter** (`markhor-greeter`,
  native X11/Rust speaking the LightDM greeter protocol
  via liblightdm-gobject; no WebKit, no GTK). The package
  installs its xgreeters entry
  (`/usr/share/xgreeters/markhor-greeter.desktop`) but
  **never switches `greeter-session`**: enabling it is an
  administrator decision, because a broken greeter means
  no graphical login. To enable, with another greeter
  (e.g. lightdm-gtk-greeter) kept installed as fallback:

      sudo cp /usr/share/markhor/greeter/50-markhor-greeter.conf \
          /etc/lightdm/lightdm.conf.d/

  To roll back, delete that file and restart LightDM.
  Requires LightDM (which brings liblightdm-gobject-1);
  the greeter dlopens it and exits with a GREETER_FAIL log
  line if it is missing. Honest status: the auth
  conversation is unit-tested as a state machine and the
  UI is proof-rendered in --demo mode, but it has **not
  yet been proven on a real LightDM seat** — test it on a
  spare seat/VM first. The older
  `lightdm-gtk-greeter-markhor.conf` styling for the GTK
  greeter also still ships here if you prefer that.
- **xrdp** (`xrdp-markhor.ini` + `markhor-xrdp-logo.bmp`):
  merge the `ls_*` keys into `/etc/xrdp/xrdp.ini` [Globals].
  xrdp's dialog is a fixed bitmap: BMP logo and colours only.

Nothing here is applied automatically by the package; an
administrator copies/merges it deliberately.
