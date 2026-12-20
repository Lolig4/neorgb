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
    spacing: 14
    function set(id, value) { backend.call("set_setting", { key: key, id: id, value: value }) }

    // Runs of settings with the same group stand together; these types take a whole row.
    readonly property var blocks: {
        var known = ["switch", "choice", "number", "color", "steps", "buttons", "action", "equalizer", "info"]
        var wide = ["steps", "buttons", "equalizer"], out = [], all = device.settings || []
        for (var i = 0; i < all.length; i++) {
            var s = all[i], last = out[out.length - 1]
            if (known.indexOf(s.type) < 0) continue
            if (s.group && last && last.group === s.group) last.items.push(s)
            else out.push({ group: s.group || "", wide: wide.indexOf(s.type) >= 0, items: [s] })
        }
        return out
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
                readonly property string notes: b.items.map(function (s) { return s.needs || s.hint || "" }).filter(function (t) { return t }).map(function (t) { return qsTr(t) }).join(" ")
                width: b.wide ? ds.width : implicitWidth
                rightPadding: b.wide ? 0 : 14     // 28 between blocks next to each other
                spacing: 6
                // NeoRGB has no software equalizer, and the name says so whatever the source calls it
                SectionLabel { visible: blk.heading.length > 0; text: blk.b.items.length === 1 && blk.b.items[0].type === "equalizer" ? qsTr("Hardware equalizer") : qsTr(blk.heading) }
                Row {
                    spacing: 6
                    Repeater {
                        model: blk.b.items.length
                        Loader {
                            id: ld
                            readonly property var s: blk.b.items[index] || ({})
                            width: blk.b.wide ? ds.width : (item ? item.implicitWidth : 0)
                            enabled: !s.needs
                            opacity: enabled ? 1 : 0.5
                            sourceComponent: ({ "switch": cSwitch, "choice": cChoice, "number": cNumber, "color": cColor, "steps": cSteps,
                                "buttons": cButtons, "action": cAction, "equalizer": cEqualizer, "info": cInfo })[s.type]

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
                            Component { id: cInfo
                                Text { color: Theme.text; font.pixelSize: 13; text: qsTr(String(ld.s.value === undefined || ld.s.value === null ? "" : ld.s.value)) + (ld.s.unit ? " " + ld.s.unit : "") } }
                        }
                    }
                }
                Text { visible: blk.notes.length > 0; width: Math.max(implicitWidth, 1) > ds.width ? ds.width : implicitWidth; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12; text: blk.notes }
            }
        }
    }

    RowLayout {
        width: parent.width; spacing: 12
        Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12; text: qsTr(ds.device.note || "") }
        NButton { text: qsTr("Read again"); onClicked: backend.call("set_setting", { key: ds.key, reload: true }) }
    }
}
