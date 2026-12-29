#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Phase 6 Xvfb cold-launch + idle + screenshots (demo identity).

Usage: phase6-capture.py <outdir> [app,app,...]
Binaries are read from $MARKHOR_BIN_DIR (default
/dev/shm/markhor-p6/debug). Cold launch = spawn to the app's
*_READY stdout line, 3 runs light (median reported by caller),
1 run dark; idle CPU/RSS sampled over 5 s on the first light
run. Xvfb numbers are labelled as such in the report — never
owner-hardware proof.
"""
import os, subprocess, sys, time, pathlib, json

BIN = pathlib.Path(os.environ.get("MARKHOR_BIN_DIR", "/dev/shm/markhor-p6/debug"))
OUT = pathlib.Path(sys.argv[1]); OUT.mkdir(parents=True, exist_ok=True)
HOME = pathlib.Path("/tmp/p6-home-alex")
DISP = ":93"
env = dict(os.environ, DISPLAY=DISP, HOME=str(HOME), USER="alex",
           XDG_RUNTIME_DIR="/tmp/p6-run", SDL_AUDIODRIVER="dummy")
pathlib.Path("/tmp/p6-run").mkdir(exist_ok=True); os.chmod("/tmp/p6-run", 0o700)
(HOME / ".config/markhor").mkdir(parents=True, exist_ok=True)
for d in ["Documents", "Pictures", "Music"]:
    (HOME / d).mkdir(exist_ok=True)
    (HOME / d / "welcome.txt").write_text("demo\n")

xvfb = subprocess.Popen(["Xvfb", DISP, "-screen", "0", "1280x800x24"],
                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
time.sleep(1)
results = {}

def set_mode(mode):
    (HOME / ".config/markhor/theme.toml").write_text(f'mode = "{mode}"\n')

def launch(name, argv, ready, shot=None, idle=False):
    log_path = pathlib.Path(f"/tmp/p6-{name}.log")
    log = open(log_path, "wb")
    t0 = time.monotonic()
    p = subprocess.Popen(argv, env=env, stdout=log, stderr=subprocess.STDOUT)
    ready_ms = None
    while time.monotonic() - t0 < 20:
        if p.poll() is not None:
            break
        if ready in log_path.read_text(errors="ignore"):
            ready_ms = round((time.monotonic() - t0) * 1000)
            break
        time.sleep(0.01)
    time.sleep(1.5)  # first paint settle
    if shot:
        subprocess.run(["import", "-window", "root", str(OUT / shot)],
                       env=env, capture_output=True)
    idle_cpu = rss = None
    if idle and p.poll() is None:
        def stat():
            f = pathlib.Path(f"/proc/{p.pid}/stat").read_text().split()
            return int(f[13]) + int(f[14])
        a = stat(); t = time.monotonic(); time.sleep(5)
        idle_cpu = round((stat() - a) / os.sysconf("SC_CLK_TCK") /
                         (time.monotonic() - t) * 100, 2)
        for line in pathlib.Path(f"/proc/{p.pid}/status").read_text().splitlines():
            if line.startswith("VmRSS"):
                rss = int(line.split()[1]) // 1024
    if p.poll() is None:
        p.terminate()
        try: p.wait(timeout=3)
        except subprocess.TimeoutExpired: p.kill(); p.wait()
    log.close()
    return {"ready_ms": ready_ms, "idle_cpu_pct_5s": idle_cpu,
            "rss_mb": rss, "exit": p.returncode}

APPS = [
    ("settings", [str(BIN/"markhor-settings"), "--page", "appearance"], "SETTINGS_READY"),
    ("files", [str(BIN/"markhor-files"), str(HOME)], "FILES_READY"),
    ("player", [str(BIN/"markhor-player")], "PLAYER_READY"),
    ("store", [str(BIN/"markhor-store")], "STORE_READY"),
    ("greeter", [str(BIN/"markhor-greeter"), "--demo"], "GREETER_DEMO_READY"),
    ("lock", [str(BIN/"markhor-lock")], "LOCK_READY"),
]
only = sys.argv[2].split(",") if len(sys.argv) > 2 else None
for mode in ["light", "dark"]:
    set_mode(mode)
    for name, argv, ready in APPS:
        if only and name not in only:
            continue
        if not pathlib.Path(argv[0]).exists():
            results[f"{mode}-{name}"] = {"missing_binary": True}
            continue
        runs = []
        for i in range(3 if mode == "light" else 1):
            runs.append(launch(name, argv, ready,
                               shot=f"{mode}-{name}.png" if i == 0 else None,
                               idle=(mode == "light" and i == 0)))
        results[f"{mode}-{name}"] = runs
        print(mode, name, runs, flush=True)

xvfb.terminate()
(OUT / "timings.json").write_text(json.dumps(results, indent=1))
print("PHASE6_CAPTURE_OK", OUT)
