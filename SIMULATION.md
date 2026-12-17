# Simulated hardware on the VPS trial box (Item O)

Owner's order (2026-12-09): *"once all done, add simulated components
like sound / bluetooth / wifi / battery and other stuff to vps server
for testing."* Implemented 2026-12-09/10 on the Ubuntu VPS
(`ubuntu@<test-vps>`, kernel 7.0.0-1013-oracle, 952 MB RAM)
after v0.0.12 was delivered. The goal: in the owner's RDP trial
session, Markhor's hardware surfaces (Control Hub tiles, Settings
pages) show **live simulated state whose controls genuinely act on
something** — no faked UI anywhere; every device below is either a
real kernel subsystem, a real userspace service, or a plainly
labelled fixture file at the real sysfs path.

Proof: a scripted Markhor session as the trial user on the VPS
(`scripts/sim-hardware-proof.sh`, Xvfb + the real session stack).
Every file installed on the VPS for the simulation is archived in
`scripts/sim/` under its installed name (the two `markhor-sim.conf`
files are prefixed `modules-load-` / `modprobe-` there), so the
whole setup can be rebuilt from the repo alone. The Wi-Fi unit was
additionally restart-verified: killing both daemons and running
`systemctl restart markhor-sim-wifi.service` rebuilt the AP +
association from nothing (wpa_state COMPLETED).
Screenshots in `docs/screenshots/item-o/`; the DE's own probe report
(`markhor-control` with no arguments) taken in that session is
`docs/screenshots/item-o/sim-probe-before.json` — all five devices
`available`. Every screenshot was inspected by eye.

## Per device

### Battery — KERNEL level (`test_power`)
- Kernel module `test_power` creates real power supplies
  `test_ac`, `test_battery`, `test_usb` in `/sys/class/power_supply`.
  Markhor's probe reads `test_battery` (type/capacity/status) exactly
  as it would a laptop battery.
- Change its state (as the trial user — the boot service below
  chmods the parameter files for him):
  - `markhor-sim-battery` — show current charge/status
  - `markhor-sim-battery 87 charging` — set 87 %, Charging
  - `markhor-sim-battery 50 discharging` — resting state used here
  (Underneath: writes to `/sys/module/test_power/parameters/
  battery_capacity` and `.../battery_status`; sysfs reflects them
  immediately — the Settings → Battery page and the panel indicator
  follow, both seen in the proof screenshots.)
- Persistence: module via `/etc/modules-load.d/markhor-sim.conf`;
  parameter permissions via `markhor-sim-battery.service`.

### Wi-Fi — KERNEL level (`mac80211_hwsim`)
- Kernel module `mac80211_hwsim` with `radios=2`
  (`/etc/modprobe.d/markhor-sim.conf`) creates two real 802.11 radios,
  `wlan0`/`wlan1`. `markhor-sim-wifi.service` brings up a complete
  simulated WLAN at boot: **hostapd** runs an open AP `markhor-sim`
  on wlan0 (10.99.0.1/24) and **wpa_supplicant** associates wlan1
  (10.99.0.2/24) to it. The association is a genuine mac80211
  association — `/proc/net/wireless` reports link quality 70,
  level −30 dBm; `wpa_cli -p /run/wpa_sim status` shows
  `wpa_state=COMPLETED`.
- Markhor's probe (no NetworkManager on this box, by design) reports
  it truthfully as host-managed: "Connected interface wlan1 (up) —
  Managed by the host".
