# NeoRGB

RGB lighting and fan control for Linux in one app.

![Overview](docs/screenshots/overview.png)

- **Lighting** for everything [OpenRGB](https://openrgb.org) supports: mainboard,
  RAM, graphics card, keyboard, mouse, fan hubs. Also the ROCCAT Kone XP Air and
  its dock. One effect for everything or one per zone, profiles, saved effects,
  and colours that follow the screen if you like: around its edges, or from the spot
  where you place each fan, strip and keyboard on a picture of the screen.
- **Keyboards** key by key on a real ISO or ANSI layout, so gradients run across the
  keys. A setup page lights each key on the keyboard to check and correct it.
- **Fans and pumps** on the mainboard, on NVIDIA and AMD graphics cards and on AIOs,
  controlled by [CoolerControl](https://docs.coolercontrol.org). A curve can follow any
  temperature sensor, or the average or the hottest of several, with hysteresis, smoothing and a limit on how fast speeds change.
- **Fail-safe:** fan control is a system service of its own and keeps running without
  the app. If it fails, the BIOS takes over again at once. If the sensor of a curve is
  missing, its fans run at a speed you can set (100 % by default).
- **Mouse settings** stored in the mouse: DPI, polling rate, buttons and its own light, for
  all mice [libratbag](https://github.com/libratbag/libratbag) supports and the ROCCAT Kone XP Air.
  Buttons are assigned on a drawing of the mouse. Also shows the battery of the Kone XP Air.
- **Logitech devices** (mice, keyboards, headsets): scroll wheel, key backlight, keys, gestures, switching between
  computers and more, ported from [Solaar](https://github.com/pwr-Solaar/Solaar). What the device forgets is set
  again when it wakes up. Reading was tried on a G604, the rest only against made-up devices.
- **Razer devices:** DPI, polling rate, battery, scroll wheel and simple lights through the drivers of
  [OpenRazer](https://openrazer.github.io), without its kernel module. Macro keys, tilting the wheel and
  blocking keys need the module; NeoRGB controls it if it is installed. Not tried on real devices yet.
- **Headsets:** battery, chat mix, sidetone, volume, equalizer, microphone, lights, noise cancelling and
  power settings through [HeadsetControl](https://github.com/Sapd/HeadsetControl), for the headsets it
  supports. What a headset cannot say is remembered by NeoRGB and sent again at start. Not tried on all models.
- **Other programs** that control the same devices (OpenRGB, OpenRazer's service, Solaar) are closed with a
  notification. This can be switched off in the settings.
- **WLED** over the network, added by IP address, and split into segments by LED address
- **Home Assistant** added like WLED, under Devices: room lights can flash when the screen
  spikes bright
- **Heat map** of the CPU cores and the graphics card
- **English and German**, chosen on first start

## Install

Download the package for your system. All versions and their changes are under
[Releases](https://github.com/Lolig4/neorgb/releases).

| System | Package |
|---|---|
| Fedora 45 | [neorgb-1.5.4-1.fc45.x86_64.rpm](https://github.com/Lolig4/neorgb/releases/download/v1.5.4/neorgb-1.5.4-1.fc45.x86_64.rpm) |
| Debian 13 | [neorgb_1.5.4-1_amd64.deb](https://github.com/Lolig4/neorgb/releases/download/v1.5.4/neorgb_1.5.4-1_amd64.deb) |
| Arch, CachyOS | [neorgb-1.5.4-1-x86_64.pkg.tar.zst](https://github.com/Lolig4/neorgb/releases/download/v1.5.4/neorgb-1.5.4-1-x86_64.pkg.tar.zst) |

Install it from the folder it is in:

```bash
sudo dnf install ./neorgb-1.5.4-1.fc45.x86_64.rpm       # Fedora 45
sudo apt install ./neorgb_1.5.4-1_amd64.deb             # Debian 13
sudo pacman -U ./neorgb-1.5.4-1-x86_64.pkg.tar.zst      # Arch, CachyOS
```

Then open NeoRGB and switch on both services under **Settings**. Or in a terminal:

```bash
systemctl --user enable --now neorgbd                # lighting
sudo systemctl enable --now neorgb-cooling           # fans
sudo usermod -aG neorgb $USER                        # access to the fans, after logging in again
```

Command line: `neorgbctl --help`.

Other programs can read and change device settings, such as equalizers, over a versioned
D-Bus API on the session bus: [docs/API.md](docs/API.md).

**AMD graphics cards from the RX 7000 series on** only allow fan control with Overdrive
enabled: set the kernel parameter `amdgpu.ppfeaturemask=0xfff7ffff` and reboot.

## Corsair Commander CORE

Fan control handles the pump and the fans (needs `liquidctl`). While NeoRGB controls the
lights, the hub no longer follows the speeds stored in it, so the lighting driver reads them
and sends them to the hub itself. If that fails, it gives the lights up and the hub takes
over again. To leave the lights of this hub alone, set `"commander_core": false` under
`"openrgb"` in `~/.config/neorgb/config.json`.
Lighting Node PRO / CORE, LS100 and LT100 are not affected.

The earlier Python version is in the `python` branch.

## Structure

| Part | Purpose | Runs as |
|---|---|---|
| `crates/neorgb-gui` | User interface (QML) and tray | user |
| `crates/neorgbd` | Effects, profiles, devices, `neorgbctl` | user |
| `crates/openrgb-sys` | Drivers from `openrgb` for Rust | in the service |
| `crates/cooling-client` | Connection to `coolercontrold`, root helper | |
| `openrgb` | Device drivers (submodule, our fork) | in the service |
| `crates/ratbag-sys` | Mouse drivers from `libratbag` for Rust | in the service |
| `libratbag` | Mouse settings (submodule, our fork) | in the service |
| `crates/openrazer-sys` | Razer drivers from `openrazer`, run in user space | in the service |
| `crates/razer-light` | Finds the Razer lights OpenRGB lacks, for `cargo xtask razer-devices` | |
| `openrazer` | Razer devices (submodule, the original) | in the service |
| `crates/headsetcontrol-sys` | Headset library from `headsetcontrol` for Rust | in the service |
| `headsetcontrol` | Headset settings (submodule, the original) | in the service |
| `coolercontrol` | Fans and temperatures (submodule, our fork) | root |

## Development

```bash
git submodule update --init
systemctl --user stop neorgbd      # never run two services on the same devices
cargo run                          # service, with its own settings in ~/.config/neorgb-dev
cargo run -p neorgb-gui            # user interface
cargo test --workspace

cargo xtask package                # packages for Arch, Debian and Fedora in containers
cargo xtask package --local        # package for this system (Fedora, Debian, Arch)
cargo xtask help
```

On Fedora this needs: `sudo dnf install cargo gcc-c++ clang-devel cmake libusb1-devel
hidapi-devel mbedtls-devel libevdev-devel glib2-devel libdrm-devel protobuf-devel pipewire-devel qt6-qtdeclarative-devel`

Package builds cache compiler results with sccache (volumes `neorgb-cache-*`). So does
`--local` if `sccache` is installed.

Pushing a tag such as `v1.2.0` starts `.github/workflows/packages.yml`: it builds the
packages and then publishes the release with them, notes from `packaging/debian/changelog`. Our own drivers and changes go into the `neorgb` branch of the forks of
[OpenRGB](https://github.com/Lolig4/OpenRGB/tree/neorgb),
[libratbag](https://github.com/Lolig4/libratbag/tree/neorgb) and
[CoolerControl](https://github.com/Lolig4/coolercontrol/tree/neorgb).

## License

GPL-3.0-or-later. The drivers come from OpenRGB (GPL-2.0-or-later), fan control from
CoolerControl (GPL-3.0-or-later), mouse settings from libratbag (MIT), more settings of Logitech devices from Solaar
(GPL-2.0-or-later, in our libratbag fork), Razer devices from
OpenRazer (GPL-2.0-or-later), headsets from HeadsetControl (GPL-3.0-or-later). The drawings of the mice come from
[Piper](https://github.com/libratbag/piper) (GPL-2.0-or-later); `crates/neorgb-gui/mice/convert.py`
adapts them, new ones go into `mice/own`.
