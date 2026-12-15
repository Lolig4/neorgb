import QtQuick
import "."

// The package of a chip seen from above, with its pins; the die goes inside.
Rectangle {
    id: frame
    implicitWidth: 400; implicitHeight: 400
    radius: 12
    color: Theme.panel
    border.color: Theme.line

    component Pins: Repeater {
        property bool vertical: false
        property real at: 0
        model: 22
        Rectangle {
            readonly property real along: 34 + index * (frame.width - 68 - 6) / 21
            x: vertical ? at : along; y: vertical ? along : at
            width: vertical ? 12 : 6; height: vertical ? 6 : 12
            radius: 2; color: Theme.faint
        }
    }
    Pins { at: 9 }
    Pins { at: frame.height - 21 }
    Pins { vertical: true; at: 9 }
    Pins { vertical: true; at: frame.width - 21 }
}
