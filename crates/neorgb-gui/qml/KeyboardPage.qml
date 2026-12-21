import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "ScreenPicture.js" as Pic
import "."

// Keyboard setup wizard: pick the layout, check every key against the real
// keyboard, place LEDs that have no spot yet.
Flickable {
    id: page
    property var win
    readonly property var st: win.st
    contentHeight: col.implicitHeight + 56
    clip: true
    WheelScroll { flick: page }
    ScrollBar.vertical: ScrollBar {}

    readonly property var kbs: (st.zones || []).filter(function (z) { return !!z.keyboard })
    readonly property var kb: {
        for (var i = 0; i < kbs.length; i++) if (kbs[i].id === win.kbZone) return kbs[i]
        return kbs.length ? kbs[0] : null
    }
    property int step: 0          // 0 layout, 1 check, 2 done
    property int sel: -1          // selected LED
    property bool showUnnamed: false
    readonly property var names: kb ? (kb.names || []) : []
    readonly property var keys: kb ? (kb.keys || []) : []

    function label(i) {
        var n = names[i] || ""
        if (!n) return qsTr("LED %1").arg(i + 1)
        return n.replace("Key: ", "")
    }
    readonly property var abbr: ({ "Escape": "Esc", "Print Screen": "PrtSc", "Scroll Lock": "ScrLk", "Pause/Break": "Pause",
        "Calculator": "Calc", "Media Mute": "Mute", "Media Volume -": "Vol−", "Media Volume +": "Vol+", "Backspace": "⌫",
        "Insert": "Ins", "Delete": "Del", "Page Up": "PgUp", "Page Down": "PgDn", "Num Lock": "Num", "Caps Lock": "Caps",
        "Left Shift": "Shift", "Right Shift": "Shift", "Left Control": "Ctrl", "Right Control": "Ctrl",
        "Left Windows": "Win", "Right Windows": "Win", "Left Alt": "Alt", "Right Alt": "AltGr", "Right Fn": "Fn", "Left Fn": "Fn",
        "Up Arrow": "↑", "Down Arrow": "↓", "Left Arrow": "←", "Right Arrow": "→", "\\ (ISO)": "<>", "\\ (ANSI)": "\\",
        "Number Pad Enter": "Enter", "Enter (ISO)": "Enter", "Media Play/Pause": "Play", "Media Previous": "Prev", "Media Next": "Next",
        "Media Stop": "Stop" })
    function keyCap(i) {
        var l = label(i)
        return abbr[l] || l.replace("Number Pad ", "")
    }
    // the key captions, made when the names change and not on every paint
    readonly property var caps: { var out = []; for (var i = 0; i < (kb ? kb.leds : 0); i++) out.push(keyCap(i)); return out }
    readonly property var placed: keys.map(function (k, i) { return k ? i : -1 }).filter(function (i) { return i >= 0 })
    readonly property var unplaced: {
        var out = []
        for (var i = 0; i < (kb ? kb.leds : 0); i++) if (!keys[i] && (showUnnamed || names[i])) out.push(i)
        return out
    }
    readonly property var order: placed.slice().sort(function (a, b) {
        var ka = keys[a], kb = keys[b]
        return Math.abs(ka[1] - kb[1]) > 0.3 ? ka[1] - kb[1] : ka[0] - kb[0] })

    property bool lit: false      // an LED shines on the real keyboard
    function light(i) {
        sel = i
        if (kb && (i >= 0 || lit)) backend.call("identify", { zone: kb.id, leds: i >= 0 ? [i] : [], seconds: 30 })
        lit = i >= 0
        view.requestPaint()
    }
    function stopLight() {
        run.running = false
        if (kb && lit) backend.call("identify", { zone: kb.id, leds: [] })
        lit = false
    }
    function setKey(i, pos) { var k = {}; k[String(i)] = pos; backend.call("set_keymap", { zone: kb.id, keys: k }) }
    onVisibleChanged: if (!visible) { stopLight(); sel = -1 }
    onKeysChanged: view.requestPaint()
    Connections { target: win; function onFrameChanged() { if (page.visible) view.requestPaint() } }

    Timer {   // running light through all keys, row by row
        id: run
        property int pos: 0
        interval: 450; repeat: true
        onTriggered: {
            if (pos >= page.order.length) { page.stopLight(); return }
            page.light(page.order[pos]); pos++
        }
    }

    ColumnLayout {
        id: col
        x: 28; y: 28
        width: page.width - 56
        spacing: Theme.gap

        RowLayout {
            Layout.fillWidth: true
            spacing: 14
            NButton { text: qsTr("← Back"); onClicked: { page.stopLight(); win.page = win.kbBack } }
            Column {
                Layout.fillWidth: true
                Text { text: qsTr("Keyboard setup"); color: Theme.text; font.pixelSize: 26; font.weight: Font.Bold }
                Text { text: page.kb ? qsTr(page.kb.name) : ""; color: Theme.muted; font.pixelSize: 13 }
            }
            Row {
                spacing: 8
                Repeater {
                    model: page.kbs.length > 1 ? page.kbs : []
                    Chip { text: qsTr(modelData.name); selected: page.kb && page.kb.id === modelData.id
                        onClicked: { page.stopLight(); win.kbZone = modelData.id; page.step = 0 } }
                }
            }
        }

        Text { visible: !page.kb; color: Theme.muted; font.pixelSize: 14; Layout.fillWidth: true; wrapMode: Text.WordWrap
            text: qsTr("No keyboard found. Keyboards come through OpenRGB.") }

        // step indicator
        Row {
            visible: page.kb !== null
            spacing: 8
            Repeater {
                model: [qsTr("1  Layout"), qsTr("2  Check and correct"), qsTr("3  Done")]
                Chip { text: modelData; selected: page.step === index; onClicked: { page.stopLight(); page.step = index } }
            }
        }

        Card {
            visible: page.kb !== null
            Layout.fillWidth: true
            title: page.step === 0 ? qsTr("Which layout does your keyboard have?")
                 : page.step === 1 ? qsTr("Is every key right?") : qsTr("Done")
            subtitle: page.step === 0 ? qsTr("NeoRGB arranges the LEDs by their key names. ISO has the tall Enter key and the <> key next to Shift.")
                    : page.step === 1 ? qsTr("Click a key: exactly this LED lights white on the real keyboard. If another one lights up, drag the key to the right spot.")
                    : qsTr("The keyboard now shows up key by key in the screen layout and in all effects.")

            Column {
                width: parent.width
                spacing: 14

                Row {
                    visible: page.step === 0
                    spacing: 8
                    Repeater {
                        model: Object.keys(st.kb_layouts || {})
                        Chip { text: qsTr(st.kb_layouts[modelData]); selected: page.kb && page.kb.layout === modelData
                            onClicked: backend.call("set_keymap", { zone: page.kb.id, layout: modelData }) }
                    }
                }

                // ------------------------------------------------ the keyboard
                Canvas {
                    id: view
                    width: parent.width
                    readonly property var size: page.kb ? page.kb.kbsize : [1, 1]
                    readonly property real u: width / Math.max(1, size[0])
                    height: Math.max(80, u * size[1])
                    renderStrategy: Canvas.Cooperative
                    onWidthChanged: requestPaint()
                    onHeightChanged: requestPaint()
                    onVisibleChanged: if (visible) requestPaint()
                    property var drag: null
                    property var ghost: null       // key being dragged: [x, y, w, h]
                    // `hex` comes once per paint: each read of a property copies it
                    function col(hex, i) {
                        var o = i * 6
                        if (o + 6 > hex.length) return "rgb(40,44,56)"
                        return Pic.css(Math.max(Pic.hexByte(hex, o), 34) << 16 | Math.max(Pic.hexByte(hex, o + 2), 38) << 8
                                       | Math.max(Pic.hexByte(hex, o + 4), 48))
                    }
                    function keyAt(ux, uy) {
                        var best = -1, area = 1e9
                        for (var i = 0; i < page.keys.length; i++) {
                            var k = page.keys[i]
                            if (k && ux >= k[0] && ux < k[0] + k[2] && uy >= k[1] && uy < k[1] + k[3] && k[2] * k[3] < area) { best = i; area = k[2] * k[3] }
                        }
                        return best
                    }
                    onPaint: {
                        var c = getContext("2d"); c.reset()
                        c.font = "10px sans-serif"; c.textAlign = "center"; c.textBaseline = "middle"
                        var keys = page.keys, caps = page.caps, sel = page.sel, d = drag, g = ghost, uu = u
                        var hex = win.frame[page.kb ? page.kb.id : ""] || ""
                        for (var i = 0; i < keys.length; i++) {
                            var k = (d && d.led === i && g) ? g : keys[i]
                            if (!k) continue
                            var x = k[0] * uu + 2, y = k[1] * uu + 2, w = k[2] * uu - 4, h = k[3] * uu - 4
                            c.fillStyle = view.col(hex, i)
                            c.fillRect(x, y, w, h)
                            if (i === sel) { c.strokeStyle = "#ffffff"; c.lineWidth = 3; c.strokeRect(x - 1, y - 1, w + 2, h + 2) }
                            if (uu > 30) {
                                c.fillStyle = "rgba(0,0,0,0.75)"
                                c.fillText(caps[i] || "", x + w / 2, y + h / 2, w - 4)
                            }
                        }
                    }
                    MouseArea {
                        anchors.fill: parent
                        enabled: page.step === 1
                        preventStealing: true      // dragging up or down moves the key, not the page
                        cursorShape: view.drag ? Qt.ClosedHandCursor : Qt.PointingHandCursor
                        onPressed: function (m) {
                            run.running = false
                            var ux = m.x / view.u, uy = m.y / view.u, hit = view.keyAt(ux, uy)
                            var selPlaced = page.sel >= 0 && page.keys[page.sel]
                            if (page.sel >= 0 && !selPlaced) {
                                // place the selected LED: on a key it takes that key's spot, the other LED loses it
                                var pos = hit >= 0 ? page.keys[hit].slice() : [Math.round(ux * 4 - 2) / 4, Math.round(uy * 2 - 1) / 2, 1, 1]
                                var k = {}
                                k[String(page.sel)] = pos
                                if (hit >= 0) k[String(hit)] = null
                                backend.call("set_keymap", { zone: page.kb.id, keys: k })
                                return
                            }
                            if (hit < 0) { page.light(-1); return }
                            page.light(hit)
                            view.drag = { led: hit, sx: ux, sy: uy, orig: page.keys[hit].slice() }
                        }
                        onPositionChanged: function (m) {
                            var d = view.drag
                            if (!d) return
                            var dx = Math.round((m.x / view.u - d.sx) * 4) / 4, dy = Math.round((m.y / view.u - d.sy) * 2) / 2
                            view.ghost = [Math.max(0, d.orig[0] + dx), Math.max(0, d.orig[1] + dy), d.orig[2], d.orig[3]]
                            view.requestPaint()
                        }
                        onCanceled: { view.drag = null; view.ghost = null; view.requestPaint() }
                        onReleased: {
                            var d = view.drag, g = view.ghost
                            view.drag = null; view.ghost = null
                            if (d && g && (g[0] !== d.orig[0] || g[1] !== d.orig[1])) page.setKey(d.led, g)
                            view.requestPaint()
                        }
                    }
                }

                Text { visible: page.step === 0; color: Theme.faint; font.pixelSize: 12
                    text: qsTr("%1 of %2 LEDs have a spot.").arg(page.placed.length).arg(page.kb ? page.kb.leds : 0) }

                // ------------------------------------------------ step 2 tools
                Column {
                    visible: page.step === 1
                    width: parent.width
                    spacing: 10
                    Row {
                        spacing: 10
                        NButton { text: run.running ? qsTr("Stop running light") : qsTr("Start running light"); primary: !run.running
                            onClicked: { if (run.running) page.stopLight(); else { run.pos = 0; run.running = true } } }
                        NButton { visible: page.sel >= 0 && !!page.keys[page.sel]; text: qsTr("LED has no key")
                            onClicked: page.setKey(page.sel, null) }
                        NButton { visible: page.sel >= 0 && !!page.keys[page.sel]; text: qsTr("Wider")
                            onClicked: { var k = page.keys[page.sel].slice(); k[2] += 0.25; page.setKey(page.sel, k) } }
                        NButton { visible: page.sel >= 0 && !!page.keys[page.sel] && page.keys[page.sel][2] > 0.5; text: qsTr("Narrower")
                            onClicked: { var k = page.keys[page.sel].slice(); k[2] -= 0.25; page.setKey(page.sel, k) } }
                        NButton { text: qsTr("Reset everything"); danger: true
                            onClicked: { page.stopLight(); backend.call("set_keymap", { zone: page.kb.id, reset: true }) } }
                    }
                    Text { width: parent.width; wrapMode: Text.WordWrap; color: Theme.muted; font.pixelSize: 13
                        text: page.sel < 0 ? qsTr("The running light goes through all keys row by row. Where the keyboard differs, stop there and click the key.")
                            : page.keys[page.sel] ? qsTr("Selected: %1 (LED %2). If another key lights up on the keyboard, drag this one to its spot.").arg(page.label(page.sel)).arg(page.sel + 1)
                            : qsTr("%1 (LED %2) is now lit on the keyboard. Click the spot in the drawing where it sits.").arg(page.label(page.sel)).arg(page.sel + 1) }

                    SectionLabel { text: qsTr("LEDs without a spot (%1)").arg(page.unplaced.length) }
                    Flow {
                        width: parent.width; spacing: 8
                        Repeater {
                            model: page.unplaced
                            Chip { text: page.label(modelData); selected: page.sel === modelData
                                onClicked: { run.running = false; page.light(modelData) } }
                        }
                    }
                    NSwitch { text: qsTr("Also show LEDs without a name (mostly they do not exist)"); checked: page.showUnnamed
                        onToggled: page.showUnnamed = checked }
                }

                Row {
                    spacing: 10
                    NButton { visible: page.step < 2; text: qsTr("Next"); primary: true; onClicked: { page.stopLight(); page.sel = -1; page.step++ } }
                    NButton { visible: page.step === 2; text: qsTr("Done"); primary: true; onClicked: { page.stopLight(); win.page = win.kbBack } }
                }
            }
        }
    }
}
