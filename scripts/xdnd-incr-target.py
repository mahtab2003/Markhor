#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""External XDND target that reads INCR payloads (v0.0.35).

Maps a visible XdndAware window, accepts a drop, converts
XdndSelection to text/uri-list and assembles the payload —
via INCR chunks when the source answers with an INCR header,
or a single property otherwise — then answers XdndFinished.

Usage: xdnd-incr-target.py <x> <y> <w> <h>
Prints XDND_INCR_TARGET_READY win=<dec>, then on completion
XDND_INCR_TARGET_OK bytes=N items=N incr=<0|1> chunks=N.
Exits after one drop (or 60 s timeout).
"""
import ctypes
import struct
import sys
import time

X = ctypes.CDLL("libX11.so.6")
X.XOpenDisplay.restype = ctypes.c_void_p
X.XInternAtom.restype = ctypes.c_ulong
X.XDefaultRootWindow.restype = ctypes.c_ulong
X.XCreateSimpleWindow.restype = ctypes.c_ulong

ClientMessage = 33
SelectionNotify = 31
PropertyNotify = 28
PropertyChangeMask = 1 << 22
NoEventMask = 0
CurrentTime = 0
XA_ATOM = 4
AnyPropertyType = 0
PropModeReplace = 0


def atom(dpy, name):
    return X.XInternAtom(ctypes.c_void_p(dpy), name.encode(), False)


def send_client(dpy, target, msg_type, data_longs):
    buf = bytearray(192)
    struct.pack_into("i", buf, 0, ClientMessage)
    struct.pack_into("i", buf, 16, 1)
    struct.pack_into("Q", buf, 24, dpy)
    struct.pack_into("Q", buf, 32, target)
    struct.pack_into("Q", buf, 40, msg_type)
    struct.pack_into("i", buf, 48, 32)
    for i, v in enumerate(data_longs):
        struct.pack_into("Q", buf, 56 + i * 8, v & 0xFFFFFFFFFFFFFFFF)
    X.XSendEvent(ctypes.c_void_p(dpy), ctypes.c_ulong(target), False,
                 NoEventMask, bytes(buf))
    X.XFlush(ctypes.c_void_p(dpy))


def get_property(dpy, win, prop, delete):
    actual_type = ctypes.c_ulong(0)
    actual_format = ctypes.c_int(0)
    nitems = ctypes.c_ulong(0)
    bytes_after = ctypes.c_ulong(0)
    data = ctypes.c_void_p(0)
    status = X.XGetWindowProperty(
        ctypes.c_void_p(dpy), ctypes.c_ulong(win), ctypes.c_ulong(prop),
        ctypes.c_long(0), ctypes.c_long(4_000_000), ctypes.c_int(1 if delete else 0),
        ctypes.c_ulong(AnyPropertyType), ctypes.byref(actual_type),
        ctypes.byref(actual_format), ctypes.byref(nitems),
        ctypes.byref(bytes_after), ctypes.byref(data))
    if status != 0 or not data.value:
        return actual_type.value, b""
    size = nitems.value * (actual_format.value // 8)
    raw = ctypes.string_at(data.value, size)
    X.XFree(data)
    return actual_type.value, raw


def main():
    x, y, w, h = (int(v) for v in sys.argv[1:5])
    dpy = X.XOpenDisplay(None)
    if not dpy:
        print("XDND_INCR_TARGET_FAIL no display", flush=True)
        return 1
    root = X.XDefaultRootWindow(ctypes.c_void_p(dpy))
    me = X.XCreateSimpleWindow(ctypes.c_void_p(dpy), ctypes.c_ulong(root),
                               x, y, w, h, 0, 0x336699, 0x336699)
    a = {n: atom(dpy, n) for n in (
        "XdndAware", "XdndEnter", "XdndPosition", "XdndStatus",
        "XdndLeave", "XdndDrop", "XdndFinished", "XdndSelection",
        "XdndActionCopy", "text/uri-list", "INCR", "MARKHOR_INCR_PROP")}
    version = struct.pack("I", 5)
    X.XChangeProperty(ctypes.c_void_p(dpy), ctypes.c_ulong(me),
                      ctypes.c_ulong(a["XdndAware"]), ctypes.c_ulong(XA_ATOM),
                      32, PropModeReplace, version, 1)
    X.XSelectInput(ctypes.c_void_p(dpy), ctypes.c_ulong(me),
                   ctypes.c_long(PropertyChangeMask))
    X.XMapWindow(ctypes.c_void_p(dpy), ctypes.c_ulong(me))
    X.XFlush(ctypes.c_void_p(dpy))
    print(f"XDND_INCR_TARGET_READY win={me}", flush=True)

    source = None
    payload = bytearray()
    incr = False
    chunks = 0
    receiving = False
    deadline = time.time() + 60
    buf = ctypes.create_string_buffer(192)
    while time.time() < deadline:
        while X.XPending(ctypes.c_void_p(dpy)) == 0:
            if time.time() > deadline:
                break
            time.sleep(0.02)
        if time.time() > deadline:
            break
        X.XNextEvent(ctypes.c_void_p(dpy), buf)
        ev = buf.raw
        etype = struct.unpack_from("i", ev, 0)[0]
        if etype == ClientMessage:
            msg = struct.unpack_from("Q", ev, 40)[0]
            data = [struct.unpack_from("Q", ev, 56 + i * 8)[0] for i in range(5)]
            if msg == a["XdndEnter"]:
                source = data[0]
                print(f"XDND_INCR_TARGET_ENTER source={source}", flush=True)
            elif msg == a["XdndPosition"]:
                source = data[0]
                send_client(dpy, source, a["XdndStatus"],
                            [me, 0b11, 0, 0, a["XdndActionCopy"]])
            elif msg == a["XdndDrop"]:
                source = data[0]
                X.XConvertSelection(ctypes.c_void_p(dpy),
                                    ctypes.c_ulong(a["XdndSelection"]),
                                    ctypes.c_ulong(a["text/uri-list"]),
                                    ctypes.c_ulong(a["MARKHOR_INCR_PROP"]),
                                    ctypes.c_ulong(me),
                                    ctypes.c_ulong(data[2]))
                X.XFlush(ctypes.c_void_p(dpy))
                print("XDND_INCR_TARGET_DROP converting", flush=True)
        elif etype == SelectionNotify:
            # requestor@32 selection@40 target@48 property@56 time@64
            prop = struct.unpack_from("Q", ev, 56)[0]
            if prop == 0:
                print("XDND_INCR_TARGET_FAIL conversion refused", flush=True)
                return 1
            ptype, raw = get_property(dpy, me, prop, delete=False)
            if ptype == a["INCR"]:
                incr = True
                receiving = True
                lower = struct.unpack("I", raw[:4])[0] if len(raw) >= 4 else 0
                print(f"XDND_INCR_TARGET_INCR_BEGIN lower={lower}", flush=True)
                X.XDeleteProperty(ctypes.c_void_p(dpy), ctypes.c_ulong(me),
                                  ctypes.c_ulong(prop))
                X.XFlush(ctypes.c_void_p(dpy))
            else:
                payload = bytearray(raw)
                X.XDeleteProperty(ctypes.c_void_p(dpy), ctypes.c_ulong(me),
                                  ctypes.c_ulong(prop))
                X.XFlush(ctypes.c_void_p(dpy))
                break
        elif etype == PropertyNotify and receiving:
            win = struct.unpack_from("Q", ev, 32)[0]
            patom = struct.unpack_from("Q", ev, 40)[0]
            state = struct.unpack_from("i", ev, 56)[0]
            if win == me and patom == a["MARKHOR_INCR_PROP"] and state == 0:
                _t, raw = get_property(dpy, me, patom, delete=True)
                X.XFlush(ctypes.c_void_p(dpy))
                if not raw:
                    break
                chunks += 1
                payload.extend(raw)

    if source is None or not payload:
        print("XDND_INCR_TARGET_FAIL no payload", flush=True)
        return 1
    items = len([l for l in payload.decode(errors="replace").splitlines() if l.strip()])
    send_client(dpy, source, a["XdndFinished"], [me, 1, a["XdndActionCopy"], 0, 0])
    print(f"XDND_INCR_TARGET_OK bytes={len(payload)} items={items} "
          f"incr={1 if incr else 0} chunks={chunks}", flush=True)
    time.sleep(0.5)
    return 0


if __name__ == "__main__":
    sys.exit(main())
