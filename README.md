# NeoRGB

RGB-Beleuchtung und Corsair-AIO-/Lüftersteuerung für Linux, in einem Dienst
und einer Oberfläche.

![Übersicht](docs/screenshots/uebersicht.png)

- **Corsair direkt:** iCUE Commander CORE / CORE XT / ST (Pumpe, Lüfter,
  Wassertemperatur, RGB), Lighting Node PRO / CORE, LS100, LT100
- **Lüfter und Pumpe:** Kurven nach Wasser-, CPU-, GPU- oder jedem anderen
  hwmon-Sensor, mit Hysterese, Glättung und begrenzter Regelgeschwindigkeit.
  Fester Wert pro Kanal möglich.
- **Ausfallsicher:** Die Kurven werden zusätzlich in der AIO gespeichert.
  Läuft NeoRGB nicht (Boot, Absturz, Dienst gestoppt), regelt die AIO selbst
  nach Wassertemperatur. Die Pumpe fällt nie unter 50 %. Ab 50 °C Wasser gehen
  alle Kanäle auf 100 %. Fällt der Sensor einer Kurve aus, laufen nur deren
  Kanäle auf einer einstellbaren Leistung (Standard 100 %).
- **Mainboard- und GPU-Lüfter** (NCT67xx, AMD Radeon) mit denselben Kurven
- **WLED** über das Netzwerk, per IP-Adresse eingetragen
- **Alles andere** (ASUS Aura, RAM, Tastatur, Maus) über einen privaten
  OpenRGB-Server, den NeoRGB selbst startet. In dessen Konfiguration sind die
  Corsair-Hubs abgeschaltet, damit nie zwei Programme gleichzeitig auf dasselbe
  Gerät zugreifen.
- **Deutsch und Englisch:** Beim ersten Start fragt die Oberfläche nach der
  Sprache, umstellen geht unter **Einstellungen**. *The app also speaks
  English: pick it on first start or under Settings.*

## Installieren

