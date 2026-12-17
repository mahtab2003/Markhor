# Login screens Markhor does not own (yet)

Markhor's own lock screen is fully customisable in
Settings -> Login Screen (`login.toml`). Two other login
screens exist before a session starts, and neither is
Markhor code:

- **LightDM** (`lightdm-gtk-greeter-markhor.conf`): opt-in
  greeter config - Markhor wallpaper, WhiteSur icons, Inter,
  clock, logo as default picture. The login window keeps
  your GTK theme because Markhor ships no GTK theme and no
  greeter of its own yet. Own greeter = next slice plan:
  a small X11 greeter speaking the LightDM greeter protocol
  (lightdm-gobject), reusing `markhor-core::login` layout and
  the lock renderer, packaged as a greeter session; needs a
  real LightDM test box to prove, which this slice did not have.
- **xrdp** (`xrdp-markhor.ini` + `markhor-xrdp-logo.bmp`):
  merge the `ls_*` keys into `/etc/xrdp/xrdp.ini` [Globals].
  xrdp's dialog is a fixed bitmap: BMP logo and colours only.

Nothing here is applied automatically by the package; an
administrator copies/merges it deliberately. Neither file
was tested against a live LightDM/xrdp in v0.0.249 - the keys
are the upstream-documented ones, stated plainly.
