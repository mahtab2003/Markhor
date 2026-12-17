#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""External (non-Markhor) XDND source for proof gates.

Speaks the real Xdnd protocol (v5) from a plain libX11 client:
owns XdndSelection, sends XdndEnter/Position/Drop to a target
window, answers the SelectionRequest with text/uri-list, and
waits for XdndFinished. This proves markhor-files accepts drops from
external X11 apps, not only from itself.

Usage: xdnd-external-source.py <target-window-dec> <file> <copy|move> <root-x> <root-y>
Prints EXTERNAL_XDND_OK action=<copy|move> on success.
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
NoEventMask = 0
CurrentTime = 0
XA_ATOM = 4
PropModeReplace = 0


def atom(dpy, name):
    return X.XInternAtom(ctypes.c_void_p(dpy), name.encode(), False)


def send_client(dpy, target, msg_type, data_longs):
    # XClientMessageEvent: type, serial, send_event, display,
    # window, message_type, format, data (5 longs) = 96 bytes;
    # XEvent union is 192 bytes.
    buf = bytearray(192)
    struct.pack_into("i", buf, 0, ClientMessage)
    struct.pack_into("i", buf, 16, 1)  # send_event
    struct.pack_into("Q", buf, 24, dpy)
    struct.pack_into("Q", buf, 32, target)
    struct.pack_into("Q", buf, 40, msg_type)
    struct.pack_into("i", buf, 48, 32)  # format
    for i, v in enumerate(data_longs):
        struct.pack_into("Q", buf, 56 + i * 8, v & 0xFFFFFFFFFFFFFFFF)
    X.XSendEvent(ctypes.c_void_p(dpy), ctypes.c_ulong(target), False,
                 NoEventMask, bytes(buf))
    X.XFlush(ctypes.c_void_p(dpy))


def main():
    target = int(sys.argv[1])
    path = os.path.abspath(sys.argv[2])
    action_name = sys.argv[3]
    root_x, root_y = int(sys.argv[4]), int(sys.argv[5])

    dpy = X.XOpenDisplay(None)
    if not dpy:
        print("EXTERNAL_XDND_FAIL no display")
        return 1
    root = X.XDefaultRootWindow(ctypes.c_void_p(dpy))
    me = X.XCreateSimpleWindow(ctypes.c_void_p(dpy), ctypes.c_ulong(root),
                               0, 0, 10, 10, 0, 0, 0)
    a = {n: atom(dpy, n) for n in (
        "XdndEnter", "XdndPosition", "XdndStatus", "XdndDrop",
        "XdndFinished", "XdndSelection", "XdndActionCopy",
        "XdndActionMove", "text/uri-list",
        "x-special/gnome-copied-files", "TARGETS")}
    action = a["XdndActionMove"] if action_name == "move" else a["XdndActionCopy"]

    X.XSetSelectionOwner(ctypes.c_void_p(dpy), ctypes.c_ulong(a["XdndSelection"]),
                         ctypes.c_ulong(me), CurrentTime)
    X.XFlush(ctypes.c_void_p(dpy))
    if X.XGetSelectionOwner(ctypes.c_void_p(dpy), ctypes.c_ulong(a["XdndSelection"])) != me:
        print("EXTERNAL_XDND_FAIL could not own XdndSelection")
        return 1

    uri = "file://" + urllib.parse.quote(path)
    payloads = {
        a["text/uri-list"]: (uri + "\r\n").encode(),
        a["x-special/gnome-copied-files"]:
            ((action_name + "\n" + uri).encode()),
    }

    send_client(dpy, target, a["XdndEnter"],
                [me, 5 << 24, a["text/uri-list"],
                 a["x-special/gnome-copied-files"], 0])
    send_client(dpy, target, a["XdndPosition"],
                [me, 0, (root_x << 16) | (root_y & 0xFFFF), CurrentTime, action])

    accepted = None
    finished = None
    dropped = False
    deadline = time.time() + 15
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
                print(f"EXTERNAL_XDND_STATUS accept={int(accepted)}")
                if accepted and not dropped:
                    send_client(dpy, target, a["XdndDrop"], [me, 0, CurrentTime, 0, 0])
                    dropped = True
            elif msg == a["XdndFinished"]:
                finished = (bool(data[1] & 1), data[2])
                break
        elif etype == SelectionRequest:
            # owner, requestor, selection, target, property, time
            requestor = struct.unpack_from("Q", ev, 40)[0]
            selection = struct.unpack_from("Q", ev, 48)[0]
            tgt = struct.unpack_from("Q", ev, 56)[0]
            prop = struct.unpack_from("Q", ev, 64)[0]
            when = struct.unpack_from("Q", ev, 72)[0]
            data = payloads.get(tgt)
            if tgt == a["TARGETS"]:
                vals = struct.pack("QQ", a["text/uri-list"],
                                   a["x-special/gnome-copied-files"])
                X.XChangeProperty(ctypes.c_void_p(dpy), ctypes.c_ulong(requestor),
                                  ctypes.c_ulong(prop), ctypes.c_ulong(XA_ATOM),
                                  32, PropModeReplace, vals, 2)
            elif data is not None:
                X.XChangeProperty(ctypes.c_void_p(dpy), ctypes.c_ulong(requestor),
                                  ctypes.c_ulong(prop), ctypes.c_ulong(tgt),
                                  8, PropModeReplace, data, len(data))
            else:
                prop = 0  # refuse
            # SelectionNotify: type, serial, send_event, display,
            # requestor, selection, target, property, time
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
            print("EXTERNAL_XDND_SELECTION_SERVED")

    if accepted and finished and finished[0]:
        got = "move" if finished[1] == a["XdndActionMove"] else "copy"
        print(f"EXTERNAL_XDND_OK action={got}")
        return 0
    print(f"EXTERNAL_XDND_FAIL accepted={accepted} finished={finished}")
    return 1


if __name__ == "__main__":
    sys.exit(main())