Fertige Pakete gibt es unter
[Releases](https://github.com/Noronus/neorgb/releases/latest).

| System | Befehl |
|---|---|
| Arch, CachyOS | `sudo pacman -U neorgb-0.2.0-1-any.pkg.tar.zst` |
| Debian 13 | `sudo apt install ./neorgb_0.2.0-1_all.deb` |
| Fedora 45 | `sudo dnf install ./neorgb-0.2.0-1.fc45.noarch.rpm` |

Danach einmal:

```sh
sudo udevadm control --reload && sudo udevadm trigger   # Zugriff auf die Corsair-Geräte
systemctl --user enable --now neorgbd                  # Dienst starten, auch nach jedem Login
```

„NeoRGB“ liegt dann im Startmenü. Kommandozeile: `neorgbctl status`.

Für ASUS Aura, RAM, Tastatur, Maus und andere Nicht-Corsair-Geräte braucht es
zusätzlich `openrgb` samt seinen udev-Regeln. Die Pakete empfehlen es nur.

**Pakete selbst bauen** (braucht `cargo` und podman oder docker):

```sh
cargo xtask package            # Arch, Debian und Fedora
cargo xtask package fedora     # nur eins davon
cargo xtask package --local    # Paket für dieses System ohne Container (Fedora, Debian, Arch)
cargo xtask help               # alle Befehle
```

Im Container wird jedes Paket probeweise installiert und die Oberfläche einmal
geladen. Das Ergebnis liegt in `dist/`. Bei jedem GitHub-Release baut
`.github/workflows/packages.yml` dieselben Pakete und hängt sie an das Release an.

## Entwickeln

Der neue Dienst in Rust (`crates/neorgbd`) ersetzt nach und nach den in Python.
Er nutzt die Treiber aus `vendor/openrgb` und spricht mit derselben Oberfläche.

```sh
git submodule update --init              # OpenRGB und CoolerControl
systemctl --user stop neorgbd            # nie zwei Dienste an denselben Geräten
cargo run                                # Dienst starten, beenden mit Strg+C
cargo run -- --only "Roccat Vulcan TKL Pro"   # nur dieses Gerät suchen
cargo test --workspace
```

`cargo run` nimmt eigene Einstellungen in `~/.config/neorgb-dev`, beim ersten
Mal als Kopie der echten. Noch nicht eingebaut sind Lüfter, WLED, die eigenen
Corsair-Treiber und der Bildschirm-Effekt.

## Bilder

| | |
|---|---|
| ![Kühlung](docs/screenshots/kuehlung.png) **Kühlung**: Kurven pro Lüfter und Pumpe, Punkte ziehen | ![Beleuchtung](docs/screenshots/beleuchtung.png) **Beleuchtung**: ein Effekt für alles oder pro Zone |
| ![Geräte](docs/screenshots/geraete.png) **Geräte**: was an den Lighting Nodes hängt, LEDs zählen | ![Einstellungen](docs/screenshots/einstellungen.png) **Einstellungen** |

## Mainboard- und GPU-Lüfter

Lüfter am Mainboard (NCT67xx, also die meisten ASUS-, MSI- und
Gigabyte-Boards) und an AMD-Grafikkarten erscheinen unter **Kühlung**.
Standard ist „BIOS“ bzw. „GPU“: Dann regelt weiter das Board bzw. die Karte,
und NeoRGB zeigt nur die Drehzahl. Mit „Kurve“ oder „Fest“ übernimmt
NeoRGB. Stoppt der Dienst, regelt wieder das BIOS.

Das Paket lädt den Treiber `nct6775` beim Booten und legt die Gruppe
`neorgb` an. Wer Lüfter steuern will, tritt ihr einmal bei:

```sh
sudo usermod -aG neorgb $USER   # danach neu starten
```

**AMD-Grafikkarten ab RX 7000** lassen ihren Lüfter nur steuern, wenn
Overdrive an ist. Dafür den Kernel-Parameter
`amdgpu.ppfeaturemask=0xfff7ffff` setzen und neu starten. Die Kurve läuft
dann in der Karte selbst, mit 5 Punkten gegen die Hotspot-Temperatur.
Ohne den Parameter zeigt NeoRGB nur die Drehzahl.

## WLED

Unter **Geräte** → „WLED-Gerät hinzufügen“ die IP-Adresse eintragen (z. B.
`10.0.5.120`). NeoRGB fragt die LED-Anzahl beim Controller ab und schickt die
Effekte per DDP (UDP-Port 4048). Der Streifen erscheint danach unter
**Beleuchtung** als eigene Zone. Ist der WLED aus, schaltet NeoRGB ihn beim
Verbinden ein. Läuft NeoRGB nicht, zeigt WLED nach ein paar Sekunden wieder
seinen eigenen Effekt.

## Lighting Nodes einrichten

Lighting Node PRO/CORE erkennen nicht, was angeschlossen ist. Unter
**Geräte** beim Kanal den Typ wählen (z. B. „RGB-LED-Streifen“) und
**LEDs zählen** drücken: Jedes Teil am Kanal leuchtet dann in einer eigenen
Farbe (Rot, Grün, Blau, …). Unten anklicken, wie viele Farben zu sehen sind,
fertig. Ist die Anzahl zu klein, behalten die LEDs dahinter ihre alte Farbe.
Dann leuchten Streifen nur teilweise.

Ist ein Kanal leer, fasst NeoRGB ihn nicht an. Er behält das Licht, das im
Hub gespeichert ist.

## Dateien

| Was | Wo |
|---|---|
| Einstellungen | `~/.config/neorgb/config.json` |
| Original-Hardwarekurven der AIO (vor dem ersten Schreiben) | `~/.config/neorgb/backup/` |
| privater OpenRGB-Server | `~/.config/neorgb/openrgb/` |
| Socket | `$XDG_RUNTIME_DIR/neorgb.sock` |

## Aufbau

```
neorgb/daemon.py          Dienst: Geräte-Threads, Effekte, Lüfterregelung, Socket-API
neorgb/devices/           Commander CORE, Lighting Node, OpenRGB-SDK-Client
neorgb/fancontrol.py      Kurven, Hysterese, Rampen, Failsafe
neorgb/effects.py         Software-Effekte
neorgb/gui/               PySide6/QML-Oberfläche
neorgb/cli.py             neorgbctl
```

Protokolle nach liquidctl, OpenLinkHub und OpenRGB (alle GPL). NeoRGB steht
unter GPL-3.0-or-later.
