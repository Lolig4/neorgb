import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "."

// Where on the screen each device takes its colour from, for the screen effect's
// "own layout": devices are dragged onto a picture of the screen.
Popup {
    id: pop
    property var win
    readonly property var st: win.st
    readonly property var lighting: (st.config || {}).lighting || ({})
    modal: true
    padding: 22
    width: parent ? parent.width - 60 : 1200
    height: parent ? parent.height - 60 : 760
    x: parent ? (parent.width - width) / 2 : 0
    y: parent ? (parent.height - height) / 2 : 0
    background: Rectangle { radius: 16; color: Theme.card; border.color: Theme.line }

    // effect each zone really runs (its own or the global one)
    function effSpec(z) { return z.cfg && z.cfg.follow === false && z.cfg.spec ? z.cfg.spec : (lighting.global || ({})) }
    readonly property var zones: (st.zones || []).filter(function (z) {
        var s = effSpec(z); return s.effect === "screen" && s.screen_area === "layout" })
    readonly property var reversed: {
        var r = {}; zones.forEach(function (z) { r[z.id] = !!effSpec(z).reverse }); return r }

    contentItem: ColumnLayout {
        spacing: 14

        RowLayout {
            Layout.fillWidth: true
            spacing: 12
            Column {
                Layout.fillWidth: true
                Text { text: qsTr("Bildschirm-Anordnung"); color: Theme.text; font.pixelSize: 20; font.weight: Font.DemiBold }
                Text { text: qsTr("Wo auf dem Bildschirm jeder Lüfter und Strip seine Farbe abnimmt"); color: Theme.muted; font.pixelSize: 13 }
            }
            NButton { visible: (pop.st.zones || []).some(function (z) { return z.kind === "matrix" }); text: qsTr("Tastatur einrichten …")
                onClicked: { pop.close(); pop.win.openKeyboard("", 2) } }
            NButton { text: qsTr("Zurücksetzen"); enabled: pop.zones.length > 0
                onClicked: backend.call("set_screen_layout", { reset: pop.zones.map(function (z) { return z.id }) }) }
            NButton { text: qsTr("Fertig"); primary: true; onClicked: pop.close() }
        }

        Text {
            Layout.fillWidth: true; wrapMode: Text.WordWrap; color: Theme.faint; font.pixelSize: 12
            text: qsTr("Lüfter, Strips und Tastatur dorthin ziehen, wo sie die Farbe abnehmen sollen. Mausrad ändert die Größe, Shift+Mausrad dreht einen Lüfter (weißer Ring = LED 1). Strips an den Enden ziehen, Rechtsklick dreht die Richtung (Quadrat = LED 1). Die Tastatur an den Ecken frei in Breite und Höhe ziehen, Rechtsklick stellt die echten Proportionen wieder her.")
        }

        Item {         // the editor, as large as fits while staying 16:9
            id: area
            Layout.fillWidth: true
            Layout.fillHeight: true
            ScreenLayout {
                readonly property real fitW: Math.min(area.width, area.height * aspect)
                width: fitW; height: fitW / aspect
                anchors.horizontalCenter: parent.horizontalCenter
                zones: pop.zones
                layout: pop.st.screen_layout || ({})
                frame: pop.win.frame
                screen: pop.st.screen || ({})
                reversed: pop.reversed
                onCommit: function (l) { backend.call("set_screen_layout", { layout: l }) }
            }
            Text {
                visible: !pop.zones.length
                anchors.centerIn: parent; width: Math.min(parent.width, 520)
                horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap
                color: Theme.muted; font.pixelSize: 14
                text: qsTr("Keine Zone nutzt gerade den Bildschirm-Effekt mit eigener Anordnung. Den Effekt „Bildschirm“ und „Eigene Anordnung“ wählen.")
            }
        }

        Text {
            Layout.fillWidth: true; font.pixelSize: 12
            readonly property var sc: pop.st.screen || ({})
            color: sc.error ? Theme.warn : Theme.faint
            text: sc.error ? qsTr("Bildschirmaufnahme: %1").arg(qsTr(sc.error))
                : (sc.live ? qsTr("Bildschirm wird aufgenommen.") : qsTr("Beim ersten Mal fragt KDE, welcher Bildschirm geteilt werden soll. Danach läuft es ohne Nachfrage."))
        }
    }
}
