import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

Flickable {
    id: page
    property var win
    readonly property var st: win.st
    readonly property var lighting: (st.config || {}).lighting || ({})
    property string target: ""          // "" = global, otherwise a zone id
    contentHeight: col.implicitHeight + 56
    clip: true
    WheelScroll { flick: page }
    ScrollBar.vertical: ScrollBar {}

    function zoneById(id) { var z = st.zones || []; for (var i = 0; i < z.length; i++) if (z[i].id === id) return z[i]; return null }
    readonly property var tzone: target ? zoneById(target) : null
    readonly property bool own: tzone !== null && tzone.cfg && tzone.cfg.follow === false
    readonly property var spec: own && tzone.cfg.spec ? tzone.cfg.spec : (lighting.global || ({}))
    // some devices store what they get and run effects of their own: those are offered instead
    readonly property bool onDevice: tzone !== null && !!tzone.effects && own
    readonly property var effects: (onDevice ? tzone.effects : st.effects) || ({})
    readonly property var tdevice: tzone ? (st.devices || []).find(function (d) { return d.key === tzone.device }) || null : null
    // a device whose zones run one effect together, or one each with a tab per zone
    readonly property bool separable: tdevice !== null && tdevice.apart !== undefined && (own || tdevice.apart)
    readonly property bool zoneTabs: separable && tdevice.apart
    // both zones start with the effect shown, whichever way it is switched
    function workTogether(on) {
        var same = Object.assign({}, spec), d = tdevice
        delete same.by_effect
        if (!tzone.effects[same.effect]) same = { effect: "static" }     // it followed one of the others
        d.orgb_zones.forEach(function (z) {
            backend.call("set_zone", { zone: d.key + "/z" + z.index, follow: false, spec: same })
        })
        target = d.zones[0]             // the one that stays when they become one
        backend.call("set_device", { key: d.key, apart: !on })
    }
    readonly property var params: (effects[spec.effect] || { params: [] }).params
    readonly property bool editable: target === "" || own

    // zones whose effect (their own or the global one) takes its colours from a placed spot
    function effSpec(z) { return z.cfg && z.cfg.follow === false && z.cfg.spec ? z.cfg.spec : (lighting.global || ({})) }
    readonly property var layoutZones: (st.zones || []).filter(function (z) {
        var s = effSpec(z); return !z.effects && s.effect === "screen" && s.screen_area === "layout" })

    function sameSpec(a, b) {
        var ka = Object.keys(a).filter(function (k) { return k !== "by_effect" }).sort()
        var kb = Object.keys(b).filter(function (k) { return k !== "by_effect" }).sort()
        if (ka.join() !== kb.join()) return false
        for (var i = 0; i < ka.length; i++) if (JSON.stringify(a[ka[i]]) !== JSON.stringify(b[ka[i]])) return false
        return true
    }
    function has(p) { return params.indexOf(p) >= 0 }
    function apply(patch) {
        if (target === "") backend.call("set_global", { spec: patch })
        else backend.call("set_zone", { zone: target, follow: false, spec: patch })
    }
    readonly property var saved: ((lighting.saved || {})[target || "global"]) || []
    // effects that need to know where the LEDs sit (only the screen so far) get a tab of their own
    function layoutEffect(id) { return !!(effects[id] || {}).layout }
    property string effTab: ""          // "" follows the chosen effect
    readonly property string shownTab: effTab || (layoutEffect(spec.effect) ? "layout" : "normal")
    onTargetChanged: effTab = ""
    function tabEffects(tab) {
        return ((onDevice ? tzone : st).effect_order || Object.keys(effects)).filter(function (id) { return layoutEffect(id) === (tab === "layout") })
    }
    // another tab runs its first effect at once: no settings of the other tab left showing
    function showTab(tab) {
        effTab = tab
        var ids = tabEffects(tab)
        if (ids.length && layoutEffect(spec.effect) !== (tab === "layout")) apply({ effect: ids[0] })
    }
    // what the pencil on a zone sets up: how its LEDs lie, or a keyboard's keys
    function layoutKind(z) {
        if (z.keyboard) return "keys"
        if (z.effects) return ""            // its effects know where the LEDs are
        if (z.preset) return "header"       // a pump head and the like: its grid is there as a part
        var d = (st.devices || []).find(function (x) { return x.key === z.device }), m = z.id.match(/\/z(\d+)$/)
        var oz = d && m ? (d.orgb_zones || []).find(function (o) { return o.index === parseInt(m[1]) }) : null
        return oz && (oz.max > oz.min || z.leds > 1 || d.kind === "wled") ? "header" : ""
    }
    // nobody has said yet how its LEDs lie, and the device does not either
    function noLayout(z) {
        return layoutKind(z) === "keys" ? !(z.keys || []).some(function (k) { return !!k }) : !(z.parts || []).length
    }
    function editLayout(z) {
        if (layoutKind(z) === "keys") win.openKeyboard(z.id, 2)
        else headerLayout.openFor(z.id)
    }
    HeaderLayout { id: headerLayout; win: page.win; parent: Overlay.overlay }
    ScreenPlacement { id: placement; win: page.win; parent: Overlay.overlay }
    Connections {
        target: page.win
        function onHeaderLayoutWanted(zone) { headerLayout.openFor(zone) }
    }
    function colorsWanted() { return has("colors1") ? 1 : (has("colors2") ? 2 : (has("colors") ? 6 : 0)) }

    ColorPicker {
        id: picker
        property int idx: 0
        property string field: "colors"
        parent: Overlay.overlay
        x: (parent.width - width) / 2; y: (parent.height - height) / 2
        onPicked: function (c) {
            var hex = c.toString()
            if (field === "background") { page.apply({ background: hex }); return }
            var cs = (page.spec.colors || []).slice()
            cs[idx] = hex
            page.apply({ colors: cs })
        }
    }

    ColumnLayout {
        id: col
        x: 28; y: 28
        width: page.width - 56
        spacing: Theme.gap

        RowLayout {
            Layout.fillWidth: true
            Column {
                Layout.fillWidth: true
                Text { text: qsTr("Lighting"); color: Theme.text; font.pixelSize: 26; font.weight: Font.Bold }
                Text { text: qsTr("One effect for everything, or separate effects per zone."); color: Theme.muted; font.pixelSize: 13 }
            }
            Text { text: qsTr("Overall brightness"); color: Theme.muted; font.pixelSize: 13 }
            NSlider { Layout.preferredWidth: 260; from: 0; to: 100; suffix: " %"; set: page.lighting.dark ? 0 : page.lighting.brightness || 0
                onMoved: backend.call("set_brightness", { value: value }) }
        }

        // ----------------------------------------------------------- profiles
        Card {
            Layout.fillWidth: true
            title: qsTr("Profiles")
            subtitle: qsTr("A profile stores the effects of all zones at once")
            Column {
                width: parent.width
                spacing: 8
                Flow {
                    width: parent.width; spacing: 8
                    Repeater {
                        model: page.lighting.profiles || []
                        Chip { text: qsTr(modelData.name); selected: st.active_profile === modelData.name
                            onClicked: backend.call("load_profile", { index: index })
                            onRightClicked: backend.call("delete_profile", { index: index }) }
                    }
                    TextField {
                        id: profName
                        width: 180; height: 30
                        placeholderText: qsTr("Name")
                        color: Theme.text; placeholderTextColor: Theme.faint; font.pixelSize: 13
                        background: Rectangle { radius: 15; color: Theme.panel; border.color: profName.activeFocus ? Theme.accent : Theme.line }
                        leftPadding: 12
                        onAccepted: profBtn.clicked()
                    }
                    NButton { id: profBtn; text: qsTr("Save all"); height: 30
                        onClicked: { backend.call("save_profile", { name: profName.text }); profName.text = "" } }
                }
                Text { width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 11
                    text: (page.lighting.profiles || []).length ? qsTr("Click loads the profile. Right-click deletes it. Saving under the same name overwrites it.")
                                                                : qsTr("No profiles yet. A profile stores the global effect and every zone with its own effect.") }
            }
        }

        // ----------------------------------------------------------- targets
        Card {
            id: zonesCard
            Layout.fillWidth: true
            title: qsTr("Zones")
            subtitle: qsTr("Click a zone to give it its own effect. The pencil sets how its LEDs lie, yellow: not set up yet.")
            // a click beside the tiles goes back to all zones; behind everything else on the card
            MouseArea { parent: zonesCard; anchors.fill: parent; z: -1; onClicked: page.target = "" }
            Column {
                width: parent.width
                spacing: 12
                Chip { text: qsTr("All (global effect)"); selected: page.target === ""; onClicked: page.target = "" }
                Item {
                    id: tiles
                    width: parent.width; height: Math.max(0, grid.rows * (cellH + gap) - gap)
                    // A grid without holes: a tile is 1, 2 or 4 cells wide and 1 or 2 high, and goes
                    // to the first free place, so that later ones fill what earlier ones left.
                    readonly property int gap: 12
                    readonly property int cellH: 60
                    readonly property int cols: 2 * Math.max(1, Math.floor((width + gap) / 312))
                    readonly property real cellW: (width - gap * (cols - 1)) / cols
                    function wide(z) {
                        var parts = z.parts || []
                        if (z.kind === "matrix" && !parts.length) return 2
                        if (z.kind !== "ring" && parts.every(function (p) { return p.kind === "linear" && p.size[1] <= 1 })) return z.leds > 40 ? Math.min(4, cols) : 2
                        // with shapes: as wide as they are drawn, 87 px high (LedPreview.qml); strips beside them need room
                        var w = parts.reduce(function (a, p) { return a + 10 + (p.kind !== "linear" ? 87 * p.size[0] / p.size[1] : p.size[1] > 1 ? 14 : 200) }, -10)
                        return w <= 130 ? 1 : w <= 320 && z.leds <= 40 ? 2 : Math.min(4, cols)
                    }
                    function high(z) {      // more than a bar to draw
                        return z.kind === "ring" || z.kind === "matrix" || (z.parts || []).some(function (p) { return p.kind !== "linear" || p.size[1] > 1 }) ? 2 : 1 }
                    readonly property var grid: {
                        var taken = {}, spots = [], rows = 0
                        ;(st.zones || []).forEach(function (z) {
                            if (z.cfg.dark) { spots.push(null); return }     // light switched off under Devices
                            var w = wide(z), h = high(z), step = Math.min(w, 2)     // short ones stay in pairs
                            for (var y = 0, spot = null; !spot; y++)
                                for (var x = 0; x + w <= cols && !spot; x += step) {
                                    var free = true
                                    for (var i = 0; i < w * h && free; i++) free = !taken[(y + Math.floor(i / w)) * cols + x + i % w]
                                    if (free) spot = { x: x, y: y, w: w, h: h }
                                }
                            for (var k = 0; k < w * h; k++) taken[(spot.y + Math.floor(k / w)) * cols + spot.x + k % w] = true
                            rows = Math.max(rows, spot.y + h)
                            spots.push(spot)
                        })
                        return { spots: spots, rows: rows }
                    }
                    Repeater {
                        model: st.zones || []
                        Rectangle {
                            readonly property var spot: tiles.grid.spots[index] || null
                            property bool sel: page.target === modelData.id
                            visible: !!spot
                            x: spot ? spot.x * (tiles.cellW + tiles.gap) : 0
                            y: spot ? spot.y * (tiles.cellH + tiles.gap) : 0
                            width: spot ? spot.w * (tiles.cellW + tiles.gap) - tiles.gap : 0
                            height: spot ? spot.h * (tiles.cellH + tiles.gap) - tiles.gap : 0
                            radius: 12
                            color: sel ? Theme.cardHi : Theme.panel
                            border.color: sel ? Theme.accent : Theme.line
                            border.width: sel ? 2 : 1
                            MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: page.target = modelData.id }
                            Column {
                                id: tileCol
                                x: 12; y: 9; width: parent.width - 24; spacing: 3
                                Row {
                                    id: tileHead
                                    width: parent.width; height: 18
                                    readonly property bool editable: page.layoutKind(modelData) !== ""
                                    readonly property bool open: editable && page.noLayout(modelData)
                                    Text { text: qsTr(modelData.name); color: Theme.text; font.pixelSize: 13; width: parent.width - ownText.width - (tileHead.editable ? 24 : 0); elide: Text.ElideRight }
                                    Text { id: ownText; text: modelData.cfg.follow === false ? qsTr("own") : ""; color: Theme.accent2; font.pixelSize: 11; width: text ? implicitWidth + 8 : 0; horizontalAlignment: Text.AlignRight }
                                    Rectangle {
                                        visible: tileHead.editable
                                        width: 22; height: 22; radius: 6; y: -3
                                        color: editMa.containsMouse ? Theme.cardHi : "transparent"
                                        Image { anchors.centerIn: parent; source: tileHead.open ? "../icons/edit-open.svg" : "../icons/edit.svg"; sourceSize: Qt.size(14, 14); opacity: editMa.containsMouse || tileHead.open ? 1 : 0.6 }
                                        MouseArea { id: editMa; anchors.fill: parent; anchors.margins: -4; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                                            onClicked: page.editLayout(modelData) }
                                        ToolTip.visible: editMa.containsMouse; ToolTip.delay: 500
                                        ToolTip.text: tileHead.open ? qsTr("No layout set up yet") : page.layoutKind(modelData) === "keys" ? qsTr("Keyboard setup") : qsTr("Edit layout")
                                    }
                                }
                                LedPreview { centered: true; width: parent.width; height: Math.max(22, tileCol.parent.height - 38); hex: win.frame[modelData.id] || ""; kind: modelData.kind; segments: modelData.segments; leds: modelData.leds
                                        keys: modelData.keys || null; kbsize: modelData.kbsize || [1, 1]; parts: modelData.parts || null }
                            }
                        }
                    }
                }
                Text { visible: !(st.zones || []).length; color: Theme.muted; font.pixelSize: 13
                    text: qsTr("No lighting zones yet. Enter under “Devices” what hangs on the Lighting Nodes.") }
            }
        }

        // ------------------------------------------- zone switch + saved effects
        Card {
            Layout.fillWidth: true
            title: page.tzone ? qsTr(page.tzone.name) : qsTr("Global effect")
            subtitle: page.tzone ? qsTr("%1 LEDs").arg(page.tzone.leds) : qsTr("Applies to all zones without their own effect")
            header: [ NButton { visible: page.tzone !== null; text: qsTr("Flash it"); onClicked: backend.call("identify", { zone: page.target }) } ]
            Column {
                width: parent.width
                spacing: 8
                NSwitch {
                    visible: page.tzone !== null
                    text: qsTr("Own effect for this zone")
                    checked: page.own
                    // a layout effect is for all zones together: an own one starts with an ordinary effect
                    onToggled: {
                        var now = page.tzone.cfg.spec || page.lighting.global || {}, p = { zone: page.target, follow: !checked }
                        if (checked && (page.tzone.effects ? !page.tzone.effects[now.effect] : page.layoutEffect(now.effect))) p.spec = { effect: "static" }
                        page.effTab = ""
                        backend.call("set_zone", p)
                    }
                }
                NSwitch {
                    visible: page.separable
                    text: qsTr("Zones work together")
                    checked: visible && !page.tdevice.apart
                    onToggled: page.workTogether(checked)
                }
                Item { visible: page.tzone !== null; width: 1; height: 6 }
                SectionLabel { text: qsTr("Saved effects") }
                Flow {
                    width: parent.width; spacing: 8
                    Repeater {
                        model: page.saved
                        Chip { text: qsTr(modelData.name); tint: Theme.accent2
                            selected: page.editable && page.sameSpec(modelData.spec, page.spec)
                            onClicked: backend.call("load_effect", { target: page.target, index: index })
                            onRightClicked: backend.call("delete_effect", { target: page.target, index: index }) }
                    }
                    TextField {
                        id: saveName
                        width: 180; height: 30
                        placeholderText: qsTr("Name")
                        color: Theme.text; placeholderTextColor: Theme.faint; font.pixelSize: 13
                        background: Rectangle { radius: 15; color: Theme.panel; border.color: saveName.activeFocus ? Theme.accent : Theme.line }
                        leftPadding: 12
                        onAccepted: saveBtn.clicked()
                    }
                    NButton { id: saveBtn; text: qsTr("Save current"); height: 30
                        onClicked: { backend.call("save_effect", { target: page.target, name: saveName.text }); saveName.text = "" } }
                }
                Text { width: parent.width; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 11
                    text: !page.saved.length ? qsTr("Nothing saved yet. Without a name, the effect's name is used.")
                        : page.target === "" ? qsTr("Click loads the effect. Right-click deletes it. Saving under the same name overwrites it.")
                        : qsTr("Click loads the effect (the zone then gets its own effect). Right-click deletes it. Saving under the same name overwrites it.") }
            }
        }

        // ------------------------------------------------------------ effects
        Card {
            Layout.fillWidth: true
            opacity: page.editable ? 1 : 0.45
            enabled: page.editable || page.zoneTabs     // the other tab may have its own
            title: page.target === "" ? qsTr("Effect for all zones") : qsTr("Effect for %1").arg(page.tzone ? qsTr(page.tzone.name) : "")
            subtitle: page.onDevice ? qsTr("These effects run on the device itself") : page.editable ? "" : qsTr("This zone follows the global effect")
            Column {
                width: parent.width
                spacing: 18
                // ordinary effects (for each zone of the device) and those that use where the LEDs sit
                Row {
                    spacing: 22
                    Repeater {
                        model: (page.zoneTabs ? page.tdevice.orgb_zones.map(function (z, i) { return [page.tdevice.zones[i], qsTr(z.name)] })
                                              : [["normal", qsTr("Effects")]]).concat([["layout", qsTr("Layout effects")]])
                        Column {
                            id: tab
                            spacing: 6
                            property string text: modelData[1]
                            signal clicked()
                            readonly property bool usable: modelData[0] !== "layout" || !page.own && !page.zoneTabs
                            opacity: usable ? 1 : 0.35
                            onClicked: if (!usable) return; else if (page.zoneTabs) page.target = modelData[0]; else page.showTab(modelData[0])
                            readonly property bool on: (page.zoneTabs ? page.target : page.shownTab) === modelData[0]
                            Text { text: tab.text; color: tab.on ? Theme.text : Theme.muted; font.pixelSize: 14; font.weight: tab.on ? Font.DemiBold : Font.Normal
                                MouseArea { anchors.fill: parent; anchors.margins: -6; enabled: tab.usable; cursorShape: Qt.PointingHandCursor; onClicked: tab.clicked() } }
                            Rectangle { width: parent.width; height: 2; radius: 1; color: tab.on ? Theme.accent : "transparent" }
                        }
                    }
                }
                Row {
                    visible: page.shownTab === "layout"
                    spacing: 12
                    NButton { text: qsTr("Place devices on the screen …"); primary: true; onClicked: placement.open() }
                    Text { anchors.verticalCenter: parent.verticalCenter; color: Theme.faint; font.pixelSize: 12
                        text: page.layoutZones.length ? qsTr("%1 zones with their own layout").arg(page.layoutZones.length)
                                                      : qsTr("Applies to the screen effect with “Own layout”") }
                }
                Flow {
                    enabled: page.editable
                    width: parent.width; spacing: 10
                    Repeater {
                        model: page.tabEffects(page.shownTab)
                        EffectTile { effectId: modelData; label: qsTr(page.effects[modelData].name); selected: page.spec.effect === modelData
                            onClicked: page.apply({ effect: modelData }) }
                    }
                }

                // colours
                Column {
                    enabled: page.editable
                    visible: page.colorsWanted() > 0
                    spacing: 8
                    SectionLabel { text: page.has("colors2") ? (page.spec.effect === "temperature" ? qsTr("Colours: cold · hot") : page.onDevice ? qsTr("Colours") : qsTr("Colours: foreground · background")) : qsTr("Colours") }
                    Row {
                        spacing: 10
                        Repeater {
                            model: Math.min(page.colorsWanted(), Math.max(page.has("colors") ? 1 : page.colorsWanted(), (page.spec.colors || []).length))
                            Rectangle {
                                width: 40; height: 40; radius: 20
                                color: (page.spec.colors || [])[index] || "#000000"
                                border.color: Theme.line; border.width: 2
                                MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor
                                    acceptedButtons: Qt.LeftButton | Qt.RightButton
                                    onClicked: function (m) {
                                        if (m.button === Qt.RightButton && page.has("colors") && (page.spec.colors || []).length > 1) {
                                            var cs = page.spec.colors.slice(); cs.splice(index, 1); page.apply({ colors: cs }); return
                                        }
                                        picker.idx = index; picker.field = "colors"; picker.openWith(parent.color)
                                    } }
                            }
                        }
                        Rectangle {
                            visible: page.has("colors") && (page.spec.colors || []).length < 6
                            width: 40; height: 40; radius: 20; color: "transparent"; border.color: Theme.faint; border.width: 2
                            Text { anchors.centerIn: parent; text: "+"; color: Theme.muted; font.pixelSize: 20 }
                            MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor
                                onClicked: { var cs = (page.spec.colors || []).slice(); cs.push("#ffffff"); page.apply({ colors: cs }); picker.idx = cs.length - 1; picker.field = "colors"; picker.openWith("#ffffff") } }
                        }
                        Text { visible: page.has("colors"); text: qsTr("Right-click removes"); color: Theme.faint; font.pixelSize: 11; anchors.verticalCenter: parent.verticalCenter }
                    }
                }

                // what only this effect has, then what every effect has
                SectionLabel { visible: ownSettings.visible; text: qsTr("Settings for %1").arg(qsTr((page.effects[page.spec.effect] || { name: "" }).name)) }
                GridLayout {
                    enabled: page.editable
                    id: ownSettings
                    visible: page.params.some(function (p) { return p.indexOf("colors") !== 0 })
                    width: Math.min(parent.width, 720)
                    columns: 2; columnSpacing: 24; rowSpacing: 10
                    Text { visible: page.has("dark"); text: qsTr("Look"); color: Theme.muted; font.pixelSize: 13 }
                    Row { id: looks; visible: page.has("dark"); spacing: 8
                        readonly property real dark: page.spec.dark === undefined ? 12 : page.spec.dark
                        readonly property real blend: page.spec.blend === undefined ? 100 : page.spec.blend
                        Chip { text: qsTr("Flowing"); selected: looks.dark === 12 && looks.blend === 100; onClicked: page.apply({ dark: 12, blend: 100 }) }
                        Chip { text: qsTr("Fully dark"); selected: looks.dark === 0 && looks.blend === 0; onClicked: page.apply({ dark: 0, blend: 0 }) } }
                    Text { visible: page.has("screen_area"); text: qsTr("Screen area"); color: Theme.muted; font.pixelSize: 13 }
                    Row { visible: page.has("screen_area"); spacing: 8
                        Chip { text: qsTr("Edges all around"); selected: (page.spec.screen_area || "edges") === "edges"; onClicked: page.apply({ screen_area: "edges" }) }
                        Chip { text: qsTr("Whole picture"); selected: page.spec.screen_area === "full"; onClicked: page.apply({ screen_area: "full" }) }
                        Chip { text: qsTr("Own layout"); selected: page.spec.screen_area === "layout"; onClicked: page.apply({ screen_area: "layout" }) } }
                    Text { visible: page.has("saturation"); text: qsTr("Colour boost"); color: Theme.muted; font.pixelSize: 13 }
                    // how many times as saturated as on the screen; stored as "saturation" 0–100,
                    // which the service turns into 1 + 1.5 × saturation / 100 (effects.rs screen())
                    NSlider { visible: page.has("saturation"); Layout.fillWidth: true; from: 1; to: 2.5; stepSize: 0.1; decimals: 1; suffix: "×"
                        set: 1 + 1.5 * (page.spec.saturation === undefined ? 40 : page.spec.saturation) / 100
                        onPressedChanged: if (!pressed) page.apply({ saturation: Math.round((value - 1) / 1.5 * 100) }) }
                    // what is darker on the screen turns the LEDs off (effects.rs screen())
                    Text { visible: page.has("black"); text: qsTr("Off when darker than"); color: Theme.muted; font.pixelSize: 13 }
                    NSlider { visible: page.has("black"); Layout.fillWidth: true; from: 0; to: 50; stepSize: 1; suffix: " %"; set: page.spec.black || 0
                        onPressedChanged: if (!pressed) page.apply({ black: Math.round(value) }) }
                    RowLayout { visible: page.has("screen_area"); Layout.columnSpan: 2; Layout.fillWidth: true; spacing: 12
                        Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: 12
                            readonly property var sc: st.screen || ({})
                            color: sc.error ? Theme.warn : Theme.faint
                            text: sc.error ? qsTr("Screen capture: %1").arg(qsTr(sc.error))
                                : (sc.live ? qsTr("Capturing the screen.") : qsTr("The first time, KDE asks which screen to share. After that it runs without asking.")) }
                        // forget the shared screen: KDE asks again
                        NButton { text: qsTr("Choose screen again"); onClicked: backend.call("choose_screen", {}) } }
                    Text { visible: page.has("speed"); text: page.has("screen_area") ? qsTr("Response") : qsTr("Speed"); color: Theme.muted; font.pixelSize: 13 }
                    NSlider { visible: page.has("speed") && !page.has("screen_area"); Layout.fillWidth: true; from: 0; to: 100; set: page.spec.speed === undefined ? 50 : page.spec.speed
                        onPressedChanged: if (!pressed) page.apply({ speed: Math.round(value) }) }
                    // the screen effect: how long an LED takes to follow the screen, in ms. Stored as
                    // "speed" like the other effects: 1000 ms at 0, 30 ms at 100 (effects.rs period())
                    NSlider { visible: page.has("speed") && page.has("screen_area"); Layout.fillWidth: true; from: 30; to: 1000; stepSize: 10; suffix: " ms"
                        set: Math.round(1000 * Math.pow(0.03, (page.spec.speed === undefined ? 50 : page.spec.speed) / 100))
                        onPressedChanged: if (!pressed) page.apply({ speed: Math.round(100 * Math.log(value / 1000) / Math.log(0.03) * 100) / 100 }) }
                    Text { visible: page.has("dark"); text: qsTr("Darkest point"); color: Theme.muted; font.pixelSize: 13 }
                    NSlider { visible: page.has("dark"); Layout.fillWidth: true; from: 0; to: 80; stepSize: 1; suffix: " %"; set: looks.dark
                        onPressedChanged: if (!pressed) page.apply({ dark: Math.round(value) }) }
                    Text { visible: page.has("blend"); text: qsTr("Colour transition"); color: Theme.muted; font.pixelSize: 13 }
                    NSlider { visible: page.has("blend"); Layout.fillWidth: true; from: 0; to: 100; stepSize: 5; suffix: " %"; set: looks.blend
                        onPressedChanged: if (!pressed) page.apply({ blend: Math.round(value) }) }
                    Text { visible: page.has("scale"); text: qsTr("Repeats"); color: Theme.muted; font.pixelSize: 13 }
                    NSlider { visible: page.has("scale"); Layout.fillWidth: true; from: 0.25; to: 4; stepSize: 0.25; decimals: 2; suffix: "×"; set: page.spec.scale || 1
                        onPressedChanged: if (!pressed) page.apply({ scale: value }) }
                    Text { visible: page.has("tail"); text: qsTr("Tail"); color: Theme.muted; font.pixelSize: 13 }
                    NSlider { visible: page.has("tail"); Layout.fillWidth: true; from: 1; to: 20; stepSize: 1; suffix: " LEDs"; set: page.spec.tail || 3
                        onPressedChanged: if (!pressed) page.apply({ tail: value }) }
                    Text { visible: page.has("density"); text: qsTr("Density"); color: Theme.muted; font.pixelSize: 13 }
                    NSlider { visible: page.has("density"); Layout.fillWidth: true; from: 1; to: 100; suffix: " %"; set: page.spec.density || 30
                        onPressedChanged: if (!pressed) page.apply({ density: Math.round(value) }) }
                    Text { visible: page.has("width"); text: qsTr("Width"); color: Theme.muted; font.pixelSize: 13 }
                    NSlider { visible: page.has("width"); Layout.fillWidth: true; from: 1; to: 10; stepSize: 1; suffix: " LEDs"; set: page.spec.width || 1
                        onPressedChanged: if (!pressed) page.apply({ width: value }) }
                    Text { visible: page.has("background"); text: qsTr("Background"); color: Theme.muted; font.pixelSize: 13 }
                    Rectangle { visible: page.has("background"); width: 32; height: 32; radius: 16; color: page.spec.background || "#000000"; border.color: Theme.line; border.width: 2
                        MouseArea { anchors.fill: parent; onClicked: { picker.field = "background"; picker.openWith(parent.color) } } }
                    Text { visible: page.has("sensor"); text: qsTr("Sensor"); color: Theme.muted; font.pixelSize: 13 }
                    NCombo { visible: page.has("sensor"); Layout.preferredWidth: 260
                        readonly property var list: win.sensorChoices(page.spec.sensor || "cpu")
                        model: list.map(function (s) { return { name: qsTr(s.label) } }); textRole: "name"
                        section: function (i) { return list[i] ? win.sensorGroup(list[i].group) : "" }
                        detail: function (i) { var t = list[i] ? win.sensor(list[i].id) : null; return t === null ? "–" : Theme.fmt(t) + " °C" }
                        currentIndex: list.map(function (s) { return s.id }).indexOf(page.spec.sensor || "cpu")
                        onActivated: function (i) { page.apply({ sensor: list[i].id }) } }
                    Text { visible: page.has("temp_low"); text: qsTr("Cold up to"); color: Theme.muted; font.pixelSize: 13 }
                    NSlider { visible: page.has("temp_low"); Layout.fillWidth: true; from: 15; to: 80; suffix: " °C"; set: page.spec.temp_low || 30
                        onPressedChanged: if (!pressed) page.apply({ temp_low: Math.round(value) }) }
                    Text { visible: page.has("temp_high"); text: qsTr("Hot from"); color: Theme.muted; font.pixelSize: 13 }
                    NSlider { visible: page.has("temp_high"); Layout.fillWidth: true; from: 25; to: 100; suffix: " °C"; set: page.spec.temp_high || 80
                        onPressedChanged: if (!pressed) page.apply({ temp_high: Math.round(value) }) }
                    Text { visible: page.has("invert"); text: qsTr("Invert colours"); color: Theme.muted; font.pixelSize: 13 }
                    NSwitch { visible: page.has("invert"); checked: !!page.spec.invert; onToggled: page.apply({ invert: checked }) }
                    // on the screen only round its edge: placed parts are turned round where they are
                    // placed or in the layout editor, and the whole picture has no direction
                    Text { visible: reverseSw.visible; text: qsTr("Reverse direction"); color: Theme.muted; font.pixelSize: 13 }
                    NSwitch { id: reverseSw; visible: page.has("reverse") && (!page.has("screen_area") || (page.spec.screen_area || "edges") === "edges"); checked: !!page.spec.reverse; onToggled: page.apply({ reverse: checked }) }
                }
                SectionLabel { visible: common.visible; text: qsTr("General") }
                GridLayout {
                    enabled: page.editable
                    id: common
                    // a mode with colours but no brightness gets darker colours
                    visible: page.spec.effect !== "off" && (!page.onDevice || (page.effects[page.spec.effect] || {}).brightness !== false || page.colorsWanted() > 0)
                    width: Math.min(parent.width, 720)
                    columns: 2; columnSpacing: 24; rowSpacing: 10
                    Text { text: qsTr("Brightness of this effect"); color: Theme.muted; font.pixelSize: 13; visible: page.spec.effect !== "off" }
                    NSlider { visible: page.spec.effect !== "off"; Layout.fillWidth: true; from: 0; to: 100; suffix: " %"; set: page.spec.brightness === undefined ? 100 : page.spec.brightness
                        onPressedChanged: if (!pressed) page.apply({ brightness: Math.round(value) }) }
                    Text { text: qsTr("Minimum brightness"); color: Theme.muted; font.pixelSize: 13; visible: page.spec.effect !== "off" && !page.onDevice }
                    NSlider { visible: page.spec.effect !== "off" && !page.onDevice; Layout.fillWidth: true; from: 0; to: 100; suffix: " %"; set: page.spec.min_brightness || 0
                        onPressedChanged: if (!pressed) page.apply({ min_brightness: Math.round(value) }) }
                }
            }
        }
    }
}
