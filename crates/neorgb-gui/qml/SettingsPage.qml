import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

Flickable {
    id: page
    property var win
    readonly property var st: win.st
    contentHeight: col.implicitHeight + 56
    clip: true
    WheelScroll { flick: page }
    onVisibleChanged: if (visible) backend.refreshAutostart()     // may have been changed elsewhere
    Component.onCompleted: backend.refreshAutostart()

    ColumnLayout {
        id: col
        x: 28; y: 28
        width: Math.min(page.width - 56, 860)
        spacing: Theme.gap

        Text { text: qsTr("Einstellungen"); color: Theme.text; font.pixelSize: 26; font.weight: Font.Bold }

        Card {
            Layout.fillWidth: true
            title: qsTr("Sprache")
            Row {
                spacing: 8
                Chip { text: "Deutsch"; selected: backend.language === "de"; onClicked: backend.setLanguage("de") }
                Chip { text: "English"; selected: backend.language === "en"; onClicked: backend.setLanguage("en") }
            }
        }

        Card {
            Layout.fillWidth: true
            title: qsTr("Scrollen")
            subtitle: qsTr("100 % scrollt das Mausrad so weit wie in anderen Programmen, nach den Einstellungen des Systems.")
            GridLayout {
                width: parent.width; columns: 2; columnSpacing: 24
                Text { text: qsTr("Geschwindigkeit"); color: Theme.muted; font.pixelSize: 13; Layout.fillWidth: true }
                NSlider { Layout.preferredWidth: 300; from: 10; to: 500; stepSize: 10; suffix: " %"; set: backend.scrollSpeed
                    onMoved: backend.scrollSpeed = value }
            }
        }

        Card {
            Layout.fillWidth: true
            title: qsTr("Beleuchtung")
            GridLayout {
                width: parent.width; columns: 2; columnSpacing: 24
                Text { text: qsTr("Bilder pro Sekunde"); color: Theme.muted; font.pixelSize: 13; Layout.fillWidth: true }
                NSlider { Layout.preferredWidth: 300; from: 10; to: 60; stepSize: 5; set: ((st.config || {}).lighting || {}).fps || 30
                    onPressedChanged: if (!pressed) backend.call("set_lighting", { fps: value }) }
            }
        }

        Card {
            Layout.fillWidth: true
            title: qsTr("Dienst")
            subtitle: qsTr("Beleuchtung und Lüfter laufen im Hintergrund weiter, auch ohne dieses Fenster.")
            Column {
                width: parent.width; spacing: 8
                NSwitch { text: qsTr("Beleuchtung beim Anmelden starten"); checked: backend.autostart; onToggled: backend.setAutostart(checked) }
                NSwitch { text: qsTr("Lüftersteuerung beim Hochfahren starten"); checked: backend.fanService; enabled: backend.fanServiceInstalled
                    onToggled: backend.setFanService(checked) }
                Text { text: qsTr("Die Lüftersteuerung startet und stoppt sofort mit und fragt nach dem Administrator-Passwort. Ist sie aus, regelt das BIOS die Lüfter.")
                    color: Theme.faint; font.pixelSize: 12; width: parent.width; wrapMode: Text.WordWrap }
                Item { width: 1; height: 4 }
                Text { text: qsTr("Läuft seit %1 min").arg(Math.round((st.uptime || 0) / 60)); color: Theme.muted; font.pixelSize: 13 }
                Row {
                    spacing: 10
                    NButton { text: qsTr("Dienst neu starten"); onClicked: backend.restartDaemon() }
                    NButton { text: qsTr("Ausschalten bis zum Neustart"); danger: true; onClicked: backend.stopDaemon() }
                }
                Text { text: qsTr("Neu starten sucht auch die Geräte neu. Ausgeschaltet bleibt die Beleuchtung bis zum nächsten Anmelden aus, die Lüfter laufen weiter.")
                    color: Theme.faint; font.pixelSize: 12; width: parent.width; wrapMode: Text.WordWrap }
                Text { text: qsTr("Konfiguration: ~/.config/neorgb/config.json"); color: Theme.text; font.family: "monospace"; font.pixelSize: 13 }
            }
        }

        Card {
            Layout.fillWidth: true
            title: qsTr("Über")
            Text { text: qsTr("NeoRGB %1 · GPL-3.0-or-later · mit den Treibern von OpenRGB und der Lüftersteuerung von CoolerControl").arg(backend.version); color: Theme.muted; font.pixelSize: 13 }
        }
    }
}
