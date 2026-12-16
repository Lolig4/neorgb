import QtQuick
import QtQuick.Controls.Basic
import "."

// The case seen through its side window, front on the left: every case place with the
// fan on it in its live colours.  A click on a place picks the fan for it.
Item {
    id: cv
    property var slots: []          // [{id, name, x, y}]
    property var places: ({})       // {slot: {zone, part}}
    property var fans: []           // fans to choose from: [{zone, part, label}]
    property var zones: []          // st.zones
    property var frame: ({})
    signal assign(string slot, var fan)   // fan null frees the place
    implicitHeight: width * 0.62

    readonly property real r: Math.min(width, height) * 0.075   // fan radius
    property string hover: ""
    onFrameChanged: if (visible) can.requestPaint()
    onPlacesChanged: can.requestPaint()
    onSlotsChanged: can.requestPaint()
    onWidthChanged: can.requestPaint()
    onVisibleChanged: if (visible) can.requestPaint()
    onHoverChanged: can.requestPaint()

    function zoneOf(id) { for (var i = 0; i < zones.length; i++) if (zones[i].id === id) return zones[i]; return null }
    // first LED and LED count of a fan inside its zone
    function span(z, part) {
        var segs = (z.segments && z.segments.length) ? z.segments : [z.leds], first = 0
        for (var i = 0; i < part && i < segs.length; i++) first += segs[i]
        return [first, segs[part] || 0]
    }
    function fanName(f) {
        if (!f) return ""
        for (var i = 0; i < fans.length; i++) if (fans[i].zone === f.zone && fans[i].part === f.part) return fans[i].label
        return ""
    }
    function slotAt(x, y) {
        for (var i = 0; i < slots.length; i++) {
            var s = slots[i]
            if (Math.hypot(x - s.x * width, y - s.y * height) < r * 1.15) return s
        }
        return null
    }

    Canvas {
        id: can
        anchors.fill: parent
        renderStrategy: Canvas.Cooperative
        onPaint: {
            var c = getContext("2d"); c.reset()
            // the case: outline, mainboard tray, power supply shroud
            c.strokeStyle = Theme.line; c.lineWidth = 2
            c.fillStyle = "#0e1117"
            c.beginPath(); c.roundedRect(1, 1, width - 2, height - 2, 14, 14); c.fill(); c.stroke()
            c.fillStyle = "#141924"
            c.fillRect(width * 0.2, height * 0.2, width * 0.6, height * 0.54)
            c.fillStyle = "#11151d"
            c.fillRect(width * 0.2, height * 0.77, width * 0.6, height * 0.035)
            c.font = "11px sans-serif"; c.textAlign = "center"; c.textBaseline = "middle"
            c.fillStyle = Theme.faint
            c.fillText(qsTr("Front"), width * 0.08, height * 0.08)
            c.fillText(qsTr("Heck"), width * 0.92, height * 0.08)
            for (var i = 0; i < cv.slots.length; i++) {
                var s = cv.slots[i], x = s.x * width, y = s.y * height, rr = cv.r
                var place = cv.places[s.id], z = place ? cv.zoneOf(place.zone) : null
                var hot = cv.hover === s.id
                if (!z) {   // a free place: a dashed circle
                    c.strokeStyle = hot ? Theme.accent : "#343c50"; c.lineWidth = 1.5
                    for (var d = 0; d < 24; d += 2) {
                        c.beginPath(); c.arc(x, y, rr, d / 24 * Math.PI * 2, (d + 1) / 24 * Math.PI * 2); c.stroke()
                    }
                    continue
                }
                var sp = cv.span(z, place.part), hex = cv.frame[z.id] || ""
                c.fillStyle = "#0b0d12"; c.beginPath(); c.arc(x, y, rr, 0, Math.PI * 2); c.fill()
                c.strokeStyle = hot ? Theme.accent : "#262c3a"; c.lineWidth = 2; c.stroke()
                for (var k = 0; k < sp[1]; k++) {
                    var o = (sp[0] + k) * 6, a = -Math.PI / 2 + k / sp[1] * Math.PI * 2
                    var col = o + 6 <= hex.length ? "#" + hex.substr(o, 6) : "#2a3040"
                    c.fillStyle = col
                    c.beginPath(); c.arc(x + Math.cos(a) * rr * 0.72, y + Math.sin(a) * rr * 0.72, Math.max(2, rr * 0.16), 0, Math.PI * 2); c.fill()
                }
            }
        }
    }

    MouseArea {
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: cv.hover ? Qt.PointingHandCursor : Qt.ArrowCursor
        onPositionChanged: function (m) { var s = cv.slotAt(m.x, m.y); cv.hover = s ? s.id : "" }
        onExited: cv.hover = ""
        onClicked: function (m) {
            var s = cv.slotAt(m.x, m.y)
            if (!s) return
            pick.slot = s
            pick.x = Math.min(m.x, cv.width - pick.width); pick.y = Math.min(m.y, cv.height - 40)
            pick.open()
        }
    }

    // name of the place under the mouse and what sits there
    Rectangle {
        visible: cv.hover !== ""
        x: 10; y: cv.height - height - 10
        width: tip.implicitWidth + 20; height: 26; radius: 8
        color: Qt.rgba(0.05, 0.06, 0.08, 0.9); border.color: Theme.line
        Text {
            id: tip; anchors.centerIn: parent; color: Theme.text; font.pixelSize: 12
            text: {
                for (var i = 0; i < cv.slots.length; i++) if (cv.slots[i].id === cv.hover) {
                    var f = cv.fanName(cv.places[cv.hover])
                    return qsTr(cv.slots[i].name) + " · " + (f || qsTr("frei"))
                }
                return ""
            }
        }
    }

    Popup {
        id: pick
        property var slot: null
        width: 320; padding: 8
        background: Rectangle { radius: 10; color: Theme.cardHi; border.color: Theme.line }
        contentItem: Column {
            spacing: 2
            Text { text: pick.slot ? qsTr(pick.slot.name) : ""; color: Theme.muted; font.pixelSize: 12; leftPadding: 8; bottomPadding: 4 }
            Repeater {
                model: cv.fans
                ItemDelegate {
                    width: 304; height: 30
                    contentItem: Text { text: modelData.label; color: Theme.text; font.pixelSize: 13; elide: Text.ElideRight; verticalAlignment: Text.AlignVCenter }
                    background: Rectangle { radius: 6; color: parent.hovered ? Theme.card : "transparent" }
                    onClicked: { cv.assign(pick.slot.id, modelData); pick.close() }
                }
            }
            Text { visible: !cv.fans.length; text: qsTr("Noch keine Lüfter eingetragen"); color: Theme.faint; font.pixelSize: 12; leftPadding: 8 }
            ItemDelegate {
                visible: pick.slot !== null && !!cv.places[pick.slot.id]
                width: 304; height: 30
                contentItem: Text { text: qsTr("Platz freigeben"); color: Theme.bad; font.pixelSize: 13; verticalAlignment: Text.AlignVCenter }
                background: Rectangle { radius: 6; color: parent.hovered ? Theme.card : "transparent" }
                onClicked: { cv.assign(pick.slot.id, null); pick.close() }
            }
        }
    }
}
