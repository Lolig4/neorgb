import QtQuick
import "."

// A chosen sensor with its reading and, if it can go, a cross.
Rectangle {
    id: tag
    property string text
    property var temp: null
    property bool removable: false
    signal removed()
    height: 32; radius: 9
    width: name.width + val.width + (removable ? 30 : 12) + 20
    color: Theme.panel; border.color: Theme.line
    Text { id: name; x: 12; anchors.verticalCenter: parent.verticalCenter; width: Math.min(implicitWidth, 190); elide: Text.ElideRight
        text: tag.text; color: Theme.text; font.pixelSize: 13 }
    Text { id: val; anchors.left: name.right; anchors.leftMargin: 8; anchors.verticalCenter: parent.verticalCenter
        text: tag.temp === null ? "–" : Math.round(tag.temp) + "°"; color: Theme.heatColor(tag.temp); font.pixelSize: 13; font.weight: Font.DemiBold }
    Text { visible: tag.removable; anchors.right: parent.right; anchors.rightMargin: 10; anchors.verticalCenter: parent.verticalCenter
        text: "×"; color: cross.containsMouse ? Theme.bad : Theme.muted; font.pixelSize: 17 }
    MouseArea { id: cross; visible: tag.removable; anchors.right: parent.right; width: 28; height: parent.height
        hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: tag.removed() }
}
