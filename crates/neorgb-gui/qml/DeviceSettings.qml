import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

// What a device stores itself, drawn by the type of each setting; it knows no vendor.
// `device` is an entry of `state.settings`.  A type it does not know is left out.
Column {
    id: ds
    property string key
    property var device: ({})
    property bool driven: false      // NeoRGB lights it: its own light only shows without NeoRGB
    spacing: 14
    function set(id, value) { backend.call("set_setting", { key: key, id: id, value: value }) }

    // Runs of settings with the same group stand together; the wide types take a whole row for themselves.
    readonly property var blocks: {
        var light = qsTr("Light while NeoRGB is not running")
        var known = ["switch", "choice", "number", "color", "steps", "buttons", "action", "equalizer", "parametric_eq", "info"]
        var wide = ["steps", "buttons", "equalizer", "parametric_eq"], out = [], all = device.settings || []
        for (var i = 0; i < all.length; i++) {
            var s = all[i], last = out[out.length - 1]
            if (known.indexOf(s.type) < 0 || s.part_of) continue     // a part is drawn by the setting it belongs to
            var alone = wide.indexOf(s.type) >= 0, group = s.light && driven ? light : s.group
            if (group && !alone && last && !last.wide && last.group === group) last.items.push(s)
            else out.push({ group: alone ? "" : group || "", wide: alone, items: [s] })
        }
        return out
    }
    // A hint that several blocks share is said once, below them.
    readonly property var shared: {
        var seen = [], twice = []
        blocks.forEach(function (b) {
            b.items.map(function (s) { return s.needs ? "" : s.hint || "" }).filter(function (t, i, a) { return t && a.indexOf(t) === i }).forEach(function (t) {
                if (seen.indexOf(t) < 0) seen.push(t); else if (twice.indexOf(t) < 0) twice.push(t) })
        })
        return twice
    }
    // Under the heading of a group, what does not explain itself gets its name in front of it.
    function caption(b, i) {
        var s = b.items[i]
        return b.group && s && (["number", "info"].indexOf(s.type) >= 0 || s.type === "choice" && i > 0) ? qsTr(s.name) : ""
    }

    Text { visible: !!ds.device.error; width: parent.width; wrapMode: Text.WordWrap; color: Theme.bad; font.pixelSize: 13; text: qsTr(ds.device.error || "") }

    Flow {
        width: parent.width; spacing: 14
        Repeater {
            model: ds.blocks.length
            Column {
                id: blk
                readonly property var b: ds.blocks[index] || ({ group: "", wide: false, items: [] })
                // these draw their name themselves
                readonly property string heading: b.group || (["switch", "buttons", "action"].indexOf(b.items[0].type) >= 0 ? "" : b.items[0].name)
                readonly property string notes: b.items.map(function (s) { return s.needs || s.hint || "" }).filter(function (t, i, a) { return t && a.indexOf(t) === i && ds.shared.indexOf(t) < 0 }).map(function (t) { return qsTr(t) }).join(" ")
                width: b.wide ? ds.width : implicitWidth
                rightPadding: b.wide ? 0 : 14     // 28 between blocks next to each other
                spacing: 6
                // NeoRGB has no software equalizer, and the name says so whatever the source calls it
                SectionLabel { visible: blk.heading.length > 0; text: blk.b.items.length === 1 && blk.b.items[0].type === "equalizer" ? qsTr("Hardware equalizer") : qsTr(blk.heading) }
                Flow {
                    id: line
                    property int made: 0    // itemAt() alone does not tell when an item appears
                    readonly property real needed: {
                        var w = 0
                        for (var i = 0; i < made; i++) { var it = parts.itemAt(i); if (it) w += it.width + (i ? spacing : 0) }
                        return w
                    }
                    width: blk.b.wide ? ds.width : Math.min(Math.ceil(needed), ds.width - blk.rightPadding)
                    spacing: 6
                    Repeater {
                        id: parts
                        model: blk.b.items.length
                        onItemAdded: line.made++
                        onItemRemoved: line.made--
                        Row {
                            id: part
                            readonly property string caption: ds.caption(blk.b, index)
                            height: blk.b.wide ? implicitHeight : Math.max(32, ld.height)
                            spacing: 8
                            rightPadding: ds.caption(blk.b, index + 1) ? 12 : 0   // not before the name: it may start a line
                            Text { visible: part.caption.length > 0; anchors.verticalCenter: parent.verticalCenter; color: Theme.muted; font.pixelSize: 13; text: part.caption }
                            Loader {
                                id: ld
                                readonly property var s: blk.b.items[index] || ({})
                                anchors.verticalCenter: blk.b.wide ? undefined : parent.verticalCenter
                                width: blk.b.wide ? ds.width : (item ? item.implicitWidth : 0)
                                enabled: !s.needs && !s.idle
                                opacity: s.idle ? 0 : enabled ? 1 : 0.5    // idle: hidden at once, but it keeps its place
                                sourceComponent: ({ "switch": cSwitch, "choice": cChoice, "number": cNumber, "color": cColor, "steps": cSteps,
                                    "buttons": cButtons, "action": cAction, "equalizer": cEqualizer, "parametric_eq": cParametric, "info": cInfo })[s.type]

                                Component { id: cSwitch
                                    NSwitch { text: qsTr(ld.s.name); checked: !!ld.s.value; onToggled: ds.set(ld.s.id, checked) } }
                                Component { id: cChoice
                                    Loader { sourceComponent: (ld.s.options || []).length > 6 ? cCombo : cChips } }
                                Component { id: cChips
                                    Row { spacing: 6
                                        Repeater { model: ld.s.options || []
                                            Chip { height: 32; text: qsTr(modelData.name) + (ld.s.unit ? " " + ld.s.unit : ""); selected: ld.s.value === modelData.value
                                                onClicked: if (!selected) ds.set(ld.s.id, modelData.value) } } } }
                                Component { id: cCombo
                                    NCombo {
                                        model: (ld.s.options || []).map(function (o) { return qsTr(o.name) + (ld.s.unit ? " " + ld.s.unit : "") })
                                        currentIndex: (ld.s.options || []).map(function (o) { return o.value }).indexOf(ld.s.value)
                                        onActivated: function (i) { ds.set(ld.s.id, ld.s.options[i].value) } } }
                                Component { id: cNumber
                                    NSlider {
                                        implicitWidth: 260
                                        from: ld.s.min !== undefined ? ld.s.min : 0; to: ld.s.max !== undefined ? ld.s.max : 100; stepSize: ld.s.step || 0
                                        decimals: ld.s.step && ld.s.step < 1 ? 1 : 0; suffix: ld.s.unit ? " " + ld.s.unit : ""; set: ld.s.value
                                        onPressedChanged: if (!pressed) ds.set(ld.s.id, value) } }
                                Component { id: cColor
                                    Item {
                                        implicitWidth: 32; implicitHeight: 32
                                        Rectangle { id: swatch; width: 32; height: 32; radius: 9; color: ld.s.value || "#000000"; border.color: Theme.line
                                            MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: { picker.openWith(swatch.color); picker.changed = false } } }
                                        ColorPicker {
                                            id: picker
                                            property bool changed: false
                                            parent: Overlay.overlay
                                            anchors.centerIn: parent
                                            onPicked: changed = true
                                            onClosed: if (changed) ds.set(ld.s.id, current.toString())
                                        }
                                    } }
                                Component { id: cSteps
                                    SettingSteps { setting: ld.s; width: ld.width; onChange: function (v) { ds.set(ld.s.id, v) } } }
                                Component { id: cButtons
                                    Item {
                                        implicitWidth: assign.width; implicitHeight: assign.height
                                        Chip { id: assign; height: 32; radius: 9; text: qsTr(ld.s.name); onClicked: assignment.open() }
                                        MouseButtons { id: assignment; device: ds.device; setting: ld.s; onChosen: function (b, a) { ds.set(ld.s.id, { index: b, action: a }) } }
                                    } }
                                Component { id: cAction
                                    NButton { text: qsTr(ld.s.name); onClicked: ds.set(ld.s.id, null) } }
                                Component { id: cEqualizer
                                    Column { spacing: 4
                                        Repeater { model: (ld.s.bands || []).length
                                            Row { spacing: 10
                                                Text { width: 60; anchors.verticalCenter: parent.verticalCenter; color: Theme.muted; font.pixelSize: 12; text: qsTr(ld.s.bands[index]) }
                                                NSlider { implicitWidth: 260; from: ld.s.min; to: ld.s.max; stepSize: ld.s.step || 0; set: (ld.s.value || [])[index] || 0
                                                    onPressedChanged: if (!pressed) { var v = (ld.s.value || []).slice(); v[index] = value; ds.set(ld.s.id, v) } } } } } }
                                Component { id: cParametric
                                    ParametricEq { setting: ld.s; width: ld.width; onChange: function (v) { ds.set(ld.s.id, v) }
                                        onToggle: function (on) { ds.set(ld.s.toggle, on) } } }
                                Component { id: cInfo
                                    Text { color: Theme.text; font.pixelSize: 13; text: qsTr(String(ld.s.value === undefined || ld.s.value === null ? "" : ld.s.value)) + (ld.s.unit ? " " + ld.s.unit : "") } }
                            }
                        }
                    }
                }
                Text { visible: blk.notes.length > 0; width: Math.max(implicitWidth, 1) > ds.width ? ds.width : implicitWidth; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12; text: blk.notes }
            }
        }
    }

    Text { visible: ds.shared.length > 0; width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12; text: ds.shared.map(function (t) { return qsTr(t) }).join(" ") }

    RowLayout {
        width: parent.width; spacing: 12
        Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12; text: qsTr(ds.device.note || "") }
        NButton { text: qsTr("Read again"); onClicked: backend.call("set_setting", { key: ds.key, reload: true }) }
    }
}
