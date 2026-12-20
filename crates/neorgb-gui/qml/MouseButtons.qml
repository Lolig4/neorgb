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
        // a drawing of this very mouse shows all it has: what is missing there and does nothing is no button
        var own = picture.kind !== "fallback"
        for (var b = 0; b < perLayer; b++)
            if (!picture.drawing.buttons[b] && !(own && (buttons[b] || {}).unused)) (l.length <= r.length ? l : r).push(b)
        return [l, r]
    }
    function specialName(s) {
        return ({ doubleclick: qsTr("Double click"), wheel_left: qsTr("Wheel left"), wheel_right: qsTr("Wheel right"), wheel_up: qsTr("Wheel up"), wheel_down: qsTr("Wheel down"),
            ratchet: qsTr("Toggle wheel ratchet"), dpi_cycle_up: qsTr("Cycle DPI steps"), dpi_cycle_down: qsTr("Cycle DPI steps back"), dpi_up: qsTr("DPI up"), dpi_down: qsTr("DPI down"),
            dpi_alternate: qsTr("Second DPI step while held"), dpi_default: qsTr("Default DPI"), profile_cycle_up: qsTr("Cycle profiles"), profile_cycle_down: qsTr("Cycle profiles back"),
            profile_up: qsTr("Next profile"), profile_down: qsTr("Previous profile"), second_mode: qsTr("Second assignment while held"), battery: qsTr("Show battery level") })[s] || s
    }
    function clickName(n) { return [qsTr("Left click"), qsTr("Right click"), qsTr("Middle click"), qsTr("Back"), qsTr("Forward")][n - 1] || qsTr("Mouse button %1").arg(n) }
    // Linux key codes.  What they type depends on the keyboard layout, asked for each time this opens.
    property var typed: ({})
    readonly property var modifiers: [[29, qsTr("Ctrl")], [42, qsTr("Shift")], [56, "Alt"], [125, "Super"]]
    readonly property var keys: {
        var out = [], us = "1234567890-=  QWERTYUIOP[]  ASDFGHJKL;'` \\ZXCVBNM,./", letters = [], signs = []
        function row(group, list) { list.forEach(function (k) { out.push({ id: "key:" + k[0], name: k[1], group: group }) }) }
        for (var c = 12; c <= 53; c++) {
            var name = typed[c] || us[c - 2]
            if (us[c - 2] !== " ") (name.toLowerCase() !== name.toUpperCase() ? letters : signs).push([c, name])
        }
        signs.push([86, typed[86] || "<"])
        letters.sort(function (a, b) { return a[1].localeCompare(b[1]) })
        row(qsTr("Letters"), letters)
        row(qsTr("Digits"), "1234567890".split("").map(function (n, i) { return [i + 2, n] }))
        row(qsTr("Characters"), signs)
        row(qsTr("Control"), [[1, "Esc"], [15, "Tab"], [57, qsTr("Space")], [28, "Enter"], [14, qsTr("Backspace")], [111, qsTr("Del")], [110, qsTr("Insert")]].concat(modifiers))
        row(qsTr("Navigation"), [[103, "↑"], [108, "↓"], [105, "←"], [106, "→"], [102, qsTr("Home")], [107, qsTr("End")], [104, qsTr("Page up")], [109, qsTr("Page down")]])
        row(qsTr("Function keys"), [59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 87, 88].map(function (k, i) { return [k, "F" + (i + 1)] }))
        row(qsTr("Media"), [[164, qsTr("Play / Pause")], [163, qsTr("Next track")], [165, qsTr("Previous track")], [113, qsTr("Mute")], [115, qsTr("Volume up")], [114, qsTr("Volume down")]])
        return out
    }
    function keyName(code) {
        for (var i = 0; i < keys.length; i++) if (keys[i].id === "key:" + code) return keys[i].name
        return ({ 97: qsTr("Right Ctrl"), 54: qsTr("Right Shift"), 100: "AltGr", 126: qsTr("Right Super") })[code] || qsTr("Key (code %1)").arg(code)
    }
    function actionName(a) {
        if (a === "none") return qsTr("off")
        var kind = a.split(":")[0], arg = a.substring(kind.length + 1)
        if (kind === "button") return clickName(Number(arg)); if (kind === "special") return specialName(arg)
        if (kind === "key" || kind === "keys") return arg.split("+").map(keyName).join(" + ")
        // the keys in the order they are pressed
        if (kind === "macro") return qsTr("Macro: %1").arg(arg.split(" ").filter(function (s) { return s[0] === "+" }).map(function (s) { return keyName(s.substring(1)) }).join(" "))
        return qsTr("unknown assignment")
    }
    // what can be chosen for a button: [{ name, keys, items: [{ id, name }] }]; `keys` go together with modifiers
    function groups(can) {
        function special(list) { return list.map(function (a) { return { id: "special:" + a, name: specialName(a) } }) }
        var mouse = [], out = []
        if (can.none) mouse.push({ id: "none", name: qsTr("off") })
        if (can.button) for (var i = 1; i <= 5; i++) mouse.push({ id: "button:" + i, name: clickName(i) })
        if (can.special) mouse = mouse.concat(special(["doubleclick"]))
        if (mouse.length) out.push({ name: qsTr("Mouse"), items: mouse })
        if (can.special) {
            out.push({ name: qsTr("Mouse wheel"), items: special(["wheel_up", "wheel_down", "wheel_left", "wheel_right"]) })
            out.push({ name: "DPI", items: special(["dpi_cycle_up", "dpi_up", "dpi_down"]) })
            out.push({ name: qsTr("Profiles"), items: special(["profile_cycle_up", "profile_up", "profile_down", "second_mode"]) })
        }
        if (can.key) keys.forEach(function (k) {
            if (out[out.length - 1].name !== k.group) out.push({ name: k.group, keys: true, items: [] })
            out[out.length - 1].items.push(k)
        })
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
    onAboutToShow: typed = backend.keyNames() || ({})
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
                    function choose() { picker.ask(button, label.text, action, now.can || {}) }
                    width: pop.sideW; height: pop.rowH
                    HoverHandler { onHoveredChanged: if (hovered) pop.hovered = line.modelData; else if (pop.hovered === line.modelData) pop.hovered = -1 }
                    Text { id: label; width: parent.width; elide: Text.ElideRight; font.pixelSize: 11; color: pop.hovered === line.modelData ? Theme.accent : Theme.muted
                        text: qsTr((pop.setting.names || [])[line.modelData] || "") || qsTr("Button %1").arg(line.modelData + 1) }
                    Rectangle {
                        id: field
                        property string text: pop.actionName(line.action)
                        signal clicked()
                        onClicked: line.choose()
                        y: 16; width: parent.width; height: 34; radius: 9
                        color: press.containsMouse ? Theme.cardHi : Theme.panel; border.color: Theme.line
                        Text { anchors { fill: parent; leftMargin: 12; rightMargin: 12 } verticalAlignment: Text.AlignVCenter; elide: Text.ElideRight
                            text: field.text; color: Theme.text; font.pixelSize: 13 }
                        MouseArea { id: press; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: field.clicked() }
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
                  : (picture.kind !== "fallback" ? "" : qsTr("Generic drawing: the buttons of this mouse may be in other places, or it may have fewer."))
        }
    }

    // everything a button can do at a glance, in groups
    Popup {
        id: picker
        property int button: 0
        property string title: ""
        property string action: ""
        property var can: ({})
        property var held: []            // modifiers that go with the key, by key code
        // the key of a combination is marked like a single one
        readonly property string marked: action.indexOf("keys:") === 0 ? "key:" + action.split("+").pop() : action
        function ask(b, name, now, what) {
            button = b; title = name; action = now; can = what
            var codes = now.indexOf("keys:") === 0 ? now.substring(5).split("+").map(Number) : []
            held = pop.modifiers.map(function (m) { return m[0] }).filter(function (m) { return codes.indexOf(m) >= 0 })
            list.contentY = 0
            open()
        }
        function choose(id) {
            var a = held.length ? "keys:" + held.concat([id.substring(4)]).join("+") : id
            if (a !== action) pop.chosen(button, a)
            close()
        }
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(parent ? parent.width - 40 : 960, 960)
        height: Math.min(parent ? parent.height - 40 : 800, implicitHeight)
        padding: 22
        modal: true; focus: true
        Overlay.modal: Rectangle { color: Qt.rgba(0.03, 0.04, 0.06, 0.6) }
        background: Rectangle { radius: Theme.radius; color: Theme.card; border.color: Theme.line }
        contentItem: ColumnLayout {
            spacing: 16
            RowLayout {
                Layout.fillWidth: true
                Column {
                    Layout.fillWidth: true; spacing: 2
                    Text { text: picker.title; color: Theme.text; font.pixelSize: 18; font.weight: Font.DemiBold }
                    Text { width: parent.width; elide: Text.ElideRight; text: qsTr("Now: %1").arg(pop.actionName(picker.action)); color: Theme.muted; font.pixelSize: 12 }
                }
                NButton { text: qsTr("Cancel"); onClicked: picker.close() }
            }
            Flickable {
                id: list
                Layout.fillWidth: true; Layout.fillHeight: true
                implicitHeight: sections.height
                contentHeight: sections.height; clip: true; boundsBehavior: Flickable.StopAtBounds
                WheelScroll { flick: list }
                ScrollBar.vertical: ScrollBar {}
                Column {
                    id: sections
                    width: list.width; spacing: 12
                    component Section: Row {
                        id: section
                        property string name
                        default property alias chips: flow.data
                        width: sections.width; spacing: 12
                        SectionLabel { width: 130; height: 30; verticalAlignment: Text.AlignVCenter; elide: Text.ElideRight; text: section.name }
                        Flow { id: flow; width: parent.width - 142; spacing: 6 }
                    }
                    Repeater {
                        model: pop.groups(picker.can)
                        Column {
                            id: group
                            required property var modelData
                            required property int index
                            readonly property bool first: !!modelData.keys && !(pop.groups(picker.can)[index - 1] || {}).keys
                            width: sections.width; spacing: 12
                            // the modifiers stand above the keys they go with
                            Rectangle { visible: group.first; width: parent.width; height: 1; color: Theme.line }
                            Section {
                                visible: group.first && !!picker.can.keys
                                name: qsTr("Together with")
                                Repeater { model: pop.modifiers
                                    Chip {
                                        text: modelData[1]; selected: picker.held.indexOf(modelData[0]) >= 0
                                        onClicked: { var m = modelData[0], on = selected
                                            picker.held = pop.modifiers.map(function (x) { return x[0] }).filter(function (x) { return x === m ? !on : picker.held.indexOf(x) >= 0 }) }
                                    } }
                            }
                            Section {
                                name: group.modelData.name
                                Repeater { model: group.modelData.items
                                    Chip {
                                        // only keys go with modifiers, and a modifier not with itself
                                        enabled: !picker.held.length || !!group.modelData.keys && !pop.modifiers.some(function (m) { return modelData.id === "key:" + m[0] })
                                        opacity: enabled ? 1 : 0.35
                                        text: modelData.name; selected: picker.marked === modelData.id
                                        onClicked: picker.choose(modelData.id)
                                    } }
                            }
                        }
                    }
                }
            }
        }
    }
}
