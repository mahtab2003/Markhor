#!/usr/bin/env python3
"""markhor-sim-btvirt: minimal Bluetooth HCI emulator over /dev/vhci.

Stands in for BlueZ's btvirt (not shipped in Ubuntu's bluez package).
Opens /dev/vhci (kernel hci_vhci module), which makes a real hci0
controller appear in /sys/class/bluetooth; bluetoothd then manages it
through the kernel mgmt interface exactly as it would real hardware.
We answer the HCI command set a controller must survive during init
(version, features, commands, bdaddr, buffers) truthfully, and reply
Command Complete/success to everything else. BR/EDR only: the LMP
feature mask deliberately leaves the LE bits clear, which keeps the
init surface small and honest (an old-style classic adapter).

Test harness for the Markhor VPS trial — see SIMULATION.md.
"""
import os
import struct
import sys

HCI_COMMAND = 0x01
HCI_ACL = 0x02
HCI_SCO = 0x03
HCI_EVENT = 0x04

EV_CMD_COMPLETE = 0x0E
EV_CMD_STATUS = 0x0F
EV_INQUIRY_COMPLETE = 0x01
EV_DISCONN_COMPLETE = 0x05

BDADDR = bytes([0x13, 0x71, 0xDA, 0x7D, 0x1A, 0x00])  # 00:1A:7D:DA:71:13 (LSB first)
NAME = b"markhor-sim-bt"

# LMP features: full classic feature set, LE bits (byte4 bit6,
# byte5 bit6) deliberately clear -> BR/EDR-only controller.
FEATURES = bytes([0xFF, 0xFF, 0xFF, 0xFF, 0x9B, 0xBD, 0x7B, 0x87])
# Supported-commands mask: generous; every command the host stack
# actually sends is answered below, the mask only gates optional
# feature probes by BlueZ.
COMMANDS = bytes([0xFF] * 56 + [0x00] * 8)


def cmd_complete(opcode, ret):
    """Command Complete event packet (H4 framed)."""
    params = bytes([1]) + struct.pack("<H", opcode) + ret
    return bytes([HCI_EVENT, EV_CMD_COMPLETE, len(params)]) + params


def cmd_status(opcode, status=0):
    params = bytes([status, 1]) + struct.pack("<H", opcode)
    return bytes([HCI_EVENT, EV_CMD_STATUS, len(params)]) + params


def event(code, params):
    return bytes([HCI_EVENT, code, len(params)]) + params


# Write commands whose Command Complete return block is exactly the
# status byte (the kernel warns on over-length replies for these).
WRITE_ONLY = {
    0x0C01, 0x0C05, 0x0C0A, 0x0C13, 0x0C16, 0x0C18, 0x0C1A, 0x0C1C,
    0x0C1E, 0x0C20, 0x0C22, 0x0C24, 0x0C26, 0x0C28, 0x0C2A, 0x0C2C,
    0x0C2F, 0x0C31, 0x0C33, 0x0C3A, 0x0C45, 0x0C47, 0x0C52, 0x0C56,
    0x0C59, 0x0C5B, 0x0C6D, 0x0C7A,
    0x2006, 0x2008, 0x2009, 0x200A, 0x200B, 0x200F, 0x2016, 0x201B,
    0x201C, 0x2022, 0x2023, 0x2024, 0x2025, 0x2027, 0x2028,
}


