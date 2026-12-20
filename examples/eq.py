#!/usr/bin/env python3
"""List the equalizers of NeoRGB and set the gain of one band (PyGObject, Gio).

    eq.py                      list equalizers
    eq.py BAND GAIN_DB         set a band of the first parametric equalizer
"""
import json
import sys

from gi.repository import Gio, GLib

NAME, PATH, IFACE = "org.neorgb.NeoRGB1", "/org/neorgb/NeoRGB1", "org.neorgb.NeoRGB1.Equalizers"


def call(bus, method, args=None):
    reply = bus.call_sync(NAME, PATH, IFACE, method, args, None, Gio.DBusCallFlags.NONE, -1, None)
    return reply.unpack()[0] if reply.n_children() else None


def main():
    bus = Gio.bus_get_sync(Gio.BusType.SESSION)
    found = call(bus, "List")
    for device, ident, name, kind in found:
        print(f"{device}  {ident}  {name}  ({kind})")
    if len(sys.argv) != 3:
        return
    band, gain = int(sys.argv[1]), float(sys.argv[2])
    para = [e for e in found if e[3] == "parametric_eq"]
    if not para:
        sys.exit("no parametric equalizer")
    device, ident = para[0][0], para[0][1]
    eq = json.loads(call(bus, "Get", GLib.Variant("(ss)", (device, ident))))
    lo, hi, _ = eq["gain"]
    bands = [[b["freq"], b["gain"], b["q"], b["filter"]] for b in eq["value"]]
    bands[band][1] = max(lo, min(hi, gain))
    args = GLib.Variant("(ssa(ddds))", (device, ident, [tuple(b) for b in bands]))
    call(bus, "SetBands", args)
    print("set band", band, "to", bands[band][1], "dB")


if __name__ == "__main__":
    main()
