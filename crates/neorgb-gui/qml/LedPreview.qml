import QtQuick
import "."

// Draws the live colours of one zone: fans/pumps as rings, strips as a bar,
// keyboards key by key.
Canvas {
    id: cv
    property string hex: ""
    property string kind: "linear"
    property var segments: []
    property int leds: 0
    property var keys: null          // keyboards: [x, y, w, h] per LED, in key units
    property var kbsize: [1, 1]
    readonly property bool keyboard: kind === "matrix" && !!keys && keys.some(function (k) { return !!k })
    implicitHeight: kind === "ring" || keyboard ? 64 : 22
    // hidden pages stay alive in the StackLayout: only paint what is on screen
    onHexChanged: if (visible) requestPaint()
    onWidthChanged: if (visible) requestPaint()
    onVisibleChanged: if (visible) requestPaint()
    onKeysChanged: if (visible) requestPaint()
    renderStrategy: Canvas.Cooperative
    function col(i, a) {
        var o = i * 6
        if (o + 6 > hex.length) return "rgb(20,24,32)"
        var r = parseInt(hex.substr(o, 2), 16), g = parseInt(hex.substr(o + 2, 2), 16), b = parseInt(hex.substr(o + 4, 2), 16)
        if (a !== undefined) return "rgba(" + r + "," + g + "," + b + "," + a + ")"
        // lift very dark LEDs a bit so "off" still shows the shape
        return "rgb(" + Math.max(r, 22) + "," + Math.max(g, 26) + "," + Math.max(b, 34) + ")"
    }
    onPaint: {
        var c = getContext("2d"); c.reset()
        var n = leds, segs = (segments && segments.length) ? segments : [n]
        if (!n) return
        if (keyboard) {
            var u = Math.min(width / kbsize[0], height / kbsize[1])
            for (var k = 0; k < keys.length; k++) {
                var kk = keys[k]
                if (!kk) continue
                c.fillStyle = col(k)
                c.fillRect(kk[0] * u + 0.5, kk[1] * u + 0.5, Math.max(1, kk[2] * u - 1), Math.max(1, kk[3] * u - 1))
            }
        } else if (kind === "ring") {
            var size = height - 6, gap = 10, idx = 0
            var count = Math.min(segs.length, Math.floor((width + gap) / (size + gap)))
            for (var s = 0; s < segs.length; s++) {
                if (s >= count) { idx += segs[s]; continue }
                var cx = 3 + s * (size + gap) + size / 2, cy = height / 2, r = size / 2 - 5
                c.strokeStyle = "#1f2431"; c.lineWidth = 6; c.beginPath(); c.arc(cx, cy, r, 0, Math.PI * 2); c.stroke()
                for (var i = 0; i < segs[s]; i++) {
                    var a = -Math.PI / 2 + i / segs[s] * Math.PI * 2
                    var px = cx + Math.cos(a) * r, py = cy + Math.sin(a) * r, dot = segs[s] > 20 ? 3 : 4.2
                    c.fillStyle = col(idx + i, 0.22)
                    c.beginPath(); c.arc(px, py, dot * 2, 0, Math.PI * 2); c.fill()
                    c.fillStyle = col(idx + i)
                    c.beginPath(); c.arc(px, py, dot, 0, Math.PI * 2); c.fill()
                }
                idx += segs[s]
            }
        } else {
            var w = width / n
            for (var j = 0; j < n; j++) {
                c.fillStyle = col(j)
                var bw = Math.max(1, w - (w > 4 ? 2 : 0))
                c.beginPath()
                if (c.roundedRect) c.roundedRect(j * w, 4, bw, height - 8, 2, 2); else c.rect(j * w, 4, bw, height - 8)
                c.fill()
            }
        }
    }
}
