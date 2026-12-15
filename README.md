# NeoRGB

RGB-Beleuchtung und Lüftersteuerung für Linux in einer Oberfläche.

![Übersicht](docs/screenshots/uebersicht.png)

- **Beleuchtung** für alles, was [OpenRGB](https://openrgb.org) kennt: Mainboard,
  RAM, Grafikkarte, Tastatur, Maus, Lüfter-Hubs. Dazu die ROCCAT Kone XP Air mit
  ihrem Dock. Ein Effekt für alles oder pro Zone, Profile,
  gespeicherte Effekte, auf Wunsch passend zum Bildschirminhalt.
- **Lüfter und Pumpen** am Mainboard, an NVIDIA- und AMD-Grafikkarten und an AIOs,
  geregelt von [CoolerControl](https://docs.coolercontrol.org). Kurven nach jedem
  Temperatursensor, mit Hysterese, Glättung und begrenzter Regelgeschwindigkeit.
- **Ausfallsicher:** Die Lüftersteuerung ist ein eigener Systemdienst und läuft ohne
  das Programm weiter. Fällt sie aus, übernimmt sofort wieder das BIOS. Fehlt der
  Sensor einer Kurve, laufen ihre Lüfter mit einstellbarer Leistung (Standard 100 %).
- **WLED** über das Netzwerk, per IP-Adresse eingetragen
- **Wärmebild** von CPU-Kernen und Grafikkarte
- **Deutsch und Englisch.** *The app also speaks English: pick it on first start.*

## Installieren

| System | Befehl |
|---|---|
| Fedora 45 | `sudo dnf install ./neorgb-0.3.0-1.fc45.x86_64.rpm` |
| Debian 13 | `sudo apt install ./neorgb_0.3.0-1_amd64.deb` |
| Arch, CachyOS | `sudo pacman -U neorgb-0.3.0-1-x86_64.pkg.tar.zst` |

Danach NeoRGB öffnen und unter **Einstellungen** beide Dienste einschalten. Oder im
Terminal:

```sh
systemctl --user enable --now neorgbd                # Beleuchtung
sudo systemctl enable --now neorgb-cooling           # Lüfter
sudo usermod -aG neorgb $USER                        # Zugriff darauf, nach neuem Anmelden
```

Kommandozeile: `neorgbctl --help`.

**AMD-Grafikkarten ab RX 7000** lassen ihren Lüfter nur steuern, wenn Overdrive an
ist: Kernel-Parameter `amdgpu.ppfeaturemask=0xfff7ffff` setzen und neu starten.

## Corsair Commander CORE

Pumpe und Lüfter regelt die Lüftersteuerung (braucht `liquidctl`). Die **Beleuchtung**
an diesem Hub ist vorerst aus: Es ist noch nicht an einem echten Gerät geprüft, ob die
Pumpe ihre Einstellung behält, während NeoRGB das Licht steuert. Wer das testen und dabei
die Wassertemperatur beobachten will, setzt in `~/.config/neorgb/config.json` unter
`"openrgb"` den Eintrag `"commander_core": true`. Lighting Node PRO / CORE, LS100 und
LT100 sind nicht betroffen.

Die frühere Python-Version liegt im Branch `python`.

## Aufbau

| Teil | Aufgabe | läuft als |
|---|---|---|
| `crates/neorgb-gui` | Oberfläche (QML) und Tray | Benutzer |
| `crates/neorgbd` | Effekte, Profile, Geräte, `neorgbctl` | Benutzer |
| `crates/openrgb-sys` | Treiber aus `vendor/openrgb` für Rust | im Dienst |
| `crates/cooling-client` | Verbindung zu `coolercontrold`, Root-Helfer | |
| `vendor/coolercontrol` | Lüfter und Temperaturen | root |

## Entwickeln

```sh
git submodule update --init
systemctl --user stop neorgbd      # nie zwei Dienste an denselben Geräten
cargo run                          # Dienst, mit eigenen Einstellungen in ~/.config/neorgb-dev
cargo run -p neorgb-gui            # Oberfläche
cargo test --workspace

cargo xtask package                # Pakete für Arch, Debian und Fedora in Containern
cargo xtask package --local        # Paket für dieses System (Fedora, Debian, Arch)
cargo xtask help
```

Fedora braucht dafür: `sudo dnf install cargo gcc-c++ clang-devel cmake libusb1-devel
hidapi-devel mbedtls-devel libdrm-devel protobuf-devel pipewire-devel qt6-qtdeclarative-devel`

Die Paketbauten merken sich Übersetztes mit sccache (Volumes `neorgb-cache-*`), auch
`--local`, wenn `sccache` installiert ist.

Bei jedem GitHub-Release baut `.github/workflows/packages.yml` die Pakete und hängt
sie an. Eigene Treiber und Änderungen kommen in den
Branch `neorgb` der Forks von [OpenRGB](https://github.com/Lolig4/OpenRGB/tree/neorgb)
und [CoolerControl](https://github.com/Lolig4/coolercontrol/tree/neorgb).

## Lizenz

GPL-3.0-or-later. Die Treiber stammen von OpenRGB (GPL-2.0-or-later), die
Lüftersteuerung von CoolerControl (GPL-3.0-or-later).
