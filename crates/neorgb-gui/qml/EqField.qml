import QtQuick
import "."

// A number with − and + buttons in one frame.  `edited` comes with a value already limited to from..to.
Rectangle {
    id: f
    property real value: 0
    property real from: 0
    property real to: 100
    property real step: 1
    property int decimals: 0
    property var stepOf: null      // function(value, direction) -> new value, for steps that depend on the value
    signal edited(real v)
    implicitWidth: 132; implicitHeight: 34
    radius: 9; color: Theme.panel; border.color: input.activeFocus ? Theme.accent : Theme.line
    opacity: enabled ? 1 : 0.4

    function show(v) { return Number(v).toFixed(decimals) }
    // rounded to what is shown, so a step is never rounded away
    function commit(v) {
        v = Math.min(Math.max(v, from), to)
        var r = Math.pow(10, decimals); v = Math.round(v * r) / r + 0      // + 0: no -0
        if (v !== value) edited(v)
    }
    function nudge(dir) { commit(stepOf ? stepOf(value, dir) : value + dir * step) }

    TextInput {
        id: input
        anchors { left: parent.left; right: parent.right; leftMargin: 12; rightMargin: 62; verticalCenter: parent.verticalCenter }
        color: Theme.text; font.pixelSize: 13; selectByMouse: true; clip: true
        text: f.show(f.value)
        onActiveFocusChanged: if (activeFocus) selectAll()
        onEditingFinished: {
            var v = parseFloat(text.replace(",", "."))
            if (!isNaN(v)) f.commit(v)
            text = Qt.binding(function () { return f.show(f.value) })
        }
    }
    Repeater {
        model: 2
        Item {
            id: btn
            readonly property int dir: index ? 1 : -1
            x: f.width - (index ? 30 : 60); width: 30; height: f.height
            Rectangle { anchors.centerIn: parent; width: 22; height: 22; radius: 6; color: ma.containsMouse ? Theme.cardHi : "transparent" }
            Rectangle { anchors.centerIn: parent; width: 10; height: 1.5; color: Theme.muted }
            Rectangle { visible: btn.dir > 0; anchors.centerIn: parent; width: 1.5; height: 10; color: Theme.muted }
            MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                onClicked: { input.focus = false; f.nudge(btn.dir) } }
        }
    }
}
