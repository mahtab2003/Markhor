#!/bin/sh
# Markhor simulated backlight: bind a writable fixture tree over
# /sys/class/backlight (this VM kernel has no virtual backlight
# device). The DE reads/writes the real sysfs path; the fixture
# files underneath are plain files owned by the trial user.
set -e
D=/var/lib/markhor-sim/backlight/sim_backlight
mkdir -p "$D"
[ -f "$D/max_brightness" ] || printf "100" > "$D/max_brightness"
[ -f "$D/brightness" ] || printf "70" > "$D/brightness"
[ -f "$D/actual_brightness" ] || printf "70" > "$D/actual_brightness"
chown -R markhor:markhor /var/lib/markhor-sim/backlight
chmod 644 "$D"/*
mountpoint -q /sys/class/backlight || mount --bind /var/lib/markhor-sim/backlight /sys/class/backlight
exit 0
