# NeoRGB D-Bus API

`neorgbd` offers a public API on the **session bus** so other programs (a mixer, a script)
can read and change what devices store, first of all their hardware equalizers.

- Bus name: `org.neorgb.NeoRGB1`
- Object path: `/org/neorgb/NeoRGB1`
- Interfaces: `org.neorgb.NeoRGB1.Devices`, `org.neorgb.NeoRGB1.Equalizers`

If the session bus is missing or the name is taken, the service logs a warning and runs
without the API.

## Stability

Version 1 only grows: new methods, signals, properties and new fields in JSON. Nothing is
removed or changed in meaning. A breaking change would be a new name, `org.neorgb.NeoRGB2`.
Ignore JSON fields and setting types you do not know. `Devices.ApiVersion` is `1`.

## Errors

Errors are D-Bus errors with a readable message:
`org.neorgb.NeoRGB1.Error.UnknownDevice`, `.UnknownSetting`, `.InvalidValue`, `.Failed`.
Changes use the same checks, the same backup before the first change and the same storage
of values the device cannot read back as the app does.

## org.neorgb.NeoRGB1.Devices

| Member | Signature | |
|---|---|---|
| `ApiVersion` | property `u` | 1 |
| `ListDevices()` | `-> a(sss)` | device key, name, kind (`headset`, `mouse`, ...) |
| `GetSettings(device)` | `s -> s` | JSON array of the settings, as the app gets them |
| `SetSetting(device, id, value_json)` | `sss -> ()` | change a setting; the value is JSON |
| `SettingsChanged(device)` | signal `s` | the settings of a device changed (any client, or a re-read) |

Only devices whose settings were read are listed. The setting types and fields are those of
`state.settings` in the app's socket API (`crates/neorgbd/src/sources/mod.rs`).

## org.neorgb.NeoRGB1.Equalizers

| Member | Signature | |
|---|---|---|
| `List()` | `-> a(ssss)` | device key, setting id, device name, type |
| `Get(device, id)` | `ss -> s` | the setting as JSON, with its limits |
| `SetBands(device, id, bands)` | `ssa(ddds) -> ()` | parametric: (freq, gain, q, filter) per band |
| `SetGains(device, id, gains)` | `ssad -> ()` | fixed bands: one gain per band |
| `Changed(device, id)` | signal `ss` | an equalizer changed |

Type `parametric_eq`:

```json
{"id": "parametric_eq", "name": "Equalizer", "type": "parametric_eq", "keep": true,
 "bands": 5, "freq": [20, 20000], "gain": [-12, 12, 0.5], "q": [0.5, 10],
 "filters": ["low_shelf", "lowpass", "peaking"],
 "value": [{"freq": 100, "gain": 0, "q": 0.707, "filter": "peaking"}]}
```

`bands` is the number of bands; `SetBands` needs exactly that many. `gain` is
`[min, max, step]` in dB. `filters` may hold `peaking`, `low_shelf`, `high_shelf`, `lowpass`,
`highpass`, `bandpass`, `notch`, `allpass`, as far as the device has them. `keep: true` means
the device cannot be read back: the last value set is remembered and set again when needed.
`default` is the starting curve (for a reset; also on type `equalizer`, one gain per band). `toggle` names a switch setting (here `eq_enabled`)
that turns the equalizer on and off; `on` is its state. Off, the device gets the bands without
gain and the curve stays stored: bands set while off are kept and heard once it is on again.
Type `equalizer` has `bands` (labels), `min`, `max`, `step` and `value` (one gain per band).

## Examples

```sh
busctl --user call org.neorgb.NeoRGB1 /org/neorgb/NeoRGB1 org.neorgb.NeoRGB1.Equalizers List
busctl --user call org.neorgb.NeoRGB1 /org/neorgb/NeoRGB1 org.neorgb.NeoRGB1.Equalizers \
    Get ss 'headset:1038:2202:1-2' parametric_eq
busctl --user call org.neorgb.NeoRGB1 /org/neorgb/NeoRGB1 org.neorgb.NeoRGB1.Devices \
    SetSetting sss 'headset:1038:2202:1-2' sidetone 64
gdbus call --session -d org.neorgb.NeoRGB1 -o /org/neorgb/NeoRGB1 \
    -m org.neorgb.NeoRGB1.Equalizers.SetBands 'headset:1038:2202:1-2' parametric_eq \
    '[(100.0, 3.0, 0.707, "peaking"), (1000.0, 0.0, 0.707, "peaking")]'
busctl --user monitor org.neorgb.NeoRGB1
```

Python with PyGObject (Gio): see `examples/eq.py`.

```python
from gi.repository import Gio, GLib
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
reply = bus.call_sync("org.neorgb.NeoRGB1", "/org/neorgb/NeoRGB1",
                      "org.neorgb.NeoRGB1.Equalizers", "List", None, None,
                      Gio.DBusCallFlags.NONE, -1, None)
print(reply.unpack()[0])
```