def handle_command(opcode, data):
    """Return a list of H4 event packets answering this command."""
    ok = bytes([0x00])
    if opcode in WRITE_ONLY:
        return [cmd_complete(opcode, ok)]
    if opcode == 0x0C03:  # Reset
        return [cmd_complete(opcode, ok)]
    if opcode == 0x1001:  # Read Local Version Information
        ret = ok + bytes([0x09]) + struct.pack("<H", 0x1234) + bytes([0x09]) \
            + struct.pack("<H", 0x0002) + struct.pack("<H", 0x1234)
        return [cmd_complete(opcode, ret)]
    if opcode == 0x1002:  # Read Local Supported Commands
        return [cmd_complete(opcode, ok + COMMANDS)]
    if opcode == 0x1003:  # Read Local Supported Features
        return [cmd_complete(opcode, ok + FEATURES)]
    if opcode == 0x1004:  # Read Local Extended Features
        page = data[0] if data else 0
        feats = FEATURES if page == 0 else bytes(8)
        return [cmd_complete(opcode, ok + bytes([page, 2]) + feats)]
    if opcode == 0x1005:  # Read Buffer Size
        ret = ok + struct.pack("<H", 1021) + bytes([64]) \
            + struct.pack("<H", 8) + struct.pack("<H", 8)
        return [cmd_complete(opcode, ret)]
    if opcode == 0x1009:  # Read BD_ADDR
        return [cmd_complete(opcode, ok + BDADDR)]
    if opcode == 0x100A:  # Read Data Block Size
        ret = ok + struct.pack("<H", 1021) + struct.pack("<H", 8) \
            + struct.pack("<H", 8192)
        return [cmd_complete(opcode, ret)]
    if opcode in (0x100B, 0x100C):  # Read Local Supported Codecs v1/v2: none
        return [cmd_complete(opcode, ok + bytes([0, 0]))]
    if opcode == 0x1006:  # Read Country Code
        return [cmd_complete(opcode, ok + bytes([0x00]))]
    if opcode == 0x0C14:  # Read Local Name
        return [cmd_complete(opcode, ok + NAME + bytes(248 - len(NAME)))]
    if opcode == 0x0C23:  # Read Class of Device
        return [cmd_complete(opcode, ok + bytes([0x00, 0x1F, 0x00]))]
    if opcode == 0x0C25:  # Read Voice Setting
        return [cmd_complete(opcode, ok + struct.pack("<H", 0x0060))]
    if opcode == 0x0C19:  # Read Scan Enable
        return [cmd_complete(opcode, ok + bytes([0x00]))]
    if opcode == 0x0C44:  # Read Inquiry Mode
        return [cmd_complete(opcode, ok + bytes([0x00]))]
    if opcode == 0x0C46:  # Read Page Scan Type
        return [cmd_complete(opcode, ok + bytes([0x00]))]
    if opcode == 0x0C55:  # Read Simple Pairing Mode
        return [cmd_complete(opcode, ok + bytes([0x00]))]
    if opcode == 0x0C6C:  # Read LE Host Supported (should not be asked: no LE)
        return [cmd_complete(opcode, ok + bytes([0x00, 0x00]))]
    if opcode == 0x0C2D:  # Read Transmit Power Level
        return [cmd_complete(opcode, ok + bytes([0x00]))]
    if opcode == 0x0C58:  # Read Inquiry Response Transmit Power Level
        return [cmd_complete(opcode, ok + bytes([0x00]))]
    if opcode == 0x0C48:  # Read AFH Channel Assessment Mode
        return [cmd_complete(opcode, ok + bytes([0x00]))]
    if opcode == 0x0C3B:  # Read Page Scan Period Mode
        return [cmd_complete(opcode, ok + bytes([0x00]))]
    if opcode == 0x0C38:  # Read Number of Supported IAC
        return [cmd_complete(opcode, ok + bytes([0x02]))]
    if opcode == 0x0C39:  # Read Current IAC LAP
        return [cmd_complete(opcode, ok + bytes([0x01, 0x33, 0x8B, 0x9E]))]
    if opcode == 0x0C09:  # Read PIN Type
        return [cmd_complete(opcode, ok + bytes([0x00]))]
    if opcode == 0x0C0D:  # Read Stored Link Key: status + max keys + keys read
        return [cmd_complete(opcode, ok + struct.pack("<HH", 16, 0))]
    if opcode == 0x0C11:  # Write Stored Link Key: status + keys written
        return [cmd_complete(opcode, ok + struct.pack("<H", 0))]
    if opcode == 0x0C12:  # Delete Stored Link Key: status + keys deleted
        return [cmd_complete(opcode, ok + struct.pack("<H", 0))]
    if opcode == 0x0C57:  # Read Local OOB Data: status + C(16) + R(16)
        return [cmd_complete(opcode, ok + bytes(32))]
    if opcode == 0x0C15:  # Read Connection Accept Timeout
        return [cmd_complete(opcode, ok + struct.pack("<H", 0x1F40))]
    if opcode == 0x0C17:  # Read Page Timeout
        return [cmd_complete(opcode, ok + struct.pack("<H", 0x2000))]
    if opcode == 0x0C1B:  # Read Page Scan Activity
        return [cmd_complete(opcode, ok + struct.pack("<HH", 0x0800, 0x0012))]
    if opcode == 0x0C1D:  # Read Inquiry Scan Activity
        return [cmd_complete(opcode, ok + struct.pack("<HH", 0x0800, 0x0012))]
    if opcode in (0x0C43, 0x0C44):  # Inquiry Scan Type / Inquiry Mode reads
        return [cmd_complete(opcode, ok + bytes([0x00]))]
    if opcode == 0x0C27:  # Read Automatic Flush Timeout
        return [cmd_complete(opcode, ok + struct.pack("<HH", 0x0000, 0x0000))]
    if opcode in (0x0C29, 0x0C2B, 0x0C2E):  # Num Broadcast Retx / Hold Mode Activity / SCO Flow Ctrl
        return [cmd_complete(opcode, ok + bytes([0x00]))]
    if opcode == 0x2002:  # LE Read Buffer Size (if asked despite no LE claim)
        return [cmd_complete(opcode, ok + struct.pack("<H", 251) + bytes([4]))]
    if opcode == 0x2003:  # LE Read Local Supported Features
        return [cmd_complete(opcode, ok + bytes(8))]
    if opcode == 0x200C:  # LE Read Supported States
        return [cmd_complete(opcode, ok + bytes(8))]
    if opcode in (0x201D, 0x202F):  # LE Read Maximum Advertising Data Length
        return [cmd_complete(opcode, ok + struct.pack("<H", 1650))]
    if opcode == 0x202A:  # LE Read Number of Supported Advertising Sets
        return [cmd_complete(opcode, ok + bytes([1]))]
    if opcode == 0x0401:  # Inquiry: status, then immediately "complete"
        return [cmd_status(opcode), event(EV_INQUIRY_COMPLETE, ok)]
    if opcode == 0x0406:  # Disconnect: status + Disconnection Complete
        handle = data[0:2] if len(data) >= 2 else b"\x00\x00"
        return [cmd_status(opcode),
                event(EV_DISCONN_COMPLETE, ok + handle + bytes([0x16]))]
    # Everything else: writes return just the status (exact), and
    # the remaining Host Controller reads are dominated by 1-byte
    # mode/settings replies; the kernel length-checks Command
    # Complete payloads as a MINIMUM, so status+1 is safe for both.
    if (opcode >> 10) == 0x03:
        return [cmd_complete(opcode, ok + bytes([0x00]))]
    return [cmd_complete(opcode, ok)]


