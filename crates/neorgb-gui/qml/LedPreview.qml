import QtQuick
import "."
import "ScreenPicture.js" as Pic

// Draws the live colours of one zone: fans/pumps as rings, strips as a bar,
// keyboards key by key, a header with parts set up part by part.
Canvas {
    id: cv
    property string hex: ""
    property string kind: "linear"
    property var segments: []
    property int leds: 0
    property bool centered: false    // what does not fill the width stands in the middle
    property var keys: null          // keyboards: [x, y, w, h] per LED, in key units
    property var kbsize: [1, 1]
    readonly property bool keyboard: kind === "matrix" && !!keys && keys.some(function (k) { return !!k })
    property var parts: null         // what hangs on a header: [{kind, points, size, leds}]
    // set up part by part: drawn so, strips as a bar like a zone without parts, the rest LED by LED
    readonly property bool mixed: !!parts && parts.length > 0
    function flat(p) { return p.kind === "linear" && p.size[1] <= 1 }
    function upright(p) { return p.kind === "linear" && p.size[1] > 1 }
    readonly property bool tallParts: mixed && parts.some(function (p) { return !flat(p) })
    implicitHeight: kind === "ring" || keyboard || tallParts ? 64 : 22
    // hidden pages stay alive in the StackLayout: only paint what is on screen
    onHexChanged: if (visible) requestPaint()
    onWidthChanged: if (visible) requestPaint()
    onHeightChanged: if (visible) requestPaint()
    onVisibleChanged: if (visible) requestPaint()
    onKeysChanged: if (visible) requestPaint()
    onPartsChanged: if (visible) requestPaint()
    renderStrategy: Canvas.Cooperative
    // `h` is `hex`, read once per paint: each read of a text property copies it
    function col(h, i, a) {
        var o = i * 6
        if (o + 6 > h.length) return "rgb(20,24,32)"
        var r = Pic.hexByte(h, o), g = Pic.hexByte(h, o + 2), b = Pic.hexByte(h, o + 4)
        if (a !== undefined) return "rgba(" + r + "," + g + "," + b + "," + a + ")"
        // lift very dark LEDs a bit so "off" still shows the shape
        return Pic.css(Math.max(r, 22) << 16 | Math.max(g, 26) << 8 | Math.max(b, 34))
    }
    function start(used) { return centered ? Math.max(0, (width - used) / 2) : 0 }
    function bar(c, x, y, w, h) {
        c.beginPath()
        if (c.roundedRect) c.roundedRect(x, y, w, h, 2, 2); else c.rect(x, y, w, h)
        c.fill()
    }
    onPaint: {
        var c = getContext("2d"), h = hex; c.reset()
        var n = leds, segs = (segments && segments.length) ? segments : [n]
        if (!n || width <= 0 || height <= 0) return
        if (mixed) {
            // natural widths: rings and shapes as boxes of their proportions, strips by their length
            var gap = 10, hh = height - 6, widths = parts.map(function (p) {
                return flat(p) ? Math.max(40, p.leds * 6) : upright(p) ? 14 : hh * p.size[0] / p.size[1] })
            var total = widths.reduce(function (a, b) { return a + b }, 0) + gap * (parts.length - 1)
            var f = Math.min(1, width / total), x0 = 0, first = 0
            // strips share what is left of the width, as on a header without parts
            var strips = 0
            for (var si = 0; si < parts.length; si++) if (flat(parts[si])) strips += widths[si]
            if (f === 1 && strips) widths = widths.map(function (w, i) { return flat(parts[i]) ? w * (1 + (width - total) / strips) : w })
            if (!strips) x0 = start(total * f)
            for (var pi = 0; pi < parts.length; pi++) {
                var pt = parts[pi], pw = widths[pi] * f, ph = flat(pt) ? 14 : upright(pt) ? hh : hh * f
                var py = (height - ph) / 2
                if (pt.kind === "linear") {
                    // each LED where it lies: a strip may be turned round or stand upright
                    var up = upright(pt), lw = (up ? ph : pw) / pt.leds, rw = Math.max(1, lw - (lw > 4 ? 2 : 0))
                    for (var li = 0; li < pt.leds; li++) {
                        c.fillStyle = col(h, first + li)
                        var lat = pt.points[li][up ? 1 : 0] * (up ? ph : pw) - lw / 2
                        if (up) bar(c, x0, py + lat, pw, rw); else bar(c, x0 + lat, py, rw, ph)
                    }
                } else {
                    if (pt.kind === "ring") {
                        c.strokeStyle = "#1f2431"; c.lineWidth = Math.max(2, 5 * f)
                        c.beginPath(); c.arc(x0 + pw / 2, py + ph / 2, Math.min(pw, ph) * 0.42, 0, Math.PI * 2); c.stroke()
                    }
                    // an arc: the line through its LEDs, from the first to the last
                    if (pt.kind === "arc" && pt.points.length > 1) {
                        c.strokeStyle = "#353c4e"; c.lineWidth = 2     // a bit lighter than in the editor: the tile is lighter
                        c.beginPath()
                        var way = pt.path || pt.points      // an arc: round, not from LED to LED
                        for (var qi = 0; qi < way.length; qi++) {
                            var qx = x0 + way[qi][0] * pw, qy = py + way[qi][1] * ph
                            if (qi) c.lineTo(qx, qy); else c.moveTo(qx, qy)
                        }
                        c.stroke()
                    }
                    // on a grid of cells they may fill most of a cell
                    var cells = pt.kind === "custom" && Math.max(pt.size[0], pt.size[1]) > 1
                    var dot = cells ? Math.max(1.5, Math.min(9, 0.4 * Math.min(pw / pt.size[0], ph / pt.size[1])))
                                    : Math.max(1.5, Math.min(4, Math.min(pw, ph) / Math.sqrt(pt.leds) / 3))
                    for (var di = 0; di < pt.points.length; di++) {
                        c.fillStyle = col(h, first + di)
                        c.beginPath(); c.arc(x0 + pt.points[di][0] * pw, py + pt.points[di][1] * ph, dot, 0, Math.PI * 2); c.fill()
                    }
                }
                x0 += pw + gap * f; first += pt.leds
            }
        } else if (keyboard) {
            var u = Math.min(width / kbsize[0], (height - 4) / kbsize[1]), kx = start(kbsize[0] * u)     // 4 px below the name
            for (var k = 0; k < keys.length; k++) {
                var kk = keys[k]
                if (!kk) continue
                c.fillStyle = col(h, k)
                c.fillRect(kx + kk[0] * u + 0.5, 4 + kk[1] * u + 0.5, Math.max(1, kk[2] * u - 1), Math.max(1, kk[3] * u - 1))
            }
        } else if (kind === "ring") {
            var size = height - 6, gap = 10, idx = 0
            var count = Math.min(segs.length, Math.floor((width + gap) / (size + gap)))
            var rx = Math.max(3, start(count * (size + gap) - gap))
            for (var s = 0; s < segs.length; s++) {
                if (s >= count) { idx += segs[s]; continue }
                var cx = rx + s * (size + gap) + size / 2, cy = height / 2, r = size / 2 - 5
                c.strokeStyle = "#1f2431"; c.lineWidth = 6; c.beginPath(); c.arc(cx, cy, r, 0, Math.PI * 2); c.stroke()
                for (var i = 0; i < segs[s]; i++) {
                    var a = -Math.PI / 2 + i / segs[s] * Math.PI * 2
                    var px = cx + Math.cos(a) * r, py = cy + Math.sin(a) * r, dot = segs[s] > 20 ? 3 : 4.2
                    c.fillStyle = col(h, idx + i, 0.22)
                    c.beginPath(); c.arc(px, py, dot * 2, 0, Math.PI * 2); c.fill()
                    c.fillStyle = col(h, idx + i)
                    c.beginPath(); c.arc(px, py, dot, 0, Math.PI * 2); c.fill()
                }
                idx += segs[s]
            }
        } else {
            var w = width / n
            for (var j = 0; j < n; j++) {
                c.fillStyle = col(h, j)
                var bw = Math.max(1, w - (w > 4 ? 2 : 0))
                bar(c, j * w, 4, bw, height - 8)
            }
        }
    }
}
