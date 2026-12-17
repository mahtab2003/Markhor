#!/bin/sh
# Markhor simulated Wi-Fi: hostapd AP on wlan0 + wpa_supplicant client on wlan1.
# Radios are mac80211_hwsim virtual devices; the "air" between them is real
# 802.11 association inside the kernel mac80211 stack.
set -e
n=0; while [ $n -lt 20 ]; do iw dev wlan0 info >/dev/null 2>&1 && iw dev wlan1 info >/dev/null 2>&1 && break; n=$((n+1)); sleep 0.5; done
ip link set wlan0 up
ip addr add 10.99.0.1/24 dev wlan0 2>/dev/null || true
pgrep -f "hostapd -B /etc/markhor-sim/hostapd.conf" >/dev/null || hostapd -B /etc/markhor-sim/hostapd.conf
ip link set wlan1 up
ip addr add 10.99.0.2/24 dev wlan1 2>/dev/null || true
pgrep -f "wpa_supplicant -B -i wlan1" >/dev/null || wpa_supplicant -B -i wlan1 -c /etc/markhor-sim/wpa.conf
exit 0
