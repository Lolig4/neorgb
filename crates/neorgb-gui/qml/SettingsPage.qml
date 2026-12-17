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

        Text { text: qsTr("Settings"); color: Theme.text; font.pixelSize: 26; font.weight: Font.Bold }

        Card {
            Layout.fillWidth: true
            title: qsTr("Language")
            Row {
                spacing: 8
                Chip { text: "Deutsch"; selected: backend.language === "de"; onClicked: backend.setLanguage("de") }
                Chip { text: "English"; selected: backend.language === "en"; onClicked: backend.setLanguage("en") }
            }
        }

        Card {
            Layout.fillWidth: true
            title: qsTr("Scrolling")
            subtitle: qsTr("At 100 % the mouse wheel scrolls as far as in other programs, following the system's settings.")
            GridLayout {
                width: parent.width; columns: 2; columnSpacing: 24
                Text { text: qsTr("Speed"); color: Theme.muted; font.pixelSize: 13; Layout.fillWidth: true }
                NSlider { Layout.preferredWidth: 300; from: 10; to: 500; stepSize: 10; suffix: " %"; set: backend.scrollSpeed
                    onMoved: backend.scrollSpeed = value }
            }
        }

        Card {
            Layout.fillWidth: true
            title: qsTr("Lighting")
            GridLayout {
                width: parent.width; columns: 2; columnSpacing: 24
                Text { text: qsTr("Frames per second"); color: Theme.muted; font.pixelSize: 13; Layout.fillWidth: true }
                NSlider { Layout.preferredWidth: 300; from: 10; to: 60; stepSize: 5; set: ((st.config || {}).lighting || {}).fps || 30
                    onPressedChanged: if (!pressed) backend.call("set_lighting", { fps: value }) }
            }
        }

        Card {
            Layout.fillWidth: true
            title: qsTr("Service")
            subtitle: qsTr("Lighting and fans keep running in the background, also without this window.")
            Column {
                width: parent.width; spacing: 8
                NSwitch { text: qsTr("Start lighting on login"); checked: backend.autostart; onToggled: backend.setAutostart(checked) }
                NSwitch { text: qsTr("Start fan control on boot"); checked: backend.fanService; enabled: backend.fanServiceInstalled
                    onToggled: backend.setFanService(checked) }
                Text { text: qsTr("Fan control starts and stops right away and asks for the administrator password. While it is off, the BIOS controls the fans.")
                    color: Theme.faint; font.pixelSize: 12; width: parent.width; wrapMode: Text.WordWrap }
                Item { width: 1; height: 4 }
                Text { text: qsTr("Running for %1 min").arg(Math.round((st.uptime || 0) / 60)); color: Theme.muted; font.pixelSize: 13 }
                Row {
                    spacing: 10
                    NButton { text: qsTr("Restart service"); onClicked: backend.restartDaemon() }
                    NButton { text: qsTr("Switch off until restart"); danger: true; onClicked: backend.stopDaemon() }
                }
                Text { text: qsTr("Restarting also looks for devices again. Switched off, lighting stays off until the next login; the fans keep running.")
                    color: Theme.faint; font.pixelSize: 12; width: parent.width; wrapMode: Text.WordWrap }
                Text { text: qsTr("Configuration: ~/.config/neorgb/config.json"); color: Theme.text; font.family: "monospace"; font.pixelSize: 13 }
            }
        }

        Card {
            Layout.fillWidth: true
            title: qsTr("About")
            Text { text: qsTr("NeoRGB %1 · GPL-3.0-or-later · with the drivers of OpenRGB and the fan control of CoolerControl").arg(backend.version); color: Theme.muted; font.pixelSize: 13 }
        }
    }
}
