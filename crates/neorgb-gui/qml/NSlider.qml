import QtQuick
import QtQuick.Controls.Basic
import "."

// `set` is the value from the settings. It waits while the slider is in use and a moment
// after, when an answer to an earlier change may still be on its way.
Slider {
    id: sl
    property real set: 0
    function sync() { if (!pressed && !hold.running) value = set }
    onSetChanged: sync()
    onPressedChanged: if (!pressed) hold.restart()
    onMoved: hold.restart()
    Component.onCompleted: sync()
    Timer { id: hold; interval: 800; onTriggered: sl.sync() }
    property color tint: Theme.accent
    property string suffix: ""
    property bool showValue: true
    property int decimals: 0
    implicitHeight: 28
    // the number has its own room, so that a click lands where the pointer is
    rightPadding: showValue ? 58 : 6
    background: Item {
        x: sl.leftPadding; y: sl.topPadding + sl.availableHeight / 2 - 3
        width: sl.availableWidth; height: 6
        Rectangle { anchors.fill: parent; radius: 3; color: Theme.line }
        Rectangle { width: sl.handle.x + sl.handle.width / 2 - sl.leftPadding; height: parent.height; radius: 3; color: sl.tint }
    }
    handle: Rectangle {
        x: sl.leftPadding + sl.visualPosition * (sl.availableWidth - width)
        y: sl.topPadding + sl.availableHeight / 2 - height / 2
        width: 18; height: 18; radius: 9
        color: sl.pressed ? "#ffffff" : Theme.text
        border.color: sl.tint; border.width: 3
    }
    Text {
        visible: sl.showValue
        anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
        width: 46; horizontalAlignment: Text.AlignRight
        text: sl.value.toFixed(sl.decimals) + sl.suffix
        color: Theme.text; font.pixelSize: 13
    }
}
