import QtQuick
import "."

// The hottest reading and the mean of one chip, shown below its picture.
Row {
    id: stats
    property var temps: []           // [{ name, t }], t null if unknown
    property string hottestLabel: ""
    readonly property var known: temps.filter(function (x) { return x.t !== null && x.t !== undefined })
    readonly property var hottest: known.reduce(function (a, b) { return a === null || b.t > a.t ? b : a }, null)

    Column {
        width: stats.width * 0.6; spacing: 4
        SectionLabel { text: stats.hottestLabel }
        Text { text: stats.hottest ? stats.hottest.name + "  ·  " + Theme.fmt(stats.hottest.t) + " °C" : "–"
            color: Theme.heatColor(stats.hottest ? stats.hottest.t : null); font.pixelSize: 18; font.weight: Font.DemiBold }
    }
    Column {
        width: stats.width * 0.4; spacing: 4
        SectionLabel { text: qsTr("Durchschnitt") }
        Text { text: stats.known.length ? Theme.fmt(stats.known.reduce(function (a, b) { return a + b.t }, 0) / stats.known.length) + " °C" : "–"
            color: Theme.text; font.pixelSize: 18; font.weight: Font.DemiBold }
    }
}
