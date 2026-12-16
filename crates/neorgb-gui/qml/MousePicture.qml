import QtQuick
import "."
import "MouseDrawings.js" as Mice

// The drawing of a mouse, whose buttons light up and can be clicked.
Item {
    id: pic
    property string ids                  // vendor:product, as in "046d:c08b"
    readonly property string kind: Mice.match[ids] || "fallback"
    readonly property var drawing: Mice.drawings[kind]
    property int marked: -1
    readonly property real unit: width / drawing.w
    signal clicked(int button)
    signal entered(int button)

    Image { anchors.fill: parent; source: "../mice/" + pic.kind + ".svg"; sourceSize: Qt.size(Math.ceil(width * 2), Math.ceil(height * 2)); mipmap: true }
    Canvas {
        id: light
        anchors.fill: parent
        Connections { target: pic; function onMarkedChanged() { light.requestPaint() } function onKindChanged() { light.requestPaint() } function onUnitChanged() { light.requestPaint() } }
        onPaint: {
            var c = getContext("2d")
            c.reset()
            var b = pic.drawing.buttons[pic.marked]
            if (!b) return
            c.scale(pic.unit, pic.unit)
            c.beginPath()
            b.p.forEach(function (p) { c.moveTo(p[0], p[1]); for (var i = 2; i < p.length; i += 2) c.lineTo(p[i], p[i + 1]); c.closePath() })
            c.fillStyle = Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.35); c.fill()
            c.strokeStyle = Theme.accent; c.lineWidth = 2; c.lineJoin = "round"; c.stroke()
        }
    }

    // the button at a point: the smallest whose outline contains it
    function buttonAt(x, y) {
        var found = -1, size = 1e9
        for (var b in drawing.buttons) drawing.buttons[b].p.forEach(function (p) {
            var inside = false, x1 = 1e9, y1 = 1e9, x2 = -1e9, y2 = -1e9
            for (var j = 0, k = p.length - 2; j < p.length; k = j, j += 2) {
                if ((p[j + 1] > y) !== (p[k + 1] > y) && x < (p[k] - p[j]) * (y - p[j + 1]) / (p[k + 1] - p[j + 1]) + p[j]) inside = !inside
                x1 = Math.min(x1, p[j]); x2 = Math.max(x2, p[j]); y1 = Math.min(y1, p[j + 1]); y2 = Math.max(y2, p[j + 1])
            }
            if (inside && (x2 - x1) * (y2 - y1) < size) { found = Number(b); size = (x2 - x1) * (y2 - y1) }
        })
        return found
    }
    MouseArea {
        anchors.fill: parent; hoverEnabled: true
        property int over: -1
        cursorShape: over >= 0 ? Qt.PointingHandCursor : Qt.ArrowCursor
        onPositionChanged: function (m) { var b = pic.buttonAt(m.x / pic.unit, m.y / pic.unit); if (b !== over) { over = b; pic.entered(b) } }
        onExited: { over = -1; pic.entered(-1) }
        onClicked: function (m) { var b = pic.buttonAt(m.x / pic.unit, m.y / pic.unit); if (b >= 0) pic.clicked(b) }
    }
}
