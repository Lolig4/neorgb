import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

Flickable {
    id: page
    property var win
    readonly property var st: win.st
    contentHeight: col.implicitHeight + 56
    clip: true
    WheelScroll { flick: page }
    ScrollBar.vertical: ScrollBar {}

    function tileWidth(z) { return z.kind === "ring" && (z.parts || []).length < 2 ? 120 : 260 }
    // [{name, prefix, zones}] in the order of the zones; prefix is how the zone names begin
    function zoneGroups() {
        var out = [], at = {}, devs = st.devices || [], zones = st.zones || []
        for (var i = 0; i < zones.length; i++) {
            var z = zones[i]
            if (!(z.device in at)) {
                var d = devs.find(function (x) { return x.key === z.device }) || {}
                at[z.device] = out.length
                out.push({ name: d.label || d.name || z.name, prefix: (d.name || "") + " · ", zones: [] })
            }
            out[at[z.device]].zones.push(z)
        }
        return out
    }
    function pump() { var f = st.fans || []; for (var i = 0; i < f.length; i++) if (f[i].pump) return win.live(f[i].id); return null }

    ColumnLayout {
        id: col
        x: 28; y: 28
        width: page.width - 56
        spacing: Theme.gap

        Column {
            Text { text: qsTr("Overview"); color: Theme.text; font.pixelSize: 26; font.weight: Font.Bold }
            Text { text: qsTr("%1 devices · %2 fans/pumps · %3 lighting zones").arg((st.devices || []).length).arg((st.fans || []).length).arg((st.zones || []).length); color: Theme.muted; font.pixelSize: 13 }
        }

        GridLayout {
            Layout.fillWidth: true
            columns: page.width > 1100 ? (win.hasLiquid ? 4 : 3) : (win.hasLiquid ? 2 : 3)
            columnSpacing: Theme.gap; rowSpacing: Theme.gap
            Stat { visible: win.hasLiquid; Layout.fillWidth: true; label: qsTr("Liquid"); value: Theme.fmt(win.sensor("liquid")); unit: "°C"
                tint: Theme.accent; fill: (win.sensor("liquid") - 20) / 30; sub: qsTr("AIO coolant") }
            Stat { Layout.fillWidth: true; label: "CPU"; value: Theme.fmt(win.sensor("cpu")); unit: "°C"
                tint: Theme.accent2; fill: (win.sensor("cpu") - 25) / 70; sub: "Tctl" }
            Stat { Layout.fillWidth: true; label: "GPU"; value: Theme.fmt(win.sensor("gpu")); unit: "°C"
                tint: Theme.pink; fill: (win.sensor("gpu") - 25) / 85; sub: qsTr("Hotspot") }
            Stat { Layout.fillWidth: true; label: qsTr("Pump"); value: page.pump() && page.pump().rpm != null ? page.pump().rpm : "–"; unit: "rpm"
                tint: Theme.good; fill: page.pump() && page.pump().duty != null ? page.pump().duty / 100 : -1
                sub: page.pump() && page.pump().duty != null ? qsTr("%1 % power").arg(Math.round(page.pump().duty)) : "" }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.gap
            Card {
                Layout.fillWidth: true
                Layout.preferredWidth: 3
                Layout.alignment: Qt.AlignTop
                title: qsTr("Temperatures"); subtitle: qsTr("last 10 minutes")
                header: [
                    Row { spacing: 14
                        Repeater { model: (win.hasLiquid ? [[qsTr("Liquid"), Theme.accent]] : []).concat([["CPU", Theme.accent2], ["GPU", Theme.pink]])
                            Row { spacing: 6
                                Rectangle { width: 10; height: 3; radius: 2; color: modelData[1]; anchors.verticalCenter: parent.verticalCenter }
                                Text { text: modelData[0]; color: Theme.muted; font.pixelSize: 12 } } } }
                ]
                Sparkline {
                    width: parent.width; height: 210
                    series: [
                        { data: (backend.history || {}).liquid || [], color: "#22d3ee" },
                        { data: (backend.history || {}).cpu || [], color: "#a78bfa" },
                        { data: (backend.history || {}).gpu || [], color: "#f472b6" }
                    ]
                }
            }
            Card {
                Layout.fillWidth: true
                Layout.preferredWidth: 2
                Layout.alignment: Qt.AlignTop
                title: qsTr("Fans & pump")
                Column {
                    width: parent.width; spacing: 14
                    Repeater {
                        model: st.fans || []
                        Column {
                            id: fr
                            property var lv: win.live(modelData.id)
                            width: parent.width; spacing: 6
                            Row {
                                width: parent.width
                                Text { text: modelData.cfg.label || qsTr(modelData.name); color: Theme.text; font.pixelSize: 13; width: parent.width - 140 }
                                Text { text: fr.lv.rpm + " rpm"; color: Theme.muted; font.pixelSize: 13; width: 80; horizontalAlignment: Text.AlignRight }
                                Text { text: fr.lv.duty == null ? "–" : Math.round(fr.lv.duty) + " %"; color: Theme.text; font.pixelSize: 13; font.weight: Font.DemiBold; width: 60; horizontalAlignment: Text.AlignRight }
                            }
                            Item { width: parent.width; height: 6
                                Rectangle { anchors.fill: parent; radius: 3; color: Theme.line }
                                Rectangle { height: 6; radius: 3; width: parent.width * (fr.lv.duty || 0) / 100
                                    color: fr.lv.failsafe ? Theme.bad : (modelData.pump ? Theme.good : Theme.accent)
                                    Behavior on width { NumberAnimation { duration: 500; easing.type: Easing.OutCubic } } }
                            }
                        }
                    }
                    Text { visible: !(st.fans || []).length; text: qsTr("No fan controller found"); color: Theme.muted; font.pixelSize: 13 }
                }
            }
        }

        Card {
            Layout.fillWidth: true
            title: qsTr("Lighting")
            subtitle: {
                var g = ((st.config || {}).lighting || {}).global || {}
                var e = (st.effects || {})[g.effect]
                return qsTr("Current effect: %1").arg(e ? qsTr(e.name) : (g.effect || "–"))
            }
            header: [ NButton { text: qsTr("Edit"); onClicked: win.page = 2 } ]
            Column {
                width: parent.width; spacing: 14
                Row {
                    width: parent.width; spacing: 14
                    Text { text: qsTr("Brightness"); color: Theme.muted; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter; width: 80 }
                    NSlider {
                        width: Math.min(420, parent.width - 100); from: 0; to: 100; suffix: " %"
                        readonly property var lighting: (st.config || {}).lighting || {}
                        set: lighting.dark ? 0 : lighting.brightness || 0
                        onMoved: backend.call("set_brightness", { value: value })
                    }
                }
                // zones by device: the device's name once above, its zones only by their own name, so
                // that many zones of one board stay apart however long the board's name is
                Flow {
                    width: parent.width; spacing: 18
                    Repeater {
                        model: page.zoneGroups()
                        Column {
                            id: group
                            required property var modelData
                            readonly property bool single: modelData.zones.length === 1
                            spacing: 8
                            width: single ? page.tileWidth(modelData.zones[0]) : parent.width
                            Text {
                                width: parent.width; elide: Text.ElideRight
                                text: group.modelData.name; color: Theme.muted; font.pixelSize: 12
                            }
                            Flow {
                                width: parent.width; spacing: 18
                                Repeater {
                                    model: group.modelData.zones
                                    Column {
                                        spacing: 6
                                        width: page.tileWidth(modelData)
                                        Text {
                                            id: zoneName
                                            visible: !group.single
                                            width: parent.width; wrapMode: Text.Wrap; maximumLineCount: 2; elide: Text.ElideRight
                                            text: modelData.name.indexOf(group.modelData.prefix) === 0 ? modelData.name.slice(group.modelData.prefix.length) : modelData.name
                                            color: Theme.faint; font.pixelSize: 12
                                            HoverHandler { id: nameHover }
                                            ToolTip.visible: nameHover.hovered && zoneName.truncated; ToolTip.text: zoneName.text
                                        }
                                        LedPreview { width: parent.width; hex: win.frame[modelData.id] || ""; kind: modelData.kind; segments: modelData.segments; leds: modelData.leds
                                        keys: modelData.keys || null; kbsize: modelData.kbsize || [1, 1]; parts: modelData.parts || null }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
