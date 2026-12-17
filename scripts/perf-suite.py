#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""perf-suite.py — v0.0.28 stutter measurement (owner: "screen is
stuttering way too much" over RDP).

Starts a comp-off session on Xvfb at 1920x1080 (his RDP size),
drives scripted interactions with xdotool, and reports per
interaction: CPU ms per component, present() frame count,
repaint megapixels (sum of presented surface areas — the pixels
xrdp must re-encode), and present-interval p50/p95/max + count of
intervals >50 ms (the stutter metric).

Present data comes from MARKHOR_PERF_STATS (markhor-render instrumentation).
Cleanup is PID/process-group scoped only — never name-based pkill.
Usage: perf-suite.py <label>   (binaries must be built)
Writes target/perf-<label>.json and prints a table.
"""
import json, os, shutil, signal, subprocess, sys, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LABEL = sys.argv[1] if len(sys.argv) > 1 else "run"
RUN = f"{os.getpid()}"
HOME = os.path.join(ROOT, "target", f"perf-home-{RUN}")
TMP = os.path.join(ROOT, "target", f"perf-tmp-{RUN}")
STATS = os.path.join(TMP, "presents.log")
os.makedirs(HOME + "/.config/markhor", exist_ok=True)
os.makedirs(HOME + "/.local/share/applications", exist_ok=True)
for d in ("Documents", "Pictures", "Desktop", "Downloads", "Music"):
    os.makedirs(f"{HOME}/{d}", exist_ok=True)
os.makedirs(TMP + "/run", exist_ok=True)
os.chmod(TMP + "/run", 0o700)
for i in range(60):
    open(f"{HOME}/Documents/report-{i:02d}.txt", "w").write(f"report {i}\n" * 20)
apps_src = os.path.join(ROOT, "assets/applications")
if os.path.isdir(apps_src):
    for f in os.listdir(apps_src):
        if f.endswith(".desktop"):
            shutil.copy(os.path.join(apps_src, f), HOME + "/.local/share/applications/")
COMP = os.environ.get("MARKHOR_PERF_COMP", "off")
open(HOME + "/.config/markhor/wm.toml", "w").write(f'comp_mode = "{COMP}"\n')
open(HOME + "/.config/markhor/theme.toml", "w").write('mode = "light"\n')
# Dock magnification ON for the hover interaction (owner may enable it;
# the remote profile must tame it).
open(HOME + "/.config/markhor/dock.toml", "w").write("magnification = true\n")

# free display
disp = None
for d in range(90, 100):
    if not os.path.exists(f"/tmp/.X{d}-lock"):
        disp = f":{d}"; break
assert disp, "no free display"

env = dict(os.environ)
env.update({
    "HOME": HOME, "TMPDIR": TMP, "DISPLAY": disp,
    "XDG_RUNTIME_DIR": TMP + "/run",
    "PATH": f"{ROOT}/target/debug:{ROOT}/assets/terminal:" + env["PATH"],
    "MARKHOR_PERF_STATS": STATS, "MARKHOR_SCENE_STATS": TMP + "/scene.log",
    "LIBRARY_PATH": ROOT + "/tools/lib",
})
dbus = subprocess.run(["dbus-daemon", "--session", "--fork",
                       "--print-address=1", "--print-pid=1"],
                      capture_output=True, text=True)
lines = dbus.stdout.strip().splitlines()
if len(lines) == 2:
    env["DBUS_SESSION_BUS_ADDRESS"] = lines[0]
    dbus_pid = int(lines[1])
else:
    dbus_pid = None

procs = []
def spawn(args, log=None, extra_env=None):
    e = dict(env); e.update(extra_env or {})
    out = open(log, "wb") if log else subprocess.DEVNULL
    p = subprocess.Popen(args, env=e, stdout=out, stderr=subprocess.STDOUT,
                         start_new_session=True)
    procs.append(p)
    return p

def xd(*args):
    subprocess.run(["xdotool"] + list(args), env=env,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

def descendants(root_pid):
    kids = {}
    for pid in os.listdir("/proc"):
        if not pid.isdigit():
            continue
        try:
            with open(f"/proc/{pid}/stat") as f:
                parts = f.read().rsplit(") ", 1)[1].split()
            ppid = int(parts[1])
            comm = open(f"/proc/{pid}/comm").read().strip()
            cpu = (int(parts[11]) + int(parts[12])) * 10  # ticks->ms @100Hz
            kids.setdefault(ppid, []).append((int(pid), comm, cpu))
        except Exception:
            pass
    out, stack = {}, [root_pid]
    while stack:
        cur = stack.pop()
        for pid, comm, cpu in kids.get(cur, []):
            out[pid] = (comm, cpu)
            stack.append(pid)
    return out

def cpu_snapshot(session_pid):
    snap = {}
    for pid, (comm, cpu) in descendants(session_pid).items():
        snap[comm] = snap.get(comm, 0) + cpu
    return snap

markers = []  # (label, start_ms, end_ms, cpu_before, cpu_after)
session_pid = None

def interact(label, fn, settle=0.6):
    time.sleep(0.4)
    cpu0 = cpu_snapshot(session_pid)
    t0 = int(time.time() * 1000)
    fn()
    time.sleep(settle)
    t1 = int(time.time() * 1000)
    cpu1 = cpu_snapshot(session_pid)
    markers.append((label, t0, t1, cpu0, cpu1))
    print(f"  did {label}", flush=True)

def drag(x1, y1, x2, y2, steps=40, step_ms=16):
    xd("mousemove", str(x1), str(y1)); time.sleep(0.25)
    xd("mousedown", "1")
    for i in range(1, steps + 1):
        xd("mousemove", str(int(x1 + (x2 - x1) * i / steps)),
           str(int(y1 + (y2 - y1) * i / steps)))
        time.sleep(step_ms / 1000)
    xd("mouseup", "1")

def move_path(x1, y1, x2, y2, steps=40, step_ms=16):
    for i in range(steps + 1):
        xd("mousemove", str(int(x1 + (x2 - x1) * i / steps)),
           str(int(y1 + (y2 - y1) * i / steps)))
        time.sleep(step_ms / 1000)

try:
    xv = spawn(["Xvfb", disp, "-screen", "0", "1920x1080x24"])
    time.sleep(1.0)
    slog = TMP + "/session.log"
    sess = spawn(["markhor-session"], log=slog)
    session_pid = sess.pid
    for _ in range(60):
        if os.path.exists(slog) and "SESSION_STARTED" in open(slog).read():
            break
        time.sleep(0.5)
    else:
        print(open(slog).read()[-2000:]); sys.exit("session did not start")
    time.sleep(2.0)

    spawn(["markhor-files", HOME + "/Documents"], log=TMP + "/files.log",
          extra_env={"MARKHOR_FILES_GEOMETRY": "300,180,1100,700"})
    time.sleep(2.5)

    interact("window-drag", lambda: drag(700, 166, 950, 300))
    interact("window-resize", lambda: drag(1648, 978, 1450, 830))
    # Button 4: under natural scrolling (the default) button 5
    # clamps scroll_target at 0 and the grid never moves.
    interact("files-scroll", lambda: [ (xd("mousemove", "950", "550"),
               [xd("click", "4") or time.sleep(0.05) for _ in range(12)]) ])
    interact("dock-hover-mag", lambda: move_path(650, 1048, 1270, 1048, 50, 16))
    interact("menu-open", lambda: (xd("mousemove", "90", "14"), xd("click", "1"),
                                   time.sleep(0.8), xd("key", "Escape")))
    def launchpad():
        xd("key", "super+space"); time.sleep(1.0)
        xd("type", "--delay", "60", "cal"); time.sleep(0.8)
        xd("key", "Escape")
    interact("launchpad+search", launchpad)
    def spotlight():
        xd("key", "ctrl+space"); time.sleep(1.0)
        xd("type", "--delay", "60", "report"); time.sleep(0.8)
        xd("key", "Escape")
    interact("spotlight-type", spotlight)
    def control_center():
        # CC button centre: clock ~1790..1908, Moonlight
        # 1760..1790, Control Hub 1726..1760 at 1920 wide.
        # (The old x=1765 hit Moonlight — v0.0.38 audit find.)
        xd("mousemove", "1743", "14"); xd("click", "1"); time.sleep(1.0)
        # Toggle the Focus tile (row 3 right, centre ~1815,236 at
        # 1920 wide / 352 panel) on then off: a settled toggle
        # should repaint/present only that tile (v0.0.38 scene).
        xd("mousemove", "1815", "236"); xd("click", "1"); time.sleep(0.7)
        xd("click", "1"); time.sleep(0.7)
        xd("key", "Escape")
    interact("control-center", control_center)
    def notify():
        # Two real banners (entrance + stack) then the
        # Notice Center open/close (v0.0.38 scene).
        for i in (1, 2):
            subprocess.run(["notify-send", "-t", "1600", "-a", "Perf",
                            f"Perf banner {i}", "scene migration probe"],
                           env=env, stdout=subprocess.DEVNULL,
                           stderr=subprocess.DEVNULL)
            time.sleep(0.8)
        subprocess.run(["markhorctl", "notify", "center"], env=env,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(1.0)
        xd("key", "Escape"); time.sleep(0.4)
    interact("notify", notify)
    def mission():
        xd("key", "ctrl+Up"); time.sleep(1.2); xd("key", "Escape")
    interact("mission-control", mission)
    spawn(["markhor-settings"], log=TMP + "/settings.log")
    time.sleep(2.5)
    def settings_switch():
        for y in (180, 260, 340, 420):
            xd("mousemove", "420", str(y)); xd("click", "1"); time.sleep(0.45)
    interact("settings-pages", settings_switch)
    def appearance():
        open(HOME + "/.config/markhor/theme.toml", "w").write('mode = "dark"\n')
        time.sleep(1.5)
        open(HOME + "/.config/markhor/theme.toml", "w").write('mode = "light"\n')
        time.sleep(1.5)
    interact("appearance-switch", appearance)
    interact("dock-hover", lambda: move_path(650, 1048, 1270, 1048, 50, 16))
    interact("idle-3s", lambda: time.sleep(3.0), settle=0.1)
finally:
    for p in reversed(procs):
        try:
            os.killpg(os.getpgid(p.pid), signal.SIGTERM)
        except Exception:
            pass
    time.sleep(0.5)
    for p in reversed(procs):
        try:
            os.killpg(os.getpgid(p.pid), signal.SIGKILL)
        except Exception:
            pass
    if dbus_pid:
        try: os.kill(dbus_pid, signal.SIGTERM)
        except Exception: pass

# ---- analyse ----
presents = []
if os.path.exists(STATS):
    for line in open(STATS):
        f = line.split()
        if len(f) == 5:
            w, h = int(f[3]), int(f[4])
            if 0 < w <= 4096 and 0 < h <= 4096:
                presents.append((int(f[0]), int(f[1]), w, h))

def pct(vals, q):
    if not vals: return 0
    vals = sorted(vals)
    return vals[min(len(vals) - 1, int(q * len(vals)))]

rows = []
for label, t0, t1, cpu0, cpu1 in markers:
    seg = [p for p in presents if t0 <= p[0] <= t1]
    mpx = sum(w * h for _, _, w, h in seg) / 1e6
    # frame intervals per pid (a process presenting = a frame)
    ivals = []
    by_pid = {}
    for ms, pid, w, h in seg:
        by_pid.setdefault(pid, []).append(ms)
    for pid, ts in by_pid.items():
        ts.sort()
        ivals += [b - a for a, b in zip(ts, ts[1:]) if b - a > 0]
    cpu = {k: cpu1.get(k, 0) - cpu0.get(k, 0)
           for k in set(cpu0) | set(cpu1)}
    cpu = {k: v for k, v in cpu.items() if v > 0}
    rows.append({
        "interaction": label, "wall_ms": t1 - t0,
        "frames": len(seg), "repaint_mpx": round(mpx, 2),
        "cpu_ms": cpu, "cpu_total_ms": sum(cpu.values()),
        "interval_p50": pct(ivals, 0.50), "interval_p95": pct(ivals, 0.95),
        "interval_max": max(ivals) if ivals else 0,
        "frames_over_50ms": sum(1 for i in ivals if i > 50),
    })

scene = []
sp = os.path.join(TMP, "scene.log")
if os.path.exists(sp):
    for line in open(sp):
        f = line.split()
        if len(f) >= 6:
            scene.append((int(f[0]), int(f[3]), int(f[4])))
for row, (label, t0, t1, _, _) in zip(rows, markers):
    seg = [x for x in scene if t0 <= x[0] <= t1]
    row["scene_frames"] = len(seg)
    row["scene_painted_mpx"] = round(sum(x[1] for x in seg) / 1e6, 3)
    row["scene_presented_mpx"] = round(sum(x[2] for x in seg) / 1e6, 3)
out = {"label": LABEL, "comp": COMP, "rows": rows}
path = os.path.join(ROOT, "target", f"perf-{LABEL}.json")
json.dump(out, open(path, "w"), indent=1)
print(f"\n{'interaction':<18} {'frames':>6} {'Mpx':>7} {'CPUms':>6} "
      f"{'p50':>4} {'p95':>4} {'max':>5} {'>50ms':>5}  top-cpu")
for r in rows:
    top = sorted(r["cpu_ms"].items(), key=lambda kv: -kv[1])[:3]
    print(f"{r['interaction']:<18} {r['frames']:>6} {r['repaint_mpx']:>7} "
          f"{r['cpu_total_ms']:>6} {r['interval_p50']:>4} {r['interval_p95']:>4} "
          f"{r['interval_max']:>5} {r['frames_over_50ms']:>5}  "
          + ", ".join(f"{k}={v}" for k, v in top))
print("wrote", path)
shutil.rmtree(HOME, ignore_errors=True)
shutil.rmtree(TMP, ignore_errors=True)