- Change its state: `sudo wpa_cli -p /run/wpa_sim disconnect` /
  `reconnect`. Observed DE behaviour on disconnect: wlan1 drops out
  of `/proc/net/wireless`, so the probe falls through to the other
  wireless interface and reports the AP radio instead ("Connected
  interface wlan0 (up)", "Network: markhor-sim") — the before/after
  pair is in the proof set. Reconnect restores wlan1.
- **Known quirk (simulation-only):** the SSID line is missing for
  the *client* radio. Markhor reads the SSID from `iw dev <iface>
  info`; for a managed interface associated through wpa_supplicant's
  external SME, this kernel does not report the SSID attribute via
  GET_INTERFACE (it *is* reported for the AP interface, and via
  `iw dev wlan1 link`). On real hardware/drivers `iw info` reports
  the SSID normally. Documented, not patched over.

### Bluetooth — KERNEL level (`hci_vhci` + HCI emulator)
- Kernel module `hci_vhci` provides `/dev/vhci`. BlueZ's `btvirt`
  emulator is **not shipped** in Ubuntu 24.04's bluez package, so a
  minimal purpose-built emulator stands in for it:
  `/usr/local/sbin/markhor-sim-btvirt.py` (service
  `markhor-sim-btvirt.service`) opens `/dev/vhci`, which makes a
  real `hci0` appear in `/sys/class/bluetooth`, and answers the HCI
  init command set truthfully (version, features, supported
  commands, BD_ADDR `00:1A:7D:DA:71:13`, buffers, stored-link-key
  counts, …). It is deliberately BR/EDR-only: the LMP feature mask
  leaves the LE bits clear, an honest description of what the
  emulator implements.
- The real `bluetoothd` (bluez 5.72, `bluetooth.service`) manages
  the controller through the kernel mgmt interface exactly as it
  would real hardware: `bluetoothctl show` → `Powered: yes`, and
  `bluetoothctl power off|on` genuinely cycles it — the Settings →
  Bluetooth page follows ("Powered: no" screenshot in the proof
  set).
- Change its state: `bluetoothctl power off` / `power on`.

### Sound — USERSPACE-REAL (PulseAudio null sink)
- Packages `pulseaudio` + `pulseaudio-utils`. Drop-in
  `/etc/pulse/default.pa.d/90-markhor-sim.pa` loads
  `module-null-sink sink_name=markhor_sim` (description
  "Simulated_Output") and makes it the default sink in every
  PulseAudio instance on this box; its monitor source serves as
  the input side. `/etc/pulse/daemon.conf.d/90-markhor-sim.conf`
  sets `exit-idle-time=-1` so the per-user daemon (and the sink's
  volume) survives for the length of a desktop session.
- Markhor's probe (`pactl get-sink-volume @DEFAULT_SINK@`) and the
  Settings → Sound Volume −/+ buttons act on this sink for real:
  in the proof, the button moved the volume 30 % → 35 % (verified
  by an independent `pactl` read). Resting volume was reset to
  50 % after the proof.
- **Bug found by this proof — fixed in v0.0.13:** the Settings
  volume buttons sent pactl the suffix form `"5%+"/"5%-"`, which
  pactl rejects (`Invalid volume specification`, exit 1) — on any
  machine with a real audio server the buttons silently did
  nothing (on machines without one they never render at all, which
  is why the sandbox gates never saw it). v0.0.13 sends `"+5%"/
  "-5%"` and only claims success when pactl exits 0.

### Brightness — FIXTURE level (bind mount at the real path)
- This kernel has no virtual backlight device (no module in
  `drivers/video/backlight` can create one without hardware), so
  brightness is the one fixture-level device — implemented at the
  operating-system level, not in DE code: a plain directory
  `/var/lib/markhor-sim/backlight/sim_backlight/` containing
  `brightness`, `max_brightness`, `actual_brightness` is
  bind-mounted over `/sys/class/backlight` by
  `markhor-sim-backlight.service`. Markhor reads and writes the real
  sysfs path; because the files are owned by the trial user, the
  probe's writability check passes and the Displays page reports
  "Backlight: sim_backlight at N%" with no "controlled by host"
  suffix.
- Change its state: `markhor-sim-brightness` (show) /
  `markhor-sim-brightness 35` (set). Resting value 70.

## Everything installed / changed on the VPS (complete record)

- **Packages installed (apt):** `pulseaudio pulseaudio-utils bluez
  iw wpasupplicant hostapd netpbm rfkill` (plus their dependencies).
  `netpbm` is proof tooling only (xwd → PNG conversion).
- **Kernel modules** (loaded now + at boot via
  `/etc/modules-load.d/markhor-sim.conf`): `test_power`,
  `mac80211_hwsim` (`options mac80211_hwsim radios=2` in
  `/etc/modprobe.d/markhor-sim.conf`), `hci_vhci`.
- **Systemd services added + enabled:** `markhor-sim-wifi.service`,
  `markhor-sim-btvirt.service`, `markhor-sim-battery.service`,
  `markhor-sim-backlight.service`; `bluetooth.service` enabled
  (shipped by bluez, previously disabled/absent).
- **Files added:** `/etc/markhor-sim/hostapd.conf`,
  `/etc/markhor-sim/wpa.conf`, `/usr/local/sbin/markhor-sim-wifi.sh`,
  `/usr/local/sbin/markhor-sim-btvirt.py`,
  `/usr/local/sbin/markhor-sim-backlight.sh`,
  `/usr/local/bin/markhor-sim-battery`,
  `/usr/local/bin/markhor-sim-brightness`,
  `/etc/pulse/default.pa.d/90-markhor-sim.pa`,
  `/etc/pulse/daemon.conf.d/90-markhor-sim.conf`,
  `/var/lib/markhor-sim/backlight/…`.
- **Untouched, verified after the work:** xrdp listening on 3389
  with its INPUT allow rule; the WireGuard hub; everything else on
  the box. The owner's RDP session was logged out throughout; the
  proof session was fully torn down (zero leftover trial-user
  processes) and Markhor 0.0.13 was installed in place — it takes
  effect at his next login, like every previous release.
- **RAM:** the always-on simulation daemons are bluetoothd,
  hostapd, wpa_supplicant and the Python emulator — a few MB each;
  the box sat at ~294 MB used / ~657 MB available after teardown,
  its pre-work baseline. PulseAudio runs only inside a session.
- **Reboot note:** all of the above is configured to restore at
  boot (modules-load.d, enabled services, config files). It was
  **not** reboot-verified: no reboot happens without the owner's
  order (a newer kernel, 7.0.0-1020, is pending on this box; the
  three modules are part of the kernel packages and exist for it
  too).

## Removing it all

```sh
sudo systemctl disable --now markhor-sim-wifi.service \
  markhor-sim-btvirt.service markhor-sim-battery.service \
  markhor-sim-backlight.service bluetooth.service
sudo rm /etc/systemd/system/markhor-sim-*.service
sudo rm /etc/modules-load.d/markhor-sim.conf /etc/modprobe.d/markhor-sim.conf
sudo rm -rf /etc/markhor-sim /var/lib/markhor-sim
sudo rm /usr/local/sbin/markhor-sim-* /usr/local/bin/markhor-sim-*
sudo rm /etc/pulse/default.pa.d/90-markhor-sim.pa \
        /etc/pulse/daemon.conf.d/90-markhor-sim.conf
sudo apt-get remove pulseaudio pulseaudio-utils bluez iw \
  wpasupplicant hostapd netpbm rfkill   # optional; they are inert without the units
sudo systemctl daemon-reload
# modules unload at the next reboot (or: sudo modprobe -r mac80211_hwsim hci_vhci test_power)
```
