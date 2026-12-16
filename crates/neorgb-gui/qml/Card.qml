import QtQuick
import "."

Rectangle {
    id: card
    property string title: ""
    property string subtitle: ""
    property int pad: 18
    default property alias content: body.data
    property alias header: headerRow.data
    color: Theme.card
    radius: Theme.radius
    border.color: Theme.line
    border.width: 1
    implicitHeight: body.childrenRect.height + body.y + pad
    readonly property real lineHeight: sub.lineCount > 0 ? sub.height / sub.lineCount : 0

    Item {
        id: head
        x: card.pad; y: card.pad
        width: card.width - card.pad * 2
        height: card.title.length ? 26 : 0
        visible: card.title.length > 0
        // centred on the title row as long as the subtitle has one line; more lines go downwards
        Column {
            y: Math.floor((parent.height - titleText.height - (sub.visible ? card.lineHeight : 0)) / 2)   // whole pixels, as centred anchors do
            width: parent.width - (headerRow.width > 0 ? headerRow.width + 12 : 0)
            Text { id: titleText; text: card.title; color: Theme.text; font.pixelSize: 15; font.weight: Font.DemiBold }
            Text { id: sub; text: card.subtitle; color: Theme.muted; font.pixelSize: 12; visible: text.length > 0
                width: parent.width; wrapMode: Text.WordWrap }
        }
        Row { id: headerRow; anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; spacing: 8 }
    }
    Item {
        id: body
        x: card.pad
        y: card.title.length ? head.y + head.height + (card.subtitle.length ? 22 + sub.height - card.lineHeight : 12) : card.pad
        width: card.width - card.pad * 2
        height: childrenRect.height
    }
}
