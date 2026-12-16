import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

// What hangs on each header: a chain of fans, strips and own parts.  Keyboards, mice and
// memory come with their layout and need nothing here.
Flickable {
    id: page
    property var win
    readonly property var st: win.st
    readonly property var lib: st.components || []
    contentHeight: col.implicitHeight + 56
    clip: true
    WheelScroll { flick: page }
    ScrollBar.vertical: ScrollBar {}

    // the colours of „Teile zeigen“, as neorgbd lights them (rgb.rs, PART_COLORS)
    readonly property var partColors: ["#00ff00", "#ff0000", "#003cff", "#ffc800", "#dc00ff", "#00e6e6", "#ffffff", "#ff5000"]
    property string testing: ""     // zone id whose parts are lit right now

    function comp(id) { for (var i = 0; i < lib.length; i++) if (lib[i].id === id) return lib[i]; return null }
    function shapeLeds(s) {
        if (!s) return 0
        if (s.type === "grid") return s.w * s.h
        if (s.type === "double") return s.outer + s.inner
        if (s.type === "free") return (s.points || []).length
        return s.leds || 0
    }
    function itemLeds(it) { var c = comp(it.component); return c && c.variable && it.leds ? it.leds : (c ? shapeLeds(c.shape) : 0) }
    function itemName(it) { var c = comp(it.component); return it.name || (c ? qsTr(c.name) : it.component) }
    // the LED count only where the name does not already say it (built-in fans do)
    function itemLabel(it) {
        var c = comp(it.component), n = itemName(it)
        return c && !c.own && !c.variable && !it.name ? n : n + " · " + itemLeds(it) + " LEDs"
    }
    function devCfg(key) { return (((st.config || {}).devices || {})[key]) || ({}) }
    function chainOf(key, index) { return (devCfg(key).chains || {})[String(index)] || [] }
    function zoneById(id) { var z = st.zones || []; for (var i = 0; i < z.length; i++) if (z[i].id === id) return z[i]; return null }
    function save(key, index, chain) {
        if (testing === key + "/z" + index) stopTest()
        backend.call("set_chain", { key: key, zone: index, chain: chain })
    }
    function test(key, index, chain) {
        testing = key + "/z" + index
        backend.call("count_test", { key: key, zone: index, parts: chain.map(itemLeds) })
    }
    function stopTest() { if (testing) backend.call("count_test", {}); testing = "" }
    onVisibleChanged: if (!visible) stopTest()

    readonly property var devices: (st.devices || []).filter(function (d) {
        return d.status === "ok" && (d.orgb_zones || []).some(function (z) { return z.count > 0 || z.max > z.min }) })
    ComponentEditor { id: editor; parent: Overlay.overlay }

    ColumnLayout {
        id: col
        x: 28; y: 28
        width: page.width - 56
        spacing: Theme.gap

        RowLayout {
            Layout.fillWidth: true
            spacing: 14
            NButton { text: qsTr("← Beleuchtung"); onClicked: win.page = 2 }
            Column {
                Layout.fillWidth: true
                Text { text: qsTr("Layouts"); color: Theme.text; font.pixelSize: 26; font.weight: Font.Bold }
                Text { text: qsTr("Was an jedem Anschluss hängt"); color: Theme.muted; font.pixelSize: 13 }
            }
        }

        // ------------------------------------------------------- the devices
        Repeater {
            model: page.devices
            Card {
                id: devCard
                required property var modelData
                readonly property var dev: modelData
                Layout.fillWidth: true
                title: qsTr(dev.name)
                Column {
                    width: parent.width
                    spacing: 18
                    Repeater {
                        model: devCard.dev.orgb_zones.filter(function (z) { return z.count > 0 || z.max > z.min })
                        Column {
                            id: zc
                            required property var modelData
                            readonly property var oz: modelData
                            readonly property string zid: devCard.dev.key + "/z" + oz.index
                            readonly property var zone: page.zoneById(zid)
                            readonly property bool header: oz.max > oz.min      // an addressable header: its parts are set here
                            readonly property var chain: page.chainOf(devCard.dev.key, oz.index)
                            readonly property int total: chain.reduce(function (a, it) { return a + page.itemLeds(it) }, 0)
                            width: parent.width
                            spacing: 8

                            RowLayout {
                                width: parent.width
                                spacing: 12
                                Text { text: qsTr(zc.oz.name); color: Theme.text; font.pixelSize: 14; font.weight: Font.DemiBold }
                                Text { color: zc.header && zc.total > Math.min(zc.oz.max, 300) ? Theme.bad : Theme.muted; font.pixelSize: 13
                                    text: !zc.header ? qsTr("%1 LEDs · automatisch").arg(zc.oz.count)
                                        : zc.chain.length ? qsTr("%1 von höchstens %2 LEDs").arg(zc.total).arg(Math.min(zc.oz.max, 300))
                                        : qsTr("%1 LEDs, nicht aufgeteilt").arg(zc.oz.count) }
                                Item { Layout.fillWidth: true }
                                NButton { visible: zc.header && zc.chain.length > 0; text: page.testing === zc.zid ? qsTr("Normal leuchten") : qsTr("Teile zeigen")
                                    onClicked: page.testing === zc.zid ? page.stopTest() : page.test(devCard.dev.key, zc.oz.index, zc.chain) }
                                NButton { visible: zc.header && zc.chain.length > 0; text: qsTr("Leeren"); danger: true
                                    onClicked: page.save(devCard.dev.key, zc.oz.index, []) }
                                NButton { visible: !!zc.zone && zc.zone.kind === "matrix"; text: qsTr("Tastatur einrichten …"); onClicked: win.openKeyboard(zc.zid, 7) }
                            }
                            LedPreview {
                                width: parent.width
                                visible: !!zc.zone
                                hex: zc.zone ? (win.frame[zc.zone.id] || "") : ""
                                kind: zc.zone ? zc.zone.kind : "linear"; segments: zc.zone ? zc.zone.segments : []; leds: zc.zone ? zc.zone.leds : 0
                                keys: zc.zone ? (zc.zone.keys || null) : null; kbsize: zc.zone ? (zc.zone.kbsize || [1, 1]) : [1, 1]
                                parts: zc.zone ? (zc.zone.parts || null) : null
                            }

                            // the chain: one chip per part, in the order on the wire
                            Flow {
                                visible: zc.header
                                width: parent.width; spacing: 8
                                Repeater {
                                    model: zc.chain
                                    Rectangle {
                                        id: chip
                                        required property var modelData
                                        required property int index
                                        height: 36; radius: 18; width: chipRow.implicitWidth + 24
                                        color: Theme.panel; border.color: page.testing === zc.zid ? page.partColors[index % 8] : Theme.line
                                        function move(to) {     // to < 0 removes the part
                                            var c = zc.chain.slice(), part = c.splice(index, 1)[0]
                                            if (to >= 0) c.splice(to, 0, part)
                                            page.save(devCard.dev.key, zc.oz.index, c)
                                        }
                                        Row {
                                            id: chipRow
                                            x: 12; anchors.verticalCenter: parent.verticalCenter; spacing: 8
                                            Rectangle { width: 10; height: 10; radius: 5; color: page.partColors[chip.index % 8]; anchors.verticalCenter: parent.verticalCenter }
                                            Text { text: (chip.index + 1) + ". " + page.itemLabel(chip.modelData)
                                                color: Theme.text; font.pixelSize: 12; anchors.verticalCenter: parent.verticalCenter }
                                            Text { text: "◀"; color: chip.index > 0 ? Theme.muted : Theme.line; font.pixelSize: 12; anchors.verticalCenter: parent.verticalCenter
                                                MouseArea { anchors.fill: parent; anchors.margins: -5; enabled: chip.index > 0; cursorShape: Qt.PointingHandCursor; onClicked: chip.move(chip.index - 1) } }
                                            Text { text: "▶"; color: chip.index < zc.chain.length - 1 ? Theme.muted : Theme.line; font.pixelSize: 12; anchors.verticalCenter: parent.verticalCenter
                                                MouseArea { anchors.fill: parent; anchors.margins: -5; enabled: chip.index < zc.chain.length - 1; cursorShape: Qt.PointingHandCursor; onClicked: chip.move(chip.index + 1) } }
                                            Text { text: "×"; color: Theme.muted; font.pixelSize: 16; anchors.verticalCenter: parent.verticalCenter
                                                MouseArea { anchors.fill: parent; anchors.margins: -5; cursorShape: Qt.PointingHandCursor; onClicked: chip.move(-1) } }
                                        }
                                    }
                                }
                                Text { visible: !zc.chain.length; height: 36; verticalAlignment: Text.AlignVCenter; color: Theme.faint; font.pixelSize: 12
                                    text: qsTr("Noch nichts eingetragen: alles läuft als ein Streifen. Teile in der Reihenfolge am Kabel hinzufügen.") }
                            }
                            Row {
                                visible: zc.header
                                spacing: 8
                                NCombo {
                                    id: pick
                                    width: 300
                                    model: page.lib.map(function (c) { return { name: qsTr(c.name) } }); textRole: "name"
                                    section: function (i) { var c = page.lib[i]; return !c ? "" : c.own ? qsTr("Eigene") : (c.shape.type === "line" ? qsTr("Streifen") : qsTr("Lüfter und Ringe")) }
                                }
                                SpinBox {
                                    id: cnt
                                    readonly property var c: page.lib[pick.currentIndex] || null
                                    visible: !!c && !!c.variable
                                    from: 1; to: 300; editable: true; height: 34
                                    value: c && c.shape.leds ? c.shape.leds : 10
                                    palette.text: Theme.text; palette.base: Theme.panel; palette.button: Theme.card; palette.buttonText: Theme.text
                                }
                                NButton {
                                    text: qsTr("Hinzufügen"); primary: true; enabled: pick.currentIndex >= 0
                                    onClicked: {
                                        var c = page.lib[pick.currentIndex], it = { component: c.id }
                                        if (c.variable) it.leds = cnt.value
                                        page.save(devCard.dev.key, zc.oz.index, zc.chain.concat([it]))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // -------------------------------------------------------- own parts
        Card {
            Layout.fillWidth: true
            title: qsTr("Eigene Bauteile")
            subtitle: qsTr("Für alles, was kein einfacher Lüfter oder Streifen ist: Panels, Doppelringe, LEDs in eigener Form.")
            header: [ NButton { text: qsTr("Neues Bauteil"); primary: true; onClicked: editor.openWith(null) } ]
            Column {
            width: parent.width
            Flow {
                width: parent.width; spacing: 8
                Repeater {
                    model: page.lib.filter(function (c) { return c.own })
                    Chip { text: qsTr(modelData.name) + " · " + page.shapeLeds(modelData.shape) + " LEDs"
                        onClicked: editor.openWith(modelData)
                        onRightClicked: backend.call("delete_component", { id: modelData.id }) }
                }
                Text { visible: !page.lib.some(function (c) { return c.own }); color: Theme.faint; font.pixelSize: 12
                    text: qsTr("Noch keine eigenen Bauteile.") }
            }
            Text { width: parent.width; color: Theme.faint; font.pixelSize: 11; topPadding: 8
                visible: page.lib.some(function (c) { return c.own })
                text: qsTr("Klick ändert das Bauteil. Rechtsklick löscht es, solange es an keinem Anschluss hängt.") }
            }
        }
    }
}
