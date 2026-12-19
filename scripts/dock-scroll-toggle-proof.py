#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Dock QEMU-test proof (owner 2026-12-19, 4GB/2core):
real markhor-wm + markhor-dock + Notes + Calculator in Xvfb
1280x720, every process pinned to 2 CPUs (taskset), demo Alex.

Measures, in one session:
  1. Dock draw frames + stacking while the wheel scrolls an app
     (40 ticks): a settled Dock owes ZERO frames for app scroll,
     and no client frame may ever sit above the Dock.
  2. Idle: Dock frames and CPU jiffies over 5 s settled.
  3. Magnification sweep frame times (in-app MARKHOR_DOCK_PERF).
  4. Icon click toggle: inactive->focus, focused->minimise,
     minimised->restore (EWMH state read back each step).
  5. Right-click menu anchoring for a middle, the first and the
     last icon (MENU_GEOM card vs the Dock card top / icon centre).
  6. Screenshots (live Calendar icon included).

Usage: dock-scroll-toggle-proof.py LABEL COMP(off|on) OUTDIR [BINDIR]
Prints PROOF_* lines; --strict assertions are the default unless
DOCK_PROOF_BASELINE=1 (before-fix measurement runs).
"""
import ctypes, json, os, re, shutil, statistics, subprocess, sys, threading, time
from pathlib import Path

LABEL, COMP, OUT = sys.argv[1], sys.argv[2], Path(sys.argv[3])
REPO = Path(__file__).resolve().parent.parent
BIN = Path(sys.argv[4]) if len(sys.argv) > 4 else REPO / "target/debug"
BASELINE = os.environ.get("DOCK_PROOF_BASELINE") == "1"
OUT.mkdir(parents=True, exist_ok=True)
RUN = REPO / "target" / f"dock-scroll-proof-{os.getpid()}"
assert "dock-scroll-proof-" in RUN.name
if RUN.exists():
    shutil.rmtree(RUN)
HOME = RUN / "home"
(HOME / ".config/markhor").mkdir(parents=True)
(HOME / ".local/share/applications").mkdir(parents=True)
for d in ("Desktop", "Documents", "Downloads", "Pictures"):
    (HOME / d).mkdir()
(RUN / "run").mkdir()
for f in (REPO / "assets/applications").glob("*.desktop"):
    shutil.copy(f, HOME / ".local/share/applications" / f.name)
(HOME / ".config/markhor/dock.toml").write_text(
    'pinned = ["files", "launchpad", "markhor-notes", "markhor-calendar", '
    '"markhor-calculator", "markhor-weather", "markhor-photos", "terminal", "settings"]\n'
    "magnification = true\nshow_recents = false\n")
(HOME / ".config/markhor/wm.toml").write_text(f'comp_mode = "{COMP}"\n')
(HOME / ".config/markhor/theme.toml").write_text('mode = "dark"\n')

disp = next(f":{d}" for d in range(120, 180) if not Path(f"/tmp/.X{d}-lock").exists())
env = dict(os.environ, HOME=str(HOME), XDG_RUNTIME_DIR=str(RUN / "run"),
           DISPLAY=disp, USER="alex", HOSTNAME="markhor-demo",
           PATH=f"{BIN}:{os.environ['PATH']}", SDL_AUDIODRIVER="dummy")
os.chmod(RUN / "run", 0o700)
procs = []
def start(name, argv, extra=None):
    log = open(RUN / f"{name}.log", "wb")
    p = subprocess.Popen(["taskset", "-c", "0,1"] + argv, env={**env, **(extra or {})},
                         stdout=log, stderr=subprocess.STDOUT)
    procs.append(p); return p
def sh(*a, **kw):
    return subprocess.run(a, env=env, capture_output=True, text=True, **kw)
def xprop(win, prop):
    return sh("xprop", "-id", str(win), prop).stdout.strip()
def root_prop(prop):
    return sh("xprop", "-root", prop).stdout.strip()
def ids(s):
    return [int(x, 16) for x in re.findall(r"0x[0-9a-fA-F]+", s.split("=", 1)[-1])]
def clients():
    return [w for w in ids(root_prop("_NET_CLIENT_LIST")) if w]
def active():
    v = ids(root_prop("_NET_ACTIVE_WINDOW")); return v[0] if v else 0
def wm_class(w):
    m = re.findall(r'"([^"]+)"', xprop(w, "WM_CLASS")); return m[-1] if m else ""
def hidden(w):
    return "_NET_WM_STATE_HIDDEN" in xprop(w, "_NET_WM_STATE")
def viewable(w):
    return "IsViewable" in sh("xwininfo", "-id", str(w)).stdout
def geom(w):
    s = sh("xwininfo", "-id", str(w)).stdout
    g = lambda k: int(re.search(rf"{k}:\s+(-?\d+)", s).group(1))
    return (g("Absolute upper-left X"), g("Absolute upper-left Y"), g("Width"), g("Height"))
def centres():
    s = root_prop("_MARKHOR_DOCK_ICON_CENTERS")
    out = {}
    for line in s.split("=", 1)[-1].strip().strip('"').split("\\n"):
        parts = line.split("\\t")
        if len(parts) == 3:
            out.setdefault(parts[0], (int(parts[1]), int(parts[2])))
    return out
def click_icon(key, button=1):
    # Park away so magnification settles to the resting layout the
    # published centres describe, then move+click in one gesture.
    sh("xdotool", "mousemove", "640", "200"); time.sleep(0.6)
    x, y = centres()[key]
    sh("xdotool", "mousemove", str(x), str(y), "click", str(button))
    return x, y
def shot(name):
    root = re.search(r"Window id: (0x[0-9a-f]+)", sh("xwininfo", "-root").stdout).group(1)
    raw = RUN / "root.rgb"
    subprocess.run([str(REPO / "target/debug/examples/ovdump")], env={**env,
        "OV_ID": root, "OV_W": "1280", "OV_H": "720", "OV_OUT": str(raw)},
        capture_output=True)
    from PIL import Image
    d = raw.read_bytes(); assert len(d) == 1280 * 720 * 4, len(d)
    Image.frombytes("RGB", (1280, 720), d, "raw", "BGRX").save(OUT / name)
    print(f"SHOT {name}", flush=True)

# Fast stacking sampler over libX11 (xwininfo is far too slow to
# catch a restack that lives for a few ms).
X11 = ctypes.CDLL("libX11.so.6")
X11.XInitThreads()
X11.XOpenDisplay.restype = ctypes.c_void_p
X11.XOpenDisplay.argtypes = [ctypes.c_char_p]
X11.XDefaultRootWindow.restype = ctypes.c_ulong
X11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
X11.XQueryTree.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(ctypes.c_ulong),
    ctypes.POINTER(ctypes.c_ulong), ctypes.POINTER(ctypes.POINTER(ctypes.c_ulong)),
    ctypes.POINTER(ctypes.c_uint)]
X11.XFree.argtypes = [ctypes.c_void_p]
class Tree:
    def __init__(self):
        self.d = X11.XOpenDisplay(disp.encode()); self.root = X11.XDefaultRootWindow(self.d)
    def children(self, w):
        r, p, kids, n = (ctypes.c_ulong(), ctypes.c_ulong(),
                         ctypes.POINTER(ctypes.c_ulong)(), ctypes.c_uint())
        if not X11.XQueryTree(self.d, w, ctypes.byref(r), ctypes.byref(p),
                              ctypes.byref(kids), ctypes.byref(n)):
            return p.value, []
        out = [kids[i] for i in range(n.value)]
        if kids: X11.XFree(ctypes.cast(kids, ctypes.c_void_p))
        return p.value, out

results, failures = {}, []
def check(name, ok, detail):
    print(f"PROOF {name}: {'PASS' if ok else 'FAIL'} {detail}", flush=True)
    results[name] = detail
    if not ok and not BASELINE: failures.append(name)

try:
    xv = subprocess.Popen(["taskset", "-c", "0,1", "Xvfb", disp, "-screen", "0",
                           "1280x720x24"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    procs.append(xv); time.sleep(1)
    print(f"PROOF_ENV label={LABEL} comp={COMP} disp={disp} cpus=0,1 "
          f"load={Path('/proc/loadavg').read_text().split()[:3]} bin={BIN}", flush=True)
    start("wm", [str(BIN / "markhor-wm")]); time.sleep(2)
    perf = RUN / "dock.perf"; perf.touch()
    dock = start("dock", [str(BIN / "markhor-dock")], {"MARKHOR_DOCK_PERF": str(perf)})
    for _ in range(60):
        if "DOCK_READY" in (RUN / "dock.log").read_text(errors="ignore"): break
        time.sleep(0.5)
    start("notes", [str(BIN / "markhor-notes" if (BIN / "markhor-notes").exists() else REPO / "target/debug/markhor-notes")]); time.sleep(2.5)
    start("calc", [str(BIN / "markhor-calculator" if (BIN / "markhor-calculator").exists() else REPO / "target/debug/markhor-calculator")]); time.sleep(2.5)
    cs = {wm_class(w): w for w in clients()}
    print("PROOF_CLIENTS", {k: hex(v) for k, v in cs.items()},
          "active=", hex(active()), "centres=", centres(), flush=True)
    notes = next(w for k, w in cs.items() if "notes" in k.lower())
    calc = next(w for k, w in cs.items() if "calc" in k.lower())
    tree = Tree()
    dock_win = next(w for w in tree.children(tree.root)[1]
                    if "markhor-dock" in xprop(w, "WM_NAME"))
    frames = {tree.children(w)[0] for w in (notes, calc)}
    def perf_lines():
        return [l for l in perf.read_text().splitlines() if l.startswith("DOCK_FRAME")]
    sh("xdotool", "mousemove", "640", "200"); time.sleep(1.2)
    shot(f"{LABEL}-{COMP}-1-desktop-calendar.png")

    # --- 1. wheel scroll over the app (Notes raised first) ---
    click_icon("markhor-notes"); time.sleep(1.0)
    nx, ny, nw, nh = geom(notes)
    px, py = nx + nw // 2, min(ny + nh // 2, 560)
    sh("xdotool", "mousemove", str(px), str(py)); time.sleep(1.0)
    above, samples, stop = [0], [0], threading.Event()
    def sampler():
        t = Tree()
        while not stop.is_set():
            _, kids = t.children(t.root)  # bottom..top
            samples[0] += 1
            if dock_win in kids:
                di = kids.index(dock_win)
                if any(f in kids[di + 1:] for f in frames): above[0] += 1
            time.sleep(0.004)
    th = threading.Thread(target=sampler, daemon=True); th.start()
    f0 = len(perf_lines()); t0 = time.time()
    sh("xdotool", "click", "--repeat", "40", "--delay", "50", "5")
    time.sleep(0.6); stop.set(); th.join()
    scroll_frames = len(perf_lines()) - f0
    check("scroll-dock-frames", scroll_frames == 0,
          f"40 wheel ticks over Notes in {time.time()-t0:.1f}s -> {scroll_frames} Dock draws "
          f"(pointer {px},{py}, Notes {nx},{ny} {nw}x{nh})")
    check("scroll-stacking", above[0] == 0,
          f"client frame above Dock in {above[0]}/{samples[0]} stacking samples (4ms)")
    # Wheel over the DESKTOP too, and over the Dock itself (a wheel
    # tick on an icon must never launch/toggle it).
    sh("xdotool", "mousemove", "80", "120"); time.sleep(0.8)
    f0 = len(perf_lines())
    sh("xdotool", "click", "--repeat", "20", "--delay", "40", "5"); time.sleep(0.5)
    check("scroll-desktop-frames", len(perf_lines()) - f0 == 0,
          f"20 wheel ticks over desktop -> {len(perf_lines())-f0} Dock draws")
    click_icon("markhor-calculator"); time.sleep(1.0)  # Notes inactive: wheel must not raise it
    was_active, was_hidden = active(), hidden(notes)
    x, y = centres()["markhor-notes"]
    sh("xdotool", "mousemove", str(x), str(y)); time.sleep(0.7)
    sh("xdotool", "click", "--repeat", "10", "--delay", "60", "5"); time.sleep(0.8)
    check("wheel-on-dock-no-activate", active() == was_active and hidden(notes) == was_hidden,
          f"10 wheel ticks on Notes icon: active {hex(was_active)}->{hex(active())} "
          f"hidden {was_hidden}->{hidden(notes)}")

    # --- 2. idle ---
    sh("xdotool", "mousemove", "640", "200"); time.sleep(1.2)
    jif = lambda p: sum(int(v) for v in Path(f"/proc/{p.pid}/stat").read_text().split()[13:15])
    f0, j0 = len(perf_lines()), jif(dock); time.sleep(5)
    hz = os.sysconf("SC_CLK_TCK"); dj = jif(dock) - j0
    check("idle", len(perf_lines()) - f0 == 0 and dj <= 5,
          f"5s settled: {len(perf_lines())-f0} Dock draws, CPU {dj} jiffies "
          f"= {dj/hz/5*100:.2f}% of one core")

    # --- 3. magnification sweep ---
    sweep = REPO / "target/debug/examples/pointersweep"
    cy = centres()["markhor-notes"][1]
    xs = [v[0] for v in centres().values()]
    f0 = len(perf_lines())
    subprocess.run([str(sweep), str(min(xs)), str(max(xs)), str(cy), "2000", "120", "2"],
                   env=env, capture_output=True)
    time.sleep(0.8)
    fr = []
    for l in perf_lines()[f0:]:
        d = dict(kv.split("=", 1) for kv in l.split()[1:] if "=" in kv)
        fr.append(d)
    if len(fr) > 10:
        ts = [int(f["t_us"]) for f in fr]
        iv = [(b - a) / 1000 for a, b in zip(ts, ts[1:]) if 0 < (b - a) / 1000 < 200]
        dr = [int(f["draw_us"]) / 1000 for f in fr]
        q = lambda v, p: sorted(v)[min(len(v) - 1, int(len(v) * p))]
        active_s = sum(iv) / 1000
        check("magnification", statistics.median(iv) <= 20 and q(dr, .95) <= 16.7,
              f"{len(fr)} frames, {len(iv)/active_s:.1f} fps active, interval ms "
              f"med {statistics.median(iv):.2f} p95 {q(iv,.95):.2f} max {max(iv):.1f}; "
              f"draw ms med {statistics.median(dr):.2f} p95 {q(dr,.95):.2f} max {max(dr):.1f}; "
              f"presented med {statistics.median([int(f['presented_px']) for f in fr]):.0f}px")
    else:
        check("magnification", False, f"only {len(fr)} sweep frames")
    shot(f"{LABEL}-{COMP}-2-magnified.png")

    # --- 4. click toggle ---
    if active() != calc or hidden(calc):  # a click on the ACTIVE app would minimise it
        click_icon("markhor-calculator"); time.sleep(1.0)
    check("toggle-setup", active() == calc, f"Calculator active={hex(active())}")
    click_icon("markhor-notes"); time.sleep(1.0)
    check("toggle-focus", active() == notes and not hidden(notes) and viewable(notes),
          f"click inactive Notes -> active={hex(active())} hidden={hidden(notes)} viewable={viewable(notes)}")
    shot(f"{LABEL}-{COMP}-3-notes-focused.png")
    click_icon("markhor-notes"); time.sleep(1.2)
    check("toggle-minimise", hidden(notes) and not viewable(notes),
          f"click focused Notes -> hidden={hidden(notes)} viewable={viewable(notes)} active={hex(active())}")
    shot(f"{LABEL}-{COMP}-4-notes-minimised.png")
    click_icon("markhor-notes"); time.sleep(1.2)
    check("toggle-restore", active() == notes and not hidden(notes) and viewable(notes),
          f"click minimised Notes -> active={hex(active())} hidden={hidden(notes)} viewable={viewable(notes)}")
    shot(f"{LABEL}-{COMP}-5-notes-restored.png")

    # --- 5. menu anchoring (middle / first / last icon) ---
    # Dock card top from the published centre + resting geometry:
    # icon 48, centre sits 11+24 below the card top at the default
    # tokens; the dock also logs DOCK_MENU_ANCHOR with its own
    # computed card top when the fix is present. Prefer the log.
    for key, tag in (("markhor-calendar", "middle"), ("files", "first"), ("trash", "last")):
        log0 = (RUN / "dock.log").read_text(errors="ignore")
        ix, iy = click_icon(key, button=3); time.sleep(0.9)
        shot(f"{LABEL}-{COMP}-6-menu-{tag}.png")
        new = (RUN / "dock.log").read_text(errors="ignore")[len(log0):]
        m = re.search(r"MENU_GEOM level=0 card_x=(-?\d+) card_y=(-?\d+) card_w=(\d+) card_h=(\d+)", new)
        a = re.search(r"DOCK_MENU_ANCHOR icon_cx=(-?\d+) card_top=(-?\d+) anchor_top=(-?\d+)", new)
        if not m:
            check(f"menu-{tag}", False, f"no MENU_GEOM for {key}: {new[-300:]}")
        else:
            cx, cyy, cw, ch = map(int, m.groups())
            if a: ix = int(a.group(1))  # live (magnifying) icon centre the Dock anchored to
            card_top = int(a.group(2)) if a else iy - 35
            anchor = int(a.group(3)) if a else card_top
            gap = anchor - (cyy + ch)
            centred = abs((cx + cw // 2) - ix)
            on_screen = cx >= 0 and cyy >= 0 and cx + cw <= 1280 and cyy + ch <= 720
            # Middle icon: centred on the icon. Edge icons: clamped
            # on screen, icon still under the card's x-range.
            ok = 0 <= gap <= 16 and on_screen and (centred <= 2 if tag == "middle"
                                                    else cx - 8 <= ix <= cx + cw + 8)
            check(f"menu-{tag}", ok,
                  f"{key} icon=({ix},{iy}) menu card=({cx},{cyy} {cw}x{ch}) "
                  f"dock_card_top={card_top} anchor_top={anchor} gap_above_anchor={gap}px gap_above_dock={card_top-(cyy+ch)}px centre_off={centred}px on_screen={on_screen}")
        sh("xdotool", "key", "Escape"); time.sleep(0.6)
        sh("xdotool", "mousemove", "640", "200", "click", "1"); time.sleep(0.5)

    # Same menu with magnification SETTLED on the icon (the real
    # user path: hover, icon grows past the card top, right-click).
    sh("xdotool", "mousemove", "640", "200"); time.sleep(0.6)
    ix, iy = centres()["markhor-calendar"]
    sh("xdotool", "mousemove", str(ix), str(iy)); time.sleep(1.0)
    log0 = (RUN / "dock.log").read_text(errors="ignore")
    sh("xdotool", "click", "3"); time.sleep(0.9)
    shot(f"{LABEL}-{COMP}-7-menu-magnified.png")
    new = (RUN / "dock.log").read_text(errors="ignore")[len(log0):]
    m = re.search(r"MENU_GEOM level=0 card_x=(-?\d+) card_y=(-?\d+) card_w=(\d+) card_h=(\d+)", new)
    a = re.search(r"DOCK_MENU_ANCHOR icon_cx=(-?\d+) card_top=(-?\d+) anchor_top=(-?\d+)", new)
    if m and a:
        cx, cyy, cw, ch = map(int, m.groups()); icx, ctop, anchor = map(int, a.groups())
        check("menu-magnified", anchor < ctop and anchor - (cyy + ch) == 8 and abs(cx + cw // 2 - icx) <= 2,
              f"magnified icon_cx={icx} card_top={ctop} icon_top/anchor={anchor} "
              f"menu=({cx},{cyy} {cw}x{ch}) gap_above_icon={anchor-(cyy+ch)}px centre_off={abs(cx+cw//2-icx)}px")
    else:
        check("menu-magnified", False, f"no anchor/geom: {new[-300:]}")
    sh("xdotool", "key", "Escape"); time.sleep(0.5)

    print("PROOF_DOCK_LOG_TAIL\n" + "\n".join(
        l for l in (RUN / "dock.log").read_text(errors="ignore").splitlines()
        if any(k in l for k in ("DOCK_TOGGLE", "DOCK_MENU", "MENU_GEOM", "DOCK_READY"))))
    (OUT / f"{LABEL}-{COMP}-results.json").write_text(json.dumps(results, indent=1))
    shutil.copy(RUN / "dock.log", OUT / f"{LABEL}-{COMP}-dock.log")
    shutil.copy(RUN / "wm.log", OUT / f"{LABEL}-{COMP}-wm.log")
    print("PROOF_DONE", "FAILURES=" + ",".join(failures) if failures else "ALL PASS")
    sys.exit(1 if failures else 0)
finally:
    for p in reversed(procs):
        try: p.terminate()
        except Exception: pass
    time.sleep(0.5)
    for p in reversed(procs):
        try: p.kill()
        except Exception: pass
    if os.environ.get("DOCK_PROOF_KEEP") != "1" and RUN.exists() and "dock-scroll-proof-" in RUN.name:
        shutil.rmtree(RUN, ignore_errors=True)
