#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""v231 proof fixtures: stateful fake host backends.

Installed by scripts/v231-proof.sh into a temp bin dir
as bluetoothctl/pactl/xrandr/udisksctl/lsblk/paplay/
systemctl/pkexec/e2label/e2fsck/resize2fs/fstrim.
State lives in $NX231_STATE (json), argv log in
$NX231_LOG. Passwords are never logged: udisksctl
unlock reads stdin and records only success/failure.
These are disclosed fixtures — the sandbox has no
Bluetooth/audio/udisks hardware. Real lsblk/df/du data
is covered separately on the VPS smoke.
"""
import json
import os
import sys
import time

STATE_DIR = os.environ.get("NX231_STATE", "/tmp/nx231-state")
LOG = os.environ.get("NX231_LOG", "/tmp/nx231-fixture.log")
os.makedirs(STATE_DIR, exist_ok=True)


def load(name, default):
    path = os.path.join(STATE_DIR, name)
    try:
        with open(path) as f:
            return json.load(f)
    except Exception:
        return default


def save(name, value):
    with open(os.path.join(STATE_DIR, name), "w") as f:
        json.dump(value, f)


def log(tool, args):
    with open(LOG, "a") as f:
        f.write(tool + " " + " ".join(args) + "\n")


BT_DEFAULT = {
    "powered": True, "discoverable": False, "pairable": True,
    "devices": {
        "AA:BB:CC:DD:EE:01": {"name": "WH-1000XM4", "paired": True,
                              "connected": True, "trusted": True,
                              "icon": "audio-headphones", "battery": 80},
        "AA:BB:CC:DD:EE:02": {"name": "Magic Keyboard", "paired": True,
                              "connected": False, "trusted": False,
                              "icon": "input-keyboard", "battery": None},
    },
}


def bluetoothctl(args):
    st = load("bt.json", BT_DEFAULT)
    log("bluetoothctl", args)
    if args == ["show"]:
        print("Controller 00:11:22:33:44:55 (public)")
        print("\tAlias: markhor-demo")
        print("\tPowered: %s" % ("yes" if st["powered"] else "no"))
        print("\tDiscoverable: %s" % ("yes" if st["discoverable"] else "no"))
        print("\tPairable: %s" % ("yes" if st["pairable"] else "no"))
    elif args == ["devices"]:
        for mac, d in st["devices"].items():
            print("Device %s %s" % (mac, d["name"]))
    elif len(args) == 2 and args[0] == "info":
        d = st["devices"].get(args[1])
        if not d:
            print("Device %s not available" % args[1])
            return 1
        print("Device %s (public)" % args[1])
        print("\tName: %s" % d["name"])
        print("\tPaired: %s" % ("yes" if d["paired"] else "no"))
        print("\tTrusted: %s" % ("yes" if d["trusted"] else "no"))
        print("\tConnected: %s" % ("yes" if d["connected"] else "no"))
        print("\tIcon: %s" % d["icon"])
        if d.get("battery") is not None:
            print("\tBattery Percentage: 0x%02x (%d)"
                  % (d["battery"], d["battery"]))
    elif len(args) == 2 and args[0] == "power":
        st["powered"] = args[1] == "on"
        print("Changing power %s succeeded" % args[1])
    elif len(args) == 2 and args[0] == "discoverable":
        st["discoverable"] = args[1] == "on"
        print("Changing discoverable %s succeeded" % args[1])
    elif len(args) == 2 and args[0] == "pairable":
        st["pairable"] = args[1] == "on"
        print("Changing pairable %s succeeded" % args[1])
    elif "scan" in args:
        # Slow on purpose: proves async dispatch (UI
        # stays responsive while this blocks).
        time.sleep(3)
        st["devices"]["AA:BB:CC:DD:EE:03"] = {
            "name": "JBL Flip 6", "paired": False, "connected": False,
            "trusted": False, "icon": "audio-speakers", "battery": None}
        print("Discovery started")
        print("[NEW] Device AA:BB:CC:DD:EE:03 JBL Flip 6")
    elif len(args) == 2 and args[0] in ("trust", "untrust"):
        d = st["devices"].get(args[1])
        if d:
            d["trusted"] = args[0] == "trust"
        print("Changing %s succeeded" % args[0])
    elif len(args) == 2 and args[0] == "remove":
        st["devices"].pop(args[1], None)
        print("Device has been removed")
    elif len(args) == 2 and args[0] == "pair":
        d = st["devices"].get(args[1])
        if d:
            d["paired"] = True
        print("Pairing successful")
    elif len(args) == 2 and args[0] == "connect":
        d = st["devices"].get(args[1])
        if d:
            d["connected"] = True
        print("Connection successful")
    elif len(args) == 2 and args[0] == "disconnect":
        d = st["devices"].get(args[1])
        if d:
            d["connected"] = False
        print("Successful disconnected")
    else:
        print("fixture: unhandled bluetoothctl %s" % args)
        return 1
    save("bt.json", st)
    return 0


PA_DEFAULT = {
    "volume": 50, "muted": False, "balance": [50, 50],
    "default_sink": "alsa_output.pci.analog-stereo",
    "sink_port": "analog-output-speaker",
    "input_volume": 70, "input_muted": False,
    "default_source": "alsa_input.pci.analog-stereo",
    "source_port": "analog-input-internal-mic",
    "app_volume": 80, "app_muted": False,
}

SINKS = """Sink #1
\tState: RUNNING
\tName: alsa_output.pci.analog-stereo
\tDescription: Built-in Audio Analog Stereo
\tMute: {muted}
\tVolume: front-left: 32768 /  {l}% / -18.06 dB,   front-right: 32768 /  {r}% / -18.06 dB
\tPorts:
\t\tanalog-output-speaker: Speakers (priority: 10000, available)
\t\tanalog-output-headphones: Headphones (priority: 9000, available)
\tActive Port: {port}
Sink #2
\tState: SUSPENDED
\tName: bluez_sink.AA_BB_CC_DD_EE_01.a2dp_sink
\tDescription: WH-1000XM4
\tMute: no
\tVolume: front-left: 26214 /  40% / -23.88 dB,   front-right: 26214 /  40% / -23.88 dB
\tActive Port: headset-output
"""

SOURCES = """Source #1
\tState: RUNNING
\tName: alsa_input.pci.analog-stereo
\tDescription: Built-in Audio Analog Stereo
\tMute: {muted}
\tVolume: front-left: 45875 /  {v}% / -9.03 dB,   front-right: 45875 /  {v}% / -9.03 dB
\tPorts:
\t\tanalog-input-internal-mic: Internal Microphone (priority: 8900, available)
\t\tanalog-input-headset-mic: Headset Microphone (priority: 8800, not available)
\tActive Port: {port}
Source #2
\tState: SUSPENDED
\tName: alsa_output.pci.analog-stereo.monitor
\tDescription: Monitor of Built-in Audio Analog Stereo
\tMute: no
\tVolume: front-left: 65536 / 100% / 0.00 dB
"""

SINK_INPUTS = """Sink Input #42
\tDriver: protocol-native.c
\tMute: {muted}
\tVolume: front-left: 52428 /  {v}% / -5.81 dB,   front-right: 52428 /  {v}% / -5.81 dB
\tProperties:
\t\tapplication.name = "Firefox"
"""


def pactl(args):
    st = load("pa.json", PA_DEFAULT)
    log("pactl", args)
    a = " ".join(args)
    if a == "get-sink-volume @DEFAULT_SINK@":
        l, r = st["balance"]
        print("Volume: front-left: 32768 /  %d%% / -18.06 dB,   "
              "front-right: 32768 /  %d%% / -18.06 dB" % (l, r))
    elif a == "get-sink-mute @DEFAULT_SINK@":
        print("Mute: %s" % ("yes" if st["muted"] else "no"))
    elif a == "get-default-sink":
        print(st["default_sink"])
    elif a == "get-default-source":
        print(st["default_source"])
    elif a == "get-source-volume @DEFAULT_SOURCE@":
        print("Volume: front-left: 45875 /  %d%% / -9.03 dB"
              % st["input_volume"])
    elif a == "get-source-mute @DEFAULT_SOURCE@":
        print("Mute: %s" % ("yes" if st["input_muted"] else "no"))
    elif a == "list sinks":
        print(SINKS.format(muted="yes" if st["muted"] else "no",
                           l=st["balance"][0], r=st["balance"][1],
                           port=st["sink_port"]))
    elif a == "list sources":
        print(SOURCES.format(muted="yes" if st["input_muted"] else "no",
                             v=st["input_volume"], port=st["source_port"]))
    elif a == "list sink-inputs":
        print(SINK_INPUTS.format(
            muted="yes" if st["app_muted"] else "no", v=st["app_volume"]))
    elif a == "list short sinks":
        print("1\talsa_output.pci.analog-stereo\tmodule-alsa-card.c")
        print("2\tbluez_sink.AA_BB_CC_DD_EE_01.a2dp_sink\tmodule-bluez5-device.c")
    elif args[:2] == ["set-sink-volume", "@DEFAULT_SINK@"]:
        if len(args) == 3:
            st["volume"] = int(args[2].rstrip("%"))
            st["balance"] = [st["volume"], st["volume"]]
        else:
            st["balance"] = [int(args[2].rstrip("%")),
                             int(args[3].rstrip("%"))]
            st["volume"] = max(st["balance"])
    elif args[:2] == ["set-source-volume", "@DEFAULT_SOURCE@"]:
        st["input_volume"] = int(args[2].rstrip("%"))
    elif args[:2] == ["set-sink-mute", "@DEFAULT_SINK@"]:
        st["muted"] = args[2] == "1"
    elif args[:2] == ["set-source-mute", "@DEFAULT_SOURCE@"]:
        st["input_muted"] = args[2] == "1"
    elif args[0] == "set-default-sink":
        st["default_sink"] = args[1]
    elif args[0] == "set-default-source":
        st["default_source"] = args[1]
    elif args[0] == "set-sink-port":
        st["sink_port"] = args[2]
    elif args[0] == "set-source-port":
        st["source_port"] = args[2]
    elif args[0] == "set-sink-input-volume":
        st["app_volume"] = int(args[2].rstrip("%"))
    elif args[0] == "set-sink-input-mute":
        st["app_muted"] = args[2] == "1"
    else:
        print("fixture: unhandled pactl %s" % a)
        return 1
    save("pa.json", st)
    return 0


XR_DEFAULT = {
    "primary": "Virtual-1",
    "outputs": {
        "Virtual-1": {"mode": "1280x720", "rate": 60, "pos": [0, 0],
                      "rotation": "normal",
                      "modes": {"1280x720": [60], "1920x1080": [60, 30]}},
        "HDMI-1": {"mode": "1920x1080", "rate": 144, "pos": [1280, 0],
                   "rotation": "normal",
                   "modes": {"1920x1080": [144, 60], "1280x720": [60]}},
    },
}


def xrandr(args):
    st = load("xr.json", XR_DEFAULT)
    log("xrandr", args)
    if "--query" in args or not args:
        print("Screen 0: minimum 8 x 8, current 3200 x 1080, "
              "maximum 32767 x 32767")
        for name, o in st["outputs"].items():
            w, h = o["mode"].split("x")
            rot = "" if o["rotation"] == "normal" else " " + o["rotation"]
            print("%s connected%s %sx%s+%d+%d%s (normal left inverted "
                  "right x axis y axis) 527mm x 296mm"
                  % (name, " primary" if st["primary"] == name else "",
                     w, h, o["pos"][0], o["pos"][1], rot))
            for mode, rates in o["modes"].items():
                cells = []
                for r in rates:
                    mark = "*+" if (mode == o["mode"] and r == o["rate"]) else ""
                    cells.append("%.2f%s" % (r, mark))
                print("   %s      %s" % (mode, "  ".join(cells)))
        print("DP-1 disconnected (normal left inverted right x axis y axis)")
        save("xr.json", st)
        return 0
    # Apply: --output NAME [--mode M] [--rate R] [--rotate R]
    #        [--primary] [--same-as/--right-of/... OTHER]
    #        [--pos XxY] [--scale SxS]
    i = 0
    cur = None
    while i < len(args):
        tok = args[i]
        if tok == "--output":
            cur = args[i + 1]
            i += 2
        elif tok == "--mode" and cur:
            st["outputs"][cur]["mode"] = args[i + 1]
            i += 2
        elif tok == "--rate" and cur:
            st["outputs"][cur]["rate"] = int(float(args[i + 1]))
            i += 2
        elif tok == "--rotate" and cur:
            st["outputs"][cur]["rotation"] = args[i + 1]
            i += 2
        elif tok == "--primary" and cur:
            st["primary"] = cur
            i += 1
        elif tok in ("--same-as", "--right-of", "--left-of",
                     "--above", "--below") and cur:
            other = st["outputs"][args[i + 1]]
            ow = int(other["mode"].split("x")[0])
            oh = int(other["mode"].split("x")[1])
            if tok == "--same-as":
                st["outputs"][cur]["pos"] = list(other["pos"])
            elif tok == "--right-of":
                st["outputs"][cur]["pos"] = [other["pos"][0] + ow,
                                             other["pos"][1]]
            elif tok == "--left-of":
                w = int(st["outputs"][cur]["mode"].split("x")[0])
                st["outputs"][cur]["pos"] = [other["pos"][0] - w,
                                             other["pos"][1]]
            elif tok == "--above":
                h = int(st["outputs"][cur]["mode"].split("x")[1])
                st["outputs"][cur]["pos"] = [other["pos"][0],
                                             other["pos"][1] - h]
            else:
                st["outputs"][cur]["pos"] = [other["pos"][0],
                                             other["pos"][1] + oh]
            i += 2
        elif tok == "--pos" and cur:
            x, y = args[i + 1].split("x")
            st["outputs"][cur]["pos"] = [int(x), int(y)]
            i += 2
        elif tok == "--scale":
            i += 2
        else:
            i += 1
    save("xr.json", st)
    return 0


LSBLK = {
    "blockdevices": [
        {"name": "sda", "size": 500107862016, "type": "disk",
         "fstype": None, "mountpoint": None, "fsuse%": None,
         "fsavail": None, "fsused": None, "model": "Samsung SSD 970",
         "label": None, "partlabel": None, "tran": "nvme",
         "rota": False, "rm": False, "uuid": None,
         "serial": "S5GXNX0M123456", "vendor": "Samsung",
         "children": [
             {"name": "sda1", "size": 1073741824, "type": "part",
              "fstype": "vfat", "mountpoint": "/boot/efi",
              "fsuse%": "12%", "fsavail": 943718400,
              "fsused": 130023424, "model": None, "label": "EFI",
              "partlabel": "EFI System", "tran": None, "rota": False,
              "rm": False, "uuid": "1234-ABCD", "serial": None,
              "vendor": None},
             {"name": "sda2", "size": 498000000000, "type": "part",
              "fstype": "ext4", "mountpoint": "/", "fsuse%": "42%",
              "fsavail": 288000000000, "fsused": 209000000000,
              "model": None, "label": "System", "partlabel": None,
              "tran": None, "rota": False, "rm": False,
              "uuid": "11111111-2222-3333-4444-555555555555",
              "serial": None, "vendor": None},
             {"name": "sda3", "size": 2000000000, "type": "part",
              "fstype": "crypto_LUKS", "mountpoint": None,
              "fsuse%": None, "fsavail": None, "fsused": None,
              "model": None, "label": None, "partlabel": "vault",
              "tran": None, "rota": False, "rm": False, "uuid": None,
              "serial": None, "vendor": None},
         ]},
        {"name": "sdb", "size": 32000000000, "type": "disk",
         "fstype": None, "mountpoint": None, "fsuse%": None,
         "fsavail": None, "fsused": None, "model": "SanDisk Ultra",
         "label": None, "partlabel": None, "tran": "usb",
         "rota": True, "rm": True, "uuid": None,
         "serial": "4C530001230", "vendor": "SanDisk",
         "children": [
             {"name": "sdb1", "size": 31900000000, "type": "part",
              "fstype": "vfat", "mountpoint": None, "fsuse%": None,
              "fsavail": None, "fsused": None, "model": None,
              "label": "BACKUP", "partlabel": None, "tran": None,
              "rota": True, "rm": True, "uuid": "ABCD-1234",
              "serial": None, "vendor": None},
         ]},
    ]
}


def lsblk(args):
    log("lsblk", args)
    print(json.dumps(LSBLK))
    return 0


def udisksctl(args):
    log("udisksctl", args)
    if args[:1] == ["info"]:
        dev = args[-1]
        print("/org/freedesktop/UDisks2/block_devices/%s:"
              % dev.rsplit("/", 1)[-1])
        print("  org.freedesktop.UDisks2.Drive.Ata:")
        if dev == "/dev/sda":
            print("    SmartEnabled:                   true")
            print("    SmartFailing:                   false")
            print("    SmartTemperature:               313")
            print("    SmartPowerOnSeconds:            360000")
            print("    SmartNumAttributesFailing:      0")
        else:
            print("    SmartEnabled:                   false")
        return 0
    if args[:1] == ["unlock"]:
        pw = sys.stdin.read()
        ok = pw == "fixture-pass"
        with open(LOG, "a") as f:
            f.write("udisksctl unlock-result %s\n"
                    % ("ok" if ok else "bad-passphrase"))
        if ok:
            print("Unlocked %s as /dev/dm-0." % args[2])
            return 0
        print("Error unlocking: bad passphrase", file=sys.stderr)
        return 1
    if args[:1] in (["mount"], ["unmount"], ["power-off"], ["lock"]):
        print("%s %s done" % (args[0], args[-1]))
        return 0
    print("fixture: unhandled udisksctl %s" % args)
    return 1


def simple(tool):
    def run(args):
        log(tool, args)
        if tool == "systemctl" and args == ["is-enabled", "fstrim.timer"]:
            print("enabled")
        if tool in ("e2fsck", "fsck.fat"):
            print("%s: clean, 123456/30507008 files" % args[-1])
        if tool == "fstrim":
            print("/: 12 GiB (12884901888 bytes) trimmed")
        return 0
    return run


def pkexec(args):
    log("pkexec", args)
    if not args:
        return 1
    import subprocess
    return subprocess.call(args)


TOOLS = {
    "bluetoothctl": bluetoothctl,
    "pactl": pactl,
    "xrandr": xrandr,
    "lsblk": lsblk,
    "udisksctl": udisksctl,
    "pkexec": pkexec,
    "paplay": simple("paplay"),
    "systemctl": simple("systemctl"),
    "e2label": simple("e2label"),
    "e2fsck": simple("e2fsck"),
    "fsck.fat": simple("fsck.fat"),
    "resize2fs": simple("resize2fs"),
    "fstrim": simple("fstrim"),
}

if __name__ == "__main__":
    tool = os.path.basename(sys.argv[0])
    fn = TOOLS.get(tool)
    if fn is None:
        print("fixture: unknown tool %s" % tool, file=sys.stderr)
        sys.exit(1)
    sys.exit(fn(sys.argv[1:]))
