import QtQuick
import QtQuick.Controls.Basic
import "."

// A setting of type "steps": DPI steps, each with its value, one of them in use.
Column {
    id: sp
    property var setting: ({})
    readonly property var steps: setting.value || []
    // whether steps can be left out when the DPI button of the mouse goes through them
    readonly property bool cycle: steps.some(function (r) { return !!r.switchable })
    signal change(var value)
    spacing: 6
    Flow {
        width: parent.width; spacing: 10
        Repeater {
            model: sp.steps.length
            Rectangle {
                id: step
                readonly property var r: sp.steps[index] || ({})
                width: 132; height: 84; radius: 10
                color: r.active ? Theme.cardHi : Theme.panel
                border.color: r.active ? Theme.accent : Theme.line; border.width: r.active ? 2 : 1
                MouseArea { anchors.fill: parent; enabled: step.r.enabled !== false && !step.r.active; cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                    onClicked: sp.change({ index: index, active: true }) }
                Text { x: 12; y: 10; text: qsTr("Step %1").arg(index + 1); color: step.r.active ? Theme.accent : Theme.muted; font.pixelSize: 12; font.weight: Font.DemiBold }
                Rectangle {
                    visible: sp.cycle
                    anchors.right: parent.right; anchors.rightMargin: 13; y: 13; width: 10; height: 10; radius: 5
                    color: step.r.enabled === false ? Theme.faint : Theme.good
                    scale: toggle.containsMouse ? 1.3 : 1
                    // the one in use cannot be left out
                    MouseArea { id: toggle; anchors.fill: parent; anchors.margins: -9; enabled: !!step.r.switchable && !step.r.active; hoverEnabled: enabled; cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                        onClicked: sp.change({ index: index, enabled: !step.r.enabled }) }
                }
                TextField {
                    id: field
                    function sync() { if (!activeFocus) text = String(step.r.dpi || "") }
                    Component.onCompleted: sync()
                    Connections { target: step; function onRChanged() { field.sync() } }
                    x: 10; y: 36; width: parent.width - 20; height: 36; opacity: step.r.enabled === false ? 0.5 : 1
                    color: Theme.text; font.pixelSize: 16; font.weight: Font.DemiBold; selectByMouse: true
                    validator: IntValidator { bottom: 0; top: 99999 }
                    background: Rectangle { radius: 8; color: Theme.card; border.color: field.activeFocus ? Theme.accent : Theme.line }
                    onEditingFinished: {
                        var n = Math.max(sp.setting.min || 50, Math.min(sp.setting.max || 99999, Number(text) || step.r.dpi))
                        text = String(n)
                        if (n !== step.r.dpi) sp.change({ index: index, dpi: n })
                    }
                }
            }
        }
    }
    Text { width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
        text: (sp.setting.max ? qsTr("%1 to %2 are possible.").arg(sp.setting.min).arg(sp.setting.max) + " " : "") + qsTr("Click a step to select it.") + (sp.cycle ? " " + qsTr("The DPI button skips steps with a grey dot.") : "") }
}
