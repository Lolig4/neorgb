.pragma library

// Frequency response of parametric equalizer bands: biquads from the RBJ audio EQ cookbook,
// as NeoMixer draws them.  Nothing here touches QML.

var RATE = 48000.0
var COLORS = ["#38bdf8", "#a68cfa", "#33d499", "#fabf24", "#fa913d", "#f573b5", "#73d9f2", "#bfe659"]
var GAINLESS = ["lowpass", "highpass", "notch", "bandpass", "allpass"]

// Qt reads #rrggbbaa as #aarrggbb, so the alpha goes through rgba()
function rgba(hex, a) { return "rgba(" + parseInt(hex.substr(1, 2), 16) + "," + parseInt(hex.substr(3, 2), 16) + "," + parseInt(hex.substr(5, 2), 16) + "," + a + ")" }
function hasGain(type) { return GAINLESS.indexOf(type) < 0 }

// [b0, b1, b2, a0, a1, a2]
function coefficients(type, freq, gain, q) {
    var w0 = 2 * Math.PI * Math.min(freq, RATE / 2) / RATE
    var c = Math.cos(w0), s = Math.sin(w0)
    var alpha = s / (2 * Math.max(q, 0.01)), amp = Math.pow(10, gain / 40)
    switch (type) {
    case "lowpass": return [(1 - c) / 2, 1 - c, (1 - c) / 2, 1 + alpha, -2 * c, 1 - alpha]
    case "highpass": return [(1 + c) / 2, -(1 + c), (1 + c) / 2, 1 + alpha, -2 * c, 1 - alpha]
    case "bandpass": return [alpha, 0, -alpha, 1 + alpha, -2 * c, 1 - alpha]
    case "notch": return [1, -2 * c, 1, 1 + alpha, -2 * c, 1 - alpha]
    case "allpass": return [1 - alpha, -2 * c, 1 + alpha, 1 + alpha, -2 * c, 1 - alpha]
    case "low_shelf": {
        var sa = 2 * Math.sqrt(amp) * alpha
        return [amp * ((amp + 1) - (amp - 1) * c + sa), 2 * amp * ((amp - 1) - (amp + 1) * c), amp * ((amp + 1) - (amp - 1) * c - sa),
                (amp + 1) + (amp - 1) * c + sa, -2 * ((amp - 1) + (amp + 1) * c), (amp + 1) + (amp - 1) * c - sa]
    }
    case "high_shelf": {
        var sh = 2 * Math.sqrt(amp) * alpha
        return [amp * ((amp + 1) + (amp - 1) * c + sh), -2 * amp * ((amp - 1) + (amp + 1) * c), amp * ((amp + 1) + (amp - 1) * c - sh),
                (amp + 1) - (amp - 1) * c + sh, 2 * ((amp - 1) - (amp + 1) * c), (amp + 1) - (amp - 1) * c - sh]
    }
    default: // peaking
        return [1 + alpha * amp, -2 * c, 1 - alpha * amp, 1 + alpha / amp, -2 * c, 1 - alpha / amp]
    }
}

// n frequencies spread evenly on a log axis, with cos(w) and cos(2w) ready for magnitude()
var tables = {}
function table(n, lo, hi) {
    var key = n + ":" + lo + ":" + hi, t = tables[key]
    if (t) return t
    t = { f: new Array(n), c1: new Array(n), c2: new Array(n) }
    for (var i = 0; i < n; i++) {
        var f = lo * Math.pow(hi / lo, i / (n - 1)), w = 2 * Math.PI * f / RATE
        t.f[i] = f; t.c1[i] = Math.cos(w); t.c2[i] = Math.cos(2 * w)
    }
    tables = {}; tables[key] = t      // one size at a time is enough
    return t
}

// |b0 + b1 z + b2 z^2|^2 for real coefficients, at z = e^-jw
function power(b0, b1, b2, c1, c2) { return b0 * b0 + b1 * b1 + b2 * b2 + 2 * (b0 * b1 + b1 * b2) * c1 + 2 * b0 * b2 * c2 }

// dB of one band at every point of the table, added to `out`
function add(co, t, out) {
    var b0 = co[0], b1 = co[1], b2 = co[2], a0 = co[3], a1 = co[4], a2 = co[5]
    for (var i = 0, n = t.f.length; i < n; i++) {
        var num = power(b0, b1, b2, t.c1[i], t.c2[i]), den = power(a0, a1, a2, t.c1[i], t.c2[i])
        out[i] += num > 0 && den > 0 ? Math.max(10 * Math.log(num / den) / Math.LN10, -120) : -120
    }
}

function zeros(n) { var o = new Array(n); for (var i = 0; i < n; i++) o[i] = 0; return o }

// Sum of all bands: [{freq, gain, q, filter}]
function total(bands, t) {
    var out = zeros(t.f.length)
    for (var i = 0; i < bands.length; i++) add(coefficients(bands[i].filter, bands[i].freq, bands[i].gain, bands[i].q), t, out)
    return out
}
function one(band, t) { var out = zeros(t.f.length); add(coefficients(band.filter, band.freq, band.gain, band.q), t, out); return out }

function fmtFreq(f) {
    if (f >= 1000) return String(Math.round(f / 100) / 10) + "k"
    return String(Math.round(f))
}
function fmtGain(g) { return g > 0 ? "+" + g : String(g) }

// Grid spacing for a range of dB: at most 8 lines
function niceStep(range) {
    var steps = [1, 2, 3, 5, 6, 10, 12, 20, 24, 30, 60]
    for (var i = 0; i < steps.length; i++) if (range / steps[i] <= 8) return steps[i]
    return 60
}
function clamp(v, lo, hi) { return Math.min(Math.max(v, lo), hi) }
