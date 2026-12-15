import QtQuick
import "."

// A graphics card's chip seen from above: many small cells, memory on both sides.
// The driver reports one temperature for all cells, so they share a colour.
ChipFrame {
    id: chip
    property var core: null          // °C, null if unknown
    property var hotspot: null
    property var memory: null
    readonly property var total: core !== null ? core : hotspot
    readonly property int side: memory !== null ? 46 : 0      // width of the memory column

    component Cells: Grid {
        id: grid
        readonly property int lines: Math.max(1, Math.round(height / (width / columns)))
        columns: 12; spacing: 3
        Repeater {
            model: grid.columns * grid.lines
            Rectangle {
                width: (grid.width - grid.spacing * (grid.columns - 1)) / grid.columns
                height: (grid.height - grid.spacing * (grid.lines - 1)) / grid.lines
                radius: 2
                color: Theme.heatColor(chip.total)
                Behavior on color { ColorAnimation { duration: 400 } }
            }
        }
    }
    component Memory: Column {
        id: mem
        visible: chip.memory !== null
        spacing: 8
        Repeater {
            model: 3
            Rectangle {
                width: mem.width; height: (mem.height - mem.spacing * 2) / 3
                radius: 5
                color: Theme.heatColor(chip.memory)
                Behavior on color { ColorAnimation { duration: 400 } }
                Column {
                    anchors.centerIn: parent
                    Text { anchors.horizontalCenter: parent.horizontalCenter; text: "VRAM"; color: Theme.bg; opacity: 0.75; font.pixelSize: 10; font.weight: Font.DemiBold }
                    Text { anchors.horizontalCenter: parent.horizontalCenter; text: Math.round(chip.memory || 0) + "°"; color: Theme.bg; font.pixelSize: 15; font.weight: Font.Bold }
                }
            }
        }
    }

    Item {
        id: area
        anchors.fill: parent; anchors.margins: 28
        Memory { width: chip.side; height: parent.height }
        Memory { width: chip.side; height: parent.height; anchors.right: parent.right }
        Rectangle {
            id: die
            readonly property real inset: chip.side ? chip.side + 8 : 0
            x: inset; width: parent.width - inset * 2; height: parent.height
            radius: 8
            color: Theme.bg
            border.width: 2; border.color: Theme.heatColor(chip.total)
            readonly property real cellsH: (height - 20 - middle.height - 16) / 2
            Cells { x: 10; y: 10; width: parent.width - 20; height: die.cellsH }
            Column {
                id: middle
                x: 10; y: 10 + die.cellsH + 8; width: parent.width - 20; spacing: 6
                Row {
                    anchors.horizontalCenter: parent.horizontalCenter; spacing: 10
                    Text { text: "GPU"; color: Theme.text; font.pixelSize: 26; font.weight: Font.Bold }
                    Text { visible: chip.total !== null; text: Math.round(chip.total || 0) + " °C"; color: Theme.heatColor(chip.total); font.pixelSize: 26; font.weight: Font.DemiBold }
                }
                Rectangle {
                    visible: chip.hotspot !== null && chip.core !== null
                    width: parent.width; height: 30; radius: 5
                    color: Theme.heatColor(chip.hotspot)
                    Behavior on color { ColorAnimation { duration: 400 } }
                    Text { anchors.centerIn: parent; text: qsTr("Hotspot") + "  " + Math.round(chip.hotspot || 0) + "°"; color: Theme.bg; font.pixelSize: 14; font.weight: Font.Bold }
                }
            }
            Cells { x: 10; y: die.height - 10 - die.cellsH; width: parent.width - 20; height: die.cellsH }
        }
    }
}
