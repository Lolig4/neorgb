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
    padding: 22
    width: parent ? parent.width - 60 : 1200
    height: parent ? parent.height - 60 : 760
    x: parent ? (parent.width - width) / 2 : 0
    y: parent ? (parent.height - height) / 2 : 0
    background: Rectangle { radius: 16; color: Theme.card; border.color: Theme.line }

    // effect each zone really runs (its own or the global one)
    function effSpec(z) { return z.cfg && z.cfg.follow === false && z.cfg.spec ? z.cfg.spec : (lighting.global || ({})) }
    // on the screen only what the user put there; it can be put there once its physical
    // layout is known (a header's parts, a keyboard's keys). The places count once a zone
    // runs the screen effect with its own layout
    readonly property var placed: lighting.screen_zones || []
    function laidOut(z) { return (z.parts || []).length > 0 || (z.kind === "matrix" && (z.keys || []).some(function (k) { return !!k })) }
    readonly property var zones: (st.zones || []).filter(function (z) { return placed.indexOf(z.id) >= 0 })
    readonly property var addable: (st.zones || []).filter(function (z) { return placed.indexOf(z.id) < 0 && laidOut(z) })
    readonly property int using: zones.filter(function (z) {
        var s = effSpec(z); return s.effect === "screen" && s.screen_area === "layout" }).length
    readonly property var reversed: {
        var r = {}; zones.forEach(function (z) { r[z.id] = !!effSpec(z).reverse }); return r }

    // keeps the capture running and its picture coming with the frames while this is open
    Timer { interval: 2000; repeat: true; triggeredOnStart: true; running: pop.opened
        onTriggered: backend.call("watch_screen", {}) }

    contentItem: ColumnLayout {
        spacing: 14

        RowLayout {
            Layout.fillWidth: true
            spacing: 12
            Column {
                Layout.fillWidth: true
                Text { text: qsTr("Screen layout"); color: Theme.text; font.pixelSize: 20; font.weight: Font.DemiBold }
                Text { text: qsTr("Where on the screen each fan and strip takes its colour from"); color: Theme.muted; font.pixelSize: 13 }
            }
            NButton { visible: (pop.st.zones || []).some(function (z) { return z.kind === "matrix" }); text: qsTr("Set up keyboard …")
                onClicked: { pop.close(); pop.win.openKeyboard("", 2) } }
            NButton { text: qsTr("Reset"); enabled: pop.zones.length > 0
                onClicked: backend.call("set_screen_layout", { reset: pop.zones.map(function (z) { return z.id }) }) }
            NButton { text: qsTr("Done"); primary: true; onClicked: pop.close() }
        }

        Text {
            Layout.fillWidth: true; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
            text: qsTr("Drag fans, strips and the keyboard to the spot whose colour they should take. The wheel resizes, Shift+wheel turns a fan (white ring = LED 1). Drag strips by their ends, right-click flips the direction (square = LED 1). Stretch the keyboard freely by its corners, right-click brings back its real proportions.")
        }

        // what is on the screen (a click takes it off) and what can come on
        Flow {
            Layout.fillWidth: true
            spacing: 8
            Repeater {
                model: pop.zones
                Chip { text: qsTr(modelData.name) + "  ×"; selected: true
                    onClicked: backend.call("set_screen_layout", { remove: [modelData.id] }) }
            }
            Repeater {
                model: pop.addable
                Chip { text: "+ " + qsTr(modelData.name)
                    onClicked: backend.call("set_screen_layout", { add: [modelData.id] }) }
            }
            Text {
                visible: !pop.addable.length && !pop.zones.length
                color: Theme.muted; font.pixelSize: 13
                text: qsTr("Set up the parts of a header with the pencil first.")
            }
        }

        Item {         // the editor, as large as fits while staying 16:9
            id: area
            Layout.fillWidth: true
            Layout.fillHeight: true
            ScreenLayout {
                readonly property real fitW: Math.min(area.width, area.height * aspect)
                width: fitW; height: fitW / aspect
                anchors.horizontalCenter: parent.horizontalCenter
                zones: pop.zones
                layout: pop.st.screen_layout || ({})
                frame: pop.win.frame
                screen: pop.st.screen || ({})
                reversed: pop.reversed
                onCommit: function (l) { backend.call("set_screen_layout", { layout: l }) }
            }
            Text {
                visible: !pop.zones.length
                anchors.centerIn: parent; width: Math.min(parent.width, 520)
                horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap
                color: Theme.muted; font.pixelSize: 14
                text: qsTr("Nothing on the screen yet.")
            }
        }

        Text {
            visible: pop.zones.length > 0 && pop.using === 0
            Layout.fillWidth: true; wrapMode: Text.WordWrap; color: Theme.warn; font.pixelSize: 12
            text: qsTr("Takes effect with the effect “Screen” and the screen area “Own layout”.")
        }
        RowLayout {
            Layout.fillWidth: true; spacing: 12
            Text {
                Layout.fillWidth: true; font.pixelSize: 12; wrapMode: Text.WordWrap
                readonly property var sc: pop.st.screen || ({})
                color: sc.error ? Theme.warn : Theme.faint
                text: sc.error ? qsTr("Screen capture: %1").arg(qsTr(sc.error))
                    : (sc.live ? qsTr("Capturing the screen.") : qsTr("The first time, KDE asks which screen to share. After that it runs without asking."))
            }
            NButton { text: qsTr("Choose screen again"); onClicked: backend.call("choose_screen", {}) }
        }
    }
}
