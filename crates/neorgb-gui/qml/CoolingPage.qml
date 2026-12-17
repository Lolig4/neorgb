import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

Flickable {
    id: page
    property var win
    readonly property var st: win.st
    readonly property var cooling: (st.config || {}).cooling || ({})
    readonly property var curves: cooling.curves || ({})
    property string selFan: ""
    property string selCurve: "balanced"
    contentHeight: col.implicitHeight + 56
    clip: true
    WheelScroll { flick: page }
    ScrollBar.vertical: ScrollBar {}

    function fanById(id) { var f = st.fans || []; for (var i = 0; i < f.length; i++) if (f[i].id === id) return f[i]; return null }
    function curveIds() { return Object.keys(curves) }
    function curveName(id) { return curves[id] ? qsTr(curves[id].name) : id }
    // The GPU runs its curve itself and only knows its own temperature.
    function gpuCurve(id) { var l = sensorsOf(curves[id]), s = l[0]; return l.length === 1 && (s === "gpu" || s.indexOf("hwmon:amdgpu") === 0) }
    function fanCurveIds(fan) {
        if (fan.source !== "gpu") return curveIds()
        var ids = curveIds().filter(gpuCurve)
        if (fan.cfg.curve && curves[fan.cfg.curve] && ids.indexOf(fan.cfg.curve) < 0) ids.push(fan.cfg.curve)
        return ids
    }
    function defaultCurve(fan) {
        var c = fan.cfg.curve
        if (fan.source === "gpu") { if (c && gpuCurve(c)) return c; var g = curveIds().filter(gpuCurve); return g.length ? g[0] : "gpu" }
        if (curves[c]) return c
        // its usual curve was deleted: take one that is there
        var ids = curveIds(), like = ids.filter(function (id) { return (id.indexOf("pump") === 0) === !!fan.pump })
        return like[0] || ids[0] || ""
    }
    // all sensors a curve follows, and the one temperature that makes
    function sensorsOf(c) { return c && c.sensors ? c.sensors : c && c.sensor ? [c.sensor] : [] }
    function curveTemp(c) {
        var t = sensorsOf(c).map(win.sensor)
        if (!t.length || t.some(function (x) { return x === null || x === undefined })) return null
        return c.mix === "max" ? Math.max.apply(null, t) : t.reduce(function (a, b) { return a + b }, 0) / t.length
    }
    readonly property var curSensors: sensorsOf(curCurve)
    readonly property var curTemp: curveTemp(curCurve)
    readonly property var curCurve: curves[selCurve] || ({ points: [], sensors: [], name: "" })
    readonly property var range: curSensors.length && curSensors.every(function (s) { return s === "liquid" }) ? [20, 55] : [20, 100]
    readonly property var selectedFan: fanById(selFan)

    Component.onCompleted: pickDefault()
    Connections { target: page.st; function onFansChanged() { if (!page.selFan) page.pickDefault() } }
    function pickDefault() {
        var f = st.fans || []
        if (f.length) { selFan = f[f.length > 1 ? 1 : 0].id; if (selectedFan && selectedFan.cfg.curve) selCurve = selectedFan.cfg.curve }
    }
    function newCurveId() { var i = 1; while (curves["custom" + i]) i++; return "custom" + i }
    function saveCurve(patch) {
        var c = JSON.parse(JSON.stringify(curCurve))
        for (var k in patch) c[k] = patch[k]
        backend.call("set_curve", { id: selCurve, curve: c })
    }

    // the colour of a curve: the chosen one, or green for pumps and blue for the rest
    function curveColor(id) { return Qt.color((curves[id] || {}).color || (id.indexOf("pump") === 0 ? Theme.good : Theme.accent)) }

    ColorPicker {
        id: picker
        property string curve: ""
        property bool changed: false
        parent: Overlay.overlay
        anchors.centerIn: parent
        onPicked: changed = true
        // saved once, not for every step of a drag; the page shows it at once
        onClosed: if (changed && curves[curve]) backend.call("set_curve", { id: curve, curve: { points: curves[curve].points, color: current.toString() } })
        function choose(id) { curve = id; changed = false; openWith(page.curveColor(id)) }
    }

    SensorPicker {
        id: sensorPicker
        property string curve: ""
        win: page.win
        parent: Overlay.overlay
        anchors.centerIn: parent
        onPicked: function (ids) { if (curves[curve]) backend.call("set_curve", { id: curve, curve: { points: curves[curve].points, sensors: ids } }) }
        function choose(id) { curve = id; openWith(page.sensorsOf(curves[id])) }
    }

    ColumnLayout {
        id: col
        x: 28; y: 28
        width: page.width - 56
        spacing: Theme.gap

        Column {
            Text { text: qsTr("Cooling"); color: Theme.text; font.pixelSize: 26; font.weight: Font.Bold }
        }

        // ------------------------------------------------------- temperature map
        Card {
            id: heat
            Layout.fillWidth: true
            readonly property var cores: {
                var n = { P: 0, E: 0, C: 0 }
                return (st.sensor_list || []).filter(function (s) { return !!s.core }).map(function (s) {
                    var i = n[s.core]++
                    return { id: s.id, core: s.core, name: s.core === "C" ? s.label.replace(/^CPU (Core )?/, "") : s.core + (i + 1) }
                })
            }
            readonly property var cpuTemps: cores.map(function (c) { return { name: c.name, t: win.sensor(c.id) } })
            readonly property var gpuTemps: [{ name: "GPU", t: gpuCore }, { name: qsTr("Hotspot"), t: gpuHotspot }, { name: "VRAM", t: gpuMemory }]
            // the first sensor there is: NVIDIA through the service, AMD through hwmon
            function gpu(ids, label) {
                var l = st.sensors || []
                for (var i = 0; i < l.length; i++)
                    if (ids.indexOf(l[i].id) >= 0 || (label && l[i].label === label && l[i].id.indexOf("hwmon:amdgpu") === 0)) return l[i].value
                return null
            }
            readonly property var gpuCore: gpu(["gpu:core"], "GPU edge")
            readonly property var gpuHotspot: gpu(["gpu:hotspot"], "GPU junction")
            readonly property var gpuMemory: gpu(["gpu:memory"], "GPU mem")
            readonly property bool hasGpu: gpuCore !== null || gpuHotspot !== null
            readonly property int chips: (cores.length ? 1 : 0) + (hasGpu ? 1 : 0)
            visible: chips > 0
            title: qsTr("Heat map")
            subtitle: hasGpu ? qsTr("CPU cores and graphics card") : qsTr("Temperature of every core")
            component ModelName: Text { visible: !!text; color: Theme.text; font.pixelSize: 15; font.weight: Font.DemiBold; elide: Text.ElideRight }
            Column {
                width: parent.width
                spacing: 20
                Flow {
                    id: map
                    width: parent.width
                    spacing: 32
                    readonly property real chipW: Math.min(420, Math.max(300, (width - spacing * (heat.chips - 1)) / Math.max(1, heat.chips)))
                    Column {
                        visible: heat.cores.length > 0
                        spacing: 14
                        ModelName { width: map.chipW; text: (st.models || {}).cpu || "" }
                        CpuChip {
                            width: map.chipW; height: width
                            cores: heat.cores
                            value: win.sensor
                            total: win.sensor("cpu")
                        }
                        HeatStats { width: map.chipW; temps: heat.cpuTemps; hottestLabel: qsTr("Hottest core") }
                    }
                    Column {
                        visible: heat.hasGpu
                        spacing: 14
                        ModelName { width: map.chipW; text: (st.models || {}).gpu || "" }
                        GpuChip {
                            width: map.chipW; height: width
                            core: heat.gpuCore; hotspot: heat.gpuHotspot; memory: heat.gpuMemory
                        }
                        HeatStats { width: map.chipW; temps: heat.gpuTemps; hottestLabel: qsTr("Hottest point") }
                    }
                }
                Row {
                    spacing: 12
                    Text { text: Theme.heatLo + " °C"; color: Theme.muted; font.pixelSize: 12; anchors.verticalCenter: parent.verticalCenter }
                    Rectangle {
                        width: 220; height: 12; radius: 6
                        anchors.verticalCenter: parent.verticalCenter
                        gradient: Gradient {
                            orientation: Gradient.Horizontal
                            GradientStop { position: 0; color: Theme.heatColor(Theme.heatLo) }
                            GradientStop { position: 0.5; color: Theme.heatColor((Theme.heatLo + Theme.heatHi) / 2) }
                            GradientStop { position: 1; color: Theme.heatColor(Theme.heatHi) }
                        }
                    }
                    Text { text: Theme.heatHi + " °C"; color: Theme.muted; font.pixelSize: 12; anchors.verticalCenter: parent.verticalCenter }
                    Text { visible: heat.cores.some(function (c) { return c.core === "E" }); leftPadding: 12; anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("P: performance cores, E: efficiency cores"); color: Theme.faint; font.pixelSize: 12 }
                }
            }
        }

        // ---------------------------------------------------- channel cards
        Text { text: qsTr("Double-click a fan's name to change it."); color: Theme.muted; font.pixelSize: 13 }
        Flow {
            Layout.fillWidth: true
            spacing: Theme.gap
            Repeater {
                // counted, not listed: a changed setting must not rebuild a card that is in use
                model: (st.fans || []).length
                Rectangle {
                    id: fc
                    required property int index
                    readonly property var modelData: (st.fans || [])[index] || ({ id: "", cfg: {} })
                    property var lv: win.live(modelData.id)
                    property bool sel: page.selFan === modelData.id
                    width: Math.max(220, (col.width - Theme.gap * 3) / 4)
                    height: Math.max(168, cardCol.implicitHeight + 28)
                    radius: Theme.radius
                    // picked: a breath of the colour it is marked in over the card, as cardHi is of blue
                    color: sel ? Qt.tint(Theme.card, Qt.rgba(mark.r, mark.g, mark.b, 0.07)) : Theme.card
                    // the colour of the curve it runs by; without one blue, green for pumps
                    readonly property color mark: modelData.cfg.mode === "curve" && page.curves[modelData.cfg.curve]
                        ? page.curveColor(modelData.cfg.curve) : modelData.pump ? Theme.good : Theme.accent
                    border.color: sel ? mark : Theme.line
                    border.width: sel ? 2 : 1
                    MouseArea { anchors.fill: parent; onClicked: { page.selFan = modelData.id; if (modelData.cfg.mode === "curve") page.selCurve = modelData.cfg.curve } }
                    Column {
                        id: cardCol
                        x: 16; y: 14; width: parent.width - 32; spacing: 8
                        Row {
                            width: parent.width
                            Item {
                                width: parent.width - fsb.width - (onChip.visible ? onChip.width : 0); height: nameText.implicitHeight
                                Text { id: nameText; visible: !nameEdit.visible; text: modelData.cfg.label || qsTr(modelData.name); color: Theme.text; font.pixelSize: 15; font.weight: Font.DemiBold
                                    width: Math.min(implicitWidth, parent.width); elide: Text.ElideRight }
                                Text { visible: nameText.visible && !!modelData.header; x: nameText.width + 8; width: parent.width - x - (onChip.visible ? 6 : 0); text: modelData.header || ""; color: Theme.faint; font.pixelSize: 11
                                    anchors.baseline: nameText.baseline; elide: Text.ElideRight }
                                MouseArea { anchors.fill: parent; enabled: !nameEdit.visible
                                    onClicked: { page.selFan = modelData.id; if (modelData.cfg.mode === "curve") page.selCurve = modelData.cfg.curve }
                                    onDoubleClicked: { nameEdit.text = nameText.text; nameEdit.visible = true; nameEdit.forceActiveFocus(); nameEdit.selectAll() } }
                                // an empty name brings the detected one back
                                TextInput { id: nameEdit; visible: false; width: parent.width; color: Theme.accent; selectionColor: Theme.accent; font: nameText.font; clip: true
                                    Keys.onEscapePressed: visible = false
                                    onEditingFinished: if (visible) { visible = false; var n = text.trim()
                                        backend.call("set_fan", { fan: modelData.id, label: n === qsTr(modelData.name) ? "" : n }) } }
                            }
                            // the curve in the device's own chip (AIO, mainboard, AMD card), where it can; up
                            // here, its label under it over the empty right of the speed line: the card keeps its size
                            Item {
                                id: onChip
                                visible: !!modelData.in_device && modelData.cfg.mode === "curve" && modelData.writable !== false && modelData.managed !== false
                                width: chipSw.width; height: chipSw.height; anchors.verticalCenter: parent.verticalCenter
                                readonly property bool on: modelData.cfg.in_device === true
                                // greyed out while the curve follows another device's sensor or several
                                readonly property bool fits: modelData.in_device_fits === true
                                readonly property string where: modelData.source === "aio" ? qsTr("In AIO") : modelData.hw_name === "GPU" ? qsTr("In card") : qsTr("In chip")
                                NSwitch { id: chipSw; checked: onChip.on && onChip.fits; padding: 0; implicitHeight: 22; implicitWidth: 40   // no room for a text
                                    onColor: fc.mark; enabled: onChip.fits; opacity: enabled ? 1 : 0.4
                                    hoverEnabled: true
                                    onToggled: backend.call("set_fan", { fan: modelData.id, in_device: checked })
                                    ToolTip.visible: chipHover.hovered; ToolTip.delay: 400
                                    ToolTip.text: onChip.where + ": " + (!onChip.fits ? qsTr("Only with one of this device's own temperatures as the curve's only sensor.")
                                        : !onChip.on ? qsTr("Let the device run this curve itself, also while NeoRGB is not running.")
                                        : modelData.in_device_now ? qsTr("The device runs this curve itself, also while NeoRGB is not running.")
                                        : qsTr("Only with one of the device's own temperatures as the only sensor; until then the computer runs the curve.")) }
                                // purple while switched on
                                Text { anchors.right: parent.right; anchors.top: chipSw.bottom; anchors.topMargin: 3
                                    text: onChip.where; font.pixelSize: 11; opacity: onChip.fits ? 1 : 0.4
                                    color: onChip.on && onChip.fits ? Theme.accent2 : Theme.muted }
                                // a disabled switch shows no tooltip of its own
                                HoverHandler { id: chipHover }
                            }
                            Text { id: fsb; text: fc.lv.failsafe ? "FAILSAFE" + (fc.lv.why ? ": " + qsTr(fc.lv.why) : "") : ""
                                color: Theme.bad; font.pixelSize: 11; font.weight: Font.Bold; width: Math.min(implicitWidth, parent.width * 0.7)
                                elide: Text.ElideRight; horizontalAlignment: Text.AlignRight; anchors.verticalCenter: parent.verticalCenter }
                        }
                        Row {
                            spacing: 6
                            Text { text: fc.lv.rpm === undefined ? "–" : fc.lv.rpm; color: Theme.text; font.pixelSize: 26; font.weight: Font.DemiBold }
                            Text { text: qsTr("rpm"); color: Theme.muted; font.pixelSize: 13; anchors.baseline: parent.children[0].baseline }
                            Item { width: 10; height: 1 }
                            Text { text: fc.lv.duty == null ? "" : Math.round(fc.lv.duty) + " %"; color: fc.mark; font.pixelSize: 15; font.weight: Font.DemiBold; anchors.baseline: parent.children[0].baseline }
                        }
                        Text { visible: modelData.managed === false; width: parent.width; wrapMode: Text.WordWrap
                            text: qsTr("Runs on its own (fan control is off for this device, see Devices)"); color: Theme.faint; font.pixelSize: 12 }
                        Text { visible: modelData.writable === false && modelData.managed !== false; width: parent.width; wrapMode: Text.WordWrap
                            text: modelData.hint ? qsTr(modelData.hint) : qsTr("Read-only: no write access (see Devices)"); color: Theme.faint; font.pixelSize: 12 }
                        Row {
                            spacing: 6
                            visible: modelData.writable !== false && modelData.managed !== false
                            Chip { visible: !!modelData.hw_name; text: modelData.hw_name || ""; selected: modelData.cfg.mode === "hardware"; height: 26
                                onClicked: backend.call("set_fan", { fan: modelData.id, mode: "hardware" }) }
                            Chip { text: qsTr("Curve"); selected: modelData.cfg.mode === "curve"; height: 26
                                onClicked: { backend.call("set_fan", { fan: modelData.id, mode: "curve", curve: page.defaultCurve(modelData) }); page.selFan = modelData.id } }
                            Chip { text: qsTr("Fixed"); selected: modelData.cfg.mode === "fixed"; height: 26
                                onClicked: { backend.call("set_fan", { fan: modelData.id, mode: "fixed", fixed: Math.round(fc.lv.duty || 50) }); page.selFan = modelData.id } }
                        }
                        Text { visible: !!modelData.mode_note && modelData.writable !== false && modelData.managed !== false; width: parent.width; wrapMode: Text.WordWrap
                            text: qsTr(modelData.mode_note || ""); color: Theme.warn; font.pixelSize: 11 }
                        Text { visible: modelData.cfg.mode === "curve" && !!page.curves[modelData.cfg.curve] && !page.sensorsOf(page.curves[modelData.cfg.curve]).length; width: parent.width; wrapMode: Text.WordWrap
                            text: qsTr("Curve without a sensor: controls itself"); color: Theme.warn; font.pixelSize: 11 }
                        Loader {
                            width: parent.width
                            visible: modelData.writable !== false && modelData.managed !== false
                            sourceComponent: modelData.cfg.mode === "hardware" ? hwC : (modelData.cfg.mode === "fixed" ? fixedC : curveC)
                            property var fan: modelData
                        }
                    }
                }
            }
            Component {
                id: hwC
                Text { text: fan.hw_name === "GPU" ? qsTr("The graphics card controls itself") : fan.hw_name === "AIO" ? qsTr("The AIO controls itself") : qsTr("The mainboard follows its BIOS settings")
                    color: Theme.muted; font.pixelSize: 12; wrapMode: Text.WordWrap; height: 34; verticalAlignment: Text.AlignVCenter }
            }
            Component {
                id: fixedC
                NSlider {
                    from: fan.pump ? 50 : 0; to: 100; suffix: " %"; tint: fan.pump ? Theme.good : Theme.accent
                    set: fan.cfg.fixed || 50
                    onPressedChanged: if (!pressed) backend.call("set_fan", { fan: fan.id, fixed: Math.round(value) })
                }
            }
            Component {
                id: curveC
                NCombo {
                    property var ids: page.fanCurveIds(fan)
                    model: ids.map(function (k) { return { id: k, name: page.curveName(k) } })
                    textRole: "name"
                    currentIndex: ids.indexOf(fan.cfg.curve)
                    onActivated: function (i) { var id = ids[i]; backend.call("set_fan", { fan: fan.id, mode: "curve", curve: id }); page.selCurve = id; page.selFan = fan.id }
                }
            }
        }

        // -------------------------------------------------------- curve editor
        Card {
            Layout.fillWidth: true
            title: qsTr("Curve: %1").arg(page.curCurve.name ? qsTr(page.curCurve.name) : page.selCurve)
            subtitle: {
                var users = (st.fans || []).filter(function (f) { return f.cfg.mode === "curve" && f.cfg.curve === page.selCurve }).map(function (f) { return f.cfg.label || qsTr(f.name) })
                return users.length ? qsTr("used by %1").arg(users.join(", ")) : qsTr("not used by any channel")
            }
            header: [
                NButton { text: qsTr("New curve"); onClicked: {
                    var id = page.newCurveId()
                    backend.call("set_curve", { id: id, curve: { name: qsTr("Custom %1").arg(id.substring(6)), sensors: page.curSensors, mix: page.curCurve.mix || "average", average: 0, points: page.curCurve.points.length > 1 ? page.curCurve.points : [[40, 30], [80, 100]] } })
                    page.selCurve = id } },
                NButton { text: qsTr("Delete"); danger: true; enabled: page.curveIds().length > 1; onClicked: backend.call("delete_curve", { id: page.selCurve }) }
            ]
            Column {
                width: parent.width
                spacing: 14
                Flow {
                    width: parent.width; spacing: 8
                    Repeater {
                        model: page.curveIds()
                        Chip { text: page.curveName(modelData); selected: page.selCurve === modelData; tint: page.curveColor(modelData); onClicked: page.selCurve = modelData }
                    }
                }
                RowLayout {
                    width: parent.width
                    spacing: 20
                    Column {
                        spacing: 6
                        SectionLabel { text: qsTr("Name") }
                        TextField {
                            id: nameField
                            width: 200; height: 34
                            text: qsTr(page.curCurve.name || "")
                            color: Theme.text; font.pixelSize: 13
                            background: Rectangle { radius: 9; color: Theme.panel; border.color: nameField.activeFocus ? Theme.accent : Theme.line }
                            onEditingFinished: {
                                var old = qsTr(page.curCurve.name || ""), n = text.trim()
                                if (n && n !== old && curves[page.selCurve]) page.saveCurve({ name: n })
                                else if (n !== old) text = Qt.binding(function () { return qsTr(page.curCurve.name || "") })   // no name: keep the old one
                            }
                        }
                    }
                    Column {
                        spacing: 6
                        SectionLabel { text: qsTr("Smoothing") }
                        NCombo {
                            width: 150
                            model: [{ v: 0, name: qsTr("off") }, { v: 4, name: qsTr("4 seconds") }, { v: 8, name: qsTr("8 seconds") }, { v: 15, name: qsTr("15 seconds") }, { v: 30, name: qsTr("30 seconds") }]
                            textRole: "name"
                            currentIndex: [0, 4, 8, 15, 30].indexOf(Number(page.curCurve.average || 0))
                            onActivated: function (i) { page.saveCurve({ average: [0, 4, 8, 15, 30][i] }) }
                        }
                    }
                    Column {
                        spacing: 6
                        SectionLabel { text: qsTr("Color") }
                        Rectangle {
                            property string text: qsTr("Color")   // NEORGB_PRESS finds it by this
                            signal clicked()
                            onClicked: picker.choose(page.selCurve)
                            width: 34; height: 34; radius: 9
                            color: page.curveColor(page.selCurve); border.color: Theme.line
                            MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: parent.clicked() }
                        }
                    }
                    Item { Layout.fillWidth: true }
                    Column {
                        spacing: 4
                        SectionLabel { text: qsTr("Now") }
                        Text {
                            text: (page.curTemp === null ? "–" : Theme.fmt(page.curTemp) + " °C") + "  ·  " + (!page.curSensors.length ? qsTr("no sensor") : page.curSensors.length === 1 ? qsTr(win.sensorLabel(page.curSensors[0]))
                                  : page.curCurve.mix === "max" ? qsTr("hottest of %1").arg(page.curSensors.length) : qsTr("average of %1").arg(page.curSensors.length))
                            color: Theme.warn; font.pixelSize: 15; font.weight: Font.DemiBold
                        }
                    }
                }
                RowLayout {
                    width: parent.width
                    spacing: 20
                    Column {
                        Layout.fillWidth: true; Layout.alignment: Qt.AlignTop
                        spacing: 6
                        SectionLabel { text: page.curSensors.length <= 1 ? qsTr("Sensor") : qsTr("Sensors") }
                        Flow {
                            id: tags
                            // many sensors: the first few and how many more
                            readonly property int most: 6
                            readonly property int shown: page.curSensors.length > most + 1 ? most : page.curSensors.length
                            width: parent.width; spacing: 8
                            Repeater {
                                model: page.curSensors.slice(0, tags.shown)
                                SensorTag { text: qsTr(win.sensorLabel(modelData)); temp: win.sensor(modelData); removable: true
                                    onRemoved: page.saveCurve({ sensors: page.curSensors.filter(function (s) { return s !== modelData }) }) }
                            }
                            Chip { visible: page.curSensors.length > tags.shown; height: 32; radius: 9; text: qsTr("+%1 more").arg(page.curSensors.length - tags.shown)
                                onClicked: sensorPicker.choose(page.selCurve) }
                            Text { visible: !page.curSensors.length; height: 32; verticalAlignment: Text.AlignVCenter; color: Theme.warn; font.pixelSize: 13
                                text: qsTr("Without a sensor, the BIOS or the graphics card is in control.") }
                            Chip { height: 32; radius: 9; text: page.curSensors.length ? qsTr("Change sensors") : qsTr("Choose sensors"); onClicked: sensorPicker.choose(page.selCurve) }
                        }
                    }
                    Column {
                        visible: page.curSensors.length > 1
                        Layout.alignment: Qt.AlignTop
                        spacing: 6
                        SectionLabel { text: qsTr("Calculation") }
                        Row {
                            spacing: 6
                            Chip { height: 32; text: qsTr("Average"); selected: page.curCurve.mix !== "max"; onClicked: page.saveCurve({ mix: "average" }) }
                            Chip { height: 32; text: qsTr("Hottest"); selected: page.curCurve.mix === "max"; onClicked: page.saveCurve({ mix: "max" }) }
                        }
                    }
                }
                CurveEditor {
                    width: parent.width; height: 320
                    points: page.curCurve.points
                    tMin: page.range[0]; tMax: page.range[1]
                    temp: page.curTemp
                    duty: page.selectedFan && page.selectedFan.cfg.mode === "curve" && page.selectedFan.cfg.curve === page.selCurve ? win.live(page.selectedFan.id).duty : null
                    tint: picker.opened && picker.changed && picker.curve === page.selCurve ? picker.current : page.curveColor(page.selCurve)
                    minDuty: page.selCurve.indexOf("pump") === 0 ? 50 : 0
                    onEdited: function (p) { page.saveCurve({ points: p }) }
                }
                Text { width: parent.width; wrapMode: Text.WordWrap; color: Theme.muted; font.pixelSize: 13
                    text: qsTr("Double-click: add a point  ·  Drag: move a point  ·  Right-click: remove a point") }
            }
        }

        // ---------------------------------------------------------- advanced
        Card {
            Layout.fillWidth: true
            title: qsTr("Behaviour")
            subtitle: qsTr("Applies to all curves")
            GridLayout {
                width: parent.width
                columns: 2; columnSpacing: 24; rowSpacing: 12
                Text { text: qsTr("Hysteresis (slow down only after this many degrees less)"); color: Theme.muted; font.pixelSize: 13; Layout.fillWidth: true }
                NSlider { Layout.preferredWidth: 300; from: 0; to: 5; stepSize: 0.5; decimals: 1; suffix: " °C"; set: (page.cooling.settings || {}).hysteresis || 0
                    onPressedChanged: if (!pressed) backend.call("set_cooling", { hysteresis: value }) }
                Text { text: qsTr("Speed up at most (per second)"); color: Theme.muted; font.pixelSize: 13 }
                NSlider { Layout.preferredWidth: 300; from: 1; to: 30; stepSize: 1; suffix: " %"; set: (page.cooling.settings || {}).ramp_up || 8
                    onPressedChanged: if (!pressed) backend.call("set_cooling", { ramp_up: value }) }
                Text { text: qsTr("Slow down at most (per second)"); color: Theme.muted; font.pixelSize: 13 }
                NSlider { Layout.preferredWidth: 300; from: 0.5; to: 20; stepSize: 0.5; decimals: 1; suffix: " %"; set: (page.cooling.settings || {}).ramp_down || 3
                    onPressedChanged: if (!pressed) backend.call("set_cooling", { ramp_down: value }) }
                Column {
                    Layout.fillWidth: true; spacing: 2
                    Text { text: qsTr("Power when a curve's sensor fails"); color: Theme.muted; font.pixelSize: 13 }
                    Text { text: qsTr("Only for channels whose own sensor is missing. The pump never runs below 50 %.")
                        color: Theme.faint; font.pixelSize: 12; wrapMode: Text.WordWrap; width: parent.width }
                }
                NSlider { Layout.preferredWidth: 300; from: 30; to: 100; stepSize: 5; suffix: " %"
                    set: (page.cooling.settings || {}).failsafe_duty !== undefined ? page.cooling.settings.failsafe_duty : 100
                    onPressedChanged: if (!pressed) backend.call("set_cooling", { failsafe_duty: value }) }
                Text { text: qsTr("Sensor counts as failed after"); color: Theme.muted; font.pixelSize: 13 }
                NSlider { Layout.preferredWidth: 300; from: 3; to: 60; stepSize: 1; suffix: " s"
                    set: (page.cooling.settings || {}).sensor_timeout || 10
                    onPressedChanged: if (!pressed) backend.call("set_cooling", { sensor_timeout: value }) }
            }
        }
    }
}
