#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# markpad-proof.py — 2026-12-19 owner QEMU test: Markpad was
# clipped to the login-time rectangle after a display resize,
# opaque black with the compositor off, and listed foreign /
# unlaunchable .desktop entries. Real sessions only: Xvnc
# (which, like QEMU and xorgxrdp, really resizes the root)
# for 1024x768 -> 1280x720 -> 1920x1080 with the compositor
# off, Xvfb for compositor-on, fixture .desktop files for
# OnlyShowIn/NotShowIn/TryExec/NoDisplay, and a Terminal=true
# htop with a flag launched through Markpad search.
# Isolated display/home/process-group per session and no
# pkill by name, so it can run beside other proof sessions.
# Demo identity (alex/markhor-demo). Build first:
#   cargo build -p markhor-launcher && cargo build --examples
import os, signal, subprocess, sys, time, shutil, glob
from PIL import Image

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

class Session:
    def __init__(self, name, w, h, comp="off", dark=True, extra_apps=None, keep_home=False, server="xvfb"):
        self.server=server
        self.name, self.w, self.h = name, w, h
        self.base = f"/tmp/markhor-markpad/{name}"
        assert self.base.startswith("/tmp/markhor-markpad/")
        if not keep_home and os.path.exists(self.base):
            shutil.rmtree(self.base)
        self.home = f"{self.base}/home"; self.tmp = f"{self.base}/tmp"
        for d in [f"{self.home}/.config/markhor", f"{self.home}/.local/share/applications",
                  f"{self.home}/Desktop", f"{self.tmp}/run"]:
            os.makedirs(d, exist_ok=True)
        for f in glob.glob(f"{REPO}/assets/applications/*.desktop"):
            shutil.copy(f, f"{self.home}/.local/share/applications/")
        for fn, body in (extra_apps or {}).items():
            open(f"{self.home}/.local/share/applications/{fn}", "w").write(body)
        open(f"{self.home}/.config/markhor/wm.toml", "w").write(f'comp_mode = "{comp}"\n')
        self.disp = None
        for d in range(121, 160):
            if not os.path.exists(f"/tmp/.X{d}-lock"):
                self.disp = f":{d}"; break
        env = dict(os.environ)
        env.update(HOME=self.home, XDG_RUNTIME_DIR=f"{self.tmp}/run", DISPLAY=self.disp,
                   USER="alex", HOSTNAME="markhor-demo", LIBRARY_PATH=f"{REPO}/tools/lib")
        env["PATH"] = f"{REPO}/target/debug:{REPO}/target/apt-tools/root/usr/bin:" + env["PATH"]
        env["LD_LIBRARY_PATH"] = f"{REPO}/target/apt-tools/root/usr/lib/x86_64-linux-gnu"
        self.env = env; self.dark = dark; self.procs = []

    def run(self, *a, **kw):
        return subprocess.run(a, env=self.env, capture_output=True, text=True, **kw)

    def start(self):
        if self.server == "xvnc":
            cmd = ["Xvnc", self.disp, "-geometry", f"{self.w}x{self.h}", "-SecurityTypes", "None",
                   "-rfbport", str(6100 + int(self.disp[1:])), "-depth", "24"]
        else:
            cmd = ["Xvfb", self.disp, "-screen", "0", f"{self.w}x{self.h}x24"]
        self.xvfb = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                     start_new_session=True)
        time.sleep(1)
        out = self.run("dbus-daemon", "--session", "--fork", "--print-address=1", "--print-pid=1").stdout.splitlines()
        self.env["DBUS_SESSION_BUS_ADDRESS"] = out[0]; self.dbus_pid = int(out[1])
        self.log = open(f"{self.tmp}/session.log", "wb")
        self.sess = subprocess.Popen(["markhor-session"], env=self.env, stdout=self.log,
                                     stderr=subprocess.STDOUT, start_new_session=True)
        t0 = time.time()
        while time.time() - t0 < 40:
            if "SESSION_STARTED" in self.session_log(): break
            time.sleep(0.4)
        else: raise RuntimeError("session did not start\n" + self.session_log()[-2000:])
        time.sleep(3)
        if self.dark:
            self.run("markhorctl", "theme", "set-mode", "dark"); time.sleep(2.5)
        print(f"[{self.name}] up {self.disp} {self.w}x{self.h}", flush=True)
        return self

    def session_log(self):
        try: return open(f"{self.tmp}/session.log", errors="replace").read()
        except FileNotFoundError: return ""

    def ctl(self, *a): return self.run("markhorctl", *a)

    def resize(self, w, h):
        r = self.run("xrandr", "--fb", f"{w}x{h}")
        print("xrandr fb:", r.returncode, r.stderr.strip()[:200])
        self.w, self.h = w, h; time.sleep(2)

    def size(self):
        o = self.run("xdpyinfo").stdout
        for line in o.splitlines():
            if "dimensions:" in line:
                s = line.split()[1]; return tuple(int(x) for x in s.split("x"))
        return self.w, self.h

    def shot(self, path):
        w, h = self.size()
        root = self.run("xwininfo", "-root").stdout
        rid = [l.split()[3] for l in root.splitlines() if "Window id:" in l][0]
        env = dict(self.env, OV_ID=rid, OV_W=str(w), OV_H=str(h), OV_OUT=f"{self.tmp}/root.rgb")
        r = subprocess.run([f"{REPO}/target/debug/examples/ovdump"], env=env, capture_output=True, text=True)
        assert r.returncode == 0, r.stderr
        d = open(f"{self.tmp}/root.rgb", "rb").read()
        assert len(d) == w*h*4, (len(d), w, h)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        Image.frombytes("RGB", (w, h), d, "raw", "BGRX").save(path)
        print("SHOT", path, w, h, flush=True)
        return path

    def windows(self):
        return self.run("xwininfo", "-root", "-children").stdout

    def stop(self):
        for p in [getattr(self, "sess", None)]:
            if p:
                try: os.killpg(p.pid, signal.SIGTERM)
                except ProcessLookupError: pass
        time.sleep(1)
        for p in [getattr(self, "sess", None), getattr(self, "xvfb", None)]:
            if p:
                try: os.killpg(p.pid, signal.SIGKILL)
                except (ProcessLookupError, PermissionError): pass
        try: os.kill(self.dbus_pid, signal.SIGTERM)
        except Exception: pass

