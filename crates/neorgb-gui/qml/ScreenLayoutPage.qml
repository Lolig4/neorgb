import QtQuick
import QtQuick.Layouts
import "."

// Full-window editor for the screen effect's "own layout".
Item {
    id: page
    property var win
    readonly property var st: win.st
    readonly property var lighting: (st.config || {}).lighting || ({})

    // effect each zone really runs (its own or the global one)
    function effSpec(z) { return z.cfg && z.cfg.follow === false && z.cfg.spec ? z.cfg.spec : (lighting.global || ({})) }
    readonly property var zones: (st.zones || []).filter(function (z) {
        var s = effSpec(z); return s.effect === "screen" && s.screen_area === "layout" })
    readonly property var reversed: {
        var r = {}; zones.forEach(function (z) { r[z.id] = !!effSpec(z).reverse }); return r }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 28
        spacing: 14

        RowLayout {
            Layout.fillWidth: true
            spacing: 14
            NButton { text: qsTr("← Beleuchtung"); onClicked: win.page = 2 }
            Column {
                Layout.fillWidth: true
                Text { text: qsTr("Bildschirm-Anordnung"); color: Theme.text; font.pixelSize: 26; font.weight: Font.Bold }
                Text { text: qsTr("Wo auf dem Bildschirm jeder Lüfter und Strip seine Farbe abnimmt"); color: Theme.muted; font.pixelSize: 13 }
            }
            NButton { visible: (st.zones || []).some(function (z) { return z.kind === "matrix" }); text: qsTr("Tastatur einrichten …")
                onClicked: win.openKeyboard("", 5) }
            NButton { text: qsTr("Zurücksetzen"); enabled: page.zones.length > 0
                onClicked: backend.call("set_screen_layout", { reset: page.zones.map(function (z) { return z.id }) }) }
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
                zones: page.zones
                layout: st.screen_layout || ({})
                frame: win.frame
                screen: st.screen || ({})
                reversed: page.reversed
                onCommit: function (l) { backend.call("set_screen_layout", { layout: l }) }
            }
            Text {
                visible: !page.zones.length
                anchors.centerIn: parent; width: Math.min(parent.width, 520)
                horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap
                color: Theme.muted; font.pixelSize: 14
                text: qsTr("Keine Zone nutzt gerade den Bildschirm-Effekt mit eigener Anordnung. Unter Beleuchtung den Effekt „Bildschirm“ und „Eigene Anordnung“ wählen.")
            }
        }

        Text {
            Layout.fillWidth: true; font.pixelSize: 12
            readonly property var sc: st.screen || ({})
            color: sc.error ? Theme.warn : Theme.faint
            text: sc.error ? qsTr("Bildschirmaufnahme: %1").arg(qsTr(sc.error))
                : (sc.live ? qsTr("Bildschirm wird aufgenommen.") : qsTr("Beim ersten Mal fragt KDE, welcher Bildschirm geteilt werden soll. Danach läuft es ohne Nachfrage."))
        }
    }
}
