import QtQuick
import "."

// One part drawn in its shape: a fan as a ring, a strip as a line, an own part as its LEDs,
// with the live colours of its LEDs where there are some.  The LED positions follow the same
// maths as neorgbd/src/components.rs.  The tiles and the editor both draw with it, so a
// part looks the same everywhere.
Canvas {
    id: cv
    property var shape: null          // {type: ring|line|grid|double|free, ...}
    property string hex: ""            // colours of these LEDs, 6 hex digits each
    property color tint: Theme.muted   // the LEDs without a live colour
    property int first: -1             // number of the first LED on the wire; -1: no numbers
    property real maxDot: 6            // largest LED radius with numbers
    property bool cells: false         // the grid to set LEDs on, for a part set LED by LED
    signal ledClicked(int i)           // i counts within this part
    property bool interactive: true    // false: whoever holds it handles the mouse
    // the LED under x, y; -1 for none
    function ledAt(x, y) {
        var g = geom(), best = -1, d = g.dot + 5
        for (var i = 0; i < g.px.length; i++) {
            var e = Math.hypot(g.px[i][0] - x, g.px[i][1] - y)
            if (e < d) { d = e; best = i }
        }
        return best
    }
    onCellsChanged: requestPaint()
    // the grid cell under x, y of a part set LED by LED; null outside
    function cellAt(x, y) {
        var g = geom(), s = shape
        var cx = Math.floor((x - g.bx) / g.bw * s.w), cy = Math.floor((y - g.by) / g.bh * s.h)
        return cx < 0 || cy < 0 || cx >= s.w || cy >= s.h ? null : [cx, cy]
    }
    renderStrategy: Canvas.Cooperative

    // turned clockwise and mirrored as neorgbd/src/components.rs orient() does
    function layout() {
        var s = shape || { type: "line", leds: 1 }, l = unturned(s)
        if (s.type === "arc") return l          // turned and mirrored as it is made
        var mirror = !!s.mirror, turn = (((s.turn || 0) % 360) + 360) % 360
        var round = s.type !== "ring" && s.type !== "double"
        if (round) turn = (Math.round(turn / 90) * 90) % 360
        if (!mirror && turn === 0) return l
        var w = l.size[0], h = l.size[1], quarter = round && Math.round(turn / 90) % 2 === 1
        var nw = quarter ? h : w, nh = quarter ? w : h, a = turn * Math.PI / 180, sn = Math.sin(a), cs = Math.cos(a)
        function move(p) {
            var x = (p[0] - 0.5) * w, y = (p[1] - 0.5) * h
            if (mirror) x = -x
            return [(x * cs - y * sn) / nw + 0.5, (x * sn + y * cs) / nh + 0.5]
        }
        l.pts = l.pts.map(move)
        if (l.path) l.path = l.path.map(move)
        l.size = [nw, nh]
        if (l.line && quarter) l.line = "v"
        return l
    }
    function unturned(s) {
        var pts = [], i
        function ring(n, r) { for (var k = 0; k < n; k++) { var a = k / n * Math.PI * 2; pts.push([0.5 + r * Math.sin(a), 0.5 - r * Math.cos(a)]) } }
        if (s.type === "ring") { ring(s.leds, 0.42); return { pts: pts, size: [1, 1], ring: [0.42] } }
        if (s.type === "double") { ring(s.outer, 0.45); ring(s.inner, 0.25); return { pts: pts, size: [1, 1], ring: [0.45, 0.25], inner: s.inner } }
        if (s.type === "arc") {     // as arc() in components.rs; path: the bow to draw under it
            var span = Math.max(10, Math.min(360, s.span || 180)), n = s.leds, path = []
            var turn = s.turn || 0, mirror = !!s.mirror
            function at(f) {
                var a = -span / 2 + span * f
                a = ((mirror ? -a : a) + turn) * Math.PI / 180
                return [Math.sin(a), -Math.cos(a)]
            }
            for (i = 0; i < n; i++) pts.push(at(n > 1 ? i / (n - 1) : 0.5))      // the angle: first LED to last
            // the bow from the first LED to the last, not beyond
            for (i = 0; i <= 48; i++) path.push(at(i / 48))
            var pad = 0.15, xs = pts.map(function (p) { return p[0] }), ys = pts.map(function (p) { return p[1] })
            var x0 = Math.min.apply(null, xs) - pad, y0 = Math.min.apply(null, ys) - pad
            var bw = Math.max.apply(null, xs) + pad - x0, bh = Math.max.apply(null, ys) + pad - y0
            function norm(p) { return [(p[0] - x0) / bw, (p[1] - y0) / bh] }
            return { pts: pts.map(norm), size: [bw, bh], path: path.map(norm) }
        }
        if (s.type === "line") {
            for (i = 0; i < s.leds; i++) pts.push([(i + 0.5) / s.leds, 0.5])
            return { pts: pts, size: [Math.max(s.leds, 4), 1], line: "h" }
        }
        if (s.type === "grid") {
            for (i = 0; i < s.w * s.h; i++) {
                var row = Math.floor(i / s.w), cl = i % s.w
                if (s.snake && row % 2) cl = s.w - 1 - cl
                pts.push([(cl + 0.5) / s.w, (row + 0.5) / s.h])
            }
            return { pts: pts, size: [s.w, s.h] }
        }
        return { pts: (s.points || []).map(function (p) { return [(p[0] + 0.5) / s.w, (p[1] + 0.5) / s.h] }), size: [s.w, s.h] }
    }
    // `hx` and `tn` are `hex` and `tint`, read once per paint: each read of a property copies it
    function col(hx, tn, i) {
        var o = i * 6
        if (o + 6 > hx.length) return tn
        var h = hx.substr(o, 6)
        return h === "000000" ? "#2b303b" : "#" + h     // an LED that is off, still to be seen
    }
    onShapeChanged: requestPaint()
    onHexChanged: requestPaint()
    onTintChanged: requestPaint()
    onWidthChanged: requestPaint()
    onHeightChanged: requestPaint()

    onFirstChanged: requestPaint()
    // where everything sits: the box (as large as fits, in the part's proportions; a long
    // strip stays a line), the LEDs in pixels and their size
    function geom() {
        var l = layout(), pad = first >= 0 ? 16 : 6
        var aw = width - 2 * pad, ah = height - 2 * pad
        var bw = Math.min(aw, ah * l.size[0] / l.size[1]), bh = l.line === "h" ? Math.min(ah, 10) : bw * l.size[1] / l.size[0]
        if (l.line === "v") { bh = Math.min(ah, aw * l.size[1] / l.size[0]); bw = Math.min(aw, 10) }
        var bx = (width - bw) / 2, by = (height - bh) / 2
        var step = l.pts.length > 1 ? Math.min(bw, bh > 10 ? bh : bw) / Math.sqrt(l.pts.length) : bw
        var dot = Math.max(1.6, Math.min(first >= 0 ? maxDot : 4.5, (l.line === "h" ? bw / l.pts.length : l.line === "v" ? bh / l.pts.length : step) * 0.32))
        var px = l.pts.map(function (p) { return [bx + p[0] * bw, by + p[1] * bh] })
        return { l: l, bx: bx, by: by, bw: bw, bh: bh, dot: dot, px: px }
    }
    MouseArea {
        anchors.fill: parent
        enabled: cv.first >= 0 && cv.interactive
        acceptedButtons: Qt.LeftButton
        propagateComposedEvents: true
        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
        // a click on an LED is for it; elsewhere it goes on to the tile
        onClicked: function (m) {
            var best = cv.ledAt(m.x, m.y)
            if (best >= 0) cv.ledClicked(best)
            else m.accepted = false
        }
    }

    onPaint: {
        var c = getContext("2d"), g = geom(), l = g.l
        c.reset()
        var bx = g.bx, by = g.by, bw = g.bw, bh = g.bh, dot = g.dot
        if (cells && shape && shape.type === "free") {
            c.fillStyle = "#0e1117"; c.fillRect(bx, by, bw, bh)
            c.strokeStyle = "#1c2230"; c.lineWidth = 1
            for (var gx = 0; gx <= shape.w; gx++) { c.beginPath(); c.moveTo(bx + gx * bw / shape.w, by); c.lineTo(bx + gx * bw / shape.w, by + bh); c.stroke() }
            for (var gy = 0; gy <= shape.h; gy++) { c.beginPath(); c.moveTo(bx, by + gy * bh / shape.h); c.lineTo(bx + bw, by + gy * bh / shape.h); c.stroke() }
        }
        c.strokeStyle = Theme.line; c.lineWidth = 1.5
        for (var r = 0; r < (l.ring || []).length; r++) {
            c.beginPath(); c.arc(bx + bw / 2, by + bh / 2, l.ring[r] * bw, 0, Math.PI * 2); c.stroke()
        }
        if (l.path) {
            c.beginPath()
            for (var q = 0; q < l.path.length; q++) {
                var qx = bx + l.path[q][0] * bw, qy = by + l.path[q][1] * bh
                if (q) c.lineTo(qx, qy); else c.moveTo(qx, qy)
            }
            c.stroke()
        }
        if (l.line && g.px.length > 1) {     // from the first LED to the last
            var e = g.px[g.px.length - 1]
            c.beginPath(); c.moveTo(g.px[0][0], g.px[0][1]); c.lineTo(e[0], e[1]); c.stroke()
        }
        var hx = hex, tn = tint, px = g.px
        for (var i = 0; i < l.pts.length; i++) {
            c.fillStyle = col(hx, tn, i)
            c.beginPath(); c.arc(px[i][0], px[i][1], dot, 0, Math.PI * 2); c.fill()
        }
        if (first < 0) return
        // numbers on the wire, next to the LED and away from the middle (an inner ring: towards
        // it); the first of each part always, the others where they do not cover one already there
        var n = l.pts.length, cx = bx + bw / 2, cy = by + bh / 2, outerN = l.inner ? n - l.inner : n
        c.font = "9px sans-serif"; c.textAlign = "center"; c.textBaseline = "middle"; c.fillStyle = Theme.muted
        var put = []
        for (var k = 0; k < n; k++) {
            var dx = g.px[k][0] - cx, dy = g.px[k][1] - cy, len = Math.hypot(dx, dy), out = k < outerN ? 1 : -1
            var ox = l.line === "h" ? 0 : l.line === "v" ? -(dot + 10) : (len > 1 ? out * dx / len : 0) * (dot + 7)
            var oy = l.line === "h" ? -(dot + 7) : l.line === "v" ? 0 : (len > 1 ? out * dy / len : -1) * (dot + 7)
            var tx = g.px[k][0] + ox, ty = g.px[k][1] + oy, label = String(first + k + 1)
            var free = put.every(function (q) { return Math.abs(q[0] - tx) > (q[2] + label.length) * 3.2 + 2 || Math.abs(q[1] - ty) > 10 })
            if (k > 0 && k !== outerN && !free) continue
            put.push([tx, ty, label.length]); c.fillText(label, tx, ty)
        }
    }
}
