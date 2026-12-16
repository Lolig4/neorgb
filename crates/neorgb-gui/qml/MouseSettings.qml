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
    property bool showButtons: false
    spacing: 14
    function set(patch) { patch.key = key; if (patch.profile === undefined) patch.profile = at; backend.call("set_mouse", patch) }

    function specialName(s) {
        return ({ doubleclick: qsTr("Doppelklick"), wheel_left: qsTr("Rad nach links"), wheel_right: qsTr("Rad nach rechts"), wheel_up: qsTr("Rad hoch"), wheel_down: qsTr("Rad runter"),
            ratchet: qsTr("Rad-Rasterung umschalten"), dpi_cycle_up: qsTr("DPI-Stufen durchschalten"), dpi_cycle_down: qsTr("DPI-Stufen rückwärts"), dpi_up: qsTr("DPI höher"), dpi_down: qsTr("DPI niedriger"),
            dpi_alternate: qsTr("Zweite DPI-Stufe, solange gedrückt"), dpi_default: qsTr("Standard-DPI"), profile_cycle_up: qsTr("Profile durchschalten"), profile_cycle_down: qsTr("Profile rückwärts"),
            profile_up: qsTr("Nächstes Profil"), profile_down: qsTr("Voriges Profil"), second_mode: qsTr("Zweite Belegung, solange gedrückt"), battery: qsTr("Akkustand anzeigen") })[s] || s
    }
    function clickName(n) { return [qsTr("Linksklick"), qsTr("Rechtsklick"), qsTr("Mittelklick"), qsTr("Zurück"), qsTr("Vor")][n - 1] || qsTr("Maustaste %1").arg(n) }
    // Linux key codes
    readonly property var keys: {
        var out = []
        function row(codes, names) { for (var i = 0; i < codes.length; i++) out.push({ id: "key:" + codes[i], name: names[i], group: qsTr("Tastatur") }) }
        out = [[164, qsTr("Wiedergabe / Pause")], [163, qsTr("Nächster Titel")], [165, qsTr("Voriger Titel")], [113, qsTr("Stumm")], [115, qsTr("Lauter")], [114, qsTr("Leiser")]]
            .map(function (k) { return { id: "key:" + k[0], name: k[1], group: qsTr("Medien") } })
        row([29, 42, 56, 125, 1, 15, 57, 28, 14, 111, 110, 102, 107, 104, 109, 103, 108, 105, 106],
            [qsTr("Strg"), qsTr("Umschalt"), "Alt", "Super", "Esc", "Tab", qsTr("Leertaste"), "Enter", qsTr("Rücktaste"), qsTr("Entf"), qsTr("Einfg"), qsTr("Pos1"), qsTr("Ende"), qsTr("Bild hoch"), qsTr("Bild runter"), "↑", "↓", "←", "→"])
        row([30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44], "ABCDEFGHIJKLMNOPQRSTUVWXYZ".split(""))
        row([2, 3, 4, 5, 6, 7, 8, 9, 10, 11], "1234567890".split(""))
        row([59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 87, 88], ["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"])
        return out
    }
    function actionName(a) {
        if (a === "none") return qsTr("aus"); if (a === "macro") return qsTr("Makro")
        var kind = a.split(":")[0], arg = a.substring(kind.length + 1)
        if (kind === "button") return clickName(Number(arg)); if (kind === "special") return specialName(arg)
        for (var i = 0; i < keys.length; i++) if (keys[i].id === a) return keys[i].name
        return kind === "key" ? qsTr("Taste (Code %1)").arg(arg) : qsTr("eigene Belegung")
    }
    // what can be chosen for a button; one it has that is not among it comes first
    function actions(button) {
        var can = button.can || {}, out = []
        if (can.none) out.push({ id: "none", name: qsTr("aus"), group: qsTr("Maus") })
        if (can.button) for (var i = 1; i <= 5; i++) out.push({ id: "button:" + i, name: clickName(i), group: qsTr("Maus") })
        if (can.special) ["doubleclick", "wheel_up", "wheel_down", "wheel_left", "wheel_right", "dpi_cycle_up", "dpi_up", "dpi_down", "profile_cycle_up", "profile_up", "profile_down", "second_mode"]
            .forEach(function (s) { out.push({ id: "special:" + s, name: specialName(s), group: qsTr("Maus") }) })
        if (can.key) out = out.concat(keys)
        if (!out.some(function (o) { return o.id === button.action })) out.unshift({ id: button.action, name: actionName(button.action), group: qsTr("Jetzt") })
        return out
    }

    Text { visible: !!ms.mouse.error; width: parent.width; wrapMode: Text.WordWrap; color: Theme.bad; font.pixelSize: 13; text: qsTr(ms.mouse.error || "") }

    Column {
        visible: (ms.mouse.profiles || []).length > 1
        spacing: 6
        SectionLabel { text: qsTr("Profil in der Maus") }
        Row { spacing: 6
            Repeater { model: (ms.mouse.profiles || []).length
                Chip { height: 32; text: String(index + 1); selected: ms.at === index; onClicked: if (!selected) ms.set({ profile: index, active: true }) } } }
    }

    Column {
        visible: ms.steps.length > 0
        width: parent.width; spacing: 6
        SectionLabel { text: qsTr("DPI-Stufen") }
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
                    Text { x: 12; y: 10; text: qsTr("Stufe %1").arg(index + 1); color: step.r.active ? Theme.accent : Theme.muted; font.pixelSize: 12; font.weight: Font.DemiBold }
                    Text {
                        visible: !!step.r.switchable && !step.r.active   // the one in use stays on
                        anchors.right: parent.right; anchors.rightMargin: 12; y: 10; font.pixelSize: 12
                        text: step.r.enabled ? qsTr("an") : qsTr("aus"); color: toggle.containsMouse ? Theme.text : (step.r.enabled ? Theme.good : Theme.faint)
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
            text: (ms.profile.dpi_max ? qsTr("Möglich sind %1 bis %2.").arg(ms.profile.dpi_min).arg(ms.profile.dpi_max) + " " : "") + qsTr("Klick auf eine Stufe wählt sie aus.") }
    }

    RowLayout {
        width: parent.width; spacing: 28
        Column { visible: (ms.profile.rates || []).length > 0; spacing: 6; Layout.alignment: Qt.AlignTop
            SectionLabel { text: qsTr("Abtastrate") }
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
                SectionLabel { text: (ms.profile.leds || []).length > 1 ? qsTr("Licht der Maus %1").arg(index + 1) : qsTr("Licht der Maus") }
                Row { spacing: 6
                    Repeater { model: light.modes
                        Chip { height: 32; text: ({ off: qsTr("aus"), on: qsTr("Dauerlicht"), cycle: qsTr("Farbwechsel"), breathing: qsTr("Atmen") })[modelData]; selected: light.led.mode === modelData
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

    Column {
        visible: (ms.profile.buttons || []).length > 0
        width: parent.width; spacing: 10
        Chip { height: 32; radius: 9; text: ms.showButtons ? qsTr("Tastenbelegung ausblenden") : qsTr("Tastenbelegung"); onClicked: ms.showButtons = !ms.showButtons }
        Loader {
            width: parent.width; active: ms.showButtons; visible: active
            sourceComponent: GridLayout {
                columns: Math.max(1, Math.floor(width / 400)); columnSpacing: 24; rowSpacing: 8
                Repeater {
                    model: (ms.profile.buttons || []).length
                    RowLayout {
                        id: line
                        readonly property string action: ((ms.profile.buttons || [])[index] || {}).action || "unknown"
                        // by the action only: other changes must not close an open list
                        property var list: ms.actions((ms.profile.buttons || [])[index] || ({}))
                        onActionChanged: list = ms.actions((ms.profile.buttons || [])[index] || ({}))
                        Layout.fillWidth: true; spacing: 10
                        Text { Layout.preferredWidth: 180; text: qsTr((ms.mouse.names || [])[index] || "") || qsTr("Taste %1").arg(index + 1); color: Theme.text; font.pixelSize: 13; elide: Text.ElideRight }
                        NCombo {
                            Layout.preferredWidth: 200
                            model: line.list; textRole: "name"
                            section: function (i) { return line.list[i] ? line.list[i].group : "" }
                            currentIndex: line.list.map(function (o) { return o.id }).indexOf(line.action)
                            onActivated: function (i) { if (line.list[i].id !== line.action) ms.set({ button: index, action: line.list[i].id }) }
                        }
                    }
                }
            }
        }
    }

    RowLayout {
        width: parent.width; spacing: 12
        Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
            text: qsTr("Wird in der Maus gespeichert und gilt auch ohne NeoRGB. Vor der ersten Änderung legt NeoRGB eine Sicherung an.") }
        NButton { text: qsTr("Neu einlesen"); onClicked: ms.set({ reload: true }) }
    }
}
