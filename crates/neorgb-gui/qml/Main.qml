import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

ApplicationWindow {
    id: win
    width: 1280; height: 820
    minimumWidth: 980; minimumHeight: 640
    visible: true
    title: "NeoRGB"
    color: Theme.bg
    property int page: 0
    readonly property int pageCount: pages.count
    property string kbZone: ""     // keyboard the setup page works on
    property int kbBack: 3         // page it goes back to
    function openKeyboard(zone, back) { kbZone = zone || ""; kbBack = back; page = 5 }
    // the lighting page opens these as popups
    signal headerLayoutWanted(string zone)
    signal screenPlacementWanted()
    function openHeaderLayout(zone) { page = 2; headerLayoutWanted(zone) }
    function openScreenPlacement() { page = 2; screenPlacementWanted() }
    // per-key store: each part only notifies when it really changed
    readonly property var st: backend.store
    readonly property var frame: backend.frame || ({})
    onPageChanged: backend.setPreview([0, 2, 3, 5].indexOf(page) >= 0)
    Component.onCompleted: backend.setPreview(true)

    function live(id) { return (st.fan_live || {})[id] || ({}) }
    function sensor(id) {
        var l = st.sensors || []
        for (var i = 0; i < l.length; i++) if (l[i].id === id) return l[i].value
        return null
    }
    // the sensors to choose from: no second name for the same reading, unless that one is in use
    function sensorChoices(used) { var u = [].concat(used); return (st.sensor_list || []).filter(function (s) { return !s.alias || u.indexOf(s.id) >= 0 }) }
    function battery(key) { return (st.batteries || {})[key] || null }
    readonly property var batteryDevices: (st.devices || []).filter(function (d) { return !!win.battery(d.key) })
    readonly property bool hasLiquid: (st.sensor_list || []).some(function (s) { return s.id === "liquid" })
    function sensorGroup(g) { return g === "combined" ? qsTr("Zusammengefasst") : qsTr("Einzelne Sensoren") }
    function sensorLabel(id) {
        var l = st.sensors || []
        for (var i = 0; i < l.length; i++) if (l[i].id === id) return l[i].label
        return id
    }

    RowLayout {
        anchors.fill: parent
        spacing: 0

        // ------------------------------------------------------- sidebar
        Rectangle {
            Layout.fillHeight: true
            Layout.preferredWidth: 220
            color: Theme.panel
            Rectangle { anchors.right: parent.right; width: 1; height: parent.height; color: Theme.line }
            Column {
                anchors.fill: parent
                anchors.topMargin: 22
                spacing: 4
                Row {
                    x: 22; spacing: 12; height: 52
                    Image { source: "../icons/neorgb.svg"; sourceSize: Qt.size(34, 34); anchors.verticalCenter: parent.verticalCenter }
                    Column {
                        anchors.verticalCenter: parent.verticalCenter
                        Text { text: "NeoRGB"; color: Theme.text; font.pixelSize: 19; font.weight: Font.Bold }
                        Text { text: backend.connected ? qsTr("verbunden") : qsTr("Dienst aus"); color: backend.connected ? Theme.good : Theme.bad; font.pixelSize: 11 }
                    }
                }
                Item { width: 1; height: 14 }
                NavItem { label: qsTr("Übersicht"); icon: "../icons/overview.svg"; active: win.page === 0; onClicked: win.page = 0 }
                NavItem { label: qsTr("Kühlung"); icon: "../icons/fan.svg"; active: win.page === 1; onClicked: win.page = 1 }
                NavItem { label: qsTr("Beleuchtung"); icon: "../icons/light.svg"; active: win.page === 2 || (win.page === 5 && win.kbBack === 2); onClicked: win.page = 2 }
                NavItem { label: qsTr("Geräte"); icon: "../icons/devices.svg"; active: win.page === 3 || (win.page === 5 && win.kbBack !== 2); onClicked: win.page = 3 }
                NavItem { label: qsTr("Einstellungen"); icon: "../icons/settings.svg"; active: win.page === 4; onClicked: win.page = 4 }
            }
            // mini status at the bottom
            Column {
                anchors.bottom: parent.bottom; anchors.bottomMargin: 18
                x: 22; spacing: 8
                width: parent.width - 44
                Repeater {
                    model: win.batteryDevices
                    Row {
                        readonly property var charge: win.battery(modelData.key) || ({ percent: 0 })
                        width: parent.width
                        Text { text: modelData.name; color: Theme.muted; font.pixelSize: 12; width: parent.width - 60; elide: Text.ElideRight }
                        Text { text: (parent.charge.charging ? "⚡ " : "") + parent.charge.percent + " %"; width: 60; horizontalAlignment: Text.AlignRight
                            color: parent.charge.charging || parent.charge.percent > 20 ? Theme.good : Theme.bad; font.pixelSize: 12; font.weight: Font.DemiBold }
                    }
                }
                Repeater {
                    model: (win.hasLiquid ? [["liquid", qsTr("Wasser")]] : []).concat([["cpu", "CPU"], ["gpu", "GPU"]])
                    Row {
                        width: parent.width
                        Text { text: modelData[1]; color: Theme.muted; font.pixelSize: 12; width: parent.width - 60 }
                        Text { text: Theme.fmt(win.sensor(modelData[0])) + " °C"; width: 60; horizontalAlignment: Text.AlignRight
                            color: Theme.tempColor(win.sensor(modelData[0]), modelData[0] === "liquid" ? 25 : 35, modelData[0] === "liquid" ? 45 : 90)
                            font.pixelSize: 12; font.weight: Font.DemiBold }
                    }
                }
            }
        }

        // --------------------------------------------------------- pages
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true
            StackLayout {
                id: pages
                anchors.fill: parent
                currentIndex: win.page
                OverviewPage { win: win }
                CoolingPage { win: win }
                LightingPage { win: win }
                DevicesPage { win: win }
                SettingsPage { win: win }
                KeyboardPage { win: win }
            }

            // daemon offline banner
            Rectangle {
                visible: !backend.connected
                anchors.fill: parent
                color: Qt.rgba(0.05, 0.06, 0.08, 0.92)
                Column {
                    anchors.centerIn: parent
                    spacing: 14
                    Text { anchors.horizontalCenter: parent.horizontalCenter; color: Theme.text; font.pixelSize: 22; font.weight: Font.DemiBold
                        text: backend.serviceMode === "restarting" ? qsTr("Der NeoRGB-Dienst startet …")
                            : backend.serviceMode === "off" ? qsTr("NeoRGB ist bis zum nächsten Neustart aus")
                            : qsTr("Der NeoRGB-Dienst läuft nicht") }
                    Text { anchors.horizontalCenter: parent.horizontalCenter; text: qsTr("Ohne ihn bleibt die Beleuchtung aus. Die Lüfter laufen weiter."); color: Theme.muted; font.pixelSize: 14 }
                    NButton { anchors.horizontalCenter: parent.horizontalCenter; text: qsTr("Dienst starten"); primary: true
                        visible: backend.serviceMode !== "restarting"; onClicked: backend.startDaemon() }
                }
            }

            // toast
            Rectangle {
                id: toast
                property string msg: ""
                anchors.horizontalCenter: parent.horizontalCenter
                anchors.bottom: parent.bottom; anchors.bottomMargin: 24
                width: tt.implicitWidth + 32; height: 40; radius: 20
                color: Theme.cardHi; border.color: Theme.bad
                opacity: msg.length ? 1 : 0
                Behavior on opacity { NumberAnimation { duration: 200 } }
                Text { id: tt; anchors.centerIn: parent; text: toast.msg; color: Theme.text; font.pixelSize: 13 }
                Timer { id: toastTimer; interval: 4000; onTriggered: toast.msg = "" }
                Connections { target: backend; function onToast(m) { toast.msg = m; toastTimer.restart() } }
            }
        }
    }

    // first start: pick the language (changeable later under Settings)
    Rectangle {
        visible: !backend.languageChosen
        anchors.fill: parent
        color: Qt.rgba(0.05, 0.06, 0.08, 0.96)
        MouseArea { anchors.fill: parent; hoverEnabled: true }   // keep clicks off the page behind
        Column {
            anchors.centerIn: parent
            spacing: 18
            Image { source: "../icons/neorgb.svg"; sourceSize: Qt.size(64, 64); anchors.horizontalCenter: parent.horizontalCenter }
            Text { anchors.horizontalCenter: parent.horizontalCenter; text: "Sprache wählen · Choose language"
                color: Theme.text; font.pixelSize: 22; font.weight: Font.DemiBold }
            Row {
                anchors.horizontalCenter: parent.horizontalCenter
                spacing: 14
                Repeater {
                    model: backend.languages
                    NButton { text: modelData.name; primary: backend.language === modelData.id; width: 160; height: 44
                        onClicked: backend.setLanguage(modelData.id) }
                }
            }
            Text { anchors.horizontalCenter: parent.horizontalCenter; color: Theme.muted; font.pixelSize: 13
                text: "Lässt sich jederzeit unter Einstellungen ändern. · You can change this any time under Settings." }
        }
    }
}
