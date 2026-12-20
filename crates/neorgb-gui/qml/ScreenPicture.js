// The screen layout's drawing, done without making new objects for each LED: in Qt 6.12 every
// new object or text cost up to 0.1 ms once the app had run for a moment, and a drawing has
// thousands of LEDs.  Pure JavaScript here, not QML properties: every read of a property
// holding a list copies all of it.
.pragma library

// the screen picture as numbers: r, g, b per spot
var pix = new Uint8Array(0)

function set(a) { pix = a }

// the picture's image on the canvas, made once (ScreenLayout.qml)
var image = null

// the picture around x, y (pixels of a w×h view) as 0xRRGGBB; -1 without a picture
function spot(x, y, w, h, tw, th) {
    if (pix.length < tw * th * 3) return -1
    var cx = Math.floor(x / w * tw), cy = Math.floor(y / h * th), r = 0, g = 0, b = 0, n = 0
    for (var j = Math.max(0, cy - 1); j <= Math.min(th - 1, cy + 1); j++)
        for (var i = Math.max(0, cx - 1); i <= Math.min(tw - 1, cx + 1); i++) {
            var o = (j * tw + i) * 3
            r += pix[o]; g += pix[o + 1]; b += pix[o + 2]; n++
        }
    return n ? (Math.round(r / n) << 16) | (Math.round(g / n) << 8) | Math.round(b / n) : -1
}

// "#rrggbb", each made once
var names = {}, named = 0
function css(c) {
    var s = names[c]
    if (s === undefined) {
        if (named > 50000) { names = {}; named = 0 }
        s = names[c] = "#" + (0x1000000 + c).toString(16).slice(1)
        named++
    }
    return s
}

// a byte of a hex text, read without cutting the text
function hexByte(t, o) { return digit(t.charCodeAt(o)) * 16 + digit(t.charCodeAt(o + 1)) }
function digit(c) { return c <= 57 ? c - 48 : (c | 32) - 87 }

// the LED positions of an item, worked out again only when the item changes
var places = {}, placed = 0
function points(key, make) {
    var p = places[key]
    if (p === undefined) {
        if (placed > 500) { places = {}; placed = 0 }
        p = places[key] = make()
        placed++
    }
    return p
}
