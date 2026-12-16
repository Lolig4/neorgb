import QtQuick

// Qt's own wheel scrolling in a Flickable moves only a few pixels per notch.
// This glides as far per notch as other Qt programs scroll: the number of lines set in the
// system, 20 pixels each, adjustable under Settings.  Touchpads are followed 1:1.
// On Wayland a mouse wheel reports a small pixelDelta too, so wheel and touchpad
// are told apart by the scroll phase: only touchpad gestures have one.
WheelHandler {
    id: wh
    required property Flickable flick
    readonly property real step: Qt.styleHints.wheelScrollLines * 20 * backend.scrollSpeed / 100   // pixels per notch
    property real goal: 0
    property NumberAnimation glide: NumberAnimation {
        target: wh.flick; property: "contentY"; duration: 140; easing.type: Easing.OutCubic
    }
    target: null
    acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
    onWheel: function (ev) {
        var lo = flick.originY, hi = Math.max(lo, lo + flick.contentHeight - flick.height)
        var touch = ev.phase !== Qt.NoScrollPhase && ev.pixelDelta.y !== 0
        var from = glide.running ? goal : flick.contentY     // fast notches add up
        goal = Math.max(lo, Math.min(hi, from - (touch ? ev.pixelDelta.y : ev.angleDelta.y / 120 * step)))
        glide.stop()
        flick.cancelFlick()
        if (touch) flick.contentY = goal
        else { glide.to = goal; glide.start() }
        ev.accepted = true
    }
}