def main():
    fd = os.open("/dev/vhci", os.O_RDWR | os.O_NONBLOCK)
    buf = b""
    seen = set()
    import select
    while True:
        r, _, _ = select.select([fd], [], [], 1.0)
        if not r:
            continue
        try:
            chunk = os.read(fd, 4096)
        except BlockingIOError:
            continue
        if not chunk:
            continue
        buf += chunk
        while buf:
            ptype = buf[0]
            if ptype == HCI_COMMAND:
                if len(buf) < 4:
                    break
                opcode, plen = struct.unpack_from("<HB", buf, 1)
                if len(buf) < 4 + plen:
                    break
                data = buf[4:4 + plen]
                buf = buf[4 + plen:]
                if opcode not in seen:
                    seen.add(opcode)
                    print(f"btvirt: cmd {opcode:#06x}", file=sys.stderr, flush=True)
                for pkt in handle_command(opcode, data):
                    os.write(fd, pkt)
            elif ptype == HCI_ACL:
                if len(buf) < 5:
                    break
                dlen = struct.unpack_from("<H", buf, 3)[0]
                if len(buf) < 5 + dlen:
                    break
                buf = buf[5 + dlen:]  # no connections exist; drop ACL data
            elif ptype == HCI_SCO:
                if len(buf) < 4:
                    break
                dlen = buf[3]
                if len(buf) < 4 + dlen:
                    break
                buf = buf[4 + dlen:]
            else:
                # Unknown framing byte: drop one byte and resync.
                buf = buf[1:]


if __name__ == "__main__":
    sys.exit(main())
