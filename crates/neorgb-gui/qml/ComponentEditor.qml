import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

// Make or change an own part: from a shape (ring, line, grid, double ring) or LED by LED
// on a grid, in the order the LEDs sit on the wire.
Popup {
    id: ed
    modal: true
    padding: 22
    width: Math.min(parent ? parent.width - 80 : 900, 900)
    height: Math.min(parent ? parent.height - 80 : 700, 700)
    x: parent ? (parent.width - width) / 2 : 0
    y: parent ? (parent.height - height) / 2 : 0
    background: Rectangle { radius: 16; color: Theme.card; border.color: Theme.line }

    property string compId: ""      // "" for a new part
    property string type: "ring"
    property var points: []         // free: [[x, y], ...] in grid cells, wire order
    function openWith(comp) {
        var s = comp ? comp.shape : { type: "ring", leds: 8 }
        compId = comp ? comp.id : ""
        nameF.text = comp ? comp.name : ""
        type = s.type
        leds.value = s.leds || 8; gw.value = s.w || 8; gh.value = s.h || 4; snake.checked = !!s.snake
        outer.value = s.outer || 12; inner.value = s.inner || 8
        points = s.type === "free" ? s.points.slice() : []
        open()
    }
    function shape() {
        if (type === "ring" || type === "line") return { type: type, leds: leds.value }
        if (type === "grid") return { type: "grid", w: gw.value, h: gh.value, snake: snake.checked }
        if (type === "double") return { type: "double", outer: outer.value, inner: inner.value }
        return { type: "free", w: gw.value, h: gh.value, points: points }
    }
    // LED positions 0..1 and proportions, as neorgbd/src/components.rs makes them
    function preview() {
        var s = shape(), pts = [], i
        function ring(n, r) { for (var k = 0; k < n; k++) { var a = k / n * Math.PI * 2; pts.push([0.5 + r * Math.sin(a), 0.5 - r * Math.cos(a)]) } }
        if (s.type === "ring") { ring(s.leds, 0.42); return { pts: pts, size: [1, 1] } }
        if (s.type === "double") { ring(s.outer, 0.45); ring(s.inner, 0.25); return { pts: pts, size: [1, 1] } }
        if (s.type === "line") { for (i = 0; i < s.leds; i++) pts.push([(i + 0.5) / s.leds, 0.5]); return { pts: pts, size: [s.leds, 1] } }
        if (s.type === "grid") {
            for (i = 0; i < s.w * s.h; i++) {
                var row = Math.floor(i / s.w), cl = i % s.w
                if (s.snake && row % 2) cl = s.w - 1 - cl
                pts.push([(cl + 0.5) / s.w, (row + 0.5) / s.h])
            }
            return { pts: pts, size: [s.w, s.h] }
        }
        return { pts: points.map(function (p) { return [(p[0] + 0.5) / s.w, (p[1] + 0.5) / s.h] }), size: [s.w, s.h] }
    }
    // everything the drawing depends on
    readonly property var look: [type, leds.value, gw.value, gh.value, snake.checked, outer.value, inner.value, points]
    onLookChanged: view.requestPaint()
    readonly property int count: { var _ = look; return preview().pts.length }
    function save() {
        var p = { name: nameF.text, shape: shape() }
        if (compId) p.id = compId
        backend.call("save_component", p)
        close()
    }

    component Num: SpinBox {
        from: 1; to: 600; editable: true; height: 34; width: 120
        palette.text: Theme.text; palette.base: Theme.panel; palette.button: Theme.card; palette.buttonText: Theme.text
    }

    contentItem: ColumnLayout {
        spacing: 14
        RowLayout {
            Layout.fillWidth: true
            Text { text: ed.compId ? qsTr("Bauteil ändern") : qsTr("Neues Bauteil"); color: Theme.text; font.pixelSize: 20; font.weight: Font.Bold; Layout.fillWidth: true }
            Text { text: qsTr("%1 LEDs").arg(ed.count); color: ed.count > 600 ? Theme.bad : Theme.accent; font.pixelSize: 14 }
        }
        RowLayout {
            spacing: 12
            Text { text: qsTr("Name"); color: Theme.muted; font.pixelSize: 13 }
            TextField {
                id: nameF
                Layout.preferredWidth: 320; Layout.preferredHeight: 34
                placeholderText: qsTr("z. B. Lian Li Strimer"); placeholderTextColor: Theme.faint
                color: Theme.text; font.pixelSize: 13
                background: Rectangle { radius: 9; color: Theme.panel; border.color: nameF.activeFocus ? Theme.accent : Theme.line }
            }
        }
        Row {
            spacing: 8
            Repeater {
                model: [["ring", qsTr("Ring")], ["line", qsTr("Linie")], ["grid", qsTr("Raster")], ["double", qsTr("Doppelring")], ["free", qsTr("Frei setzen")]]
                Chip { text: modelData[1]; selected: ed.type === modelData[0]; onClicked: ed.type = modelData[0] }
            }
        }
        Row {
            spacing: 12
            Text { visible: ed.type === "ring" || ed.type === "line"; text: qsTr("LEDs"); color: Theme.muted; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter }
            Num { id: leds; visible: ed.type === "ring" || ed.type === "line" }
            Text { visible: ed.type === "grid" || ed.type === "free"; text: qsTr("Breite"); color: Theme.muted; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter }
            Num { id: gw; visible: ed.type === "grid" || ed.type === "free"; to: 60
                onValueChanged: ed.points = ed.points.filter(function (p) { return p[0] < value }) }
            Text { visible: ed.type === "grid" || ed.type === "free"; text: qsTr("Höhe"); color: Theme.muted; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter }
            Num { id: gh; visible: ed.type === "grid" || ed.type === "free"; to: 60
                onValueChanged: ed.points = ed.points.filter(function (p) { return p[1] < value }) }
            NSwitch { id: snake; visible: ed.type === "grid"; text: qsTr("Jede zweite Reihe zurück") }
            Text { visible: ed.type === "double"; text: qsTr("Außen"); color: Theme.muted; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter }
            Num { id: outer; visible: ed.type === "double" }
            Text { visible: ed.type === "double"; text: qsTr("Innen"); color: Theme.muted; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter }
            Num { id: inner; visible: ed.type === "double" }
            NButton { visible: ed.type === "free"; text: qsTr("Letzte entfernen"); enabled: ed.points.length > 0
                onClicked: ed.points = ed.points.slice(0, ed.points.length - 1) }
            NButton { visible: ed.type === "free"; text: qsTr("Leeren"); danger: true; enabled: ed.points.length > 0; onClicked: ed.points = [] }
        }
        Text {
            Layout.fillWidth: true; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
            text: ed.type === "free" ? qsTr("Die LEDs in der Reihenfolge anklicken, in der sie am Kabel hängen. Klick auf eine gesetzte LED nimmt sie wieder weg.")
                : ed.type === "ring" || ed.type === "double" ? qsTr("Die Zahlen zeigen die Reihenfolge am Kabel. LED 1 eines Rings sitzt oben, dann geht es im Uhrzeigersinn.")
                : qsTr("Die Zahlen zeigen die Reihenfolge am Kabel.")
        }

        Canvas {
            id: view
            Layout.fillWidth: true; Layout.fillHeight: true
            renderStrategy: Canvas.Cooperative
            // the part's box, as large as fits
            function box() {
                var pv = ed.preview(), a = pv.size[0] / pv.size[1]
                var w = Math.min(width - 20, (height - 20) * a), h = w / a
                return [(width - w) / 2, (height - h) / 2, w, h, pv]
            }
            onWidthChanged: requestPaint()
            onHeightChanged: requestPaint()
            onPaint: {
                var c = getContext("2d"); c.reset()
                var b = box(), pv = b[4]
                c.fillStyle = "#0e1117"; c.fillRect(b[0], b[1], b[2], b[3])
                if (ed.type === "free") {     // the grid to click on
                    var cw = b[2] / gw.value, ch = b[3] / gh.value
                    c.strokeStyle = "#1c2230"; c.lineWidth = 1
                    for (var gx = 0; gx <= gw.value; gx++) { c.beginPath(); c.moveTo(b[0] + gx * cw, b[1]); c.lineTo(b[0] + gx * cw, b[1] + b[3]); c.stroke() }
                    for (var gy = 0; gy <= gh.value; gy++) { c.beginPath(); c.moveTo(b[0], b[1] + gy * ch); c.lineTo(b[0] + b[2], b[1] + gy * ch); c.stroke() }
                }
                var n = pv.pts.length, dot = Math.max(3, Math.min(14, Math.min(b[2], b[3]) / Math.sqrt(Math.max(1, n)) / 3))
                c.font = Math.round(Math.max(8, dot * 0.9)) + "px sans-serif"; c.textAlign = "center"; c.textBaseline = "middle"
                for (var i = 0; i < n; i++) {
                    var x = b[0] + pv.pts[i][0] * b[2], y = b[1] + pv.pts[i][1] * b[3]
                    c.fillStyle = Qt.hsla(0.52 - 0.5 * i / Math.max(1, n), 0.8, 0.55, 1)
                    c.beginPath(); c.arc(x, y, dot, 0, Math.PI * 2); c.fill()
                    if (dot >= 7) { c.fillStyle = "#0b0d12"; c.fillText(String(i + 1), x, y) }
                }
            }
            MouseArea {
                anchors.fill: parent
                enabled: ed.type === "free"
                cursorShape: enabled ? Qt.CrossCursor : Qt.ArrowCursor
                onClicked: function (m) {
                    var b = view.box(), cx = Math.floor((m.x - b[0]) / b[2] * gw.value), cy = Math.floor((m.y - b[1]) / b[3] * gh.value)
                    if (cx < 0 || cy < 0 || cx >= gw.value || cy >= gh.value) return
                    var p = ed.points.slice()
                    for (var i = 0; i < p.length; i++) if (p[i][0] === cx && p[i][1] === cy) { p.splice(i, 1); ed.points = p; return }
                    p.push([cx, cy]); ed.points = p
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Item { Layout.fillWidth: true }
            NButton { text: qsTr("Abbrechen"); onClicked: ed.close() }
            NButton { text: qsTr("Speichern"); primary: true; enabled: nameF.text.trim().length > 0 && ed.count > 0 && ed.count <= 600
                onClicked: ed.save() }
        }
    }
}
