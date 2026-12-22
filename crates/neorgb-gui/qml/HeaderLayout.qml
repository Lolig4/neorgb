import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

// What hangs on one header, a chain of fans, strips and own parts in the order on the wire.
// The parts show in their shape, with the live colours of their LEDs.  The one picked is
// changed right here; saved, it can be added to any other header.  While it is open only
// this header lights, or only the part picked: green, its first LED white; a click on a
// drawn LED turns it white or green, to find where each one sits.
Popup {
    id: pop
    property var win
    readonly property var st: win.st
    readonly property var lib: st.components || []
    property string zoneId: ""          // "<device key>/z<index>"
    readonly property string devKey: zoneId.replace(/\/z\d+$/, "")
    readonly property int index: parseInt((zoneId.match(/\/z(\d+)$/) || [0, -1])[1])
    readonly property var dev: (st.devices || []).find(function (d) { return d.key === pop.devKey }) || null
    readonly property var devCfg: (((st.config || {}).devices || {})[devKey]) || ({})
    readonly property var oz: !dev ? null : (dev.orgb_zones || []).find(function (z) { return z.index === pop.index }) || null
    readonly property var zone: (st.zones || []).find(function (z) { return z.id === pop.zoneId }) || null
    // while open the popup keeps the chain itself: each change builds on the one before,
    // even before the service's state shows it
    property var work: null
    readonly property var stored: (devCfg.chains || {})[String(index)] || null
    // what the device itself says about its LEDs; holds until it is changed, and again once cleared
    readonly property var preset: zone && zone.preset ? zone.preset : []
    readonly property var chain: work !== null ? work : (stored || preset)
    // the LED count set up under Devices: the parts may use no more than that
    readonly property int budget: zone ? zone.leds : oz ? oz.count : 0
    readonly property int free: budget - total
    readonly property int total: chain.reduce(function (a, it) { return a + itemLeds(it) }, 0)
    modal: true
    padding: 22
    width: Math.min(parent ? parent.width - 60 : 1100, 1100)
    height: parent ? parent.height - 60 : 760
    x: parent ? (parent.width - width) / 2 : 0
    y: parent ? (parent.height - height) / 2 : 0
    background: Rectangle { radius: 16; color: Theme.card; border.color: Theme.line }

    function openFor(id) { work = null; zoneId = id; white = []; sel = -1; open(); light() }
    onClosed: { flush(); dropEmpty(); work = null; sel = -1; backend.call("count_test", {}) }
    // send what is still being typed: the shape (it waits for a pause) and the name
    function flush() {
        shapeEd.flush()
        if (picked && partName.text.trim() !== (picked.name || "")) setItem(sel, { name: partName.text.trim() })
    }

    property var white: []              // finding LEDs: these light white, the rest green
    Timer { id: full; interval: 2500 }  // shows for a while that nothing fits any more

    function comp(id) { for (var i = 0; i < lib.length; i++) if (lib[i].id === id) return lib[i]; return null }
    function shapeLeds(s) {
        if (!s) return 0
        if (s.type === "grid") return s.w * s.h
        if (s.type === "double") return s.outer + s.inner
        if (s.type === "free") return (s.points || []).length
        return s.leds || 0
    }
    // a part on the wire: its own shape if it was changed here, else its component's
    function itemShape(it) {
        if (it.shape) return it.shape
        var c = comp(it.component)
        if (!c) return { type: "line", leds: 1 }
        return c.variable && it.leds ? Object.assign({}, c.shape, { leds: it.leds }) : c.shape
    }
    function itemLeds(it) { return shapeLeds(itemShape(it)) }
    function itemName(it) { var c = comp(it.component); return it.name || (c ? qsTr(c.name) : qsTr("Own shape")) }
    // the LED count only where the name does not already say it (built-in fans do)
    function itemLabel(it) {
        var c = comp(it.component), n = itemName(it)
        return /\d+ LED/.test(n) && (!it.shape || shapeLeds(it.shape) === shapeLeds(c ? c.shape : null)) ? n : n + " · " + itemLeds(it) + " LEDs"
    }
    // a part without LEDs (set freely, none set yet) is only here, while it is picked: the
    // service keeps the chain it has until the part has some, or goes with dropEmpty()
    readonly property bool empty: !!picked && itemLeds(picked) === 0
    function dropEmpty() { if (empty) move(sel, -1) }
    function save(c) {
        if (c.every(function (it) { return itemLeds(it) > 0 })) backend.call("set_chain", { key: devKey, zone: index, chain: c })
        if (!c.length) c = preset
        work = c
        light(c)   // the test goes on with the new parts
    }
    // light the header, the rest dark; c: the chain if it is about to change
    function light(c) {
        c = c || chain
        var parts = c.length ? c.map(itemLeds) : [0]      // no parts yet: all dark
        var p = { key: devKey, zone: index, parts: parts }
        {
            // nothing picked: the first LED of every part white, to see where each one starts
            var w = white.slice(), from = 0
            if (sel < 0) for (var i = 0; i < c.length; i++) { if (w.indexOf(from) < 0) w.push(from); from += itemLeds(c[i]) }
            p.white = w
        }
        if (sel >= 0 && sel < c.length) p.only = sel
        backend.call("count_test", p)
    }
    function toggle(led) {
        // an LED of another part picks that part first
        for (var i = 0; i < chain.length; i++)
            if (led >= firstLed(i) && led < firstLed(i + 1) && i !== sel) { select(i); break }
        var w = white.slice(), at = w.indexOf(led)
        if (at >= 0) w.splice(at, 1); else w.push(led)
        white = w
        light()
    }
    // the service ends a test after a minute
    Timer { interval: 30000; repeat: true; running: pop.opened; onTriggered: pop.light() }
    function setItem(i, patch) {
        var c = chain.slice()
        c[i] = Object.assign({}, c[i], patch)
        save(c)
    }
    // a saved part, or (c null) a new one to shape in the editor
    function add(c) {
        flush()
        dropEmpty()
        if (c ? shapeLeds(c.shape) > free : free < 1) { full.restart(); return }
        var it = c ? { component: c.id } : { shape: { type: "line", leds: Math.min(20, free) } }
        var c2 = chain.concat([it])
        save(c2)                        // first: the editor's limit counts this part
        pick(c2.length - 1, c2, itemShape(it))
    }
    // number of the first LED of the part at position i
    function firstLed(i) { var from = 0; for (var k = 0; k < i; k++) from += itemLeds(chain[k]); return from }
    // live colours of the part at position i of the chain
    function partHex(i) {
        var hex = zone ? (win.frame[zone.id] || "") : ""
        return hex.substr(firstLed(i) * 6, itemLeds(chain[i]) * 6)
    }

    // ------------------------------------------------- the part being changed
    property int sel: -1
    readonly property var picked: sel >= 0 && sel < chain.length ? chain[sel] : null
    readonly property var origin: picked ? comp(picked.component) : null
    // shape: given when the chain does not have the new part yet
    // pick part i (-1: none) and light only it, its first LED white unless one of it is already
    function select(i) {
        flush()
        if (empty && i !== sel) { if (i > sel) i--; dropEmpty() }
        pick(i, chain)
        light()
    }
    function pick(i, c, shape) {
        if (i !== sel) flush()     // what was typed belongs to the part picked so far
        sel = i
        if (i < 0) return
        shapeEd.load(shape || itemShape(c[i]))
        partName.text = c[i].name || ""
        var from = 0
        for (var k = 0; k < i; k++) from += itemLeds(c[k])
        var to = from + itemLeds(c[i])
        if (!white.some(function (l) { return l >= from && l < to })) white = white.concat([from])
    }
    function move(i, to) {     // to < 0 removes the part
        flush()
        var c = chain.slice(), part = c.splice(i, 1)[0]
        if (to >= 0) c.splice(to, 0, part)
        if (sel === i) sel = to
        else if (to < 0 && sel > i) sel--
        else if (to >= 0 && sel === to) sel = i
        save(c)
    }
    function store(asNew) {
        flush()
        if (!stored && work === null) save(chain)       // the service saves a part of a chain it has
        var p = { name: partName.text.trim() || itemName(picked), shape: itemShape(picked), on: { key: devKey, zone: index, index: sel } }
        if (!asNew) p.id = origin.id
        backend.call("save_component", p)
        work = null     // the service puts the saved part there; its state shows it
        light()
    }

    // a part in its shape, with its name below
    component PartTile: Rectangle {
        id: tile
        property var shape
        property string name
        property string hex: ""
        property color tint: Theme.muted
        property bool chosen: false
        property int first: -1
        readonly property string text: name     // for pressing it by text in screenshots
        property bool removable: false
        property bool dim: false            // does not fit: the part pale, its × not
        signal clicked()
        signal ledClicked(int i)
        signal rightClicked()
        signal removeClicked()
        property int box: 76                    // height of the drawing
        width: 132; height: box + 48; radius: 12
        color: chosen ? Theme.cardHi : (ma.containsMouse ? Theme.cardHi : Theme.panel)
        border.color: chosen ? Theme.accent : Theme.line; border.width: chosen ? 2 : 1
        PartShape { x: 8; y: 6; width: parent.width - 16; height: tile.box; opacity: tile.dim ? 0.35 : 1; shape: tile.shape; hex: tile.hex; tint: tile.tint
            first: tile.first; onLedClicked: function (i) { tile.ledClicked(i) } }
        Text { x: 8; y: tile.box + 10; width: parent.width - 16; text: tile.name; opacity: tile.dim ? 0.35 : 1; color: Theme.text; font.pixelSize: 12
            horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap; maximumLineCount: 2; elide: Text.ElideRight }
        Rectangle {     // delete it, top right
            visible: tile.removable
            x: parent.width - width - 6; y: 6; width: 24; height: 24; radius: 12; z: 2
            color: xMa.containsMouse ? Theme.bad : Theme.card; border.color: Theme.line
            Text { anchors.centerIn: parent; text: "×"; color: xMa.containsMouse ? Theme.bg : Theme.muted; font.pixelSize: 16 }
            MouseArea { id: xMa; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: tile.removeClicked() }
            ToolTip.visible: xMa.containsMouse; ToolTip.delay: 400; ToolTip.text: qsTr("Delete part")
        }
        MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; z: -1
            acceptedButtons: Qt.LeftButton | Qt.RightButton
            onClicked: function (m) { if (m.button === Qt.RightButton) tile.rightClicked(); else tile.clicked() } }
    }
    component Field: TextField {
        id: f
        Layout.preferredHeight: 34
        placeholderTextColor: Theme.faint
        color: Theme.text; font.pixelSize: 13
        background: Rectangle { radius: 9; color: Theme.panel; border.color: f.activeFocus ? Theme.accent : Theme.line }
    }

    contentItem: ColumnLayout {
        spacing: 14
        RowLayout {
            Layout.fillWidth: true
            spacing: 12
            Column {
                Layout.fillWidth: true
                Text { text: pop.zone ? qsTr(pop.zone.name) : (pop.oz ? qsTr(pop.oz.name) : ""); color: Theme.text; font.pixelSize: 20; font.weight: Font.DemiBold
                    width: parent.width; elide: Text.ElideRight }
                Text { color: pop.total > pop.budget || !pop.budget || full.running ? Theme.bad : Theme.muted; font.pixelSize: 13
                    text: !pop.budget ? qsTr("No LED count is set for this header under Devices yet.")
                                      : full.running ? qsTr("All %1 LEDs used: make a part smaller first").arg(pop.budget)
                                      : qsTr("%1 of %2 set LEDs used").arg(pop.total).arg(pop.budget) }
            }
            NButton { visible: pop.chain.length > 0 && (!!pop.stored || !pop.preset.length); text: qsTr("Clear"); danger: true; onClicked: { pop.pick(-1); pop.save([]) } }
            NButton { text: qsTr("Done"); primary: true; onClicked: pop.close() }
        }

        Flickable {
            id: fl
            Layout.fillWidth: true
            Layout.fillHeight: true
            contentHeight: body.implicitHeight
            clip: true
            WheelScroll { flick: fl }
            ScrollBar.vertical: ScrollBar {}

            Column {
                id: body
                width: fl.width - 14
                spacing: 12

                // ---------------------------------------------- on the wire
                SectionLabel { text: qsTr("On the wire, from the header") }
                Flow {
                    width: parent.width; spacing: 10
                    Repeater {
                        model: pop.chain
                        Column {
                            id: slot
                            required property var modelData
                            required property int index
                            spacing: 4
                            PartTile {
                                shape: pop.itemShape(slot.modelData)
                                name: (slot.index + 1) + ". " + pop.itemLabel(slot.modelData)
                                hex: pop.partHex(slot.index)
                                chosen: pop.sel === slot.index
                                width: 190; box: 150
                                first: pop.firstLed(slot.index)
                                onLedClicked: function (i) { pop.toggle(pop.firstLed(slot.index) + i) }
                                onClicked: pop.select(pop.sel === slot.index ? -1 : slot.index)
                                onRightClicked: pop.move(slot.index, -1)
                            }
                            Row {
                                anchors.horizontalCenter: parent.horizontalCenter
                                spacing: 18
                                Text { text: "◀"; color: slot.index > 0 ? Theme.muted : Theme.line; font.pixelSize: 13
                                    MouseArea { anchors.fill: parent; anchors.margins: -6; enabled: slot.index > 0; cursorShape: Qt.PointingHandCursor; onClicked: pop.move(slot.index, slot.index - 1) } }
                                Text { text: "×"; color: Theme.muted; font.pixelSize: 16; y: -2
                                    MouseArea { anchors.fill: parent; anchors.margins: -6; cursorShape: Qt.PointingHandCursor; onClicked: pop.move(slot.index, -1) } }
                                Text { text: "▶"; color: slot.index < pop.chain.length - 1 ? Theme.muted : Theme.line; font.pixelSize: 13
                                    MouseArea { anchors.fill: parent; anchors.margins: -6; enabled: slot.index < pop.chain.length - 1; cursorShape: Qt.PointingHandCursor; onClicked: pop.move(slot.index, slot.index + 1) } }
                            }
                        }
                    }
                    Rectangle {
                        visible: !pop.chain.length
                        width: 260; height: 80; radius: 12
                        color: "transparent"; border.color: Theme.line
                        Text { anchors.fill: parent; anchors.margins: 16; wrapMode: Text.WordWrap; verticalAlignment: Text.AlignVCenter
                            color: Theme.faint; font.pixelSize: 13
                            text: qsTr("No parts entered yet.") }
                    }
                }

                // --------------------------------------- the picked part
                Rectangle {
                    visible: !!pop.picked
                    width: parent.width; height: editCol.implicitHeight + 32; radius: 12
                    color: Theme.panel; border.color: Theme.accent
                    ColumnLayout {
                        id: editCol
                        x: 16; y: 16; width: parent.width - 32
                        spacing: 12
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 12
                            Text { text: qsTr("Edit part %1").arg(pop.sel + 1); color: Theme.text; font.pixelSize: 15; font.weight: Font.DemiBold }
                            Item { width: 8 }
                            Text { text: qsTr("Name"); color: Theme.muted; font.pixelSize: 13 }
                            Field {
                                id: partName
                                Layout.preferredWidth: 280
                                placeholderText: pop.picked ? pop.itemName(Object.assign({}, pop.picked, { name: "" })) : ""
                                onEditingFinished: if (pop.picked && text.trim() !== (pop.picked.name || "")) pop.setItem(pop.sel, { name: text.trim() })
                            }
                            Item { Layout.fillWidth: true }
                            // an own part saved before: change it everywhere, or keep it and save a copy
                            NButton { visible: !!pop.origin && !!pop.origin.own; text: qsTr("Save")
                                enabled: !!pop.picked && !pop.empty && (!!pop.picked.shape || !!pop.picked.name)
                                onClicked: pop.store(false) }
                            NButton { text: qsTr("Save as new"); enabled: !pop.empty; onClicked: pop.store(true) }
                            // changes count already: this only closes the editor (saving is for templates)
                            NButton { text: qsTr("Done"); primary: true; onClicked: pop.select(-1) }
                        }
                        ShapeEditor {
                            id: shapeEd
                            Layout.fillWidth: true
                            hex: pop.picked ? pop.partHex(pop.sel) : ""
                            limit: pop.picked ? pop.free + pop.itemLeds(pop.picked) : 0
                            first: pop.picked ? pop.firstLed(pop.sel) : 0
                            onEdited: function (s) { if (pop.picked) pop.setItem(pop.sel, { shape: s }) }
                            onLedClicked: function (i) { pop.toggle(pop.firstLed(pop.sel) + i) }
                        }
                    }
                }

                // ------------------------------------------------- to add
                Item { width: 1; height: 8 }
                SectionLabel { text: qsTr("Add") }
                Flow {
                    width: parent.width; spacing: 10
                    // a new part starts as a strip; type and LED count are set in the editor
                    Rectangle {
                        width: 132; height: 124; radius: 12
                        color: newMa.containsMouse ? Theme.cardHi : "transparent"; border.color: Theme.line
                        Text { anchors.centerIn: parent; anchors.verticalCenterOffset: -12; text: "+"; color: Theme.accent; font.pixelSize: 34 }
                        Text { x: 8; y: 86; width: parent.width - 16; text: qsTr("New part"); color: Theme.text; font.pixelSize: 12; horizontalAlignment: Text.AlignHCenter }
                        MouseArea { id: newMa; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: pop.add(null) }
                    }
                    Repeater {
                        model: pop.lib.filter(function (c) { return c.own })
                        PartTile {
                            shape: modelData.shape
                            name: modelData.name + " · " + pop.shapeLeds(modelData.shape) + " LEDs"
                            tint: Theme.accent2
                            dim: pop.shapeLeds(modelData.shape) > pop.free
                            onClicked: pop.add(modelData)
                            // where it hangs it stays, only the list loses it
                            removable: true
                            onRemoveClicked: backend.call("delete_component", { id: modelData.id })
                        }
                    }
                }
            }
        }
    }
}
