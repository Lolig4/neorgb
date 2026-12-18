import QtQuick
import QtQuick.Controls.Basic
import "."

// A list of all sensors to tick any number of.
Popup {
    id: pop
    property var win
    property var chosen: []
    property var list: []
    property bool changed: false
    signal picked(var ids)
    width: 380; height: Math.min(560, parent ? parent.height - 40 : 560)
    padding: 14
    focus: true
    background: Rectangle { radius: 14; color: Theme.card; border.color: Theme.line }

    function openWith(ids) { chosen = ids.slice(); list = win.sensorChoices(chosen); changed = false; open() }
    function toggle(id) {
        var c = chosen.slice(), i = c.indexOf(id)
        if (i < 0) c.push(id)
        else c.splice(i, 1)
        chosen = c; changed = true
    }
    // the fans whose device can run a curve on this sensor alone itself, and those devices
    function ownFans(s) { var ids = s.in_device || []; return (win.st.fans || []).filter(function (f) { return ids.indexOf(f.id) >= 0 }) }
    function places(s) {
        var kinds = ownFans(s).map(function (f) { return f.source === "aio" ? qsTr("AIO") : f.source === "gpu" ? qsTr("Graphics card") : qsTr("Mainboard") })
        return kinds.filter(function (k, i) { return kinds.indexOf(k) === i })
    }
    function fanNames(s) { return ownFans(s).map(function (f) { return f.cfg.label || qsTr(f.name) }).join(", ") }
    // saved once, when the list closes
    onClosed: if (changed) picked(chosen)

    contentItem: Item {
        Column {
            id: head
            width: parent.width; spacing: 2
            Text { text: qsTr("Choose sensors"); color: Theme.text; font.pixelSize: 15; font.weight: Font.DemiBold }
            Text { text: qsTr("%1 selected").arg(pop.chosen.length); color: Theme.muted; font.pixelSize: 12 }
            Text { visible: pop.list.some(function (s) { return pop.places(s).length > 0 }); width: parent.width; topPadding: 4; wrapMode: Text.WordWrap
                text: qsTr("Curve in the chip: choose only one marked sensor"); color: Theme.accent2; font.pixelSize: 12 }
        }
        ListView {
            id: lv
            anchors { left: parent.left; right: parent.right; top: head.bottom; bottom: done.top; topMargin: 10; bottomMargin: 10 }
            clip: true
            model: pop.list
            WheelScroll { flick: lv }
            ScrollBar.vertical: ScrollBar {}
            delegate: Item {
                id: entry
                readonly property bool on: pop.chosen.indexOf(modelData.id) >= 0
                readonly property bool first: index === 0 || pop.list[index - 1].group !== modelData.group
                readonly property var t: pop.win.sensor(modelData.id)
                width: lv.width - 10; height: 34 + (first ? 28 : 0)
                SectionLabel { x: 8; y: 9; visible: entry.first; text: pop.win.sensorGroup(modelData.group) }
                Rectangle {
                    property string text: qsTr(modelData.label)
                    signal clicked()
                    onClicked: pop.toggle(modelData.id)
                    y: entry.first ? 28 : 0; width: parent.width; height: 34; radius: 8
                    color: ma.containsMouse ? Theme.cardHi : "transparent"
                    Rectangle {
                        id: box
                        x: 8; anchors.verticalCenter: parent.verticalCenter; width: 18; height: 18; radius: 5
                        color: entry.on ? Theme.accent : "transparent"; border.color: entry.on ? Theme.accent : Theme.muted
                        Text { anchors.centerIn: parent; visible: entry.on; text: "✓"; color: Theme.card; font.pixelSize: 13; font.weight: Font.Bold }
                    }
                    Text { anchors { left: box.right; leftMargin: 10; right: place.visible ? place.left : val.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
                        text: parent.text; color: Theme.text; font.pixelSize: 13; elide: Text.ElideRight }
                    Text { id: place; visible: text !== ""; anchors { right: val.left; rightMargin: 10; verticalCenter: parent.verticalCenter }
                        // an input with nothing connected reads 0 °C or its upper end
                        readonly property bool dead: entry.t !== null && (entry.t <= 0 || entry.t >= 125)
                        text: dead ? qsTr("no valid reading") : pop.places(modelData).join(", "); color: dead ? Theme.faint : Theme.accent2; font.pixelSize: 11 }
                    Text { id: val; width: Math.max(implicitWidth, 52); horizontalAlignment: Text.AlignRight
                        anchors { right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter }
                        text: entry.t === null ? "–" : Theme.fmt(entry.t) + " °C"; color: Theme.muted; font.pixelSize: 13 }
                    ToolTip.visible: ma.containsMouse && !place.dead && place.visible; ToolTip.delay: 400
                    ToolTip.text: qsTr("Can run the curve itself for: %1").arg(pop.fanNames(modelData))
                    MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: parent.clicked() }
                }
            }
        }
        NButton { id: done; anchors { right: parent.right; bottom: parent.bottom } text: qsTr("Done"); primary: true; onClicked: pop.close() }
    }
}
