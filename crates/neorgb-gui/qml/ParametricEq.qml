import QtQuick
import QtQuick.Layouts
import "."
import "EqMath.js" as Eq

// Parametric equalizer of a device: the summed response of its bands as a curve with one handle per
// band (drag: frequency and gain, wheel: Q), the bands as buttons, the selected band's numbers below.
// `setting` is the "parametric_eq" setting as the daemon sends it; `change(value)` carries the new
// list of bands, `toggle(on)` the switch named in `setting.toggle`.  Reset goes back to `setting.default`.
// An "equalizer" setting (fixed bands, one gain each) is drawn the same way: its bands sit at the
// frequencies of their labels and only move up and down; `change(value)` then carries the gains.
Column {
    id: eq
    property var setting: ({})
    signal change(var value)
    signal toggle(bool on)
    readonly property bool isOn: setting.on !== false
    readonly property bool fixed: setting.type === "equalizer"
    // fixed bands: the frequency of each label ("31", "1k", "16 kHz"), else spread over the range
    readonly property var fixedFreqs: {
        var l = setting.bands || [], out = []
        for (var i = 0; i < l.length; i++) {
            var m = String(l[i]).replace(",", ".").match(/^\s*([0-9.]+)\s*(k?)/i)
            out.push(m && Number(m[1]) > 0 ? Number(m[1]) * (m[2] ? 1000 : 1) : 0)
        }
        var known = out.length > 1 && out.every(function (f, i) { return f >= 20 && f <= 20000 && (i === 0 || f > out[i - 1]) })
        if (!known) out = out.map(function (f, i) { return 32 * Math.pow(16000 / 32, out.length > 1 ? i / (out.length - 1) : 0.5) })
        return out
    }
    function toBands(gains) {
        return (gains || []).map(function (g, i) { return { freq: eq.fixedFreqs[i] || 1000, gain: Number(g), q: 1.41, filter: "peaking" } })
    }

    spacing: 10

    readonly property var fr: setting.freq || [20, 20000]
    readonly property var gr: fixed ? [setting.min, setting.max, setting.step || 0.5] : setting.gain || [-12, 12, 0.5]
    readonly property var qr: setting.q || [0.1, 10]
    readonly property var kinds: (setting.filters && setting.filters.length ? setting.filters : ["peaking"])
    readonly property real gStep: gr[2] > 0 ? gr[2] : 0.5
    readonly property real gridStep: Eq.niceStep(gr[1] - gr[0])
    readonly property real yMin: Math.floor(gr[0] / gridStep) * gridStep
    readonly property real yMax: Math.max(Math.ceil(gr[1] / gridStep) * gridStep, yMin + gridStep)
    readonly property int padL: 34
    readonly property int padR: 12
    readonly property int padT: 10
    readonly property int padB: 22
    readonly property int grab: 18
    readonly property int handleR: 9

    // The bands as they are being edited.  The daemon's value is only taken over while nothing is
    // being edited and not just after a change of ours (its answer may still be on the way).
    property var work: []
    property int sel: 0
    property int drag: -1
    property real holdUntil: 0
    property bool dirty: false
    function copyIn() {
        if (drag >= 0 || Date.now() < holdUntil) return
        work = fixed ? toBands(setting.value)
             : (setting.value || []).map(function (b) { return { freq: Number(b.freq), gain: Number(b.gain), q: Number(b.q), filter: b.filter } })
        if (sel >= work.length) sel = Math.max(work.length - 1, 0)
    }
    onSettingChanged: copyIn()
    Component.onCompleted: copyIn()
    Timer { id: hold; interval: 1500; onTriggered: eq.copyIn() }

    function push() {
        holdUntil = Date.now() + 1500; hold.restart(); dirty = false
        change(fixed ? work.map(function (b) { return b.gain })
                     : work.map(function (b) { return { freq: b.freq, gain: b.gain, q: b.q, filter: b.filter } }))
    }
    // while dragging: at most every 100 ms; flush() sends what is left
    function queue() {
        // new band objects: bindings on a band (the fields below) only see a new object
        work = work.map(function (b) { return { freq: b.freq, gain: b.gain, q: b.q, filter: b.filter } })
        if (!tick.running) { push(); tick.start() } else dirty = true
    }
    function flush() { tick.stop(); if (dirty) push() }
    function reset() {
        if (!setting.default) return
        tick.stop(); dirty = false
        work = fixed ? toBands(setting.default)
             : setting.default.map(function (b) { return { freq: Number(b.freq), gain: Number(b.gain), q: Number(b.q), filter: b.filter } })
        sel = 0; push()
    }
    Timer { id: tick; interval: 100; onTriggered: if (eq.dirty) { eq.push(); tick.start() } }

    function edit(i, key, v) { work[i][key] = v; queue() }
    function round(v, d) { var r = Math.pow(10, d); return Math.round(v * r) / r }
    function rFreq(f) { return round(Eq.clamp(f, fr[0], fr[1]), f < 100 ? 1 : 0) }
    function rGain(g) { return Eq.clamp(round(Math.round(g / gStep) * gStep, 3), gr[0], gr[1]) }

    function filterName(k) {
        return ({ peaking: qsTr("Peaking"), low_shelf: qsTr("Low shelf"), high_shelf: qsTr("High shelf"), lowpass: qsTr("Low pass"),
                  highpass: qsTr("High pass"), bandpass: qsTr("Band pass"), notch: qsTr("Notch"), allpass: qsTr("All pass") })[k] || k
    }

    // Axes
    function xOf(f, w) { return padL + (w - padL - padR) * Math.log(f / fr[0]) / Math.log(fr[1] / fr[0]) }
    function fOf(x, w) { return fr[0] * Math.pow(fr[1] / fr[0], Eq.clamp((x - padL) / Math.max(w - padL - padR, 1), 0, 1)) }
    function yOf(g, h) { return padT + (h - padT - padB) * (yMax - g) / (yMax - yMin) }
    function gOf(y, h) { return yMax - Eq.clamp((y - padT) / Math.max(h - padT - padB, 1), 0, 1) * (yMax - yMin) }
    function bandAt(x, y) {
        var w = graph.width, h = graph.height, best = -1, bd = grab
        for (var i = 0; i < work.length; i++) {
            var b = work[i], d = Math.hypot(xOf(b.freq, w) - x, yOf(Eq.hasGain(b.filter) ? b.gain : 0, h) - y)
            if (d < bd) { best = i; bd = d }
        }
        return best
    }

    // The graph
    Rectangle {
        enabled: eq.isOn; opacity: enabled ? 1 : 0.45
        id: frame
        width: parent.width; height: 300
        radius: 10; color: "#0e1117"; border.color: Theme.line
        clip: true

        Canvas {
            id: graph
            anchors.fill: parent
            renderTarget: Canvas.Image
            property var rev: eq.work    // repaint on any change of the bands
            onRevChanged: if (visible) requestPaint()
            Connections { target: eq; function onSelChanged() { if (graph.visible) graph.requestPaint() }
                function onSettingChanged() { if (graph.visible) graph.requestPaint() } }
            onVisibleChanged: if (visible) requestPaint()
            onWidthChanged: requestPaint()
            onHeightChanged: requestPaint()

            onPaint: {
                var w = width, h = height, bands = eq.work, sel = eq.sel
                var L = eq.padL, R = eq.padR, T = eq.padT, B = eq.padB, gHandle = eq.handleR
                var lo = eq.fr[0], hi = eq.fr[1], yMin = eq.yMin, yMax = eq.yMax, gs = eq.gridStep
                var span = Math.log(hi / lo), pw = w - L - R, ph = h - T - B
                var ctx = getContext("2d")
                ctx.reset()
                ctx.font = "10px sans-serif"
                ctx.lineWidth = 1

                function X(f) { return L + pw * Math.log(f / lo) / span }
                function Y(g) { return T + ph * (yMax - g) / (yMax - yMin) }

                // grid: frequencies
                var marks = [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000]
                ctx.textAlign = "left"; ctx.textBaseline = "alphabetic"
                for (var i = 0; i < marks.length; i++) {
                    var f = marks[i]
                    if (f < lo * 0.999 || f > hi * 1.001) continue
                    var x = X(f), tx = Eq.fmtFreq(f), tw = ctx.measureText(tx).width
                    ctx.strokeStyle = "rgba(255,255,255,0.07)"
                    ctx.beginPath(); ctx.moveTo(Math.round(x) + 0.5, T); ctx.lineTo(Math.round(x) + 0.5, h - B); ctx.stroke()
                    ctx.fillStyle = "rgba(255,255,255,0.45)"
                    ctx.fillText(tx, Math.min(Math.max(x - tw / 2, 0), w - tw - 1), h - 7)
                }
                // grid: dB
                ctx.textAlign = "right"; ctx.textBaseline = "middle"
                for (var g = Math.ceil(yMin / gs - 1e-9) * gs; g <= yMax + 1e-9; g += gs) {
                    var y = Y(g)
                    ctx.strokeStyle = g === 0 ? "rgba(255,255,255,0.2)" : "rgba(255,255,255,0.07)"
                    ctx.beginPath(); ctx.moveTo(L, Math.round(y) + 0.5); ctx.lineTo(w - R, Math.round(y) + 0.5); ctx.stroke()
                    ctx.fillStyle = "rgba(255,255,255,0.45)"
                    ctx.fillText(Eq.fmtGain(Math.round(g * 100) / 100), L - 6, y)
                }
                if (!bands.length || pw < 10) return

                // the response: a point every ~3 px, 200 at most
                var n = Math.max(Math.min(Math.floor(pw / 3), 300), 8)
                var tab = Eq.table(n, lo, hi)
                var sum = Eq.total(bands, tab)
                var cap = (yMax - yMin) * 0.25
                function trace(vals) {
                    for (var k = 0; k < n; k++) {
                        var yy = Y(Math.min(Math.max(vals[k], yMin - cap), yMax + cap))
                        if (k) ctx.lineTo(X(tab.f[k]), yy); else ctx.moveTo(X(tab.f[k]), yy)
                    }
                }
                ctx.save()
                ctx.beginPath(); ctx.rect(L, T, pw, ph); ctx.clip()
                if (sel < bands.length) {      // the selected band alone, faint
                    ctx.beginPath(); trace(Eq.one(bands[sel], tab))
                    ctx.strokeStyle = Eq.rgba(Eq.COLORS[sel % Eq.COLORS.length], 0.45); ctx.lineWidth = 1; ctx.stroke()
                }
                var zero = Y(Math.min(Math.max(0, yMin), yMax))
                ctx.beginPath(); trace(sum)
                ctx.lineTo(X(tab.f[n - 1]), zero); ctx.lineTo(X(tab.f[0]), zero); ctx.closePath()
                ctx.fillStyle = "rgba(251,191,36,0.14)"; ctx.fill()
                ctx.beginPath(); trace(sum)
                ctx.strokeStyle = "#fbbf24"; ctx.lineWidth = 2.2; ctx.lineJoin = "round"; ctx.stroke()
                ctx.restore()

                // handles
                ctx.textAlign = "center"; ctx.textBaseline = "middle"; ctx.font = "bold 10px sans-serif"
                for (var j = 0; j < bands.length; j++) {
                    var b = bands[j], hx = X(b.freq), hy = Y(Eq.hasGain(b.filter) ? b.gain : 0), col = Eq.COLORS[j % Eq.COLORS.length]
                    if (j === sel) {
                        ctx.beginPath(); ctx.arc(hx, hy, gHandle + 3, 0, 2 * Math.PI); ctx.fillStyle = Eq.rgba(col, 0.3); ctx.fill()
                    }
                    ctx.beginPath(); ctx.arc(hx, hy, gHandle, 0, 2 * Math.PI); ctx.fillStyle = col; ctx.fill()
                    ctx.fillStyle = "#0d0f14"; ctx.fillText(String(j + 1), hx, hy + 0.5)
                }
            }
        }

        // the wheel on a band sets its Q; anywhere else it scrolls the page (a MouseArea with a
        // wheel handler would keep the wheel for itself)
        WheelHandler {
            enabled: area.over >= 0 && area.over < eq.work.length
            acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
            onWheel: function (ev) {
                var i = area.over, b = eq.work[i], q = Eq.clamp(b.q * Math.pow(1.1, ev.angleDelta.y / 120), eq.qr[0], eq.qr[1])
                eq.sel = i; b.q = eq.round(q, 2)
                eq.queue()
                ev.accepted = true
            }
        }
        MouseArea {
            id: area
            anchors.fill: parent
            hoverEnabled: true
            acceptedButtons: Qt.LeftButton
            preventStealing: true      // dragging a band up or down moves it, not the page
            property int over: -1
            onExited: over = -1
            cursorShape: over >= 0 ? Qt.SizeAllCursor : Qt.ArrowCursor
            onPressed: function (m) {
                var i = eq.bandAt(m.x, m.y)
                if (i < 0) { m.accepted = false; return }    // off the bands the page may scroll
                eq.sel = i; eq.drag = i; eq.holdUntil = Date.now() + 1500
            }
            onPositionChanged: function (m) {
                if (eq.drag < 0) { over = eq.bandAt(m.x, m.y); return }
                var b = eq.work[eq.drag], w = width, h = height, f = eq.fixed ? b.freq : eq.rFreq(eq.fOf(m.x, w))
                var g = Eq.hasGain(b.filter) ? eq.rGain(eq.gOf(m.y, h)) : b.gain
                if (f === b.freq && g === b.gain) return
                b.freq = f; b.gain = g
                eq.queue()
            }
            onReleased: { if (eq.drag >= 0) { eq.drag = -1; eq.flush(); eq.holdUntil = Date.now() + 1500; hold.restart() } }
            onCanceled: { eq.drag = -1; eq.flush() }
            onDoubleClicked: function (m) {
                var i = eq.bandAt(m.x, m.y)
                if (i < 0 || !Eq.hasGain(eq.work[i].filter)) return
                eq.work[i].gain = eq.rGain(0); eq.sel = i; eq.queue(); eq.flush()
            }
        }
    }

    // The bands
    Row {
        id: chips
        enabled: eq.isOn; opacity: enabled ? 1 : 0.45
        width: parent.width; spacing: 4
        Repeater {
            model: eq.work.length
            Rectangle {
                readonly property bool on: index === eq.sel
                width: (chips.width - (eq.work.length - 1) * chips.spacing) / Math.max(eq.work.length, 1); height: 32
                radius: 9; color: on ? Theme.cardHi : cma.containsMouse ? Theme.card : Theme.panel
                border.color: on ? Qt.lighter(Eq.COLORS[index % Eq.COLORS.length], 1.0) : Theme.line
                border.width: on ? 1.5 : 1
                Text { anchors.centerIn: parent; font.pixelSize: 12; font.weight: parent.on ? Font.DemiBold : Font.Normal
                    color: parent.on ? Theme.text : Theme.muted
                    text: (index + 1) + " · " + Eq.fmtFreq(eq.work[index].freq) }
                MouseArea { id: cma; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: eq.sel = index }
            }
        }
    }

    // The selected band, and on the right what concerns all of them
    RowLayout {
        width: parent.width; spacing: 10
        Flow {
            id: detail
            readonly property var b: eq.work[eq.sel] || ({ freq: eq.fr[0], gain: 0, q: 1, filter: eq.kinds[0] })
            Layout.fillWidth: true; Layout.alignment: Qt.AlignTop; spacing: 10
            enabled: eq.isOn; opacity: enabled ? 1 : 0.45
            NCombo {
                visible: !eq.fixed && eq.kinds.length > 1     // a device with one filter type has nothing to choose
                width: 150
                model: eq.kinds.map(function (k) { return eq.filterName(k) })
                currentIndex: Math.max(eq.kinds.indexOf(detail.b.filter), 0)
                onActivated: function (i) { if (eq.work.length) eq.edit(eq.sel, "filter", eq.kinds[i]) }
            }
            Text { visible: eq.fixed; height: 32; verticalAlignment: Text.AlignVCenter; color: Theme.text; font.pixelSize: 13
                text: Eq.fmtFreq(detail.b.freq) + " Hz" }
            Row { spacing: 6; visible: !eq.fixed
                EqField { value: detail.b.freq; from: eq.fr[0]; to: eq.fr[1]; decimals: detail.b.freq < 100 ? 1 : 0
                    stepOf: function (v, d) { return v + d * (v < 100 ? 1 : v < 1000 ? 5 : 50) }
                    onEdited: function (v) { eq.edit(eq.sel, "freq", v) } }
                Text { anchors.verticalCenter: parent.verticalCenter; color: Theme.faint; font.pixelSize: 12; text: "Hz" } }
            Row { spacing: 6
                EqField { value: detail.b.gain; from: eq.gr[0]; to: eq.gr[1]; step: eq.gStep; decimals: eq.gStep < 0.1 ? 2 : eq.gStep < 1 ? 1 : 0
                    enabled: Eq.hasGain(detail.b.filter)
                    onEdited: function (v) { eq.edit(eq.sel, "gain", v) } }
                Text { anchors.verticalCenter: parent.verticalCenter; color: Theme.faint; font.pixelSize: 12; text: "dB" } }
            Row { spacing: 6; visible: !eq.fixed
                EqField { value: detail.b.q; from: eq.qr[0]; to: eq.qr[1]; step: 0.05; decimals: 2
                    onEdited: function (v) { eq.edit(eq.sel, "q", v) } }
                Text { anchors.verticalCenter: parent.verticalCenter; color: Theme.faint; font.pixelSize: 12; text: "Q" } }
        }
        NSwitch { visible: !!eq.setting.toggle; Layout.alignment: Qt.AlignTop; text: qsTr("On"); checked: eq.isOn; onToggled: eq.toggle(checked) }
        NButton { visible: !!eq.setting.default; Layout.alignment: Qt.AlignTop; text: qsTr("Reset"); onClicked: eq.reset() }
    }
}

