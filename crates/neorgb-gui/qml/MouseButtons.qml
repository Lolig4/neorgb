import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

// What the buttons of a mouse do: a picture of it with a line from each button to its choice.
// Lies over the page inside the window.
Popup {
    id: pop
    property var device                  // its entry in the settings: name, ids, error
    property var setting                 // the setting of type "buttons"
    signal chosen(int button, string action)
    readonly property var buttons: setting.value || []
    // the Kone has every button a second time, for while Easy-Shift is held
    readonly property int perLayer: picture.kind === "roccat-kone-xp-air" ? 15 : buttons.length
    readonly property bool layers: buttons.length > perLayer
    property bool shifted: false
    readonly property int first: layers && shifted ? perLayer : 0
    property int hovered: -1
    // which buttons stand on which side; those the picture does not show are added below
    readonly property var sides: {
        var l = picture.drawing.left.filter(function (b) { return b < pop.perLayer }), r = picture.drawing.right.filter(function (b) { return b < pop.perLayer })
        for (var b = 0; b < perLayer; b++)
            if (!picture.drawing.buttons[b]) (l.length <= r.length ? l : r).push(b)
        return [l, r]
    }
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
    readonly property int rowH: 54
    readonly property int sideW: 224

    parent: Overlay.overlay
    anchors.centerIn: parent
    width: Math.min(parent ? parent.width - 40 : 1040, 1040)
    height: Math.min(parent ? parent.height - 40 : 680, 680)
    padding: 22
    modal: true; focus: true
    Overlay.modal: Rectangle { color: Qt.rgba(0.03, 0.04, 0.06, 0.72) }
    background: Rectangle { radius: Theme.radius; color: Theme.card; border.color: Theme.line }
    onOpened: shifted = false

    contentItem: ColumnLayout {
        spacing: 14
        RowLayout {
            Layout.fillWidth: true; spacing: 10
            Column {
                Layout.fillWidth: true; spacing: 2
                Text { text: qsTr("Button assignment"); color: Theme.text; font.pixelSize: 18; font.weight: Font.DemiBold }
                Text { width: parent.width; elide: Text.ElideRight; color: Theme.muted; font.pixelSize: 12
                    text: pop.device.name || "" }
            }
            Chip { visible: pop.layers; height: 32; text: qsTr("Normal"); selected: !pop.shifted; onClicked: pop.shifted = false }
            Chip { visible: pop.layers; height: 32; text: qsTr("With Easy-Shift"); selected: pop.shifted; onClicked: pop.shifted = true }
            NButton { text: qsTr("Done"); primary: true; onClicked: pop.close() }
        }
        Text { visible: !!pop.device.error; Layout.fillWidth: true; wrapMode: Text.WordWrap; color: Theme.bad; font.pixelSize: 13; text: qsTr(pop.device.error || "") }

        Flickable {
            id: scroll
            Layout.fillWidth: true; Layout.fillHeight: true
            clip: true; contentHeight: map.height; boundsBehavior: Flickable.StopAtBounds
            WheelScroll { flick: scroll }
            ScrollBar.vertical: ScrollBar {}
            Item {
                id: map
                width: scroll.width
                height: Math.max(scroll.height, Math.max(pop.sides[0].length, pop.sides[1].length) * pop.rowH)
                function rowY(side, i) { return (height - pop.sides[side].length * pop.rowH) / 2 + i * pop.rowH }

                MousePicture {
                    id: picture
                    // stays in view while a long list scrolls
                    x: (map.width - width) / 2; y: scroll.contentY + (scroll.height - height) / 2
                    // as large as fits between the two sides
                    readonly property real factor: Math.min(1.6, Math.min(scroll.height, 520) / drawing.h, (map.width - 2 * pop.sideW - 90) / drawing.w)
                    width: drawing.w * factor; height: drawing.h * factor
                    ids: pop.device.ids || ""; marked: pop.hovered
                    onEntered: function (b) { pop.hovered = b }
                    onClicked: function (b) { for (var s = 0; s < 2; s++) { var i = pop.sides[s].indexOf(b); if (i >= 0) (s ? rightRows : leftRows).itemAt(i).choose() } }
                }
                Canvas {
                    id: lines
                    anchors.fill: parent
                    Connections { target: pop; function onHoveredChanged() { lines.requestPaint() } function onSidesChanged() { lines.requestPaint() } }
                    Connections { target: picture; function onXChanged() { lines.requestPaint() } function onYChanged() { lines.requestPaint() } function onHeightChanged() { lines.requestPaint() } }
                    onPaint: {
                        var c = getContext("2d")
                        c.reset()
                        for (var s = 0; s < 2; s++) for (var i = 0; i < pop.sides[s].length; i++) {
                            var b = pop.sides[s][i], shown = picture.drawing.buttons[b]
                            if (!shown) continue
                            var on = b === pop.hovered, y = map.rowY(s, i) + 33, d = s ? -1 : 1
                            var x = s ? width - pop.sideW - 6 : pop.sideW + 6
                            var px = picture.x + shown.at[0] * picture.unit, py = picture.y + shown.at[1] * picture.unit
                            c.strokeStyle = c.fillStyle = on ? Theme.accent : Theme.muted
                            c.lineWidth = on ? 2 : 1
                            c.beginPath(); c.moveTo(x, y); c.lineTo(x + 16 * d, y); c.lineTo(px, py); c.stroke()
                            c.beginPath(); c.arc(px, py, on ? 4 : 3, 0, 2 * Math.PI); c.fill()
                        }
                    }
                }
                component Choice: Item {
                    id: line
                    required property int modelData      // the button, counted without layers
                    readonly property int button: pop.first + modelData
                    readonly property var now: pop.buttons[button] || ({})
                    readonly property string action: now.action || "unknown"
                    // as text: a state without changes here must not close an open list
                    readonly property string can: JSON.stringify(now.can || {})
                    readonly property var list: pop.actions({ action: action, can: JSON.parse(can) })
                    function choose() { combo.forceActiveFocus(); combo.popup.open() }
                    width: pop.sideW; height: pop.rowH
                    HoverHandler { onHoveredChanged: if (hovered) pop.hovered = line.modelData; else if (pop.hovered === line.modelData) pop.hovered = -1 }
                    Text { width: parent.width; elide: Text.ElideRight; font.pixelSize: 11; color: pop.hovered === line.modelData ? Theme.accent : Theme.muted
                        text: qsTr((pop.setting.names || [])[line.modelData] || "") || qsTr("Button %1").arg(line.modelData + 1) }
                    NCombo {
                        id: combo
                        y: 16; width: parent.width
                        model: line.list; textRole: "name"
                        section: function (i) { return line.list[i] ? line.list[i].group : "" }
                        currentIndex: line.list.map(function (o) { return o.id }).indexOf(line.action)
                        onActivated: function (i) { if (line.list[i].id !== line.action) pop.chosen(line.button, line.list[i].id) }
                    }
                }
                Repeater { id: leftRows; model: pop.sides[0]; Choice { required property int index; x: 0; y: map.rowY(0, index) } }
                Repeater { id: rightRows; model: pop.sides[1]; Choice { required property int index; x: map.width - width; y: map.rowY(1, index) } }
            }
        }
        Text {
            // same height in both layers, so switching moves nothing
            Layout.fillWidth: true; elide: Text.ElideRight; color: Theme.faint; font.pixelSize: 12
            visible: pop.layers || picture.kind === "fallback"
            text: pop.shifted && !pop.buttons.slice(0, pop.perLayer).some(function (b) { return b.action === "special:second_mode" })
                  ? qsTr("Only takes effect once a button under “Normal” is set to “Second assignment while held”.")
                  : (picture.kind !== "fallback" ? "" : qsTr("Generic drawing: the buttons of this mouse may be in other places."))
        }
    }
}
