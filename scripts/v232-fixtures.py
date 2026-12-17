#!/usr/bin/env python3
# v232 proof fixtures (disclosed): stateful fakes for
# nmcli/ip/iw/gsettings/timedatectl/lpstat/lpoptions/lp/
# cancel/lpadmin/scanimage/xinput/xset/xmodmap/setxkbmap/
# powerprofilesctl/systemctl/notify-send/pkexec/usermod/
# gpasswd/xfce4-terminal. Sandbox has no NM/CUPS/libinput
# hardware; state lives in $NX232_STATE, argv log in
# $NX232_LOG. pkexec logs then execs the real argv (so
# install/tee write into the fixture lightdm/battery dirs).
import os, sys, json, subprocess

tool = os.path.basename(sys.argv[0])
args = sys.argv[1:]
state_dir = os.environ.get("NX232_STATE", "/tmp")
log = os.environ.get("NX232_LOG", "/dev/null")
with open(log, "a") as f:
    f.write(tool + " " + " ".join(args) + "\n")

def load(name, default):
    try:
        with open(os.path.join(state_dir, name)) as f:
            return json.load(f)
    except Exception:
        return default

def save(name, value):
    with open(os.path.join(state_dir, name), "w") as f:
        json.dump(value, f)

if tool == "pkexec":
    # Log (above) then run the real command.
    r = subprocess.run(args)
    sys.exit(r.returncode)

if tool == "xfce4-terminal":
    sys.exit(0)

if tool == "nmcli":
    conns = load("conns.json", [
        {"name": "HomeWiFi", "uuid": "uuid-1", "type": "802-11-wireless", "device": "wlan0", "active": True},
        {"name": "CoffeeShop", "uuid": "uuid-2", "type": "802-11-wireless", "device": "", "active": False},
        {"name": "Office VPN", "uuid": "uuid-3", "type": "vpn", "device": "", "active": False},
        {"name": "Wired", "uuid": "uuid-4", "type": "802-3-ethernet", "device": "eth0", "active": True},
    ])
    if args[:2] == ["radio", "wifi"]:
        print("enabled"); sys.exit(0)
    if args[:3] == ["-t", "-f", "NAME,UUID,TYPE,DEVICE"]:
        active_only = "--active" in args
        for c in conns:
            if active_only and not c["active"]:
                continue
            print(f"{c['name']}:{c['uuid']}:{c['type']}:{c['device']}")
        sys.exit(0)
    if args[:2] == ["-g", "802-11-wireless.mode"]:
        print("infrastructure"); sys.exit(0)
    if args[-3:] == ["device", "wifi", "list"]:
        print("yes:HomeWiFi:82:WPA2")
        print("no:CoffeeShop:55:WPA2")
        sys.exit(0)
    if args[:3] == ["device", "wifi", "rescan"]:
        sys.exit(0)
    if args[:3] == ["device", "wifi", "hotspot"]:
        ssid = args[args.index("ssid") + 1]
        conns.append({"name": ssid, "uuid": "uuid-hotspot",
                      "type": "802-11-wireless", "device": "wlan0",
                      "active": True})
        save("conns.json", conns)
        print("Hotspot active"); sys.exit(0)
    if args[:2] == ["connection", "delete"]:
        conns = [c for c in conns if c["uuid"] != args[2]]
        save("conns.json", conns); sys.exit(0)
    if args[:2] in (["connection", "up"], ["connection", "down"]):
        for c in conns:
            if c["uuid"] == args[2]:
                c["active"] = args[1] == "up"
        save("conns.json", conns); sys.exit(0)
    if args[:3] == ["device", "wifi", "connect"]:
        sys.exit(0)
    if args[:2] == ["device", "disconnect"]:
        sys.exit(0)
    sys.exit(0)

if tool == "ip":
    if args[:2] == ["-brief", "addr"]:
        print("lo UNKNOWN 127.0.0.1/8 ::1/128")
        # Real sandbox iface names vary; settings joins by
        # /sys name, so emit common ones (detail still
        # shows MAC/state from real sysfs).
        for n in os.listdir("/sys/class/net"):
            if n != "lo":
                print(f"{n} UP 192.168.1.20/24 2001:db8::5/64")
    elif args[:3] == ["route", "show", "default"]:
        print("default via 192.168.1.1 dev eth0 proto dhcp metric 100")
    sys.exit(0)

if tool == "iw":
    print("Supported interface modes:")
    print("\t * IBSS")
    print("\t * managed")
    print("\t * AP")
    sys.exit(0)

if tool == "gsettings":
    proxy = load("proxy.json", {"mode": "none", "host": "", "port": "8080"})
    if args[0] == "get":
        key = args[2]
        if key == "mode":
            print(f"'{proxy['mode']}'")
        elif key == "host":
            print(f"'{proxy['host']}'")
        elif key == "port":
            print(proxy["port"])
    elif args[0] == "set":
        key, val = args[2], args[3]
        if key == "mode":
            proxy["mode"] = val
        elif key == "host":
            proxy["host"] = val
        elif key == "port":
            proxy["port"] = val
        save("proxy.json", proxy)
    sys.exit(0)

