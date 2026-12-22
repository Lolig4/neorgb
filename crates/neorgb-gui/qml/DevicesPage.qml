import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

Flickable {
    id: page
    property var win
    readonly property var st: win.st
    readonly property var presets: st.presets || []
    contentHeight: col.implicitHeight + 56
    clip: true
    WheelScroll { flick: page }
    ScrollBar.vertical: ScrollBar {}

    function isFans(kind) { return /_fans?$/.test(kind || "") }     // devices that are only fans
    readonly property var hwNames: ({
        "auto": qsTr("Same as the global effect"), "rainbow_wave": qsTr("Rainbow wave"), "rainbow": qsTr("Rainbow"),
        "color_shift": qsTr("Colour shift"), "color_pulse": qsTr("Pulse"), "color_wave": qsTr("Colour wave"), "static": qsTr("Static"),
        "visor": "Visor", "marquee": qsTr("Marquee"), "blink": qsTr("Blink"), "sequential": qsTr("Sequential"), "off": qsTr("Off")
    })
    function effect(z) { return ((z.cfg && z.cfg.follow === false && z.cfg.spec) || (((st.config || {}).lighting || {}).global) || ({})).effect || "" }
    // light off and on again, whatever its effects are; a zone switched on follows the global effect if that shows anything
    function light(zones, on) {
        var all = effect({}) === "off" ? { follow: false, spec: { effect: "static" } } : { follow: true }
        zones.filter(function (z) { return (effect(z) !== "off") !== on || !!z.cfg.dark === on }).forEach(function (z) {
            backend.call("set_zone", Object.assign({ zone: z.id, dark: !on }, on ? all : { follow: false, spec: { effect: "off" } })) })
    }
    // What the source of a device stores, plus what NeoRGB knows of it from elsewhere: the
    // battery (under Power, at the top) and the firmware (under Device, at the bottom), so
    // every device shows them in the same place.
    function settingsOf(dev, charge) {
        var info = (st.settings || {})[dev.key], all = ((info || {}).settings || []).slice()
        var has = function (id) { return all.some(function (s) { return s.id === id }) }
        var top = []
        if (charge && !has("battery"))
            top.push({ id: "battery", name: charge.old ? "Battery, last known" : "Battery", type: "info",
                       value: charge.percent, unit: "%", group: "Power" })
        if (charge && !charge.old && !has("charging"))
            top.push({ id: "charging", name: "Charging", type: "info", value: charge.charging ? "Yes" : "No", group: "Power" })
        if (dev.firmware && !has("firmware"))
            all.push({ id: "firmware", name: "Firmware", type: "info", value: dev.firmware, group: "Device" })
        all = top.concat(all)
        if (!info && all.length === 0) return null
        var out = Object.assign({}, info || {})
        out.settings = all
        return out
    }
    // OpenRGB names the bus first ("HID: /dev/hidraw14", "I2C: ..."); the other sources give the
    // path alone, and the page shows every device the same way
    function shownPath(p) { return (p || "").replace(/^[A-Za-z0-9]+: /, "") }
    function devCfg(key) { return (((st.config || {}).devices || {})[key]) || ({}) }
    function chanCfg(key, ch) { return (devCfg(key).channels || {})[String(ch)] || ({}) }
    function items(key, ch) {
        var c = chanCfg(key, ch)
        if (c.items) return c.items
        return (c.segments || []).map(function (n) { return { name: n + " LEDs", leds: n, kind: c.kind || "linear" } })
    }
    function saveItems(key, ch, its, name) {
        var ring = its.length > 0 && its.every(function (i) { return i.kind === "ring" })
        var c = { items: its, segments: its.map(function (i) { return i.leds }), kind: ring ? "ring" : "linear",
                  name: name !== undefined ? name : (chanCfg(key, ch).name || "") }
        var chans = {}; chans[String(ch)] = c
        backend.call("set_device", { key: key, channels: chans })
    }
    property string addKind: "wled"
    readonly property bool haAdded: (st.devices || []).some(function (d) { return d.kind === "homeassistant" })
    function addHa() {
        if (!haUrlNew.text.trim() || !haTokenNew.text.trim()) return
        backend.call("add_homeassistant", { url: haUrlNew.text.trim(), token: haTokenNew.text.trim(), name: haNameNew.text.trim() })
    }
    // added: empty the form, the token must not stay in it
    onHaAddedChanged: if (haAdded) { haUrlNew.text = ""; haTokenNew.text = ""; haNameNew.text = ""; addKind = "wled" }
    property string addingHost: ""
    function addWled() {
        var h = wHost.text.trim()
        if (!h) return
        addingHost = h.replace(/^https?:\/\//, "").replace(/\/.*$/, "")
        backend.call("add_wled", { host: h, name: wName.text.trim() })
    }
    // the new device shows up in the list: empty the form
    Connections { target: page.st; function onDevicesChanged() {
        var d = page.st.devices || []
        for (var i = 0; i < d.length; i++) if (d[i].kind === "wled" && d[i].host === page.addingHost) { wHost.text = ""; wName.text = ""; page.addingHost = "" }
    } }
    function zoneFor(key, ch) { var z = st.zones || []; for (var i = 0; i < z.length; i++) if (z[i].id === key + "/ch" + ch) return z[i]; return null }

    ColumnLayout {
        id: col
        x: 28; y: 28
        width: page.width - 56
        spacing: Theme.gap

        Column {
            Text { text: qsTr("Devices"); color: Theme.text; font.pixelSize: 26; font.weight: Font.Bold }
            Text { text: qsTr("Lighting Nodes cannot detect what is connected. Enter here, per channel, what hangs on it and in which order.")
                color: Theme.muted; font.pixelSize: 13; wrapMode: Text.WordWrap; width: col.width }
        }

        Card {
            Layout.fillWidth: true
            title: qsTr("Add device")
            subtitle: page.addKind === "wled"
                      ? qsTr("IP address or host name of the WLED controller. NeoRGB sends it the effects over DDP.")
                      : qsTr("Room lights from Home Assistant that flash along with bright peaks on the screen. Create the access token in Home Assistant under Profile → Security.")
            Column {
                width: parent.width; spacing: 12
                Row {
                    spacing: 8
                    Chip { text: "WLED"; selected: page.addKind === "wled"; onClicked: page.addKind = "wled" }
                    Chip { visible: !page.haAdded; text: "Home Assistant"; selected: page.addKind === "homeassistant"; onClicked: page.addKind = "homeassistant" }
                }
                Row {
                    visible: page.addKind === "wled"
                    spacing: 10
                    TextField {
                        id: wHost
                        width: 240; height: 34
                        placeholderText: qsTr("e.g. 10.0.5.120"); placeholderTextColor: Theme.faint
                        color: Theme.text; font.pixelSize: 13
                        background: Rectangle { radius: 9; color: Theme.panel; border.color: wHost.activeFocus ? Theme.accent : Theme.line }
                        onAccepted: page.addWled()
                    }
                    TextField {
                        id: wName
                        width: 200; height: 34
                        placeholderText: qsTr("Name (optional)"); placeholderTextColor: Theme.faint
                        color: Theme.text; font.pixelSize: 13
                        background: Rectangle { radius: 9; color: Theme.panel; border.color: wName.activeFocus ? Theme.accent : Theme.line }
                        onAccepted: page.addWled()
                    }
                    NButton { text: qsTr("Add"); primary: true; enabled: wHost.text.trim().length > 0; onClicked: page.addWled() }
                }
                Flow {
                    visible: page.addKind === "homeassistant"
                    width: parent.width; spacing: 10
                    TextField {
                        id: haUrlNew
                        width: 260; height: 34
                        placeholderText: "http://homeassistant.local:8123"; placeholderTextColor: Theme.faint
                        color: Theme.text; font.pixelSize: 13
                        background: Rectangle { radius: 9; color: Theme.panel; border.color: haUrlNew.activeFocus ? Theme.accent : Theme.line }
                        onAccepted: page.addHa()
                    }
                    TextField {
                        id: haTokenNew
                        width: 260; height: 34
                        echoMode: TextInput.Password
                        placeholderText: qsTr("Long-lived access token"); placeholderTextColor: Theme.faint
                        color: Theme.text; font.pixelSize: 13
                        background: Rectangle { radius: 9; color: Theme.panel; border.color: haTokenNew.activeFocus ? Theme.accent : Theme.line }
                        onAccepted: page.addHa()
                    }
                    TextField {
                        id: haNameNew
                        width: 200; height: 34
                        placeholderText: qsTr("Name (optional)"); placeholderTextColor: Theme.faint
                        color: Theme.text; font.pixelSize: 13
                        background: Rectangle { radius: 9; color: Theme.panel; border.color: haNameNew.activeFocus ? Theme.accent : Theme.line }
                        onAccepted: page.addHa()
                    }
                    NButton { text: qsTr("Add"); primary: true
                        enabled: haUrlNew.text.trim().length > 0 && haTokenNew.text.trim().length > 0; onClicked: page.addHa() }
                }
                Text {
                    visible: page.addKind === "homeassistant"
                    width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
                    text: qsTr("Only http:// on the home network, that keeps the delay short. The token stays in the service; the app never sees it again.")
                }
            }
        }

        Repeater {
            model: st.devices || []
            Card {
                id: dc
                property var dev: modelData
                property bool off: dev.status === "disabled"
                readonly property var charge: win.battery(dev.key)
                readonly property var zones: (page.st.zones || []).filter(function (z) { return z.device === dc.dev.key })
                readonly property bool lit: zones.some(function (z) { return page.effect(z) !== "off" })
                Layout.fillWidth: true
                opacity: off ? 0.6 : 1
                title: qsTr(dev.name)
                subtitle: off ? qsTr("Excluded: NeoRGB does not touch this device")
                              : [page.shownPath(dev.path),
                                 (dev.status !== "ok" && !page.isFans(dev.kind)) ? qsTr(dev.status) + (dev.error ? ": " + qsTr(dev.error) : "") : ""]
                                .filter(function (x) { return x.length > 0 }).join(" · ")
                header: [
                    NButton { visible: dc.dev.key !== "openrgb" && dc.dev.kind !== "homeassistant"; text: dc.off ? qsTr("Include again") : qsTr("Exclude"); primary: dc.off; danger: !dc.off
                        onClicked: backend.call("set_device", { key: dc.dev.key, disabled: !dc.off, name: dc.dev.name, kind: dc.dev.kind }) },
                    Rectangle { width: 10; height: 10; radius: 5; anchors.verticalCenter: parent.verticalCenter
                        color: dc.off ? Theme.faint : (dc.dev.status === "ok" ? Theme.good : (dc.dev.status === "starting" ? Theme.warn : Theme.bad)) }
                ]

                Column {
                    width: parent.width; spacing: 14
                    Text { visible: dc.off; width: parent.width; wrapMode: Text.WordWrap; color: Theme.muted; font.pixelSize: 13
                        text: dc.dev.kind === "commander_core"
                              ? qsTr("The AIO then runs fans and pump on its stored curve. The setting survives restarts.")
                              : qsTr("The device keeps its own lighting. The setting survives restarts.") }
                    Loader {
                        visible: !dc.off; active: !dc.off
                        width: parent.width
                        property var dev: dc.dev
                        sourceComponent: dc.dev.kind === "lighting_node" ? lnC : (dc.dev.kind === "commander_core" ? ccC : (dc.dev.kind === "wled" ? wledC : dc.dev.kind === "homeassistant" ? haC : (page.isFans(dc.dev.kind) ? fanC : (!!(st.settings || {})[dc.dev.key] && dc.dev.kind !== "openrgb" ? null : otherC))))
                    }
                    NSwitch {
                        visible: !dc.off && dc.zones.length > 0
                        text: qsTr("Light"); checked: dc.lit
                        onToggled: page.light(dc.zones, checked)
                    }
                    Loader {
                        readonly property var info: page.settingsOf(dc.dev, dc.charge)
                        visible: active; active: !dc.off && !!info
                        width: parent.width
                        sourceComponent: DeviceSettings { key: dc.dev.key; driven: dc.zones.length > 0; device: page.settingsOf(dc.dev, dc.charge) || ({}) }
                    }
                    Column {
                        visible: !dc.off && (dc.dev.fans || []).length > 0
                        width: parent.width; spacing: 4
                        NSwitch { text: qsTr("Let NeoRGB control the fans"); checked: page.devCfg(dc.dev.key).fan_control !== false
                            onToggled: backend.call("set_device", { key: dc.dev.key, fan_control: checked, restart: false }) }
                        Text { width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
                            text: dc.dev.kind === "commander_core"
                                  ? qsTr("Off: the AIO runs its stored curve. Speeds stay visible under “Cooling”.")
                                  : dc.dev.kind === "amdgpu_fan" || dc.dev.kind === "nvidia_fan" ? qsTr("Off: the graphics card controls itself. Speeds stay visible under “Cooling”.")
                                  : qsTr("Off: the BIOS is in control. Speeds stay visible under “Cooling”.") }
                    }
                    RowLayout {        // the last row, with "Read again" in the corner of the card
                        id: foot
                        readonly property bool dims: (dc.dev.zones || []).length > 0
                        readonly property bool reads: !!page.settingsOf(dc.dev, dc.charge)
                        visible: !dc.off && (dims || reads)
                        width: parent.width; spacing: 24
                        Text { visible: foot.dims; text: qsTr("Minimum brightness"); color: Theme.muted; font.pixelSize: 13 }
                        NSlider { visible: foot.dims; Layout.fillWidth: true; Layout.maximumWidth: 560; from: 0; to: 100; suffix: " %"; set: page.devCfg(dc.dev.key).min_brightness || 0
                            onPressedChanged: if (!pressed) backend.call("set_device", { key: dc.dev.key, min_brightness: Math.round(value), restart: false }) }
                        Item { Layout.fillWidth: true }
                        NButton { visible: foot.reads; text: qsTr("Read again"); onClicked: backend.call("set_setting", { key: dc.dev.key, reload: true }) }
                    }
                }
            }
        }
    }

    // ------------------------------------------------------ Lighting Node
    Component {
        id: lnC
        Column {
            spacing: 16
            Repeater {
                model: dev.channels || 0
                Rectangle {
                    id: chBox
                    property int ch: index
                    property var its: page.items(dev.key, ch)
                    property bool testing: !!dev.test && dev.test.ch === ch
                    property var testPreset: pre.currentIndex < page.presets.length ? page.presets[pre.currentIndex] : { name: cnt.value + " LEDs", leds: cnt.value, kind: "linear" }
                    property int total: its.reduce(function (a, b) { return a + b.leds }, 0)
                    width: parent.width
                    height: chCol.implicitHeight + 28
                    radius: 12; color: Theme.panel; border.color: Theme.line
                    Column {
                        id: chCol
                        x: 14; y: 14; width: parent.width - 28; spacing: 10
                        RowLayout {
                            width: parent.width
                            Text { text: qsTr("Channel %1").arg(chBox.ch + 1); color: Theme.text; font.pixelSize: 14; font.weight: Font.DemiBold }
                            Text { text: chBox.total + " LEDs"; color: chBox.total > 204 ? Theme.bad : Theme.accent; font.pixelSize: 13 }
                            Item { Layout.fillWidth: true }
                            NButton { text: chBox.testing ? qsTr("Stop counting") : qsTr("Count LEDs"); primary: !chBox.its.length && !chBox.testing
                                onClicked: backend.call("led_test", { key: dev.key, ch: chBox.ch, block: chBox.testPreset.leds, on: !chBox.testing }) }
                            NButton { text: qsTr("Flash"); enabled: page.zoneFor(dev.key, chBox.ch) !== null
                                onClicked: backend.call("identify", { zone: dev.key + "/ch" + chBox.ch }) }
                            NButton { text: qsTr("Clear"); danger: true; enabled: chBox.its.length > 0; onClicked: page.saveItems(dev.key, chBox.ch, []) }
                        }
                        Rectangle {
                            visible: chBox.testing
                            width: parent.width; height: tcol.implicitHeight + 24
                            radius: 10; color: Theme.card; border.color: Theme.accent
                            Column {
                                id: tcol
                                x: 12; y: 12; width: parent.width - 24; spacing: 10
                                Text { width: parent.width; wrapMode: Text.WordWrap; color: Theme.text; font.pixelSize: 13
                                    text: qsTr("Each part on this channel now lights up in its own colour (%1 LEDs each, type from the list above). Look into the case and count the colours in this order:").arg(dev.test ? dev.test.block : 10) }
                                Row {
                                    spacing: 10
                                    Repeater {
                                        model: [["#ff0000", qsTr("Red")], ["#00ff00", qsTr("Green")], ["#003cff", qsTr("Blue")], ["#ffc800", qsTr("Yellow")], ["#dc00ff", qsTr("Purple")], ["#00e6e6", qsTr("Cyan")], ["#ffffff", qsTr("White")], ["#ff5000", qsTr("Orange")]]
                                        Column {
                                            spacing: 4
                                            Rectangle { width: 46; height: 14; radius: 7; color: modelData[0]; anchors.horizontalCenter: parent.horizontalCenter }
                                            Text { text: (index + 1) + ". " + modelData[1]; color: Theme.muted; font.pixelSize: 11; anchors.horizontalCenter: parent.horizontalCenter }
                                        }
                                    }
                                }
                                Text { width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
                                    text: qsTr("Whatever stays dark or keeps its old colours is not on this channel. If a colour only shows on half a part, pick another type above and count again.") }
                                Row {
                                    spacing: 6
                                    Text { text: qsTr("I see:"); color: Theme.text; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter }
                                    Repeater {
                                        model: 8
                                        NButton { text: (index + 1) === 1 ? qsTr("1 colour") : (index + 1) + ""; onClicked: {
                                            var a = []; for (var i = 0; i <= index; i++) a.push({ name: chBox.testPreset.name, leds: chBox.testPreset.leds, kind: chBox.testPreset.kind })
                                            page.saveItems(dev.key, chBox.ch, a) } }
                                    }
                                    NButton { text: qsTr("nothing"); danger: true; onClicked: backend.call("led_test", { key: dev.key, ch: chBox.ch, on: false }) }
                                }
                            }
                        }
                        LedPreview {
                            width: parent.width
                            visible: page.zoneFor(dev.key, chBox.ch) !== null && !chBox.testing
                            property var zn: page.zoneFor(dev.key, chBox.ch)
                            hex: zn ? (win.frame[zn.id] || "") : ""
                            kind: zn ? zn.kind : "linear"; segments: zn ? zn.segments : []; leds: zn ? zn.leds : 0
                        }
                        Flow {
                            width: parent.width; spacing: 8
                            Repeater {
                                model: chBox.its
                                Rectangle {
                                    height: 30; radius: 15; width: lab.implicitWidth + 44
                                    color: Theme.card; border.color: Theme.line
                                    Text { id: lab; x: 12; anchors.verticalCenter: parent.verticalCenter; text: (index + 1) + ". " + qsTr(modelData.name); color: Theme.text; font.pixelSize: 12 }
                                    Text { anchors.right: parent.right; anchors.rightMargin: 10; anchors.verticalCenter: parent.verticalCenter; text: "×"; color: Theme.muted; font.pixelSize: 16
                                        MouseArea { anchors.fill: parent; anchors.margins: -6; cursorShape: Qt.PointingHandCursor
                                            onClicked: { var a = chBox.its.slice(); a.splice(index, 1); page.saveItems(dev.key, chBox.ch, a) } } }
                                }
                            }
                            Text { visible: !chBox.its.length; text: qsTr("Nothing entered: the hub keeps its own lighting"); color: Theme.faint; font.pixelSize: 12; height: 30; verticalAlignment: Text.AlignVCenter }
                        }
                        Row {
                            spacing: 8
                            NCombo { id: pre; width: 340; model: page.presets.map(function (p) { return { name: qsTr(p.name) } }).concat([{ name: qsTr("Custom count…") }]); textRole: "name" }
                            SpinBox {
                                id: cnt
                                visible: pre.currentIndex === page.presets.length
                                from: 1; to: 204; value: 10; editable: true
                                height: 34
                                palette.text: Theme.text; palette.base: Theme.panel; palette.button: Theme.card; palette.buttonText: Theme.text
                            }
                            NButton { text: qsTr("Add"); primary: true; onClicked: {
                                var p = pre.currentIndex < page.presets.length ? page.presets[pre.currentIndex] : { name: cnt.value + " LEDs", leds: cnt.value, kind: "linear" }
                                var a = chBox.its.slice(); a.push({ name: p.name, leds: p.leds, kind: p.kind }); page.saveItems(dev.key, chBox.ch, a) } }
                        }
                    }
                }
            }
            Row {
                spacing: 12
                Text { text: qsTr("When NeoRGB is not running:"); color: Theme.muted; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter }
                NCombo {
                    width: 260
                    property var keys: st.hw_effects || []
                    model: keys.map(function (k) { return { name: page.hwNames[k] || k } }); textRole: "name"
                    currentIndex: keys.indexOf(page.devCfg(dev.key).hw_effect || "auto")
                    onActivated: function (i) { backend.call("set_device", { key: dev.key, hw_effect: keys[i], restart: false }) }
                }
            }
        }
    }

    // ------------------------------------------------------ Commander CORE
    Component {
        id: ccC
        Column {
            spacing: 10
            Text { text: qsTr("The Commander CORE reports the connected fans and the pump itself."); color: Theme.muted; font.pixelSize: 13 }
            Repeater {
                model: dev.detected || []
                Row {
                    spacing: 12
                    property var names: [qsTr("Pump"), qsTr("Fan %1").arg(1), qsTr("Fan %1").arg(2), qsTr("Fan %1").arg(3), qsTr("Fan %1").arg(4), qsTr("Fan %1").arg(5), qsTr("Fan %1").arg(6)]
                    property var over: (page.devCfg(dev.key).ports || {})[String(index)]
                    Text { text: names[index]; color: Theme.text; font.pixelSize: 13; width: 90; anchors.verticalCenter: parent.verticalCenter }
                    Text { text: modelData ? qsTr("%1 LEDs detected").arg(modelData) : qsTr("nothing detected"); color: modelData ? Theme.muted : Theme.faint; font.pixelSize: 13; width: 160; anchors.verticalCenter: parent.verticalCenter }
                    NCombo {
                        width: 220
                        visible: index > 0
                        property var opts: [-1, 0, 4, 8, 10, 12, 16, 34]
                        model: opts.map(function (n) { return { name: n < 0 ? qsTr("automatic") : (n === 0 ? qsTr("off") : n + " LEDs") } }); textRole: "name"
                        currentIndex: parent.over === undefined || parent.over === null ? 0 : opts.indexOf(parent.over)
                        onActivated: function (i) { var p = {}; p[String(index)] = opts[i] < 0 ? null : opts[i]; backend.call("set_device", { key: dev.key, ports: p }) }
                    }
                }
            }
        }
    }

    // ------------------------------------------------- mainboard / GPU fans
    Component {
        id: fanC
        Column {
            spacing: 8
            Text { width: parent.width; wrapMode: Text.WordWrap; color: Theme.muted; font.pixelSize: 13
                text: qsTr("%1 fans · set them up under “Cooling”.").arg((dev.fans || []).length) + " " + (dev.kind === "hwmon_fans"
                      ? qsTr("Headers show up once a fan has spun on them. When NeoRGB stops, the BIOS takes over again.")
                      : dev.kind === "amdgpu_fan" ? qsTr("Newer cards (RDNA 3 and 4) can run a curve in the card itself: switch it on at the fan under “Cooling”.") : "") }
            Text { visible: !!dev.error; width: parent.width; wrapMode: Text.WordWrap; color: Theme.warn; font.pixelSize: 13; text: qsTr(dev.error || "") }
            Row {
                visible: !!dev.fix_cmd
                spacing: 10
                Rectangle {
                    width: cmdText.implicitWidth + 24; height: 34; radius: 8
                    color: Theme.panel; border.color: Theme.line
                    TextEdit { id: cmdText; anchors.centerIn: parent; text: dev.fix_cmd || ""; readOnly: true; selectByMouse: true
                        color: Theme.text; selectionColor: Theme.accent; font.family: "monospace"; font.pixelSize: 13 }
                }
                NButton { text: qsTr("Copy"); onClicked: backend.copyText(dev.fix_cmd) }
            }
        }
    }

    // ---------------------------------------------------------------- Home Assistant
    Component {
        id: haC
        Column {
            id: ha
            spacing: 10
            readonly property var cfg: ((page.st.config || {}).homeassistant) || ({})
            readonly property var live: page.st.ha || ({})
            readonly property var test: live.test || null
            function save() {
                var p = { entities: haEnt.text }
                if (haToken.text.trim().length > 0) p.token = haToken.text
                backend.call("set_homeassistant", p)
                haToken.text = ""
            }
            Text { width: parent.width; wrapMode: Text.WordWrap; font.pixelSize: 13
                color: dev.status === "offline" ? Theme.bad : Theme.muted
                text: dev.status === "offline" ? qsTr("Not reachable, NeoRGB tries again every 30 s.")
                    : qsTr("When the screen briefly gets very bright (strobes, light beams in rave videos), NeoRGB switches these lights along. Afterwards they get their old state back.") }
            Row {
                spacing: 10
                TextField {
                    id: haRename
                    width: 220; height: 34
                    text: dev.name; color: Theme.text; font.pixelSize: 13
                    background: Rectangle { radius: 9; color: Theme.panel; border.color: haRename.activeFocus ? Theme.accent : Theme.line }
                    onEditingFinished: if (text.trim() !== dev.name) backend.call("set_homeassistant", { name: text.trim() })
                }
                NButton { text: qsTr("Open Home Assistant"); onClicked: Qt.openUrlExternally(dev.path) }
                NButton { text: qsTr("Remove"); danger: true; onClicked: backend.call("remove_homeassistant", {}) }
            }
            NSwitch { text: qsTr("Room lights flash with the screen"); checked: !!ha.cfg.enabled
                enabled: (ha.cfg.entities || []).length > 0
                onToggled: backend.call("set_homeassistant", { enabled: checked }) }
            GridLayout {
                width: parent.width; columns: 2; columnSpacing: 24; rowSpacing: 8
                Text { text: qsTr("Lights"); color: Theme.muted; font.pixelSize: 13 }
                TextField {
                    id: haEnt
                    Layout.fillWidth: true; Layout.preferredHeight: 34
                    text: (ha.cfg.entities || []).join(", ")
                    placeholderText: "switch.licht_1, light.decke"; placeholderTextColor: Theme.faint
                    color: Theme.text; font.pixelSize: 13
                    background: Rectangle { radius: 9; color: Theme.panel; border.color: haEnt.activeFocus ? Theme.accent : Theme.line }
                    onAccepted: ha.save()
                }
                Text { text: qsTr("Threshold"); color: Theme.muted; font.pixelSize: 13 }
                NSlider { Layout.fillWidth: true; from: 5; to: 100; stepSize: 1; suffix: " %"; set: ha.cfg.threshold || 54
                    onPressedChanged: if (!pressed) backend.call("set_homeassistant", { threshold: value }) }
                Text { text: qsTr("Flashes per second at most"); color: Theme.muted; font.pixelSize: 13 }
                NSlider { Layout.fillWidth: true; from: 1; to: 20; stepSize: 1; set: ha.cfg.max_rate || 10
                    onPressedChanged: if (!pressed) backend.call("set_homeassistant", { max_rate: value }) }
                Text { text: qsTr("New token"); color: Theme.muted; font.pixelSize: 13 }
                TextField {
                    id: haToken
                    Layout.fillWidth: true; Layout.preferredHeight: 34
                    echoMode: TextInput.Password
                    placeholderText: qsTr("stored, enter a new one to change it"); placeholderTextColor: Theme.faint
                    color: Theme.text; font.pixelSize: 13
                    background: Rectangle { radius: 9; color: Theme.panel; border.color: haToken.activeFocus ? Theme.accent : Theme.line }
                    onAccepted: ha.save()
                }
            }
            Text { width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
                text: qsTr("Relays and lamps switch very often this way; not every light takes that for long.") }
            Row {
                spacing: 10
                NButton { text: qsTr("Save"); primary: true; onClicked: ha.save() }
                NButton { text: qsTr("Test connection")
                    onClicked: backend.call("test_homeassistant", { token: haToken.text, entities: haEnt.text }) }
            }
            Text {
                visible: !!ha.test
                width: parent.width; wrapMode: Text.WordWrap; font.pixelSize: 12
                color: ha.test && ha.test.ok ? Theme.muted : Theme.bad
                text: !ha.test ? "" : !ha.test.ok ? qsTr(ha.test.error || "")
                    : qsTr("Connected") + " · " + Object.keys(ha.test.entities || {}).map(function (k) {
                          var e = ha.test.entities[k]
                          return e.state === "missing" ? qsTr("%1 does not exist").arg(k) : e.name + " (" + e.state + ")" }).join(", ")
            }
            Row {
                visible: !!ha.live.active
                spacing: 10
                Rectangle {
                    width: 160; height: 8; radius: 4; color: Theme.line; anchors.verticalCenter: parent.verticalCenter
                    Rectangle { width: parent.width * Math.min(1, ha.live.level || 0); height: parent.height; radius: 4
                        color: ha.live.on ? "#ffffff" : Theme.accent }
                    Rectangle { x: parent.width * (ha.cfg.threshold || 54) / 100 - 1; y: -3; width: 2; height: 14; color: Theme.text }
                }
                Text { color: Theme.muted; font.pixelSize: 12
                    text: qsTr("Picture %1 % · light %2 · %3 flashes").arg(Math.round((ha.live.level || 0) * 100))
                          .arg(ha.live.on ? qsTr("on") : qsTr("off")).arg(ha.live.flashes || 0) }
            }
            Text {
                visible: !!ha.live.active
                text: qsTr("Flashes only on short peaks above the threshold. Long bright stretches leave the light off.")
                color: Theme.faint; font.pixelSize: 12; width: parent.width; wrapMode: Text.WordWrap
            }
            Text {
                visible: !!ha.live.screen_error
                width: parent.width; wrapMode: Text.WordWrap; color: Theme.bad; font.pixelSize: 12
                text: qsTr(ha.live.screen_error || "")
            }
        }
    }

    // ---------------------------------------------------------------- WLED
    Component {
        id: wledC
        Column {
            spacing: 10
            Text { width: parent.width; wrapMode: Text.WordWrap; font.pixelSize: 13
                color: dev.status === "ok" ? Theme.muted : Theme.bad
                text: dev.status === "ok"
                      ? qsTr("WLED over the network · %1 LEDs. When NeoRGB is not running, WLED shows its own effect again after a few seconds.").arg(dev.leds)
                      : qsTr("Not reachable, NeoRGB retries every 10 s.") + (dev.error ? " (" + qsTr(dev.error) + ")" : "") }
            Row {
                spacing: 10
                TextField {
                    id: wRename
                    width: 220; height: 34
                    text: dev.name; color: Theme.text; font.pixelSize: 13
                    background: Rectangle { radius: 9; color: Theme.panel; border.color: wRename.activeFocus ? Theme.accent : Theme.line }
                    onEditingFinished: if (text.trim() !== dev.name) backend.call("rename_wled", { key: dev.key, name: text.trim() })
                }
                NButton {
                    readonly property var zone: (page.st.zones || []).find(function (z) { return z.id === (dev.zones || [])[0] }) || null
                    readonly property var chain: (page.devCfg(dev.key).chains || {})["0"] || (zone && zone.preset) || []
                    visible: (dev.zones || []).length > 0
                    text: chain.length > 1 ? qsTr("%1 parts · edit layout").arg(chain.length) : qsTr("Edit layout")
                    onClicked: page.win.openHeaderLayout(dev.zones[0])
                }
                NButton { text: qsTr("Open WLED interface"); onClicked: Qt.openUrlExternally(dev.path) }
                NButton { text: qsTr("Remove"); danger: true; onClicked: backend.call("remove_wled", { key: dev.key }) }
            }
            // own segments by LED address, e.g. one per edge of the monitor
            Column {
                id: wseg
                visible: dev.status === "ok" && dev.leds > 1 && (dev.zones || []).length > 0
                width: parent.width; spacing: 8
                readonly property var segs: dev.segs || []
                readonly property var starts: { var o = [], a = 0; for (var i = 0; i < segs.length; i++) { o.push(a); a += segs[i] } return o }
                readonly property bool own: (dev.split || []).length > 0
                Item { width: 1; height: 4 }
                SectionLabel { text: qsTr("Segments") }
                Text { width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
                    text: qsTr("Splits the strip into sections by LED address, e.g. one per edge of the monitor. Each section can be placed on its own in the screen layout. The first LED has address 0.") }
                Row {
                    spacing: 10
                    Text { text: qsTr("First LED of each segment"); color: Theme.muted; font.pixelSize: 13; anchors.verticalCenter: parent.verticalCenter }
                    TextField {
                        id: segF
                        width: 260; height: 34
                        text: wseg.starts.join(", ")
                        placeholderText: "0, 45, 90"; placeholderTextColor: Theme.faint
                        color: Theme.text; font.pixelSize: 13
                        background: Rectangle { radius: 9; color: Theme.panel; border.color: segF.activeFocus ? Theme.accent : Theme.line }
                        validator: RegularExpressionValidator { regularExpression: /[0-9 ,;]*/ }
                        onAccepted: segApply.clicked()
                    }
                    NButton { id: segApply; text: qsTr("Apply"); primary: true
                        onClicked: {
                            var v = segF.text.split(/[ ,;]+/).map(function (x) { return parseInt(x) })
                                         .filter(function (x) { return x > 0 && x < dev.leds })
                            backend.call("set_device", { key: dev.key, split: v })
                        } }
                    NButton { visible: wseg.own; text: qsTr("Use WLED's segments")
                        onClicked: backend.call("set_device", { key: dev.key, split: [] }) }
                }
                Flow {
                    width: parent.width; spacing: 8
                    Repeater {
                        model: wseg.segs
                        Chip {
                            readonly property int first: wseg.starts[index]
                            text: qsTr("%1: LED %2–%3").arg(index + 1).arg(first).arg(first + modelData - 1)
                            onClicked: {
                                var l = []; for (var i = 0; i < modelData; i++) l.push(first + i)
                                backend.call("identify", { zone: dev.zones[0], leds: l, seconds: 4 })
                            }
                        }
                    }
                }
                Text { width: parent.width; wrapMode: Text.WordWrap; font.pixelSize: 12
                    readonly property bool fromWled: !wseg.own && (dev.wled_segs || []).length > 1
                    color: fromWled ? Theme.warn : Theme.faint
                    text: (wseg.segs.length > 1 ? qsTr("Click a segment to light it white for 4 s.") + " " : "")
                        + (wseg.own ? qsTr("Own split, stored in NeoRGB. It stays when WLED restarts.")
                        : fromWled ? qsTr("These segments come from WLED. If they are not saved there, they are gone after WLED restarts. “Apply” stores them in NeoRGB.")
                        : qsTr("No split yet. Enter the start addresses and click “Apply”.")) }
            }
        }
    }

    Component {
        id: otherC
        Column {
            spacing: 10
            Text { text: qsTr("Connected through OpenRGB · %1").arg(page.shownPath(dev.path)); color: Theme.muted; font.pixelSize: 13; width: parent.width; elide: Text.ElideRight }
            Repeater {
                model: (page.st.zones || []).filter(function (z) { return z.device === dev.key && !!z.keyboard })
                Row {
                    spacing: 12
                    NButton { text: qsTr("Set up keyboard …"); primary: true; onClicked: page.win.openKeyboard(modelData.id, 3) }
                    Text { anchors.verticalCenter: parent.verticalCenter; color: Theme.faint; font.pixelSize: 12
                        text: qsTr("Arranges the LEDs like the real keys, for the screen effect and gradients.")
                        width: Math.max(0, parent.parent.width - x); wrapMode: Text.WordWrap; maximumLineCount: 2; elide: Text.ElideRight }
                }
            }
            Repeater {
                model: dev.orgb_zones || []
                Row {
                    id: zrow
                    spacing: 12
                    // the parts set up under Lighting may use at most this count
                    readonly property var zone: (page.st.zones || []).find(function (z) { return z.id === dev.key + "/z" + modelData.index }) || null
                    readonly property var chain: ((page.devCfg(dev.key).chains || {})[String(modelData.index)]) || (zone && zone.preset) || []
                    Text { text: qsTr(modelData.name); color: Theme.text; font.pixelSize: 13; width: 220; anchors.verticalCenter: parent.verticalCenter; elide: Text.ElideRight }
                    Text { text: modelData.count + " LEDs"; color: modelData.count ? Theme.muted : Theme.faint; font.pixelSize: 13; width: 80; anchors.verticalCenter: parent.verticalCenter }
                    NButton { visible: zrow.chain.length > 0; text: zrow.chain.length === 1 ? qsTr("Edit layout") : qsTr("%1 parts · edit layout").arg(zrow.chain.length); onClicked: page.win.openHeaderLayout(dev.key + "/z" + modelData.index) }
                    SpinBox {
                        id: zs
                        visible: modelData.max > modelData.min
                        from: modelData.min; to: Math.min(modelData.max, 300); value: modelData.count; editable: true
                        height: 34
                        palette.text: Theme.text; palette.base: Theme.panel; palette.button: Theme.card; palette.buttonText: Theme.text
                        // the first LEDs light green and all others go dark until „Übernehmen“;
                        // back at the stored count the effects run again
                        function test() {
                            backend.call("count_test", value === modelData.count ? {} : { key: dev.key, zone: modelData.index, count: value })
                        }
                        onValueModified: test()
                        // a typed number counts at once, not only after Enter: for the LEDs and for + and -
                        contentItem: TextInput {
                            z: 2
                            text: zs.displayText
                            font: zs.font; color: Theme.text
                            selectionColor: Theme.accent; selectedTextColor: Theme.bg; selectByMouse: true
                            horizontalAlignment: Qt.AlignHCenter; verticalAlignment: Qt.AlignVCenter
                            readOnly: !zs.editable; validator: zs.validator; inputMethodHints: Qt.ImhDigitsOnly
                            onTextEdited: {
                                var n = parseInt(text)
                                if (isNaN(n)) return
                                n = Math.max(zs.from, Math.min(zs.to, n))
                                if (n !== zs.value) { zs.value = n; zs.test() }
                            }
                        }
                    }
                    NButton { visible: zs.visible; text: qsTr("Apply"); enabled: zs.value !== modelData.count
                        onClicked: backend.call("set_orgb_zone", { key: dev.key, zone: modelData.index, size: zs.value }) }
                }
            }
            // once below the headers: in the rows it ran out of the card
            Text { width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
                visible: (dev.orgb_zones || []).some(function (z) { return z.max > z.min && z.count === 0 })
                text: qsTr("ARGB header: enter the number of LEDs, then add the parts under Lighting with the pencil") }
        }
    }
}
