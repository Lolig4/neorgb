import QtQuick
import QtQuick.Controls.Basic
import "."
import "ScreenPicture.js" as Pic

// Screen effect, "own layout": a 16:9 picture of the screen on which every fan
// (ring) and strip of the zones is placed where its LEDs should take their
// colour from.  Drag to move, wheel resizes, Shift+wheel turns a fan, strips are
// dragged by their ends, right-click on a strip swaps its direction.  Fans,
// keyboards and own parts have corner handles that stretch them (a fan into an
// oval); tools beside the one touched lock the proportions or reset it.
Item {
    id: ed
    property var zones: []          // zones that use this layout
    property var layout: ({})       // {zone id: [item per segment]} from the daemon
    property var frame: ({})        // live LED colours, hex per zone
    // which parts of a zone are on the screen: function (zone, segment) -> bool; null: all
    property var segShown: null
    function shown(z, s) { return !segShown || segShown(z, s) }
    property var screen: ({})       // {thumb, w, h}
    property var inverted: ({})     // {zone id: bool}: shows the picture as a negative
    onInvertedChanged: fg.requestPaint()
    signal commit(var layout)
    // the one picked lights green (its first LED white), here and on the PC, where all else is dark: which part of the
    // zone, or none (null) for the normal light
    signal light(var zone, int seg)
    function lightPicked() { var z = act ? zoneOf(act.zone) : null; light(z, z ? act.seg : -1) }
    Timer { interval: 30000; repeat: true; running: !!ed.act; onTriggered: ed.lightPicked() }   // the service ends it after a minute
    property var over: null         // under the mouse: {zone, seg}
    // the one picked, by pressing it: {zone, seg}; drawn highlighted, its tools float beside it.
    // A click beside everything lets go of it
    property var act: null
    onActChanged: { lightPicked(); fg.requestPaint() }
    property var actBox: null       // its outline in pixels [left, top, width, height]; null: no tools
    readonly property var actItem: act && work[act.zone] ? work[act.zone][act.seg] || null : null
    // where the tools go: an own part or keyboard (box) or a fan (ring); strips have none
    function boxOf(z, s, it) {
        if (!it || !shown(z, s)) return null
        if (boxy(z, s)) { var r = rectOf(z, s, it); return [r[0], r[1], r[2], r[3]] }
        if ("r" in it) { var rr = ringRect(it); return [rr[0] - 4, rr[1] - 4, rr[2] + 8, rr[3] + 8] }
        var x0 = Math.min(it.x0, it.x1) * width, y0 = Math.min(it.y0, it.y1) * height
        return [x0 - 6, y0 - 6, Math.abs(it.x1 - it.x0) * width + 12, Math.abs(it.y1 - it.y0) * height + 12]
    }
    // the item is changed in place, so bindings on it would not see a new lock: kept here
    property bool actLocked: false
    function updateTools() {
        var z = act ? zoneOf(act.zone) : null
        actBox = z ? boxOf(z, act.seg, actItem) : null
        actLocked = !!actItem && locked(actItem)
    }
    // the size "Reset" gives (effects.rs DEFAULT_*); a strip keeps its middle and direction
    function defaultSize() {
        var it = actItem, z = zoneOf(act.zone)
        if ("r" in it) { it.r = 0.15; delete it.ry }
        else if ("x0" in it) {
            var mx = (it.x0 + it.x1) / 2, my = (it.y0 + it.y1) / 2
            var dx = (it.x1 - it.x0) * width, dy = (it.y1 - it.y0) * height, l = Math.hypot(dx, dy) || 1
            var half = 0.15 * width / l          // default: 0.3 of the width long
            it.x0 = clamp(mx - dx * half / width, 0, 1); it.x1 = clamp(mx + dx * half / width, 0, 1)
            it.y0 = clamp(my - dy * half / height, 0, 1); it.y1 = clamp(my + dy * half / height, 0, 1)
        }
        else { it.w = z.kind === "matrix" ? 0.5 : 0.3; delete it.h }
        fg.requestPaint(); send()
    }
    // keyboards and own parts back to their real proportions, a fan round again
    function realProportions() { delete actItem.h; delete actItem.ry; fg.requestPaint(); send() }
    // a strip lying across (or standing up), the same length, around its middle; the
    // direction it runs in stays (left or right, up or down)
    function straighten(across) {
        var it = actItem, mx = (it.x0 + it.x1) / 2, my = (it.y0 + it.y1) / 2
        var dx = (it.x1 - it.x0) * width, dy = (it.y1 - it.y0) * height, l = Math.hypot(dx, dy)
        if (across) {
            var hx = l / 2 / width * ((Math.abs(dx) >= Math.abs(dy) ? dx : dy) < 0 ? -1 : 1)
            it.x0 = clamp(mx - hx, 0, 1); it.x1 = clamp(mx + hx, 0, 1); it.y0 = my; it.y1 = my
        } else {
            var hy = l / 2 / height * ((Math.abs(dy) >= Math.abs(dx) ? dy : dx) < 0 ? -1 : 1)
            it.y0 = clamp(my - hy, 0, 1); it.y1 = clamp(my + hy, 0, 1); it.x0 = mx; it.x1 = mx
        }
        fg.requestPaint(); send()
    }
    // proportions are locked unless unlocked by hand ("lock": 0)
    function locked(it) { return it.lock !== 0 }
    function toggleLock() { var it = actItem; if (locked(it)) it.lock = 0; else delete it.lock; send(); updateTools() }

    readonly property real aspect: 16 / 9
    // keyboards are drawn first (behind) and hit last, so a big keyboard never hides fans and strips
    readonly property var order: zones.filter(function (z) { return z.kind === "matrix" })
                                      .concat(zones.filter(function (z) { return z.kind !== "matrix" }))
    property var work: ({})
    property var drag: null
    property real holdUntil: 0      // ignore daemon updates right after our own change
    implicitHeight: width / aspect

    function copyIn() { if (!drag && Date.now() > holdUntil) { work = JSON.parse(JSON.stringify(layout || {})); fg.requestPaint() } }
    onLayoutChanged: copyIn()
    onZonesChanged: {
        var z = act ? zoneOf(act.zone) : null
        if (act && (!z || !shown(z, act.seg))) act = null      // taken off the screen
        fg.requestPaint()
    }
    onFrameChanged: if (visible && !drag) fg.requestPaint()   // while dragging the picture stays still
    onScreenChanged: if (!drag && visible) takePicture()
    // the screen picture: with the frames while placing (live), else from the state
    readonly property string thumb: frame.screen || (screen || {}).thumb || ""
    readonly property int tw: (screen || {}).w || 64
    readonly property int th: (screen || {}).h || 36
    // the picture as numbers, decoded once and not for every LED
    property bool hasPicture: false
    onThumbChanged: if (!drag && visible) takePicture()     // while dragging the picture stays still
    Component.onCompleted: if (visible) takePicture()
    function takePicture() {
        // read once: each read of a text property copies all of it, 14 KB for every byte here
        var t = thumb, a = new Uint8Array(t.length / 2)
        for (var i = 0; i < a.length; i++) a[i] = Pic.hexByte(t, i * 2)
        Pic.set(a)
        hasPicture = a.length >= tw * th * 3
        if (visible) bg.requestPaint()
    }
    // the colour an LED at x, y (pixels) takes from the screen: the picture around that spot,
    // so each LED shows what it gets where it sits; without a picture its live colour
    function shot(px, py, hex, i, z) {
        var m = Pic.spot(px, py, width, height, tw, th)
        if (m >= 0 && inverted[z.id]) m ^= 0xffffff
        return m < 0 ? col(hex, i) : Pic.css(Math.max(m >> 16, 30) << 16 | Math.max(m >> 8 & 255, 34) << 8 | Math.max(m & 255, 44))
    }
    // a ring around an LED that stands out from any picture: its inverted colour
    function rim(px, py) {
        var m = Pic.spot(px, py, width, height, tw, th)
        return m < 0 ? "rgba(0,0,0,0.6)" : Pic.css(m ^ 0xffffff)
    }
    onWidthChanged: { grid.requestPaint(); fg.requestPaint() }
    onVisibleChanged: if (visible) { takePicture(); grid.requestPaint(); fg.requestPaint() }

    function send() {
        holdUntil = Date.now() + 1500
        var out = {}
        for (var i = 0; i < zones.length; i++) if (work[zones[i].id]) out[zones[i].id] = work[zones[i].id]
        commit(out)
    }
    Timer { id: wheelDone; interval: 350; onTriggered: ed.send() }

    // how segment s is placed: "ring", "linear", "matrix" (a keyboard) or "custom" (an own part
    // or an arc in its box); a header set up part by part has the kind of each part
    function isArc(z, s) { return !!z.parts && !!z.parts[s] && z.parts[s].kind === "arc" }
    function segKind(z, s) { return isArc(z, s) ? "custom" : z.parts && z.parts[s] ? z.parts[s].kind : (z.kind === "ring" || z.kind === "matrix" ? z.kind : "linear") }
    function boxy(z, s) { var k = segKind(z, s); return k === "matrix" || k === "custom" }
    // box of a keyboard or own part in pixels: [left, top, width, height, px per unit across, down];
    // "h" is only set once it was stretched, without it the proportions hold
    function rectOf(z, s, it) {
        var sz = z.parts && z.parts[s] ? z.parts[s].size : z.kbsize
        var kw = sz[0], kh = sz[1], w = it.w * width, h = it.h ? it.h * height : w * kh / kw
        return [it.x * width - w / 2, it.y * height - h / 2, w, h, w / kw, h / kh]
    }
    // a fan's oval in pixels: [left, top, width, height]
    function ringRect(it) {
        var rx = it.r * height, ry = (it.ry || it.r) * height
        return [it.x * width - rx, it.y * height - ry, 2 * rx, 2 * ry]
    }
    function segsOf(z) { return (z.segments && z.segments.length) ? z.segments : [z.leds] }
    function zoneOf(id) { for (var i = 0; i < zones.length; i++) if (zones[i].id === id) return zones[i]; return null }
    // on the picture the zone's own part of the name ("Header 2") with the device small above
    // it, both cut to the room there; a part of a header shows its own name below the header's.
    // The full name shows in the bar at the top for the one under the mouse or last touched
    function nameParts(z, s) {
        if (z.parts && z.parts[s]) return [qsTr(z.name), partName(z, s)]
        var n = qsTr(z.name), i = n.lastIndexOf(" · "), extra = s >= 0 && segsOf(z).length > 1 ? " " + (s + 1) : ""
        return i >= 0 ? [n.substr(0, i), n.substr(i + 3) + extra] : ["", n + extra]
    }
    function partName(z, s) { return (s + 1) + ". " + qsTr(z.parts[s].name) }
    function label(c, z, s, x, y, room, sel) {
        var p = nameParts(z, s)
        c.textAlign = "center"
        if (p[0]) {
            c.font = "10px sans-serif"; c.fillStyle = "rgba(255,255,255,0.5)"
            c.fillText(fit(c, p[0], room), x, y - 13)
        }
        c.font = "11px sans-serif"; c.fillStyle = sel ? Theme.text : "rgba(255,255,255,0.8)"
        c.fillText(fit(c, p[1], room), x, y)
    }
    function fit(c, text, room) {
        if (c.measureText(text).width <= room) return text
        while (text.length > 1 && c.measureText(text + "…").width > room) text = text.substr(0, text.length - 1)
        return text + "…"
    }
    readonly property string caption: {
        var h = over ? over : act, z = h ? zoneOf(h.zone) : null
        if (!z) return ""
        if (h.seg >= 0 && z.parts && z.parts[h.seg]) return qsTr(z.name) + " · " + partName(z, h.seg)
        return qsTr(z.name) + (h.seg >= 0 && segsOf(z).length > 1 ? " " + (h.seg + 1) : "")
    }
    function clamp(v, a, b) { return Math.max(a, Math.min(b, v)) }

    // LED positions in pixels, the same maths as layout_points() in neorgbd/src/effects.rs
    function points(z, s, it) {
        var size = segsOf(z)[s], W = width, H = height, kind = segKind(z, s)
        var shape = (z.parts || [])[s] ? z.parts[s].points : null
        return Pic.points(z.id + "|" + s + "|" + size + "|" + W + "|" + H + "|" + kind + "|" + JSON.stringify(it)
                          + (shape ? "|" + JSON.stringify(shape) : ""), function () { return placePoints(z, s, it, size, W, H, kind) })
    }
    function placePoints(z, s, it, size, W, H, kind) {
        var pts = [], part = (z.parts || [])[s], own = part && part.points && part.points.length >= size ? part.points : null
        if (kind === "custom") {
            var b = rectOf(z, s, it), p = z.parts[s].points
            for (var q = 0; q < p.length; q++) pts.push([b[0] + p[q][0] * b[2], b[1] + p[q][1] * b[3]])
        } else if (kind === "ring") {
            for (var i = 0; i < size; i++) {
                var a = it.rot * Math.PI / 180 + (own ? Math.atan2(own[i][0] - 0.5, 0.5 - own[i][1]) : i / size * 2 * Math.PI)
                pts.push([it.x * W + it.r * H * Math.sin(a), it.y * H - (it.ry || it.r) * H * Math.cos(a)])
            }
        } else {
            for (var j = 0; j < size; j++) {
                var f = own ? own[j][part.size[1] > part.size[0] ? 1 : 0] : (j + 0.5) / size
                pts.push([(it.x0 + (it.x1 - it.x0) * f) * W, (it.y0 + (it.y1 - it.y0) * f) * H])
            }
        }
        return pts
    }
    function col(hex, i) {
        var o = i * 6
        if (!hex || o + 6 > hex.length) return "rgb(40,44,56)"
        return Pic.css(Math.max(Pic.hexByte(hex, o), 30) << 16 | Math.max(Pic.hexByte(hex, o + 2), 34) << 8 | Math.max(Pic.hexByte(hex, o + 4), 44))
    }

    // what is under the mouse: {zone, seg, part: move | p0 | p1 | c0..c3}.  Small
    // things go before large ones, whatever lies on top: the ends of strips, then their lines and
    // the LEDs of arcs, then the corners of boxes, then the boxes; of the same kind the nearest
    function hit(mx, my) {
        var W = width, H = height, best = null, rank = Infinity
        function found(level, d, part) {
            if (level * 1000 + d >= rank) return
            rank = level * 1000 + d
            best = { zone: z.id, seg: s, part: part }
        }
        for (var zi = order.length - 1; zi >= 0; zi--) {
            var z = order[zi], items = work[z.id] || []
            for (var s = items.length - 1; s >= 0; s--) {
                var it = items[s], e
                if (!shown(z, s)) continue
                if (boxy(z, s)) {
                    var kr = rectOf(z, s, it), cx = [kr[0], kr[0] + kr[2]], cy = [kr[1], kr[1] + kr[3]]
                    if (z.kind !== "matrix" && z.parts[s].kind === "arc")
                        points(z, s, it).forEach(function (p) { var d = Math.hypot(mx - p[0], my - p[1]); if (d < 9) found(1, d, "move") })
                    for (var ci = 0; ci < 4; ci++)       // corners: 0 top left, 1 top right, 2 bottom left, 3 bottom right
                        if ((e = Math.hypot(mx - cx[ci % 2], my - cy[ci >> 1])) < 12) found(2, e, "c" + ci)
                    if (mx >= kr[0] && mx <= kr[0] + kr[2] && my >= kr[1] && my <= kr[1] + kr[3]) found(3, 0, "move")
                } else if (segKind(z, s) === "ring") {
                    var rr = ringRect(it), rx = [rr[0] - 4, rr[0] + rr[2] + 4], ry = [rr[1] - 4, rr[1] + rr[3] + 4]
                    for (var cj = 0; cj < 4; cj++)
                        if ((e = Math.hypot(mx - rx[cj % 2], my - ry[cj >> 1])) < 12) found(2, e, "c" + cj)
                    var ex = (mx - it.x * W) / (rr[2] / 2 + 10), ey = (my - it.y * H) / (rr[3] / 2 + 10)
                    if (ex * ex + ey * ey <= 1) found(3, 0, "move")
                } else {
                    var ax = it.x0 * W, ay = it.y0 * H, bx = it.x1 * W, by = it.y1 * H
                    if ((e = Math.hypot(mx - ax, my - ay)) < 10) found(0, e, "p0")
                    if ((e = Math.hypot(mx - bx, my - by)) < 10) found(0, e, "p1")
                    var dx = bx - ax, dy = by - ay, l2 = dx * dx + dy * dy
                    var t = l2 ? clamp(((mx - ax) * dx + (my - ay) * dy) / l2, 0, 1) : 0
                    if ((e = Math.hypot(mx - (ax + dx * t), my - (ay + dy * t))) < 9) found(1, e, "move")
                }
            }
        }
        return best
    }

    Rectangle { anchors.fill: parent; radius: 10; color: "#0b0d12"; border.color: Theme.line }

    // The screen picture: one pixel per spot, written at once and scaled up.  Drawing every
    // spot as a rectangle took longer than a frame and held up the mouse.
    Canvas {
        id: bg
        width: ed.tw; height: ed.th
        transformOrigin: Item.TopLeft
        scale: ed.width / ed.tw
        smooth: false
        visible: ed.hasPicture
        renderStrategy: Canvas.Cooperative
        onAvailableChanged: requestPaint()
        onPaint: {
            var c = getContext("2d")
            if (!ed.hasPicture) return
            // one image for good: a new one for every picture slowed down all of the app's
            // JavaScript after a few seconds
            if (!Pic.image || Pic.image.width !== width || Pic.image.height !== height) Pic.image = c.createImageData(width, height)
            var img = Pic.image, d = img.data, p = Pic.pix
            for (var i = 0, j = 0; i < width * height; i++, j += 3) {
                d[i * 4] = p[j]; d[i * 4 + 1] = p[j + 1]; d[i * 4 + 2] = p[j + 2]; d[i * 4 + 3] = 255
            }
            c.drawImage(img, 0, 0)      // putImageData shows nothing here (Qt 6.12)
        }
    }
    Rectangle { anchors.fill: parent; visible: ed.hasPicture; color: Qt.rgba(0, 0, 0, 0.45) }
    Canvas {     // no picture: a grid
        id: grid
        visible: !ed.hasPicture
        anchors.fill: parent; anchors.margins: 1
        renderStrategy: Canvas.Cooperative
        onPaint: {
            var c = getContext("2d"); c.reset()
            c.strokeStyle = "#1a1e28"; c.lineWidth = 1
            for (var gx = 1; gx < 8; gx++) { c.beginPath(); c.moveTo(gx * width / 8, 0); c.lineTo(gx * width / 8, height); c.stroke() }
            for (var gy = 1; gy < 6; gy++) { c.beginPath(); c.moveTo(0, gy * height / 6); c.lineTo(width, gy * height / 6); c.stroke() }
        }
    }

    // Fans and strips.  While one is dragged it sits alone on its own layer, which a move
    // shifts at once, so it sticks to the mouse.  It is drawn where the move began, with the
    // colours of where it is now.
    function paintItems(c, mine) {
            var d = drag
            function want(z, s) { var it = !!d && d.zone === z.id && (z.kind === "matrix" || d.seg === s); return mine ? it : !it }
            function picked(z, s) { var a = ed.act; return !!a && a.zone === z.id && (z.kind === "matrix" || a.seg === s) }
            var moving = mine && !!d && d.part === "move", ox = moving ? dl.x : 0, oy = moving ? dl.y : 0
            c.font = "11px sans-serif"
            for (var zi = 0; zi < ed.order.length; zi++) {
                var z = ed.order[zi], items = ed.work[z.id] || [], hex = ed.frame[z.id] || "", idx = 0
                var segs = ed.segsOf(z), sel = picked(z, 0)
                var line = sel ? Theme.accent : "rgba(255,255,255,0.35)"
                if (z.kind === "matrix" && items.length && z.keys) {
                    if (!want(z, 0)) continue
                    var kr = ed.rectOf(z, 0, moving ? d.orig : items[0]), u = kr[4], v = kr[5]
                    c.strokeStyle = line; c.lineWidth = sel ? 2 : 1
                    c.fillStyle = "rgba(10,12,18,0.35)"
                    c.fillRect(kr[0] - 4, kr[1] - 4, kr[2] + 8, kr[3] + 8)
                    c.globalAlpha = 0.7                   // keys see-through: the screen and other items stay visible
                    c.strokeRect(kr[0] - 4, kr[1] - 4, kr[2] + 8, kr[3] + 8)
                    for (var k = 0; k < z.keys.length; k++) {
                        var kk = z.keys[k]
                        if (!kk) continue
                        c.fillStyle = sel ? (k ? "#00ff00" : "#ffffff") : ed.shot(kr[0] + (kk[0] + kk[2] / 2) * u + ox, kr[1] + (kk[1] + kk[3] / 2) * v + oy, hex, k, z)
                        c.fillRect(kr[0] + kk[0] * u + 1, kr[1] + kk[1] * v + 1, kk[2] * u - 2, kk[3] * v - 2)
                    }
                    c.globalAlpha = 1
                    c.fillStyle = line                    // corner handles
                    for (var ci = 0; ci < 4; ci++)
                        c.fillRect(kr[0] - 4 + (ci % 2) * (kr[2] + 8) - 5, kr[1] - 4 + (ci >> 1) * (kr[3] + 8) - 5, 10, 10)
                    ed.label(c, z, -1, kr[0] + kr[2] / 2, kr[1] - 9, Math.max(60, kr[2]), sel)
                    continue
                }
                for (var s = 0; s < items.length && s < segs.length; s++) {
                    if (!ed.shown(z, s) || !want(z, s)) { idx += segs[s]; continue }
                    sel = picked(z, s)
                    line = sel ? Theme.accent : "rgba(255,255,255,0.35)"
                    var it = moving ? d.orig : items[s], pts = ed.points(z, s, it), dot = segs[s] > 24 ? 2.6 : 4
                    var lx, ly, room, kind = ed.segKind(z, s)
                    c.strokeStyle = line; c.lineWidth = sel ? 2 : 1
                    if (kind === "custom") {      // an own part: its box with corner handles
                        var pr = ed.rectOf(z, s, it)
                        c.globalAlpha = 0.7
                        c.strokeRect(pr[0] - 4, pr[1] - 4, pr[2] + 8, pr[3] + 8)
                        c.globalAlpha = 1
                        c.fillStyle = line
                        for (var pc = 0; pc < 4; pc++)
                            c.fillRect(pr[0] - 4 + (pc % 2) * (pr[2] + 8) - 5, pr[1] - 4 + (pc >> 1) * (pr[3] + 8) - 5, 10, 10)
                        lx = pr[0] + pr[2] / 2; ly = pr[1] - 9; room = Math.max(60, pr[2])
                        // no wider than the way to the next LED; an arc also has its bow
                        var near = Math.min(pr[4], pr[5])
                        for (var pn = 1; pn < pts.length; pn++) {
                            var way = Math.hypot(pts[pn][0] - pts[pn - 1][0], pts[pn][1] - pts[pn - 1][1])
                            if (way > 0) near = Math.min(near, way)
                        }
                        dot = Math.max(2, Math.min(5, near * 0.35))
                        if (ed.isArc(z, s) && pts.length > 1) {
                            var bow = z.parts[s].path || z.parts[s].points
                            c.beginPath()
                            for (var pl = 0; pl < bow.length; pl++) {
                                var bx = pr[0] + bow[pl][0] * pr[2], by = pr[1] + bow[pl][1] * pr[3]
                                if (pl) c.lineTo(bx, by); else c.moveTo(bx, by)
                            }
                            c.stroke()
                        }
                    } else if (kind === "ring") {
                        var rb = ed.ringRect(it)
                        c.beginPath(); c.ellipse(rb[0], rb[1], rb[2], rb[3]); c.stroke()
                        c.strokeRect(rb[0] - 4, rb[1] - 4, rb[2] + 8, rb[3] + 8)      // the box, as around the other parts
                        c.fillStyle = line                // corner handles
                        for (var rc = 0; rc < 4; rc++)
                            c.fillRect(rb[0] - 4 + (rc % 2) * (rb[2] + 8) - 5, rb[1] - 4 + (rc >> 1) * (rb[3] + 8) - 5, 10, 10)
                        lx = it.x * width; ly = it.y * height + 10; room = Math.max(60, rb[2] + 20)
                    } else {
                        c.beginPath(); c.moveTo(it.x0 * width, it.y0 * height); c.lineTo(it.x1 * width, it.y1 * height); c.stroke()
                        c.fillStyle = line
                        c.fillRect(it.x0 * width - 5, it.y0 * height - 5, 10, 10)        // start: square
                        c.beginPath(); c.arc(it.x1 * width, it.y1 * height, 5, 0, Math.PI * 2); c.fill()
                        lx = (it.x0 + it.x1) / 2 * width; ly = (it.y0 + it.y1) / 2 * height - 12
                        room = Math.max(60, Math.hypot((it.x1 - it.x0) * width, (it.y1 - it.y0) * height) + 20)
                    }
                    for (var i = 0; i < pts.length; i++) {
                        c.fillStyle = sel ? (i ? "#00ff00" : "#ffffff") : ed.shot(pts[i][0] + ox, pts[i][1] + oy, hex, idx + i, z)
                        c.beginPath(); c.arc(pts[i][0], pts[i][1], dot, 0, Math.PI * 2); c.fill()
                        c.strokeStyle = ed.rim(pts[i][0] + ox, pts[i][1] + oy); c.lineWidth = 2; c.stroke()   // apart from the picture
                    }
                    ed.label(c, z, s, lx, ly, room, sel)
                    idx += segs[s]
                }
            }
    }
    property bool settling: false   // dropped: the layer goes once the rest shows the item again
    Canvas {
        id: fg
        anchors.fill: parent
        renderStrategy: Canvas.Cooperative
        onPaint: {
            ed.updateTools()
            var c = getContext("2d"); c.reset()
            ed.paintItems(c, false)
        }
        onPainted: if (ed.settling) { ed.settling = false; dl.x = 0; dl.y = 0; dl.requestPaint() }
    }
    Canvas {     // the one being dragged
        id: dl
        width: parent.width; height: parent.height
        renderStrategy: Canvas.Cooperative
        onPaint: {
            var c = getContext("2d"); c.reset()
            if (ed.drag) ed.paintItems(c, true)
        }
    }
    function drop() { if (drag) { drag = null; settling = true; takePicture(); fg.requestPaint() } }

    MouseArea {
        anchors.fill: parent
        hoverEnabled: true
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        cursorShape: ed.drag ? Qt.ClosedHandCursor : (ed.over ? (ed.over.part === "move" ? Qt.OpenHandCursor : Qt.CrossCursor) : Qt.ArrowCursor)
        onExited: ed.over = null
        onPositionChanged: function (m) {
            if (!ed.drag) { ed.over = ed.hit(m.x, m.y); return }
            var d = ed.drag, it = ed.work[d.zone][d.seg], o = d.orig
            var dx = (m.x - d.sx) / ed.width, dy = (m.y - d.sy) / ed.height
            if (d.part[0] === "c") {                // stretch a keyboard by one corner, the opposite one stays
                var ring = "r" in o, r0 = ring ? ed.ringRect(o) : ed.rectOf(ed.zoneOf(d.zone), d.seg, o), ci = parseInt(d.part[1])
                var l = r0[0] / ed.width, t = r0[1] / ed.height, rr = (r0[0] + r0[2]) / ed.width, b = (r0[1] + r0[3]) / ed.height
                if (ci % 2) rr = ed.clamp(rr + dx, l + 0.05, 1.2); else l = ed.clamp(l + dx, -0.2, rr - 0.05)
                if (ci >> 1) b = ed.clamp(b + dy, t + 0.05, 1.2); else t = ed.clamp(t + dy, -0.2, b - 0.05)
                if (ed.locked(o)) {                 // aspect locked: the width leads, the height follows
                    var ph = (rr - l) * ed.width * r0[3] / r0[2] / ed.height
                    if (ci >> 1) b = t + ph; else t = b - ph
                }
                it.x = (l + rr) / 2; it.y = (t + b) / 2
                if (ring) { it.r = (rr - l) * ed.width / ed.height / 2; it.ry = (b - t) / 2 }
                else { it.w = rr - l; it.h = b - t }
            } else if (d.part === "move" && "x" in o) {
                it.x = ed.clamp(o.x + dx, 0, 1); it.y = ed.clamp(o.y + dy, 0, 1)
                dl.x = (it.x - o.x) * ed.width; dl.y = (it.y - o.y) * ed.height
                dl.requestPaint()
                return
            } else if (d.part === "move") {
                dx = ed.clamp(dx, -Math.min(o.x0, o.x1), 1 - Math.max(o.x0, o.x1))
                dy = ed.clamp(dy, -Math.min(o.y0, o.y1), 1 - Math.max(o.y0, o.y1))
                it.x0 = o.x0 + dx; it.x1 = o.x1 + dx; it.y0 = o.y0 + dy; it.y1 = o.y1 + dy
                dl.x = dx * ed.width; dl.y = dy * ed.height
                dl.requestPaint()
                return
            } else {
                var k = d.part === "p0" ? "0" : "1"
                it["x" + k] = ed.clamp(o["x" + k] + dx, 0, 1); it["y" + k] = ed.clamp(o["y" + k] + dy, 0, 1)
            }
            dl.requestPaint()       // stretched: only this one is drawn again
        }
        onPressed: function (m) {
            var h = ed.hit(m.x, m.y)
            if (!h) { ed.act = null; return }
            ed.act = { zone: h.zone, seg: h.seg }
            if (m.button === Qt.RightButton) {
                var it = ed.work[h.zone][h.seg]
                if ("x0" in it) {
                    var t = [it.x0, it.y0]; it.x0 = it.x1; it.y0 = it.y1; it.x1 = t[0]; it.y1 = t[1]
                    fg.requestPaint(); ed.send()
                } else if ("h" in it) {             // keyboard: back to the real key proportions
                    delete it.h
                    fg.requestPaint(); ed.send()
                }
                ed.updateTools()
                return
            }
            h.sx = m.x; h.sy = m.y; h.orig = JSON.parse(JSON.stringify(ed.work[h.zone][h.seg]))
            ed.drag = h
            dl.x = 0; dl.y = 0
            dl.requestPaint(); fg.requestPaint()
        }
        onReleased: if (ed.drag) { ed.drop(); ed.send() }
        onCanceled: ed.drop()
        onWheel: function (w) {
            var h = ed.hit(w.x, w.y)
            var it = h ? ed.work[h.zone][h.seg] : null
            if (!it || !("r" in it || "w" in it)) { w.accepted = false; return }
            var steps = w.angleDelta.y / 120 || w.angleDelta.x / 120
            if ("w" in it) {
                var f = Math.pow(1.1, steps), nw = ed.clamp(it.w * f, 0.08, 1.2)
                if (it.h) it.h = ed.clamp(it.h * nw / it.w, 0.03, 1.2)
                it.w = nw
            }
            else if (w.modifiers & Qt.ShiftModifier) it.rot = ((it.rot || 0) + steps * 15 + 360) % 360
            else {
                var nr = ed.clamp(it.r * Math.pow(1.1, steps), 0.02, 0.5)
                if (it.ry) it.ry = ed.clamp(it.ry * nr / it.r, 0.02, 0.6)
                it.r = nr
            }
            ed.holdUntil = Date.now() + 1500
            fg.requestPaint(); wheelDone.restart()
        }
    }

    // tools beside the one last touched: lock its proportions, bring back the real ones, default size
    component Tool: Rectangle {
        id: tool
        property string icon
        property string tip
        property bool on: false
        signal clicked()
        width: 28; height: 28; radius: 8
        color: on ? Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.3) : (toolMa.containsMouse ? Theme.cardHi : Qt.rgba(0.05, 0.06, 0.08, 0.9))
        border.color: on ? Theme.accent : Theme.line
        Image { anchors.centerIn: parent; source: "../icons/" + tool.icon + ".svg"; sourceSize: Qt.size(16, 16) }
        MouseArea { id: toolMa; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: tool.clicked() }
        ToolTip.visible: toolMa.containsMouse; ToolTip.delay: 400; ToolTip.text: tip
    }
    Column {
        id: tools
        visible: !!ed.actBox && !ed.drag
        spacing: 6
        readonly property bool line: !!ed.actItem && "x0" in ed.actItem
        readonly property bool ring: !!ed.actItem && "r" in ed.actItem
        readonly property bool boxy: !!ed.actItem && !line
        // right of it, or left when there is no room; never off the picture
        x: !ed.actBox ? 0 : (ed.actBox[0] + ed.actBox[2] + 10 + width <= ed.width ? ed.actBox[0] + ed.actBox[2] + 10 : Math.max(0, ed.actBox[0] - 10 - width))
        y: !ed.actBox ? 0 : Math.max(0, Math.min(ed.height - height, ed.actBox[1]))
        Tool { visible: tools.boxy; icon: ed.actLocked ? "lock" : "unlock"; on: ed.actLocked
            tip: on ? qsTr("Proportions locked") : qsTr("Lock proportions"); onClicked: ed.toggleLock() }
        Tool { visible: tools.boxy; icon: tools.ring ? "round" : "ratio"; tip: tools.ring ? qsTr("Round") : qsTr("Real proportions")
            onClicked: ed.realProportions() }
        Tool { visible: tools.line; icon: "straight"; tip: qsTr("Horizontal"); onClicked: ed.straighten(true) }
        Tool { visible: tools.line; icon: "straight"; rotation: 90; tip: qsTr("Vertical"); onClicked: ed.straighten(false) }
        Tool { icon: "size"; tip: qsTr("Default size"); onClicked: ed.defaultSize() }
    }

    // full name of the one under the mouse or last touched
    Rectangle {
        visible: ed.caption !== ""
        x: 10; y: 10
        width: Math.min(capText.implicitWidth + 20, ed.width - 20); height: 26; radius: 8
        color: Qt.rgba(0.05, 0.06, 0.08, 0.85); border.color: Theme.line
        Text { id: capText; anchors.centerIn: parent; width: parent.width - 20; elide: Text.ElideRight
            text: ed.caption; color: Theme.text; font.pixelSize: 12 }
    }
}