if tool == "timedatectl":
    tz = load("tz.json", {"tz": "Asia/Karachi", "ntp": True})
    if args[:1] == ["show"]:
        prop = args[args.index("-p") + 1]
        print(tz["tz"] if prop == "Timezone" else ("yes" if tz["ntp"] else "no"))
    elif args[:1] == ["set-timezone"]:
        tz["tz"] = args[1]; save("tz.json", tz)
    elif args[:1] == ["set-ntp"]:
        tz["ntp"] = args[1] == "true"; save("tz.json", tz)
    elif args[:1] == ["set-time"]:
        with open(log, "a") as f:
            f.write("timedatectl-set-time " + args[1] + "\n")
    sys.exit(0)

if tool in ("lpstat", "lpoptions", "lp", "cancel", "lpadmin"):
    pr = load("printers.json", {
        "printers": ["Office", "PDF"],
        "default": "Office",
        "jobs": [{"id": "Office-42", "user": "mahtab", "size": "2048"}],
    })
    if tool == "lpstat":
        if args == ["-p"]:
            for p in pr["printers"]:
                print(f"printer {p} is idle. enabled since Wed")
        elif args == ["-l", "-p"]:
            for p in pr["printers"]:
                print(f"printer {p} is idle.")
                print(f"\tDescription: {p} Printer")
                print("\tLocation: Desk")
        elif args == ["-d"]:
            print(f"system default destination: {pr['default']}")
        elif args == ["-o"]:
            for j in pr["jobs"]:
                print(f"{j['id']} {j['user']} {j['size']} Wed 17 Dec 2026")
    elif tool == "lpoptions":
        pr["default"] = args[args.index("-d") + 1]
        save("printers.json", pr)
    elif tool == "lp":
        sys.stdin.read()
        pr["jobs"].append({"id": "Office-43", "user": "mahtab", "size": "512"})
        save("printers.json", pr)
        print("request id is Office-43 (1 file(s))")
    elif tool == "cancel":
        pr["jobs"] = [j for j in pr["jobs"] if j["id"] != args[0]]
        save("printers.json", pr)
    elif tool == "lpadmin":
        if "-x" in args:
            name = args[args.index("-x") + 1]
            pr["printers"] = [p for p in pr["printers"] if p != name]
        elif "-p" in args:
            name = args[args.index("-p") + 1]
            if name not in pr["printers"]:
                pr["printers"].append(name)
        save("printers.json", pr)
    sys.exit(0)

if tool == "scanimage":
    print("device `genesys:libusb:001:002' is a Canon LiDE flatbed scanner")
    sys.exit(0)

if tool == "xinput":
    mouse = load("mouse.json", {"natural": 0, "tapping": 1, "speed": 0.0})
    if args == ["list"]:
        print("⎡ Virtual core pointer\tid=2\t[master pointer (3)]")
        print("⎜   ↳ Logitech Mouse\tid=10\t[slave pointer (2)]")
    elif args[:1] == ["list-props"]:
        print("Device 'Logitech Mouse':")
        print(f"\tlibinput Natural Scrolling Enabled (285):\t{mouse['natural']}")
        print(f"\tlibinput Tapping Enabled (300):\t{mouse['tapping']}")
        print(f"\tlibinput Accel Speed (290):\t{mouse['speed']:.6f}")
        print("\tlibinput Accel Profile Enabled (288):\t1, 0")
    elif args[:1] == ["set-prop"]:
        prop, val = args[2], args[3]
        if "Natural" in prop:
            mouse["natural"] = int(val)
        elif "Tapping" in prop:
            mouse["tapping"] = int(val)
        elif "Accel Speed" in prop:
            mouse["speed"] = float(val)
        save("mouse.json", mouse)
    sys.exit(0)

if tool == "xmodmap":
    if args == ["-pke"]:
        print("keycode  66 = Caps_Lock NoSymbol Caps_Lock")
        print("keycode  37 = Control_L NoSymbol Control_L")
    sys.exit(0)

if tool == "setxkbmap":
    if args == ["-query"]:
        print("rules: evdev\nmodel: pc105\nlayout: us")
    sys.exit(0)

if tool == "powerprofilesctl":
    pp = load("pp.json", {"cur": "balanced"})
    if args == ["get"]:
        print(pp["cur"])
    elif args == ["list"]:
        for p in ["performance", "balanced", "power-saver"]:
            print(("* " if p == pp["cur"] else "  ") + p + ":")
    elif args[:1] == ["set"]:
        pp["cur"] = args[1]; save("pp.json", pp)
    sys.exit(0)

if tool == "systemctl":
    if args[:1] == ["is-active"]:
        print("active" if args[1] in ("ssh",) else "inactive")
        sys.exit(0 if args[1] in ("ssh",) else 3)
    sys.exit(0)

if tool in ("xset", "notify-send", "usermod", "gpasswd", "chfn"):
    sys.exit(0)

sys.exit(0)
