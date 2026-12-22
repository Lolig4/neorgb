import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

// The shape of one part: ring, line, grid, double ring, or LED by LED on a grid in the
// order the LEDs sit on the wire.  load() fills it, edited() says what it became; the LED
// positions follow neorgbd/src/components.rs.
ColumnLayout {
    id: ed
    spacing: 12
    signal edited(var shape)
    signal ledClicked(int i)            // except while setting LEDs freely
    property string hex: ""             // live colours of the part, 6 hex digits each
    property int first: 0               // number of its first LED on the wire, from 0
    property int limit: 600             // most LEDs it may have: what is left on the header
    readonly property bool fits: count > 0 && count <= limit

    property string type: "ring"
    property var points: []         // free: [[x, y], ...] in grid cells, wire order
    property real turn: 0           // degrees clockwise
    property bool mirror: false     // left and right swapped: a ring runs the other way round
    // a ring or arc turns by half an LED (an LED or the gap between two can sit on top; on an
    // arc the angle runs from its first LED to its last),
    // everything else by a quarter
    readonly property real step: type === "ring" ? 360 / leds.value / 2 : type === "arc" ? span.value / Math.max(1, leds.value - 1) / 2 : type === "double" ? 360 / outer.value / 2 : 90
    // a new LED count (or angle) changes the steps: the turn goes to the nearest one there is
    onStepChanged: if (!loading && turn) turnBy(0)
    // n steps on from the nearest step (a turn saved off the steps lands on them again)
    function turnBy(n) { turn = ((Math.round((Math.round(turn / step) + n) * step * 100) / 100) % 360 + 360) % 360 }
    property bool loading: false
    function load(s) {
        loading = true
        type = s.type
        leds.value = s.leds || 8; gw.value = s.w || 8; gh.value = s.h || 4; snake.checked = !!s.snake
        outer.value = s.outer || 12; inner.value = s.inner || 8; span.value = s.span || 180
        points = s.type === "free" ? s.points.slice() : []
        turn = s.turn || 0; mirror = !!s.mirror; mirrorSw.checked = mirror
        loading = false
        had = leds_() || had
        sent = JSON.stringify(shape())
    }
    // what the part has: a part that is only looked at is not sent again
    property string sent: ""
    function send() {
        var s = shape(), j = JSON.stringify(s)
        if (!fitsNow() || j === sent) return
        sent = j; edited(s)
    }
    function shape() {
        var s = unturned()
        if (turn && type !== "line") s.turn = turn     // a strip lies the way it is laid on the screen
        if (mirror) s.mirror = true
        return s
    }
    function unturned() {
        if (type === "ring" || type === "line") return { type: type, leds: leds.value }
        if (type === "arc") return { type: "arc", leds: leds.value, span: span.value }
        if (type === "grid") return { type: "grid", w: gw.value, h: gh.value, snake: snake.checked }
        if (type === "double") return { type: "double", outer: outer.value, inner: inner.value }
        return { type: "free", w: gw.value, h: gh.value, points: points }
    }
    // everything the drawing depends on
    readonly property var look: [type, leds.value, span.value, gw.value, gh.value, snake.checked, outer.value, inner.value, points, turn, mirror]
    // counted from the controls each time: a binding on `look` could still hold the last count
    // while `look` reports the change
    function leds_() {
        var s = unturned()
        return s.type === "grid" ? s.w * s.h : s.type === "double" ? s.outer + s.inner : s.type === "free" ? s.points.length : s.leds
    }
    // another kind keeps about as many LEDs as before, never more than may be: a grid of 8 x 4
    // behind other parts would overrun the header at once
    property int had: 8             // the last count above none: "Set freely" starts with none
    function switchTo(t) {
        if (t === type) return
        had = leds_() || had
        var n = Math.max(1, Math.min(had, limit))
        loading = true
        type = t
        if (t === "ring" || t === "line" || t === "arc") leds.value = n
        if (t === "grid") { gh.value = Math.max(1, Math.floor(Math.sqrt(n))); gw.value = Math.max(1, Math.floor(n / gh.value)) }
        if (t === "double") { inner.value = Math.max(1, Math.floor(n / 2)); outer.value = Math.max(1, n - inner.value) }
        if (t === "free") points = []
        turn = 0                        // a ring's half-LED steps mean nothing to a grid
        loading = false
        if (fitsNow()) settle.restart()
    }
    // set freely it may be none for now: whoever holds it shows that too
    function fitsNow() { var n = leds_(); return (n > 0 || type === "free") && n <= limit }
    readonly property int count: { var _ = look; return leds_() }
    onLookChanged: {
        if (loading) return
        if (fitsNow()) settle.restart(); else settle.stop()     // too many are only shown, not sent
    }
    // each change is saved: send it once typing stops
    Timer { id: settle; interval: 300; onTriggered: ed.send() }
    function flush() { if (settle.running) { settle.stop(); send() } }

    // what the user just changed may not go past the limit: taken back to the most that fits.
    // Only then: a limit bound to `to` would also cut the value whenever the service's state
    // shows a smaller header for a moment
    function capped(spin) {
        var over = leds_() - limit
        if (over <= 0 || limit < 1) return
        if (type === "grid") spin.value = Math.max(1, Math.floor(limit / (spin === gw ? gh.value : gw.value)))
        else spin.value = Math.max(spin.from, spin.value - over)
    }
    component Num: SpinBox {
        id: num
        onValueModified: ed.capped(num)
        from: 1; to: 600; editable: true; height: 34; width: 120
        palette.text: Theme.text; palette.base: Theme.panel; palette.button: Theme.card; palette.buttonText: Theme.text
        // a typed number counts at once, not only after Enter: for the drawing and for + and -;
        // one below the lowest is still being typed (the 1 of 10) and waits
        contentItem: TextInput {
            z: 2
            text: num.displayText
            font: num.font; color: Theme.text
            selectionColor: Theme.accent; selectedTextColor: Theme.bg; selectByMouse: true
            horizontalAlignment: Qt.AlignHCenter; verticalAlignment: Qt.AlignVCenter
            readOnly: !num.editable; validator: num.validator; inputMethodHints: Qt.ImhDigitsOnly
            onTextEdited: {
                var n = parseInt(text)
                if (isNaN(n) || n < num.from) return
                num.value = Math.min(num.to, n)
                ed.capped(num)
            }
        }
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: 8
        Repeater {
            model: [["ring", qsTr("Ring")], ["line", qsTr("Line")], ["grid", qsTr("Grid")], ["double", qsTr("Double ring")], ["arc", qsTr("Arc")], ["free", qsTr("Set freely")]]
            Chip { text: modelData[1]; selected: ed.type === modelData[0]; onClicked: ed.switchTo(modelData[0]) }
        }
        Item { Layout.fillWidth: true }
        Text { text: qsTr("%1 of at most %2 LEDs").arg(ed.count).arg(ed.limit); color: ed.fits ? Theme.accent : Theme.bad; font.pixelSize: 14 }
    }
    Row {
        spacing: 12
        Text { visible: ed.type === "ring" || ed.type === "line" || ed.type === "arc"; text: qsTr("LEDs"); color: Theme.muted; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter }
        Num { id: leds; visible: ed.type === "ring" || ed.type === "line" || ed.type === "arc" }
        Text { visible: ed.type === "arc"; text: qsTr("Angle"); color: Theme.muted; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter }
        Num { id: span; visible: ed.type === "arc"; from: 10; to: 360 }
        Text { visible: ed.type === "grid" || ed.type === "free"; text: qsTr("Width"); color: Theme.muted; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter }
        Num { id: gw; visible: ed.type === "grid" || ed.type === "free"; to: 60
            onValueChanged: if (!ed.loading) ed.points = ed.points.filter(function (p) { return p[0] < value }) }
        Text { visible: ed.type === "grid" || ed.type === "free"; text: qsTr("Height"); color: Theme.muted; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter }
        Num { id: gh; visible: ed.type === "grid" || ed.type === "free"; to: 60
            onValueChanged: if (!ed.loading) ed.points = ed.points.filter(function (p) { return p[1] < value }) }
        NSwitch { id: snake; visible: ed.type === "grid"; text: qsTr("Every second row runs back") }
        Text { visible: ed.type === "double"; text: qsTr("Outer"); color: Theme.muted; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter }
        Num { id: outer; visible: ed.type === "double" }
        Text { visible: ed.type === "double"; text: qsTr("Inner"); color: Theme.muted; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter }
        Num { id: inner; visible: ed.type === "double" }
        NButton { visible: ed.type === "free"; text: qsTr("Remove the last"); enabled: ed.points.length > 0
            onClicked: ed.points = ed.points.slice(0, ed.points.length - 1) }
        NButton { visible: ed.type === "free"; text: qsTr("Clear"); danger: true; enabled: ed.points.length > 0; onClicked: ed.points = [] }
        Item { width: 16; height: 1 }
        NButton { visible: ed.type !== "line"; text: "⟲"; onClicked: ed.turnBy(-1) }
        NButton { visible: ed.type !== "line"; text: "⟳"; onClicked: ed.turnBy(1) }
        Text { visible: ed.type !== "line"; text: qsTr("Turned %1°").arg(Math.round(ed.turn * 10) / 10); color: Theme.muted; font.pixelSize: 13; width: 90; anchors.verticalCenter: parent.verticalCenter }
        NSwitch { id: mirrorSw; text: qsTr("Mirror"); onToggled: ed.mirror = checked }
    }
    Text {
        visible: ed.type === "free"
        color: Theme.faint; font.pixelSize: 12
        text: qsTr("Click sets an LED (in cable order), right click removes, drag moves.")
    }

    // drawn like the tiles; a click on an LED is for finding it
    Item {
        Layout.fillWidth: true
        Layout.preferredHeight: 280
        PartShape {
            id: view
            anchors.fill: parent
            // set LED by LED on the grid as it is, unturned; elsewhere the way it hangs
            shape: { var _ = ed.look; return ed.type === "free" ? ed.unturned() : ed.shape() }
            hex: ed.hex
            first: ed.first
            maxDot: 12
            cells: true
            interactive: ed.type !== "free"
            onLedClicked: function (i) { ed.ledClicked(i) }
        }
        // setting freely: a click on an empty cell adds an LED, on an LED finds it (white and
        // green), a right click takes it away, dragging moves it to another cell
        MouseArea {
            anchors.fill: parent
            enabled: ed.type === "free"
            acceptedButtons: Qt.LeftButton | Qt.RightButton
            hoverEnabled: true
            preventStealing: drag >= 0      // dragging up or down moves the LED, not the page
            property int drag: -1
            property bool moved: false
            cursorShape: drag >= 0 ? Qt.ClosedHandCursor : !enabled ? Qt.ArrowCursor
                : view.ledAt(mouseX, mouseY) >= 0 ? Qt.PointingHandCursor : Qt.CrossCursor
            function taken(c) { return ed.points.some(function (p) { return p[0] === c[0] && p[1] === c[1] }) }
            onPressed: function (m) {
                drag = m.button === Qt.LeftButton ? view.ledAt(m.x, m.y) : -1
                moved = false
            }
            onPositionChanged: function (m) {
                if (drag < 0) return
                var c = view.cellAt(m.x, m.y)
                if (!c || taken(c)) return
                var p = ed.points.slice(); p[drag] = c; ed.points = p; moved = true
            }
            onReleased: function (m) { var i = drag; drag = -1; if (m.button === Qt.LeftButton && i >= 0 && !moved) ed.ledClicked(i) }
            onClicked: function (m) {
                var i = view.ledAt(m.x, m.y)
                if (m.button === Qt.RightButton) {
                    if (i >= 0) { var p = ed.points.slice(); p.splice(i, 1); ed.points = p }
                    return
                }
                if (i >= 0) return          // found or moved on release
                var c = view.cellAt(m.x, m.y)
                if (c && !taken(c) && ed.points.length < ed.limit) ed.points = ed.points.concat([c])
            }
        }
    }
}
