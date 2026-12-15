import QtQuick
import QtQuick.Controls.Basic
import "."

ComboBox {
    id: cb
    property var section: null       // function(index) -> heading; shown where it differs from the entry above
    property var detail: null        // function(index) -> text on the right of an entry, may change while open
    implicitHeight: 34
    implicitWidth: 200
    font.pixelSize: 13
    contentItem: Text {
        leftPadding: 12; rightPadding: 28
        text: cb.displayText; color: Theme.text; font: cb.font
        verticalAlignment: Text.AlignVCenter; elide: Text.ElideRight
    }
    indicator: Canvas {
        x: cb.width - width - 12; y: cb.height / 2 - height / 2
        width: 10; height: 6
        onPaint: { var c = getContext("2d"); c.reset(); c.strokeStyle = "#8b93a7"; c.lineWidth = 1.6
            c.beginPath(); c.moveTo(1, 1); c.lineTo(5, 5); c.lineTo(9, 1); c.stroke() }
    }
    background: Rectangle { radius: 9; color: cb.hovered ? Theme.cardHi : Theme.panel; border.color: cb.activeFocus ? Theme.accent : Theme.line }
    delegate: ItemDelegate {
        id: entry
        readonly property string heading: cb.section && (index === 0 || cb.section(index) !== cb.section(index - 1)) ? cb.section(index) : ""
        readonly property int headH: heading.length ? 28 : 0
        width: cb.width - 8; implicitHeight: 34 + headH
        topPadding: headH; bottomPadding: 0
        highlighted: cb.highlightedIndex === index
        containmentMask: rowArea       // the heading itself is not clickable
        SectionLabel { x: 12; y: 10; visible: entry.heading.length > 0; text: entry.heading }
        contentItem: Item {
            Text {
                anchors { left: parent.left; right: det.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
                text: cb.textAt(index); color: Theme.text; font: cb.font; elide: Text.ElideRight
            }
            Text {
                id: det
                anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                text: cb.detail ? cb.detail(index) : ""; color: Theme.muted; font: cb.font
            }
        }
        background: Item {
            Rectangle { id: rowArea; y: entry.headH; width: parent.width; height: 34; radius: 7; color: entry.highlighted ? Theme.cardHi : Theme.card }
        }
    }
    popup: Popup {
        y: cb.height + 4; width: cb.width
        implicitHeight: Math.min(contentItem.implicitHeight + 8, 360)
        padding: 4
        contentItem: ListView {
            id: lv
            clip: true; implicitHeight: contentHeight; model: cb.popup.visible ? cb.delegateModel : null; currentIndex: cb.highlightedIndex
            WheelScroll { flick: lv; step: 136 }
            ScrollBar.vertical: ScrollBar {}
        }
        background: Rectangle { radius: 10; color: Theme.card; border.color: Theme.line }
    }
}
