#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""External XDND source that serves its payload via INCR (v0.0.35).

Same protocol shape as xdnd-external-source.py, but the
SelectionRequest is answered with an INCR header and the
text/uri-list payload (many files, >64 KiB) is then sent in
16 KiB chunks, each triggered by the requestor deleting the
property, ending with a zero-length chunk.

Usage: xdnd-incr-source.py <target-window-dec> <file-list> <copy|move> <root-x> <root-y>
  file-list: one absolute path per line.
Prints EXTERNAL_XDND_INCR_OK action=<copy|move> bytes=N chunks=N.
"""
import ctypes
import os
import struct
import sys
import time
import urllib.parse

X = ctypes.CDLL("libX11.so.6")
X.XOpenDisplay.restype = ctypes.c_void_p
X.XInternAtom.restype = ctypes.c_ulong
X.XDefaultRootWindow.restype = ctypes.c_ulong
X.XCreateSimpleWindow.restype = ctypes.c_ulong
X.XGetSelectionOwner.restype = ctypes.c_ulong

ClientMessage = 33
SelectionRequest = 30
SelectionNotify = 31
PropertyNotify = 28
PropertyChangeMask = 1 << 22
NoEventMask = 0
CurrentTime = 0
PropModeReplace = 0
CHUNK = 16384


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


def main():
    target = int(sys.argv[1])
    paths = [l.strip() for l in open(sys.argv[2]) if l.strip()]
    action_name = sys.argv[3]
    root_x, root_y = int(sys.argv[4]), int(sys.argv[5])

    dpy = X.XOpenDisplay(None)
    if not dpy:
        print("EXTERNAL_XDND_INCR_FAIL no display")
        return 1
    root = X.XDefaultRootWindow(ctypes.c_void_p(dpy))
    me = X.XCreateSimpleWindow(ctypes.c_void_p(dpy), ctypes.c_ulong(root),
                               0, 0, 10, 10, 0, 0, 0)
    a = {n: atom(dpy, n) for n in (
        "XdndEnter", "XdndPosition", "XdndStatus", "XdndDrop",
        "XdndFinished", "XdndSelection", "XdndActionCopy",
        "XdndActionMove", "text/uri-list", "INCR")}
    action = a["XdndActionMove"] if action_name == "move" else a["XdndActionCopy"]

    X.XSetSelectionOwner(ctypes.c_void_p(dpy), ctypes.c_ulong(a["XdndSelection"]),
                         ctypes.c_ulong(me), CurrentTime)
    X.XFlush(ctypes.c_void_p(dpy))
    if X.XGetSelectionOwner(ctypes.c_void_p(dpy), ctypes.c_ulong(a["XdndSelection"])) != me:
        print("EXTERNAL_XDND_INCR_FAIL could not own XdndSelection")
        return 1

    payload = "".join(
        "file://" + urllib.parse.quote(os.path.abspath(p)) + "\r\n"
        for p in paths).encode()
    print(f"EXTERNAL_XDND_INCR_PAYLOAD bytes={len(payload)} items={len(paths)}")

    send_client(dpy, target, a["XdndEnter"],
                [me, 5 << 24, a["text/uri-list"], 0, 0])
    send_client(dpy, target, a["XdndPosition"],
                [me, 0, (root_x << 16) | (root_y & 0xFFFF), CurrentTime, action])

    accepted = None
    finished = None
    dropped = False
    incr = None  # (requestor, prop, target_type, offset)
    chunks = 0
    deadline = time.time() + 30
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
            if msg == a["XdndStatus"]:
                accepted = bool(data[1] & 1)
                print(f"EXTERNAL_XDND_INCR_STATUS accept={int(accepted)}")
                if accepted and not dropped:
                    send_client(dpy, target, a["XdndDrop"], [me, 0, CurrentTime, 0, 0])
                    dropped = True
            elif msg == a["XdndFinished"]:
                finished = (bool(data[1] & 1), data[2])
                break
        elif etype == SelectionRequest:
            requestor = struct.unpack_from("Q", ev, 40)[0]
            selection = struct.unpack_from("Q", ev, 48)[0]
            tgt = struct.unpack_from("Q", ev, 56)[0]
            prop = struct.unpack_from("Q", ev, 64)[0]
            when = struct.unpack_from("Q", ev, 72)[0]
            if tgt == a["text/uri-list"]:
                X.XSelectInput(ctypes.c_void_p(dpy), ctypes.c_ulong(requestor),
                               ctypes.c_long(PropertyChangeMask))
                size = struct.pack("I", len(payload))
                X.XChangeProperty(ctypes.c_void_p(dpy), ctypes.c_ulong(requestor),
                                  ctypes.c_ulong(prop), ctypes.c_ulong(a["INCR"]),
                                  32, PropModeReplace, size, 1)
                incr = (requestor, prop, tgt, 0)
                print("EXTERNAL_XDND_INCR_HEADER_SENT")
            else:
                prop = 0
            note = bytearray(192)
            struct.pack_into("i", note, 0, SelectionNotify)
            struct.pack_into("i", note, 16, 1)
            struct.pack_into("Q", note, 24, dpy)
            struct.pack_into("Q", note, 32, requestor)
            struct.pack_into("Q", note, 40, selection)
            struct.pack_into("Q", note, 48, tgt)
            struct.pack_into("Q", note, 56, prop)
            struct.pack_into("Q", note, 64, when)
            X.XSendEvent(ctypes.c_void_p(dpy), ctypes.c_ulong(requestor),
                         False, NoEventMask, bytes(note))
            X.XFlush(ctypes.c_void_p(dpy))
        elif etype == PropertyNotify and incr is not None:
            # XPropertyEvent: window@32 atom@40 time@48 state@56
            win = struct.unpack_from("Q", ev, 32)[0]
            patom = struct.unpack_from("Q", ev, 40)[0]
            state = struct.unpack_from("i", ev, 56)[0]
            requestor, prop, tgt, offset = incr
            if win == requestor and patom == prop and state == 1:  # PropertyDelete
                chunk = payload[offset:offset + CHUNK]
                X.XChangeProperty(ctypes.c_void_p(dpy), ctypes.c_ulong(requestor),
                                  ctypes.c_ulong(prop), ctypes.c_ulong(tgt),
                                  8, PropModeReplace, chunk, len(chunk))
                X.XFlush(ctypes.c_void_p(dpy))
                if chunk:
                    chunks += 1
                    incr = (requestor, prop, tgt, offset + len(chunk))
                else:
                    print(f"EXTERNAL_XDND_INCR_SENT bytes={len(payload)} chunks={chunks}")
                    incr = None

    if accepted and finished and finished[0]:
        got = "move" if finished[1] == a["XdndActionMove"] else "copy"
        print(f"EXTERNAL_XDND_INCR_OK action={got} bytes={len(payload)} chunks={chunks}")
        return 0
    print(f"EXTERNAL_XDND_INCR_FAIL accepted={accepted} finished={finished} chunks={chunks}")
    return 1


if __name__ == "__main__":
    sys.exit(main())
