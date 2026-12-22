import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

// Where on the screen each device takes its colour from, for the screen effect's
// "own layout": devices are dragged onto a picture of the screen.
Popup {
    id: pop
    property var win
    readonly property var st: win.st
    readonly property var lighting: (st.config || {}).lighting || ({})
    modal: true
    padding: 16
    width: parent ? parent.width - 32 : 1200
    height: parent ? parent.height - 32 : 760
    x: parent ? (parent.width - width) / 2 : 0
    y: parent ? (parent.height - height) / 2 : 0
    background: Rectangle { radius: 16; color: Theme.card; border.color: Theme.line }

    // effect each zone really runs (its own or the global one)
    function effSpec(z) { return z.cfg && z.cfg.follow === false && z.cfg.spec ? z.cfg.spec : (lighting.global || ({})) }
    // on the screen is every zone whose physical layout is known (a header's parts, a keyboard's
    // keys), but not one with an effect of its own, unless that one takes its colours from here
    function here(z) { var s = effSpec(z); return s.effect === "screen" && s.screen_area === "layout" }
    // the LEDs left over on a header have no place
    function segOn(z, s) { return z.kind === "matrix" || (!!(z.parts || [])[s] && z.parts[s].component !== "rest") }
    readonly property var zones: (st.zones || []).filter(function (z) {
        if (z.cfg && z.cfg.follow === false && !here(z)) return false
        return z.kind === "matrix" ? (z.keys || []).some(function (k) { return !!k }) : (z.parts || []).some(function (p, s) { return segOn(z, s) }) })
    readonly property var inverted: {
        var r = {}; zones.forEach(function (z) { r[z.id] = here(z) && !!effSpec(z).invert }); return r }
    readonly property int using: zones.filter(here).length

    onClosed: placing.act = null

    // keeps the capture running and its picture coming with the frames while this is open
    Timer { interval: 2000; repeat: true; triggeredOnStart: true; running: pop.opened
        onTriggered: backend.call("watch_screen", {}) }

    contentItem: ColumnLayout {
        spacing: 10

        RowLayout {
            Layout.fillWidth: true
            spacing: 12
            Column {
                Layout.fillWidth: true
                Text { text: qsTr("Screen layout"); color: Theme.text; font.pixelSize: 20; font.weight: Font.DemiBold }
                Text { text: qsTr("Where on the screen each fan and strip takes its colour from"); color: Theme.muted; font.pixelSize: 13 }
            }
            Rectangle {       // how it works, without taking room from the picture
                width: 26; height: 26; radius: 13; color: "transparent"; border.color: helpMa.containsMouse ? Theme.accent : Theme.line
                Text { anchors.centerIn: parent; text: "?"; color: helpMa.containsMouse ? Theme.accent : Theme.muted; font.pixelSize: 14 }
                MouseArea { id: helpMa; anchors.fill: parent; hoverEnabled: true }
                ToolTip {
                    visible: helpMa.containsMouse; y: parent.height + 8; width: 440
                    contentItem: Text { wrapMode: Text.WordWrap; color: Theme.text; font.pixelSize: 13; text: qsTr("Drag fans, strips and the keyboard to the spot whose colour they should take. The wheel resizes, Shift+wheel turns a fan. Drag strips by their ends, right-click flips the direction (square = LED 1). Stretch the keyboard freely by its corners, right-click brings back its real proportions.") }
                    background: Rectangle { radius: 8; color: Theme.card; border.color: Theme.line }
                }
            }
            // the capture starts anew with the effect, which a picked part holds
            NButton { text: qsTr("Choose screen again"); onClicked: { placing.act = null; backend.call("choose_screen", {}) } }
            NButton { text: qsTr("Reset"); enabled: pop.zones.length > 0
                onClicked: backend.call("set_screen_layout", { reset: pop.zones.map(function (z) { return z.id }) }) }
            NButton { text: qsTr("Done"); primary: true; onClicked: pop.close() }
        }

        Item {         // the editor, as large as fits while staying 16:9
            id: area
            Layout.fillWidth: true
            Layout.fillHeight: true
            MouseArea { anchors.fill: parent; onClicked: placing.act = null }     // beside the picture
            ScreenLayout {
                id: placing
                readonly property real fitW: Math.min(area.width, area.height * aspect)
                width: fitW; height: fitW / aspect
                anchors.horizontalCenter: parent.horizontalCenter
                zones: pop.zones
                segShown: pop.segOn
                layout: pop.st.screen_layout || ({})
                frame: pop.win.frame
                screen: pop.st.screen || ({})
                inverted: pop.inverted
                onCommit: function (l) { backend.call("set_screen_layout", { layout: l }) }
                // the same test light as in the layout editor: one part green, its first LED white, all else dark
                onLight: function (z, s) {
                    var at = z ? z.id.match(/^(.*)\/z(\d+)$/) : null
                    var parts = z ? segsOf(z) : [], part = Math.max(0, s)
                    var first = parts.slice(0, part).reduce(function (a, n) { return a + n }, 0)
                    backend.call("count_test", at ? { key: at[1], zone: parseInt(at[2]), parts: parts, only: part, white: [first] } : {})
                }
            }
            Text {
                visible: !pop.zones.length
                anchors.centerIn: parent; width: Math.min(parent.width, 520)
                horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap
                color: Theme.muted; font.pixelSize: 14
                text: qsTr("Set up the parts of a header with the pencil first.")
            }
        }

        Text {
            visible: pop.zones.length > 0 && pop.using === 0
            Layout.fillWidth: true; wrapMode: Text.WordWrap; color: Theme.warn; font.pixelSize: 12
            text: qsTr("Takes effect with the effect “Screen” and the screen area “Own layout”.")
        }
        Text {       // only while there is no picture
            readonly property var sc: pop.st.screen || ({})
            visible: !!sc.error || !sc.live
            Layout.fillWidth: true; font.pixelSize: 12; wrapMode: Text.WordWrap
            color: sc.error ? Theme.warn : Theme.faint
            text: sc.error ? qsTr("Screen capture: %1").arg(qsTr(sc.error))
                : qsTr("The first time, KDE asks which screen to share. After that it runs without asking.")
        }
    }
}
