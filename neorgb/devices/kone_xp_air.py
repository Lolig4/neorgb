"""Roccat Kone XP Air: wireless mouse (through its dongle) and charging dock.

OpenRGB does not know these devices.  The packets follow the SignalRGB
profiles for the same USB ids; only the lighting part is used, never the
DPI, button or profile commands.

Everything is a HID feature report, first byte = report id:
  Dock (interface 0)
    02 ...            lighting setup, 39 bytes
    01 ff ff          direct mode, 5 bytes
    03 (r g b ff)x4   colours, 17 bytes
  Mouse dongle (interface 2, 30 bytes; byte 1: 00 dongle, 01 mouse)
    06 01 4e 06 04 01 01 01 ff       direct mode
    06 01 44 07                      apply
    06 01 4d 06 15 00 00 00 (r g b)x5  colours
"""

from __future__ import annotations

import time

from ..hidraw import HidDevice, HidInfo

VID = 0x1E7D
PID_DOCK = 0x2CB8
PID_MOUSE = 0x2CB6


class KoneDock:
    name = "Roccat Kone XP Air Dock"
    interface = 0
    leds = 4              # front left, back left, back right, front right
    zone_kind = "ring"
    min_interval = 0.03

    SETUP = bytes.fromhex("02000912fa00ff0000ff0912fa00ff7d00ff0912fa00ffff00ff0912fa007dff00ff000001ff00")

    def __init__(self, info: HidInfo):
        self.dev = HidDevice(info, 64, 64)

    def open(self) -> None:
        self.dev.send_feature(self.SETUP, 39)
        self.dev.send_feature(b"\x01\xff\xff", 5)

    def write_colors(self, rgb: bytes) -> None:
        body = b"".join(rgb[i * 3:i * 3 + 3] + b"\xff" for i in range(self.leds))
        self.dev.send_feature(b"\x03" + body, 17)

    def close(self) -> None:
        self.dev.close()


class KoneMouse:
    name = "Roccat Kone XP Air"
    interface = 2
    leds = 5              # wheel, left front, right front, left back, right back
    zone_kind = "linear"
    min_interval = 0.05   # goes over the radio link: 20 frames per second are enough

    SIZE = 30
    SETUP = [bytes.fromhex(p) for p in (
        "0601130702", "06000004", "06000005", "06013507", "06010004", "06010005",
        "06014e0604010101ff", "06014407", "060149060104", "06014407")]

    def __init__(self, info: HidInfo):
        self.dev = HidDevice(info, 64, 64)

    def open(self) -> None:
        for p in self.SETUP:
            self.dev.send_feature(p, self.SIZE)
            time.sleep(0.03)

    def write_colors(self, rgb: bytes) -> None:
        self.dev.send_feature(bytes.fromhex("06014d0615000000") + rgb[:self.leds * 3], self.SIZE)

    def close(self) -> None:
        self.dev.close()


MODELS = {PID_DOCK: KoneDock, PID_MOUSE: KoneMouse}