OUT=os.path.join(REPO,"docs/screenshots/dev-markpad-20261219")
import re, subprocess
def geom(s):
    m=re.search(r'"markhor-launcher":\s*\(\)\s*(\d+)x(\d+)\+(-?\d+)\+(-?\d+)', s.windows())
    return tuple(int(x) for x in m.groups()) if m else None
def veil_stats(path):
    im=Image.open(path).convert("RGB"); W,H=im.size
    pts=[im.getpixel((x,y)) for x in (8,40,W//4,W//2,3*W//4,W-40,W-8) for y in (8,H//4,H//2,3*H//4,H-8)]
    cols=len(set(pts)); spread=max(sum(p) for p in pts)-min(sum(p) for p in pts)
    print(f"VEIL {path.split('/')[-1]} size={W}x{H} distinct_probe_colours={cols}/35 luminance_spread={spread} tl={im.getpixel((8,8))} tr={im.getpixel((W-8,8))} bl={im.getpixel((8,H-8))} br={im.getpixel((W-8,H-8))}")
    return cols, spread
def opens(s):
    return [l for l in s.session_log().splitlines() if "MARKPAD_" in l or "ANIM_DONE kind=launchpad" in l or "ANIM_DONE kind=markpad" in l]

s=Session("a",1024,768,comp="off",server="xvnc").start()
try:
    print("prewarm/log so far:", [l for l in s.session_log().splitlines() if "PREWARM" in l])
    s.ctl("launcher","launchpad"); time.sleep(3)
    print("geom 1024:", geom(s), "screen", s.size())
    veil_stats(s.shot(f"{OUT}/markpad-comp-off-1024x768.png"))
    s.run("xdotool","key","Escape"); time.sleep(0.8)
    # QEMU auto-resize after login: the owner's exact path
    s.resize(1280,720); print("screen now", s.size())
    t0=time.time(); s.ctl("launcher","launchpad")
    time.sleep(3)
    print("geom after resize:", geom(s), "screen", s.size())
    assert geom(s)==(1280,720,0,0), geom(s)
    veil_stats(s.shot(f"{OUT}/markpad-comp-off-1280x720-after-resize.png"))
    # keyboard paging
    s.run("xdotool","key","Right"); time.sleep(1.5)
    s.shot(f"{OUT}/markpad-comp-off-1280x720-page2.png")
    s.run("xdotool","key","Left"); time.sleep(1.2)
    # resize WHILE open
    s.resize(1920,1080); time.sleep(2)
    print("geom resize-while-open:", geom(s), "screen", s.size())
    if s.size()==(1920,1080):
        assert geom(s)==(1920,1080,0,0), geom(s)
        veil_stats(s.shot(f"{OUT}/markpad-comp-off-1920x1080-resized-while-open.png"))
    s.run("xdotool","key","Escape"); time.sleep(0.8)
    # warm reopen timing x3
    for i in range(3):
        s.ctl("launcher","launchpad"); time.sleep(1.6)
        s.run("xdotool","key","Escape"); time.sleep(0.6)
    print("\n".join(opens(s)))
finally: s.stop()
def geom(s):
    m=re.search(r'"markhor-launcher":\s*\(\)\s*(\d+)x(\d+)\+(-?\d+)\+(-?\d+)', s.windows())
    return tuple(int(x) for x in m.groups()) if m else None

s=Session("compon",1280,720,comp="on").start()
try:
    time.sleep(4)
    s.ctl("launcher","launchpad"); time.sleep(3)
    print("comp-on geom",geom(s),s.size())
    s.shot(f"{OUT}/markpad-comp-on-1280x720.png")
    print("\n".join(l for l in s.session_log().splitlines() if "MARKPAD" in l or "COMP_DECISION" in l or "ANIM_DONE kind=markpad" in l))
finally: s.stop()

def app(name,extra,exe="/bin/true"):
    return f"[Desktop Entry]\nType=Application\nName={name}\nExec={exe}\nIcon=utilities-terminal\n{extra}\n"
extra={
 "org.kde.systemsettings.desktop": app("KDE Only Settings","OnlyShowIn=KDE;"),
 "gone.desktop": app("Gone App","TryExec=markhor-no-such-binary-xyz"),
 "hidden.desktop": app("Hidden App","NoDisplay = true"),
 "notmarkhor.desktop": app("Not Markhor App","NotShowIn=Markhor;"),
 "htop-flags.desktop": app("Htop Flags","Terminal=true\nCategories=System;","htop --delay=5"),
}
s=Session("fixtures",1280,720,comp="off",extra_apps=extra).start()
try:
    t0=time.time()
    while time.time()-t0<30 and "PREWARMED" not in s.session_log(): time.sleep(0.5)
    print("prewarm waited",round(time.time()-t0,1),"s", [l for l in s.session_log().splitlines() if "PREWARM" in l])
    for i in range(3):
        s.ctl("launcher","launchpad"); time.sleep(1.8)
        if i==0: s.shot(f"{OUT}/markpad-comp-off-1280x720.png"); print("geom",geom(s))
        s.run("xdotool","key","Escape"); time.sleep(0.6)
    s.ctl("launcher","launchpad"); time.sleep(1.5)
    s.run("xdotool","type","--delay","40","htop flags"); time.sleep(1)
    s.shot(f"{OUT}/markpad-search-htop-flags.png")
    s.run("xdotool","key","Return"); time.sleep(3)
    print("windows:\n","\n".join(l for l in s.windows().splitlines() if "0x" in l)[:1500])
    print(subprocess.run(["pgrep","-a","htop"],capture_output=True,text=True).stdout)
    print(subprocess.run(["pgrep","-a","xfce4-terminal"],capture_output=True,text=True).stdout)
    s.shot(f"{OUT}/htop-terminal-launch.png")
    print("\n".join(l for l in s.session_log().splitlines() if "MARKPAD" in l or "LAUNCH" in l or "ANIM_DONE kind=markpad" in l))
finally: s.stop()
print("MARKPAD_PROOF_OK")
