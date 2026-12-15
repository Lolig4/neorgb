import QtQuick
import "."

// A processor seen from above: one tile per core sensor, green (cool) to red (hot).
Rectangle {
    id: chip
    property var cores: []           // [{ id, core, name }], performance cores first
    property var value               // function(id) -> °C or null
    property var total: null         // °C of the whole package
    readonly property var upper: part("P", 0)
    readonly property var lower: part("E", 1)

    // Hybrid CPUs: P cores above the label, E cores below.  Others: one half each.
    function part(kind, half) {
        if (cores.some(function (c) { return c.core === "E" }))
            return cores.filter(function (c) { return (c.core === "E") === (kind === "E") })
        var mid = Math.ceil(cores.length / 2)
        return half ? cores.slice(mid) : cores.slice(0, mid)
    }
    function columns(n) {
        for (var c = Math.max(1, Math.ceil(Math.sqrt(n))); c <= 8; c++) if (n % c === 0) return c
        return Math.ceil(Math.sqrt(n * 1.5))
    }

    implicitWidth: 400; implicitHeight: 400
    radius: 12
    color: Theme.panel
    border.color: Theme.line

    component Pins: Repeater {
        property bool vertical: false
        property real at: 0
        model: 22
        Rectangle {
            readonly property real along: 34 + index * (chip.width - 68 - 6) / 21
            x: vertical ? at : along; y: vertical ? along : at
            width: vertical ? 12 : 6; height: vertical ? 6 : 12
            radius: 2; color: Theme.faint
        }
    }
    Pins { at: 9 }
    Pins { at: chip.height - 21 }
    Pins { vertical: true; at: 9 }
    Pins { vertical: true; at: chip.width - 21 }

    component Tiles: Grid {
        id: grid
        property var list: []
        readonly property int rowsUsed: Math.ceil(list.length / Math.max(1, columns))
        columns: chip.columns(list.length)
        spacing: 5
        Repeater {
            model: grid.list
            Rectangle {
                readonly property var t: chip.value ? chip.value(modelData.id) : null
                width: (grid.width - grid.spacing * (grid.columns - 1)) / grid.columns
                height: (grid.height - grid.spacing * (grid.rowsUsed - 1)) / Math.max(1, grid.rowsUsed)
                radius: 5
                color: Theme.heatColor(t)
                Behavior on color { ColorAnimation { duration: 400 } }
                Column {
                    anchors.centerIn: parent
                    Text { anchors.horizontalCenter: parent.horizontalCenter; text: modelData.name; color: Theme.bg; opacity: 0.75; font.pixelSize: 10; font.weight: Font.DemiBold }
                    Text { anchors.horizontalCenter: parent.horizontalCenter; text: t === null ? "–" : Math.round(t) + "°"; color: Theme.bg; font.pixelSize: 17; font.weight: Font.Bold }
                }
            }
        }
    }

    Rectangle {
        id: die
        anchors.fill: parent; anchors.margins: 28
        radius: 8
        color: Theme.bg
        border.width: 2; border.color: Theme.heatColor(chip.total)
        readonly property real room: height - 20 - plate.height - 16
        readonly property real share: chip.lower.length ? (chip.upper.length ? 0.54 : 0) : 1
        Tiles { list: chip.upper; x: 10; y: 10; width: parent.width - 20; height: die.room * die.share }
        Item {
            id: plate
            x: 10; y: 10 + die.room * die.share + 8; width: parent.width - 20; height: 44
            Row {
                anchors.centerIn: parent; spacing: 12
                Text { text: "CPU"; color: Theme.text; font.pixelSize: 28; font.weight: Font.Bold }
                Text { visible: chip.total !== null; text: Math.round(chip.total || 0) + " °C"; color: Theme.heatColor(chip.total); font.pixelSize: 28; font.weight: Font.DemiBold }
            }
        }
        Tiles { list: chip.lower; x: 10; y: plate.y + plate.height + 8; width: parent.width - 20; height: die.room * (1 - die.share) }
    }
}
