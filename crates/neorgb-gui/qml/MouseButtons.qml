import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

// What the buttons of a mouse do: a picture of it with a line from each button to its choice.
// Lies over the page inside the window.
Popup {
    id: pop
    property var settings                // the MouseSettings it belongs to
    readonly property var mouse: settings.mouse
    readonly property var buttons: settings.profile.buttons || []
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
                Text { text: qsTr("Tastenbelegung"); color: Theme.text; font.pixelSize: 18; font.weight: Font.DemiBold }
                Text { width: parent.width; elide: Text.ElideRight; color: Theme.muted; font.pixelSize: 12
                    text: (pop.mouse.name || "") + ((pop.mouse.profiles || []).length > 1 ? " · " + qsTr("Profil %1").arg(pop.settings.at + 1) : "") }
            }
            Chip { visible: pop.layers; height: 32; text: qsTr("Normal"); selected: !pop.shifted; onClicked: pop.shifted = false }
            Chip { visible: pop.layers; height: 32; text: qsTr("Mit Easy-Shift"); selected: pop.shifted; onClicked: pop.shifted = true }
            NButton { text: qsTr("Fertig"); primary: true; onClicked: pop.close() }
        }
        Text { visible: !!pop.mouse.error; Layout.fillWidth: true; wrapMode: Text.WordWrap; color: Theme.bad; font.pixelSize: 13; text: qsTr(pop.mouse.error || "") }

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
                    ids: pop.mouse.ids || ""; marked: pop.hovered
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
                    readonly property var list: pop.settings.actions({ action: action, can: JSON.parse(can) })
                    function choose() { combo.forceActiveFocus(); combo.popup.open() }
                    width: pop.sideW; height: pop.rowH
                    HoverHandler { onHoveredChanged: if (hovered) pop.hovered = line.modelData; else if (pop.hovered === line.modelData) pop.hovered = -1 }
                    Text { width: parent.width; elide: Text.ElideRight; font.pixelSize: 11; color: pop.hovered === line.modelData ? Theme.accent : Theme.muted
                        text: qsTr((pop.mouse.names || [])[line.modelData] || "") || qsTr("Taste %1").arg(line.modelData + 1) }
                    NCombo {
                        id: combo
                        y: 16; width: parent.width
                        model: line.list; textRole: "name"
                        section: function (i) { return line.list[i] ? line.list[i].group : "" }
                        currentIndex: line.list.map(function (o) { return o.id }).indexOf(line.action)
                        onActivated: function (i) { if (line.list[i].id !== line.action) pop.settings.set({ button: line.button, action: line.list[i].id }) }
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
                  ? qsTr("Wirkt erst, wenn unter „Normal“ eine Taste mit „Zweite Belegung, solange gedrückt“ belegt ist.")
                  : (picture.kind !== "fallback" ? "" : qsTr("Allgemeine Zeichnung: Bei dieser Maus können die Tasten anders liegen."))
        }
    }
}
