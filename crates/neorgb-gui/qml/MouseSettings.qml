import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

// What a mouse stores itself: DPI steps, polling rate, buttons and its own light.
// Everything shown depends on what the mouse can do.
Column {
    id: ms
    property string key
    property var mouse: ({})
    readonly property int at: mouse.profile || 0
    readonly property var profile: (mouse.profiles || [])[at] || ({})
    readonly property var steps: profile.resolutions || []
    spacing: 14
    function set(patch) { patch.key = key; if (patch.profile === undefined) patch.profile = at; backend.call("set_mouse", patch) }

    function specialName(s) {
        return ({ doubleclick: qsTr("Double click"), wheel_left: qsTr("Wheel left"), wheel_right: qsTr("Wheel right"), wheel_up: qsTr("Wheel up"), wheel_down: qsTr("Wheel down"),
            ratchet: qsTr("Toggle wheel ratchet"), dpi_cycle_up: qsTr("Cycle DPI steps"), dpi_cycle_down: qsTr("Cycle DPI steps back"), dpi_up: qsTr("DPI up"), dpi_down: qsTr("DPI down"),
            dpi_alternate: qsTr("Second DPI step while held"), dpi_default: qsTr("Default DPI"), profile_cycle_up: qsTr("Cycle profiles"), profile_cycle_down: qsTr("Cycle profiles back"),
            profile_up: qsTr("Next profile"), profile_down: qsTr("Previous profile"), second_mode: qsTr("Second assignment while held"), battery: qsTr("Show battery level") })[s] || s
    }
    function clickName(n) { return [qsTr("Left click"), qsTr("Right click"), qsTr("Middle click"), qsTr("Back"), qsTr("Forward")][n - 1] || qsTr("Mouse button %1").arg(n) }
    // Linux key codes
    readonly property var keys: {
        var out = []
        function row(codes, names) { for (var i = 0; i < codes.length; i++) out.push({ id: "key:" + codes[i], name: names[i], group: qsTr("Keyboard") }) }
        out = [[164, qsTr("Play / Pause")], [163, qsTr("Next track")], [165, qsTr("Previous track")], [113, qsTr("Mute")], [115, qsTr("Volume up")], [114, qsTr("Volume down")]]
            .map(function (k) { return { id: "key:" + k[0], name: k[1], group: qsTr("Media") } })
        row([29, 42, 56, 125, 1, 15, 57, 28, 14, 111, 110, 102, 107, 104, 109, 103, 108, 105, 106],
            [qsTr("Ctrl"), qsTr("Shift"), "Alt", "Super", "Esc", "Tab", qsTr("Space"), "Enter", qsTr("Backspace"), qsTr("Del"), qsTr("Insert"), qsTr("Home"), qsTr("End"), qsTr("Page up"), qsTr("Page down"), "↑", "↓", "←", "→"])
        row([30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44], "ABCDEFGHIJKLMNOPQRSTUVWXYZ".split(""))
        row([2, 3, 4, 5, 6, 7, 8, 9, 10, 11], "1234567890".split(""))
        // what these type depends on the keyboard layout
        row([26, 39, 40, 12, 13, 27, 43, 41, 86, 51, 52, 53], [qsTr("["), qsTr(";"), qsTr("'"), qsTr("-"), qsTr("="), qsTr("]"), qsTr("\\"), qsTr("`"), qsTr("< (next to Shift)"), ",", ".", qsTr("/")])
        row([59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 87, 88], ["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"])
        return out
    }
    function actionName(a) {
        if (a === "none") return qsTr("off"); if (a === "macro") return qsTr("Macro")
        var kind = a.split(":")[0], arg = a.substring(kind.length + 1)
        if (kind === "button") return clickName(Number(arg)); if (kind === "special") return specialName(arg)
        for (var i = 0; i < keys.length; i++) if (keys[i].id === a) return keys[i].name
        return kind === "key" ? qsTr("Key (code %1)").arg(arg) : qsTr("custom assignment")
    }
    // what can be chosen for a button; one it has that is not among it comes first
    function actions(button) {
        var can = button.can || {}, out = []
        if (can.none) out.push({ id: "none", name: qsTr("off"), group: qsTr("Mouse") })
        if (can.button) for (var i = 1; i <= 5; i++) out.push({ id: "button:" + i, name: clickName(i), group: qsTr("Mouse") })
        if (can.special) ["doubleclick", "wheel_up", "wheel_down", "wheel_left", "wheel_right", "dpi_cycle_up", "dpi_up", "dpi_down", "profile_cycle_up", "profile_up", "profile_down", "second_mode"]
            .forEach(function (s) { out.push({ id: "special:" + s, name: specialName(s), group: qsTr("Mouse") }) })
        if (can.key) out = out.concat(keys)
        if (!out.some(function (o) { return o.id === button.action })) out.unshift({ id: button.action, name: actionName(button.action), group: qsTr("Current") })
        return out
    }

    Text { visible: !!ms.mouse.error; width: parent.width; wrapMode: Text.WordWrap; color: Theme.bad; font.pixelSize: 13; text: qsTr(ms.mouse.error || "") }

    Column {
        visible: (ms.mouse.profiles || []).length > 1
        spacing: 6
        SectionLabel { text: qsTr("Profile in the mouse") }
        Row { spacing: 6
            Repeater { model: (ms.mouse.profiles || []).length
                Chip { height: 32; text: String(index + 1); selected: ms.at === index; onClicked: if (!selected) ms.set({ profile: index, active: true }) } } }
    }

    Column {
        visible: ms.steps.length > 0
        width: parent.width; spacing: 6
        SectionLabel { text: qsTr("DPI steps") }
        Flow {
            width: parent.width; spacing: 10
            Repeater {
                model: ms.steps.length
                Rectangle {
                    id: step
                    readonly property var r: ms.steps[index] || ({})
                    width: 132; height: 84; radius: 10
                    color: r.active ? Theme.cardHi : Theme.panel
                    border.color: r.active ? Theme.accent : Theme.line; border.width: r.active ? 2 : 1
                    MouseArea { anchors.fill: parent; enabled: step.r.enabled !== false && !step.r.active; cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                        onClicked: ms.set({ resolution: index, active: true }) }
                    Text { x: 12; y: 10; text: qsTr("Step %1").arg(index + 1); color: step.r.active ? Theme.accent : Theme.muted; font.pixelSize: 12; font.weight: Font.DemiBold }
                    Text {
                        visible: !!step.r.switchable && !step.r.active   // the one in use stays on
                        anchors.right: parent.right; anchors.rightMargin: 12; y: 10; font.pixelSize: 12
                        text: step.r.enabled ? qsTr("on") : qsTr("off"); color: toggle.containsMouse ? Theme.text : (step.r.enabled ? Theme.good : Theme.faint)
                        MouseArea { id: toggle; anchors.fill: parent; anchors.margins: -8; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: ms.set({ resolution: index, enabled: !step.r.enabled }) }
                    }
                    TextField {
                        id: field
                        function sync() { if (!activeFocus) text = String(step.r.dpi || "") }
                        Component.onCompleted: sync()
                        Connections { target: step; function onRChanged() { field.sync() } }
                        x: 10; y: 36; width: parent.width - 20; height: 36; opacity: step.r.enabled === false ? 0.5 : 1
                        color: Theme.text; font.pixelSize: 16; font.weight: Font.DemiBold; selectByMouse: true
                        validator: IntValidator { bottom: 0; top: 99999 }
                        background: Rectangle { radius: 8; color: Theme.card; border.color: field.activeFocus ? Theme.accent : Theme.line }
                        onEditingFinished: {
                            var n = Math.max(ms.profile.dpi_min || 50, Math.min(ms.profile.dpi_max || 99999, Number(text) || step.r.dpi))
                            text = String(n)
                            if (n !== step.r.dpi) ms.set({ resolution: index, dpi: n })
                        }
                    }
                }
            }
        }
        Text { width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
            text: (ms.profile.dpi_max ? qsTr("%1 to %2 are possible.").arg(ms.profile.dpi_min).arg(ms.profile.dpi_max) + " " : "") + qsTr("Click a step to select it.") }
    }

    RowLayout {
        width: parent.width; spacing: 28
        Column { visible: (ms.profile.rates || []).length > 0; spacing: 6; Layout.alignment: Qt.AlignTop
            SectionLabel { text: qsTr("Polling rate") }
            Row { spacing: 6
                Repeater { model: ms.profile.rates || []
                    Chip { height: 32; text: modelData + " Hz"; selected: ms.profile.rate === modelData; onClicked: if (!selected) ms.set({ rate: modelData }) } } } }
        Repeater {
            model: (ms.profile.leds || []).length
            Column {
                id: light
                readonly property var led: (ms.profile.leds || [])[index] || ({})
                readonly property var modes: led.modes || []
                spacing: 6; Layout.alignment: Qt.AlignTop
                SectionLabel { text: (ms.profile.leds || []).length > 1 ? qsTr("Light of the mouse %1").arg(index + 1) : qsTr("Light of the mouse") }
                Row { spacing: 6
                    Repeater { model: light.modes
                        Chip { height: 32; text: ({ off: qsTr("off"), on: qsTr("Steady"), cycle: qsTr("Colour shift"), breathing: qsTr("Breathing") })[modelData]; selected: light.led.mode === modelData
                            onClicked: if (!selected) ms.set({ led: index, mode: modelData }) } }
                    Rectangle { visible: light.led.mode === "on" || light.led.mode === "breathing"; width: 32; height: 32; radius: 9; color: light.led.color || "#000000"; border.color: Theme.line
                        MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: { picker.led = index; picker.openWith(parent.color); picker.changed = false } } }
                }
            }
        }
        Item { Layout.fillWidth: true }
    }
    ColorPicker {
        id: picker
        property int led: 0
        property bool changed: false
        parent: Overlay.overlay
        anchors.centerIn: parent
        onPicked: changed = true
        onClosed: if (changed) ms.set({ led: led, color: current.toString() })
    }

    Chip { visible: (ms.profile.buttons || []).length > 0; height: 32; radius: 9; text: qsTr("Button assignment"); onClicked: assignment.open() }
    MouseButtons { id: assignment; settings: ms }

    RowLayout {
        width: parent.width; spacing: 12
        Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
            text: qsTr("Stored in the mouse, also works without NeoRGB. NeoRGB makes a backup before the first change.") }
        NButton { text: qsTr("Read again"); onClicked: ms.set({ reload: true }) }
    }
}
