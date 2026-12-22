import QtQuick
import "."

// Many choices of the same kind (what each key does): the first list picks one, the second its value.
Row {
    id: map
    property var setting: ({})      // `items`: the choices; one may take its options from another (`options_of`)
    signal change(string id, var value)
    readonly property var items: setting.items || []
    property int at: 0
    readonly property var item: items[at] || ({})
    readonly property var options: {
        for (var i = 0; item.options_of && i < items.length; i++) if (items[i].id === item.options_of) return items[i].options || []
        return item.options || []
    }
    spacing: 6
    NCombo {
        model: map.items.map(function (s) { return qsTr(s.name) })
        currentIndex: map.at
        onActivated: function (i) { map.at = i }
    }
    NCombo {
        implicitWidth: 260
        model: map.options.map(function (o) { return qsTr(o.name) })
        currentIndex: map.options.map(function (o) { return o.value }).indexOf(map.item.value)
        onActivated: function (i) { map.change(map.item.id, map.options[i].value) }
    }
}
