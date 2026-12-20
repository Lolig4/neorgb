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
            id: cf
            readonly property var c: st.conflicts || ({})
            readonly property var programs: c.programs || []
            Layout.fillWidth: true
            visible: c.stop !== undefined
            title: qsTr("Other programs")
            subtitle: qsTr("OpenRGB, OpenRazer's service and others control the same devices. Two at once overwrite each other.")
            Column {
                width: parent.width; spacing: 8
                NSwitch { text: qsTr("Close such programs and notify me"); checked: !!cf.c.stop; onToggled: backend.call("set_conflicts", { stop: checked }) }
                Text { text: qsTr("System services are only stopped with the administrator password. Switched off, NeoRGB only warns and leaves Razer devices to OpenRazer while its service runs.")
                    color: Theme.faint; font.pixelSize: 12; width: parent.width; wrapMode: Text.WordWrap }
                Repeater {
                    model: cf.programs.length
                    Row {
                        id: prog
                        readonly property var p: cf.programs[index] || ({})
                        height: 32; spacing: 8
                        Rectangle { width: 9; height: 9; radius: 5; anchors.verticalCenter: parent.verticalCenter; color: Theme.warn }
                        Text { anchors.verticalCenter: parent.verticalCenter; color: Theme.text; font.pixelSize: 13
                            text: (prog.p.state === "stopping" ? qsTr("%1 is being closed") : qsTr("%1 is running")).arg(prog.p.name || "") }
                        NButton { visible: !!prog.p.system; text: qsTr("Stop it"); onClicked: backend.call("stop_conflict", { name: prog.p.name }) }
                    }
                }
            }
        }

        Card {
            id: rm
            readonly property var m: st.razer_module || ({})
            readonly property var commands: m.commands || []
            readonly property bool there: m.state === "active" || m.state === "installed"
            property bool open: false
            Layout.fillWidth: true
            visible: !!m.state
            title: qsTr("OpenRazer driver")
            subtitle: qsTr("A kernel driver for Razer devices. NeoRGB needs it only for a few functions.")
            Column {
                width: parent.width; spacing: 10
                Row {
                    spacing: 8
                    Rectangle { width: 9; height: 9; radius: 5; anchors.verticalCenter: parent.verticalCenter; color: rm.m.state === "active" ? Theme.good : rm.there ? Theme.warn : Theme.faint }
                    Text { color: Theme.text; font.pixelSize: 13; text: ({ active: qsTr("Detected"), installed: qsTr("Installed, but not loaded"),
                        unbuilt: qsTr("Installed, but not built for the running kernel"), missing: qsTr("Not installed") })[rm.m.state] || "" }
                }
                Text { visible: rm.m.state !== "active"; width: parent.width; wrapMode: Text.WordWrap; color: Theme.muted; font.pixelSize: 13
                    text: qsTr("Does not work without it: macro keys (M1 to M6), tilting the mouse wheel, and blocking the Windows key, Alt+Tab and Alt+F4. Light, DPI, battery and everything else work without it.") }
                Text { visible: rm.m.state === "installed"; width: parent.width; wrapMode: Text.WordWrap; color: Theme.muted; font.pixelSize: 13
                    text: qsTr("It loads by itself as soon as a supported Razer device is connected.") }
                Text { visible: rm.m.state !== "active" && !!rm.m.secure_boot; width: parent.width; wrapMode: Text.WordWrap; color: Theme.warn; font.pixelSize: 13
                    text: rm.m.key ? qsTr("Secure Boot detected: the kernel only loads the driver with a key of your own. The commands set it up.")
                        : qsTr("Secure Boot detected: the kernel may refuse the driver unless it is signed with a key this computer trusts.") }
                Text { visible: !!rm.m.eac; width: parent.width; wrapMode: Text.WordWrap; color: Theme.bad; font.pixelSize: 13
                    text: qsTr("Easy Anti-Cheat v2 detected: games like Fortnite only accept kernel drivers signed by a known organization. A driver built on your own computer is not, so they may no longer start.") }
                Row {
                    spacing: 10
                    visible: rm.m.state !== "active"
                    NButton { visible: rm.commands.length > 0; text: rm.open ? qsTr("Hide commands") : qsTr("Show commands"); onClicked: rm.open = !rm.open }
                    NButton { text: qsTr("Open instructions"); onClicked: Qt.openUrlExternally("https://openrazer.github.io/#download") }
                }
                Text { visible: !rm.there && rm.commands.length === 0; width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
                    text: qsTr("There are no ready commands for this system.") }
                Column {
                    visible: rm.open && rm.commands.length > 0
                    width: parent.width; spacing: 10
                    Rectangle {
                        width: parent.width; height: cmds.implicitHeight + 24; radius: 8
                        color: Theme.panel; border.color: Theme.line
                        TextEdit { id: cmds; x: 12; y: 12; width: parent.width - 24; text: rm.commands.join("\n"); readOnly: true; selectByMouse: true; wrapMode: TextEdit.WrapAnywhere
                            color: Theme.text; selectionColor: Theme.accent; font.family: "monospace"; font.pixelSize: 13 }
                    }
                    NButton { text: qsTr("Copy"); onClicked: backend.copyText(rm.commands.join("\n")) }
                    Text { width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12; text: qsTr("Run them in a terminal one after the other, then restart the computer.") }
                    Text { visible: !!rm.m.headers; width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
                        text: qsTr("If the kernel headers are not found, your kernel comes from somewhere else: get the matching headers there.") }
                    Text { visible: !!rm.m.key; width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
                        text: qsTr("The last command asks for a password for the key. After the restart pick “Enroll MOK” and enter it.") }
                }
            }
        }

        Card {
            Layout.fillWidth: true
            title: qsTr("About")
            Text { text: qsTr("NeoRGB %1 · GPL-3.0-or-later · with the drivers of OpenRGB and the fan control of CoolerControl").arg(backend.version); color: Theme.muted; font.pixelSize: 13 }
        }
    }
}
