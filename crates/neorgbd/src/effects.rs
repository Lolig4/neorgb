//! Software lighting effects.
//!
//! Every effect renders one zone (a chain of LEDs) into R,G,B bytes.  A zone may
//! be split into segments (one per fan or strip) so ring effects run on each fan
//! separately.  tests/effects.json holds frames of the Python version; both have
//! to produce the same bytes, except for breathing: it was too coarse in the dark there.

use crate::components::Part;
use crate::keyboard::{Grid, Key};
use crate::screen::{self, Capture, Frame};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Arc;

type Rgb = [f64; 3];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zone {
    pub id: String,
    pub device: String,
    pub name: String,
    pub leds: usize,
    /// LEDs per sub device; ignored unless they add up to `leds`.
    pub segments: Vec<usize>,
    /// "linear", "ring", "single" or "matrix" (LEDs in a grid: a keyboard, but also a pump head).
    pub kind: &'static str,
    /// A grid that is a keyboard, which the user can set up key by key.
    pub keyboard: bool,
    /// Grids: the LED names ("Key: Q") and OpenRGB's matrix map, where the keys come from.
    pub names: Vec<String>,
    pub grid: Option<Grid>,
    /// Grids: where each LED sits, `[x, y, w, h]` in key units, the extent of all keys,
    /// and the layout they come from.
    pub keys: Vec<Option<Key>>,
    pub kbsize: [f64; 2],
    pub kblayout: String,
    /// Addressable headers: what hangs on them, one part per segment; empty if not set up.
    pub parts: Vec<Part>,
    /// Grids that are no keyboard: the chain that holds until the user sets up another one,
    /// the grid itself as a part of its own.
    pub preset: Value,
    /// The effects to choose from if they run on the device (stored.rs), else null.
    pub effects: Value,
}

impl Zone {
    pub fn segs(&self) -> Vec<usize> {
        if !self.segments.is_empty() && self.segments.iter().sum::<usize>() == self.leds {
            self.segments.clone()
        } else if self.leds > 0 {
            vec![self.leds]
        } else {
            vec![]
        }
    }

    /// 0..1 position of each LED.  Rings map around the fan, strips along, keyboards
    /// from left to right across the keys.
    fn positions(&self) -> Vec<f64> {
        let part = |n: usize| (0..n).map(move |i| i as f64 / n as f64);
        if self.kind == "matrix" && self.keys.iter().any(Option::is_some) {
            let w = if self.kbsize[0] > 0.0 { self.kbsize[0] } else { 1.0 };
            let at = |i| self.keys.get(i).copied().flatten().map_or(0.0, |k: Key| (k[0] + k[2] / 2.0) / w);
            return (0..self.leds).map(at).collect();
        }
        // a pump head and the like: from left to right too
        if self.grid.is_some() && !self.parts.is_empty() && self.parts.iter().all(|p| p.kind == "custom") {
            return self.parts.iter().flat_map(|p| p.points.iter().map(|at| at[0])).collect();
        }
        if self.kind == "ring" { self.segs().into_iter().flat_map(part).collect() } else { part(self.leds).collect() }
    }
}

/// `#rrggbb` or `#rgb`; anything unreadable is black.
pub fn hex_to_rgb(s: &str) -> Rgb {
    let mut s = s.trim_start_matches('#').to_string();
    if s.len() == 3 {
        s = s.chars().flat_map(|c| [c, c]).collect();
    }
    let byte = |i: usize| s.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok()).map(f64::from);
    match (byte(0), byte(2), byte(4)) {
        (Some(r), Some(g), Some(b)) => [r, g, b],
        _ => [0.0; 3],
    }
}

fn mix(a: Rgb, b: Rgb, f: f64) -> Rgb {
    let f = f.clamp(0.0, 1.0);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * f)
}

/// Fully saturated hue, as Python's colorsys computes it.
fn hue(h: f64) -> Rgb {
    let h = h.rem_euclid(1.0) * 6.0;
    let f = h - h.trunc();
    let (p, q, t) = (0.0, 1.0 - f, 1.0 - (1.0 - f));
    let c = match h as i64 % 6 {
        0 => [1.0, t, p],
        1 => [q, 1.0, p],
        2 => [p, 1.0, t],
        3 => [p, q, 1.0],
        4 => [t, p, 1.0],
        _ => [1.0, p, q],
    };
    c.map(|v| v * 255.0)
}

/// One colour per breath.  `blend` (0..0.5) is the part of a breath on either side of its
/// darkest point in which one colour turns into the next.
fn breath_color(colors: &[Rgb], cycle: f64, blend: f64) -> Rgb {
    let (n, i, at) = (colors.len(), cycle as usize, cycle.rem_euclid(1.0));
    let (from, to, f) = if at < blend {
        (i + n - 1, i, 0.5 + at / blend / 2.0)
    } else if at > 1.0 - blend {
        (i, i + 1, (at - 1.0 + blend) / blend / 2.0)
    } else {
        return colors[i % n];
    };
    mix(colors[from % n], colors[to % n], f * f * (3.0 - 2.0 * f))
}

/// `v` as a byte that is right on average: dark light has so few levels that each one shows
/// as a step.  In between, neighbouring LEDs and frames take turns between two levels.
/// Quarters are enough, and finer ones would flicker slowly.  The golden ratio keeps the
/// turns even, also for a device that skips every other frame.
fn dithered(v: f64, led: usize, tick: usize) -> u8 {
    let turn = ((tick as f64 + led as f64 * 3.0) * 0.618_033_988_75).fract();
    ((v * 4.0).round() / 4.0 + turn) as u8
}

/// Smooth cyclic gradient through the colours.
fn palette(colors: &[Rgb], x: f64) -> Rgb {
    let n = colors.len();
    if n == 1 {
        return colors[0];
    }
    let x = x.rem_euclid(1.0) * n as f64;
    let i = x as usize;
    mix(colors[i % n], colors[(i + 1) % n], x - i as f64)
}

pub fn num(spec: &Value, key: &str, default: f64) -> f64 {
    spec.get(key).and_then(Value::as_f64).unwrap_or(default)
}

fn flag(spec: &Value, key: &str) -> bool {
    spec.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// Map speed 0..100 to a period in seconds (slow..fast).
fn period(spec: &Value, slow: f64, fast: f64) -> f64 {
    slow * (fast / slow).powf(num(spec, "speed", 50.0).clamp(0.0, 100.0) / 100.0)
}

// ---------------------------------------------------------------- screen layout
// Where each fan, strip and keyboard sits on the screen for screen_area "layout".  Stored
// per zone as one item per segment, in fractions of the screen (x of the width, y of the
// height):
//   ring:     {"x", "y", "r", "rot"}   centre, radius (of the height), angle of LED 1 in degrees
//   strip:    {"x0", "y0", "x1", "y1"} first and last LED
//   keyboard: {"x", "y", "w", "h"?}    centre, width and, once stretched, height; without
//                                      "h" the keys keep their proportions
//   shape:    {"x", "y", "w", "h"?}    an own part (panel, double ring ...), like a keyboard
// A header set up part by part has one item per part, each of the part's kind.

/// The screen's width over its height.
pub const ASPECT: f64 = 16.0 / 9.0;
/// Default sizes on the screen: a fan's radius (of the height), a keyboard's and an own
/// part's width and a strip's length (of the width).
const DEFAULT_RING: f64 = 0.15;
const DEFAULT_KEYBOARD: f64 = 0.5;
const DEFAULT_PART: f64 = 0.3;
const DEFAULT_STRIP: f64 = 0.3;

fn round4(v: f64) -> Value {
    json!((v * 1e4).round() / 1e4)
}

impl Zone {
    /// How segment `s` is placed: "ring", "linear", "matrix" (the whole keyboard) or
    /// "custom" (an own part or an arc in its box).
    pub fn seg_kind(&self, s: usize) -> &'static str {
        match self.parts.get(s) {
            Some(p) if p.kind == "arc" => "custom",
            Some(p) => p.kind,
            None if self.kind == "ring" || self.kind == "matrix" => self.kind,
            None => "linear",
        }
    }

    /// The proportions of a box-shaped segment: the keys of a keyboard, the box of a part.
    fn seg_size(&self, s: usize) -> [f64; 2] {
        self.parts.get(s).map_or(self.kbsize, |p| p.size)
    }
}

/// Every segment of every zone in a grid, so nothing overlaps before the user arranges it.
pub fn default_screen_layout(zones: &[Zone]) -> Map<String, Value> {
    let items: Vec<(&Zone, usize)> = zones.iter().flat_map(|z| (0..z.segs().len()).map(move |s| (z, s))).collect();
    let mut out = Map::new();
    // what is on the screen gets a cell of a grid over the picture, the rest waits in the middle
    let count = items.iter().filter(|(z, s)| on_screen(z, *s)).count().max(1);
    let cols = ((count as f64 * ASPECT).sqrt().ceil() as usize).max(1);
    let rows = count.div_ceil(cols);
    let (cw, ch) = (1.0 / cols as f64, 1.0 / rows as f64);
    let mut k = 0;
    for (z, s) in items {
        let (cx, cy) = if on_screen(z, s) {
            k += 1;
            ((((k - 1) % cols) as f64 + 0.5) * cw, (((k - 1) / cols) as f64 + 0.5) * ch)
        } else {
            (0.5, 0.5)
        };
        // the same sizes as "Default size" beside one in the GUI (ScreenLayout.qml)
        let it = match z.seg_kind(s) {
            "ring" => json!({"x": round4(cx), "y": round4(cy), "r": DEFAULT_RING, "rot": 0}),
            "matrix" => json!({"x": round4(cx), "y": round4(cy), "w": DEFAULT_KEYBOARD}),
            "custom" => json!({"x": round4(cx), "y": round4(cy), "w": DEFAULT_PART}),
            _ => json!({"x0": round4(cx - DEFAULT_STRIP / 2.0), "y0": round4(cy),
                        "x1": round4(cx + DEFAULT_STRIP / 2.0), "y1": round4(cy)}),
        };
        let list = out.entry(z.id.clone()).or_insert_with(|| json!([]));
        list.as_array_mut().unwrap().push(it);
    }
    out
}

/// The stored places, and the default ones where a zone or segment has none (or one of
/// the wrong kind, after a strip became a fan).
pub fn resolve_screen_layout(zones: &[Zone], stored: &Value) -> Map<String, Value> {
    let mut dflt = default_screen_layout(zones);
    let mut out = Map::new();
    for z in zones {
        let want = |s| match z.seg_kind(s) {
            "ring" => "r",
            "matrix" | "custom" => "w",
            _ => "x0",
        };
        let mine = stored[&z.id].as_array();
        let items = dflt.remove(&z.id).unwrap_or_default();
        let items = items.as_array().into_iter().flatten().enumerate().map(|(i, d)| {
            let Some(own) = mine.and_then(|m| m.get(i)) else { return d.clone() };
            if own.get(want(i)).is_some_and(Value::is_number) {
                return own.clone();
            }
            // placed as a strip before (arcs were): the box goes there, as wide as it was long
            let at = |k: &str| own.get(k).and_then(Value::as_f64);
            match (want(i), at("x0"), at("y0"), at("x1"), at("y1")) {
                ("w", Some(x0), Some(y0), Some(x1), Some(y1)) => {
                    let w = (x1 - x0).hypot((y1 - y0) / ASPECT).max(0.05);
                    json!({"x": round4((x0 + x1) / 2.0), "y": round4((y0 + y1) / 2.0), "w": round4(w)})
                }
                _ => d.clone(),
            }
        });
        out.insert(z.id.clone(), items.collect());
    }
    out
}

/// Whether segment `s` of the zone has a place on the screen: every part set up on a header (not
/// the LEDs left over, the "rest" part) and every keyboard whose keys are known.
pub fn on_screen(zone: &Zone, s: usize) -> bool {
    if zone.kind == "matrix" {
        return zone.keys.iter().any(Option::is_some);
    }
    zone.parts.get(s).is_some_and(|p| p.component != "rest")
}

/// Screen point and half the height of the spot to sample (fractions of the height) for
/// every LED of the zone.  A part turned or mirrored in the layout editor is so here too.
pub fn layout_points(zone: &Zone, items: &[Value]) -> Vec<(f64, f64, f64)> {
    let get = |it: Option<&Value>, k: &str, d: f64| it.and_then(|i| i.get(k)).and_then(Value::as_f64).unwrap_or(d);
    let mut pts = vec![];
    if zone.kind == "matrix" {
        let it = items.first();
        let [kw, kh] = zone.kbsize;
        let w = get(it, "w", 0.5);
        let h = Some(get(it, "h", 0.0)).filter(|h| *h > 0.0).unwrap_or(w * ASPECT * kh / kw);
        let (x0, y0) = (get(it, "x", 0.5) - w / 2.0, get(it, "y", 0.5) - h / 2.0);
        let unit = (h / kh).min(w * ASPECT / kw); // one key, as a fraction of the height
        for i in 0..zone.leds {
            pts.push(match zone.keys.get(i).copied().flatten() {
                Some(k) => (
                    x0 + (k[0] + k[2] / 2.0) / kw * w,
                    y0 + (k[1] + k[3] / 2.0) / kh * h,
                    (unit * k[2].min(k[3]) / 2.0).max(0.015),
                ),
                None => (x0 + w / 2.0, y0 + h / 2.0, h / 2.0), // an LED without a key: the whole keyboard
            });
        }
        return pts;
    }
    for (s, size) in zone.segs().into_iter().enumerate() {
        let it = items.get(s);
        let kind = zone.seg_kind(s);
        if kind == "custom" {
            // an own part: its LEDs where they sit in its box
            let [pw, ph] = zone.seg_size(s);
            let w = get(it, "w", 0.3);
            let h = Some(get(it, "h", 0.0)).filter(|h| *h > 0.0).unwrap_or(w * ASPECT * ph / pw);
            let (x0, y0) = (get(it, "x", 0.5) - w / 2.0, get(it, "y", 0.5) - h / 2.0);
            // half the way to the next LED, of the height
            let spot = (h / ph).min(w * ASPECT / pw) * zone.parts[s].gap() * 0.5;
            for p in &zone.parts[s].points {
                pts.push((x0 + p[0] * w, y0 + p[1] * h, spot.max(0.015)));
            }
        } else if kind == "ring" {
            let (x, y) = (get(it, "x", 0.5), get(it, "y", 0.5));
            let r = get(it, "r", 0.15).max(0.01);
            let ry = get(it, "ry", r).max(0.01); // pulled out of round: the height on its own
            let rot = get(it, "rot", 0.0).to_radians();
            let h = (r.min(ry) * 0.45).max(0.03);
            for i in 0..size {
                let own = zone.parts.get(s).and_then(|p| p.points.get(i));
                let a = rot + own.map_or(i as f64 / size as f64 * 2.0 * PI, |p| (p[0] - 0.5).atan2(0.5 - p[1]));
                pts.push((x + r * a.sin() / ASPECT, y - ry * a.cos(), h));
            }
        } else {
            let (x0, y0, x1, y1) = (get(it, "x0", 0.1), get(it, "y0", 0.5), get(it, "x1", 0.9), get(it, "y1", 0.5));
            let length = ((x1 - x0) * ASPECT).hypot(y1 - y0);
            let h = (length / size.max(1) as f64 * 0.6).max(0.03);
            let upright = zone.parts.get(s).is_some_and(|p| p.size[1] > p.size[0]);
            for i in 0..size {
                let own = zone.parts.get(s).and_then(|p| p.points.get(i));
                let f = own.map_or((i as f64 + 0.5) / size as f64, |p| p[usize::from(upright)]);
                pts.push((x0 + (x1 - x0) * f, y0 + (y1 - y0) * f, h));
            }
        }
    }
    pts
}

#[derive(Default)]
struct Twinkle {
    leds: Vec<(f64, usize)>,
    last: f64,
}

/// What the screen effect keeps for one zone: the colours shown and when they were updated.
struct Follow {
    px: Vec<Rgb>,
    last: f64,
}

/// Mean colours of screen rectangles, valid for one frame only: all zones share them.
#[derive(Default)]
struct Samples {
    frame: Option<Frame>,
    memo: HashMap<[i64; 4], Rgb>,
}

pub struct Engine {
    twinkle: HashMap<String, Twinkle>,
    follow: HashMap<String, Follow>,
    samples: Samples,
    /// Time and number of the current frame.
    now: f64,
    tick: usize,
    /// Where each zone sits on the screen, for screen_area "layout" (see [`resolve_screen_layout`]).
    pub layout: Map<String, Value>,
    /// Latest screen thumbnail; None while there is no capture.
    pub frames: Box<dyn Fn() -> Option<Frame> + Send>,
}

impl Default for Engine {
    fn default() -> Self {
        Engine {
            twinkle: HashMap::new(),
            follow: HashMap::new(),
            samples: Samples::default(),
            now: f64::NAN,
            tick: 0,
            layout: Map::new(),
            frames: Box::new(|| None),
        }
    }
}

impl Engine {
    pub fn with_screen(capture: Arc<Capture>) -> Self {
        Engine { frames: Box::new(move || capture.frame()), ..Default::default() }
    }

    /// One frame of `zone` at time `t`; `temp` looks up a sensor.
    pub fn render(&mut self, zone: &Zone, spec: &Value, t: f64, temp: &dyn Fn(&str) -> Option<f64>) -> Vec<u8> {
        let n = zone.leds;
        let effect = spec.get("effect").and_then(Value::as_str).unwrap_or("static");
        if n == 0 || effect == "off" {
            return vec![0; n * 3];
        }
        let mut colors: Vec<Rgb> = match spec.get("colors").and_then(Value::as_array) {
            Some(list) => list.iter().map(|c| hex_to_rgb(c.as_str().unwrap_or(""))).collect(),
            None => vec![],
        };
        if colors.is_empty() {
            colors.push([255.0; 3]);
        }
        let second = |default: Rgb| colors.get(1).copied().unwrap_or(default);
        let sign = if flag(spec, "reverse") { -1.0 } else { 1.0 };

        let px: Vec<Rgb> = match effect {
            "breathing" => {
                let cycle = t / period(spec, 8.0, 1.5);
                // how dark it gets, and how long the colours take to change, both in percent
                let dark = num(spec, "dark", 12.0).clamp(0.0, 100.0) / 100.0;
                let blend = num(spec, "blend", 100.0).clamp(0.0, 100.0) / 200.0;
                let c = breath_color(&colors, cycle, blend);
                let v = (1.0 - (cycle.rem_euclid(1.0) * 2.0 * PI).cos()) / 2.0;
                let v = dark + (1.0 - dark) * v.powf(1.1);
                vec![c.map(|x| x * v); n]
            }
            "spectrum" => vec![hue(t / period(spec, 40.0, 3.0)); n],
            "rainbow" | "gradient" => {
                let scale = Some(num(spec, "scale", 1.0)).filter(|s| *s != 0.0).unwrap_or(1.0);
                let moving = num(spec, "speed", 50.0) > 0.0;
                let phase = if moving { sign * t / period(spec, 20.0, 1.5) } else { 0.0 };
                let at = zone.positions().into_iter().map(|p| p * scale - phase);
                if effect == "rainbow" { at.map(hue).collect() } else { at.map(|x| palette(&colors, x)).collect() }
            }
            "spin" | "comet" => {
                let bg = second([0.0; 3]);
                let turn = (sign * t / period(spec, 6.0, 0.6)).rem_euclid(1.0);
                let tail = num(spec, "tail", 3.0).max(1.0);
                let segs = if effect == "spin" { zone.segs() } else { vec![n] };
                let one = |size: usize| {
                    let (bg, fg, size_f) = (bg, colors[0], size as f64);
                    (0..size).map(move |i| {
                        let d = (turn * size_f - i as f64).rem_euclid(size_f);
                        let f = if d < tail { (1.0 - d / tail).max(0.0) } else { 0.0 };
                        mix(bg, fg, f * f)
                    })
                };
                segs.into_iter().flat_map(one).collect()
            }
            "twinkle" => self.twinkle(zone, spec, t, &colors),
            "screen" => self.screen(zone, spec, t),
            "temperature" => {
                let (lo, hi) = (num(spec, "temp_low", 30.0), num(spec, "temp_high", 80.0));
                let (cold, hot) = (colors[0], second([255.0, 0.0, 0.0]));
                let sensor = spec.get("sensor").and_then(Value::as_str).unwrap_or("cpu");
                let c = match temp(sensor) {
                    // blink: sensor missing
                    None => mix([0.0; 3], [255.0, 120.0, 0.0], ((t * 6.0).sin() + 1.0) / 2.0),
                    Some(now) => {
                        let f = if hi > lo { (now - lo) / (hi - lo) } else { 1.0 };
                        match colors.get(2) {
                            Some(mid) if f < 0.5 => mix(cold, *mid, f * 2.0),
                            Some(mid) => mix(*mid, hot, (f - 0.5) * 2.0),
                            None => mix(cold, hot, f),
                        }
                    }
                };
                vec![c; n]
            }
            _ => vec![colors[0]; n],
        };

        let brightness = (num(spec, "brightness", 100.0).clamp(0.0, 100.0) / 100.0).powi(2); // perceptual
        if t != self.now {
            (self.now, self.tick) = (t, self.tick.wrapping_add(1));
        }
        let tick = self.tick;
        let mut out: Vec<u8> = if effect == "breathing" {
            let led = |(i, c): (usize, &Rgb)| c.map(|v| dithered(v * brightness, i, tick));
            px.iter().enumerate().flat_map(led).collect()
        } else {
            px.iter().flatten().map(|v| (v * brightness + 0.5) as u8).collect()
        };
        out.resize(n * 3, 0);
        let floor = num(spec, "min_brightness", 0.0).clamp(0.0, 100.0) / 100.0;
        if floor > 0.0 {
            lift(&mut out, floor, spec, colors[0]);
        }
        out
    }

    /// Colours from the screen: the whole picture, the screen edge around each fan, or the
    /// spot the user placed each fan, strip or keyboard on (`self.layout`).
    fn screen(&mut self, zone: &Zone, spec: &Value, t: f64) -> Vec<Rgb> {
        let n = zone.leds;
        let st = self.follow.entry(zone.id.clone()).or_insert_with(|| Follow { px: vec![[0.0; 3]; n], last: t });
        st.px.resize(n, [0.0; 3]);
        let Some(frame) = (self.frames)() else { return st.px.clone() };
        if !self.samples.frame.as_ref().is_some_and(|f| Arc::ptr_eq(f, &frame)) {
            self.samples = Samples { frame: Some(frame.clone()), memo: HashMap::new() };
        }
        let memo = &mut self.samples.memo;
        let invert = flag(spec, "invert"); // as if the picture were a negative; the samples are shared
        let mut smp = |r: [f64; 4]| {
            let key = r.map(|v| (v * 1e4).round_ties_even() as i64);
            let c = *memo.entry(key).or_insert_with(|| {
                let [x0, y0, x1, y1] = key.map(|k| k as f64 / 1e4);
                screen::sample(&frame, x0, y0, x1, y1)
            });
            if invert { c.map(|v| 255.0 - v) } else { c }
        };
        let spec_str = |k, d| spec.get(k).and_then(Value::as_str).unwrap_or(d);
        let area = spec_str("screen_area", "edges");
        let mut target: Vec<Rgb> = if area == "full" {
            vec![smp([0.0, 0.0, 1.0, 1.0]); n]
        } else if area == "layout" {
            // only what has a place on the screen takes colours from it, the rest stays dark
            let Some(own) = self.layout.get(&zone.id) else { return vec![[0.0; 3]; n] };
            let items = own.as_array().map_or(&[][..], Vec::as_slice);
            let mut v: Vec<Rgb> = layout_points(zone, items)
                .into_iter()
                .map(|(x, y, h)| {
                    let hx = h / ASPECT;
                    smp([(x - hx).max(0.0), (y - h).max(0.0), (x + hx).min(1.0), (y + h).min(1.0)])
                })
                .collect();
            v.resize(n, [0.0; 3]);
            // parts not on the screen stay dark
            let mut from = 0;
            for (s, size) in zone.segs().into_iter().enumerate() {
                if !on_screen(zone, s) {
                    v[from.min(n)..(from + size).min(n)].fill([0.0; 3]);
                }
                from += size;
            }
            v
        } else if zone.kind == "ring" {
            let sign = if flag(spec, "reverse") { -1.0 } else { 1.0 };
            let mut v = vec![];
            for size in zone.segs() {
                for i in 0..size {
                    let a = (i as f64 / size as f64) * 2.0 * PI * sign;
                    // point on the screen border in this direction, LED 0 at the top
                    let (dx, dy) = (a.sin(), -a.cos());
                    let k = 0.5 / dx.abs().max(dy.abs());
                    let (cx, cy, d) = (0.5 + dx * k, 0.5 + dy * k, 0.12);
                    v.push(smp([(cx - d).max(0.0), (cy - d).max(0.0), (cx + d).min(1.0), (cy + d).min(1.0)]));
                }
            }
            v
        } else {
            let rev = flag(spec, "reverse");
            (0..n)
                .map(|i| {
                    let x = (if rev { n - 1 - i } else { i }) as f64 / n as f64;
                    smp([x, 0.0, x + 1.0 / n as f64, 1.0])
                })
                .collect()
        };
        // "black": what is darker on the screen counts as black; from there to twice as
        // bright it fades in, so nothing flickers at the edge, and above it nothing changes
        let black = num(spec, "black", 0.0).clamp(0.0, 50.0) * 2.55;
        if black > 0.0 {
            for c in &mut target {
                let level = c.iter().fold(0.0_f64, |a, v| a.max(*v));
                let f = ((level - black) / black).clamp(0.0, 1.0);
                *c = c.map(|v| v * f);
            }
        }
        let sat = num(spec, "saturation", 40.0) / 100.0;
        if sat != 0.0 {
            let f = 1.0 + 1.5 * sat;
            for c in &mut target {
                let m = (c[0] + c[1] + c[2]) / 3.0;
                *c = c.map(|v| (m + (v - m) * f).clamp(0.0, 255.0));
            }
        }
        let dt = (t - st.last).clamp(0.0, 0.5);
        st.last = t;
        let tau = period(spec, 1.0, 0.03); // seconds to follow a change
        let f = if tau > 0.0 { 1.0 - (-dt / tau).exp() } else { 1.0 };
        for (px, to) in st.px.iter_mut().zip(target) {
            *px = mix(*px, to, f);
        }
        st.px.clone()
    }

    fn twinkle(&mut self, zone: &Zone, spec: &Value, t: f64, colors: &[Rgb]) -> Vec<Rgb> {
        let st = self.twinkle.entry(zone.id.clone()).or_insert_with(|| Twinkle { last: t, ..Default::default() });
        st.leds.resize(zone.leds, (0.0, 0));
        let dt = (t - st.last).clamp(0.0, 0.2);
        st.last = t;
        let fade = dt / period(spec, 3.0, 0.4);
        // LEDs one sparkle lights up; wider ones start less often, so the density stays alike
        let width = num(spec, "width", 1.0).clamp(1.0, 20.0) as usize;
        let chance = num(spec, "density", 30.0) / 100.0 * dt * 2.0 / width as f64;
        let bg = hex_to_rgb(spec.get("background").and_then(Value::as_str).unwrap_or("#000000"));
        for (v, color) in &mut st.leds {
            *v = (*v - fade).max(0.0);
            if *v <= 0.0 && fastrand::f64() < chance {
                *v = 1.0;
                *color = fastrand::usize(..colors.len());
            }
        }
        let glow = |v: f64| if v > 0.0 { (v * PI).sin() } else { 0.0 };
        if width == 1 {
            return st.leds.iter().map(|(v, color)| mix(bg, colors[*color % colors.len()], glow(*v))).collect();
        }
        // each sparkle spreads over `width` LEDs, brightest in the middle; on a fan it
        // wraps around, a strip ends at its end
        let mut level = vec![(0.0, 0usize); zone.leds];
        let (mid, half) = ((width - 1) as f64 / 2.0, width as f64 / 2.0);
        let mut start = 0;
        for size in zone.segs() {
            for k in 0..size {
                let (v, color) = st.leds[start + k];
                if v <= 0.0 {
                    continue;
                }
                for o in 0..width {
                    let j = (k + o) as i64 - (width as i64 - 1) / 2;
                    let j = if zone.kind == "ring" { j.rem_euclid(size as i64) } else { j };
                    if !(0..size as i64).contains(&j) {
                        continue;
                    }
                    let d = (o as f64 - mid).abs() / half;
                    let w = glow(v) * (1.0 - d * d);
                    let slot = &mut level[start + j as usize];
                    if w > slot.0 {
                        *slot = (w, color);
                    }
                }
            }
            start += size;
        }
        level.into_iter().map(|(w, color)| mix(bg, colors[color % colors.len()], w)).collect()
    }
}

/// No LED gets darker than `floor` (0..1, same perceptual scale as brightness).
///
/// Dim LEDs are lifted keeping their colour.  Black ones take the background (if
/// the effect has one) or the effect's first colour.
fn lift(out: &mut [u8], floor: f64, spec: &Value, first: Rgb) {
    let target = 255.0 * floor * floor;
    let bg = hex_to_rgb(spec.get("background").and_then(Value::as_str).unwrap_or("#000000"));
    let max = |c: Rgb| c[0].max(c[1]).max(c[2]);
    let fill = [bg, first, [255.0; 3]].into_iter().find(|c| max(*c) > 0.0).unwrap_or([255.0; 3]);
    for led in out.as_chunks_mut::<3>().0 {
        let mut c: Rgb = [led[0], led[1], led[2]].map(f64::from);
        if max(c) >= target {
            continue;
        }
        if max(c) == 0.0 {
            c = fill;
        }
        let k = target / max(c);
        for i in 0..3 {
            led[i] = (c[i] * k + 0.5) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyboard;
    use crate::screen::{H, W};
    use std::sync::Mutex;

    fn zone(leds: usize, segments: Vec<usize>, kind: &'static str) -> Zone {
        Zone { id: "z".into(), device: "d".into(), name: "n".into(), leds, segments, kind, ..Default::default() }
    }

    /// An engine that sees a screen whose left half is red and right half blue.
    fn halves() -> Engine {
        let f: Frame =
            Arc::new((0..W * H).flat_map(|i| if i % W < W / 2 { [255, 0, 0] } else { [0, 0, 255] }).collect());
        Engine { frames: Box::new(move || Some(f.clone())), ..Default::default() }
    }

    #[test]
    fn dark_grey_on_the_screen_counts_as_black() {
        let shown = |grey: u8, black: Value| {
            let f: Frame = Arc::new(vec![grey; W * H * 3]);
            let mut e = Engine { frames: Box::new(move || Some(f.clone())), ..Default::default() };
            let spec =
                json!({"effect": "screen", "speed": 100, "saturation": 0, "screen_area": "full", "black": black});
            settled(&mut e, &zone(1, vec![1], "linear"), &spec)[0]
        };
        assert_eq!([shown(30, json!(0)), shown(30, Value::Null)], [30, 30], "off unless set");
        assert_eq!([shown(20, json!(10)), shown(25, json!(10))], [0, 0]);
        assert!((1..38).contains(&shown(38, json!(10))), "fades in");
        assert_eq!(
            [shown(52, json!(10)), shown(255, json!(10)), shown(255, json!(50))],
            [52, 255, 255],
            "bright stays"
        );
    }

    #[test]
    fn the_screen_as_a_negative() {
        let mut e = halves(); // red on the left, blue on the right
        let two = zone(2, vec![2], "linear");
        let spec = |more: Value| {
            let mut s = json!({"effect": "screen", "speed": 100, "saturation": 0, "screen_area": "edges"});
            s.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            s
        };
        assert_eq!(settled(&mut e, &two, &spec(json!({"invert": true}))), [0, 255, 255, 255, 255, 0]);
        let mut e = halves(); // the same samples, not inverted for another zone
        settled(&mut e, &Zone { id: "other".into(), ..two.clone() }, &spec(json!({"invert": true})));
        assert_eq!(settled(&mut e, &two, &spec(json!({}))), [255, 0, 0, 0, 0, 255]);
        e.layout = Default::default();
        assert_eq!(
            settled(&mut e, &two, &spec(json!({"invert": true, "screen_area": "layout"}))),
            [0; 6],
            "no place: dark"
        );
    }

    /// Run the screen effect long enough to follow the picture fully.
    fn settled(e: &mut Engine, z: &Zone, spec: &Value) -> Vec<u8> {
        (0..40).map(|i| e.render(z, spec, f64::from(i) * 0.1, &|_| None)).last().unwrap()
    }

    #[test]
    fn same_frames_as_the_python_version() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("../tests/effects.json")).unwrap();
        assert!(cases.len() > 400);
        for c in cases.iter().filter(|c| c["spec"]["effect"] != "breathing") {
            let z = &c["zone"];
            let zone = zone(
                z["leds"].as_u64().unwrap() as usize,
                z["segments"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as usize).collect(),
                if z["kind"] == "ring" { "ring" } else { "linear" },
            );
            let temp = |s: &str| (s == "cpu").then_some(61.5);
            let got = Engine::default().render(&zone, &c["spec"], c["t"].as_f64().unwrap(), &temp);
            let hex: String = got.iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(hex, c["rgb"].as_str().unwrap(), "{c}");
        }
    }

    #[test]
    fn same_screen_frames_as_the_python_version() {
        let ref_: Value = serde_json::from_str(include_str!("../tests/screen.json")).unwrap();
        let unhex = |s: &str| -> Vec<u8> {
            (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
        };
        let frames: Vec<Frame> =
            ref_["frames"].as_array().unwrap().iter().map(|f| Arc::new(unhex(f.as_str().unwrap()))).collect();
        let cases = ref_["cases"].as_array().unwrap();
        assert!(cases.len() > 100);
        for c in cases {
            let z = &c["zone"];
            let zone = zone(
                z["leds"].as_u64().unwrap() as usize,
                z["segments"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as usize).collect(),
                if z["kind"] == "ring" { "ring" } else { "linear" },
            );
            let now = Arc::new(Mutex::new(None));
            let mut engine = Engine {
                frames: Box::new({
                    let now = now.clone();
                    move || now.lock().unwrap().clone()
                }),
                ..Default::default()
            };
            for step in c["steps"].as_array().unwrap() {
                *now.lock().unwrap() = step["frame"].as_u64().map(|i| frames[i as usize].clone());
                let got = engine.render(&zone, &c["spec"], step["t"].as_f64().unwrap(), &|_| None);
                let hex: String = got.iter().map(|b| format!("{b:02x}")).collect();
                assert_eq!(hex, step["rgb"].as_str().unwrap(), "{} {step}", c["spec"]);
            }
        }
    }

    #[test]
    fn breathing_is_smooth_in_the_dark() {
        let z = zone(1, vec![], "linear");
        let run = |more: Value| -> Vec<Vec<u8>> {
            let mut spec = json!({"effect": "breathing", "speed": 40, "colors": ["#00e5ff", "#7c4dff"]});
            spec.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            let mut e = Engine::default();
            (0..1200).map(|i| e.render(&z, &spec, f64::from(i) / 60.0, &|_| None)).collect()
        };
        let top = |f: &Vec<u8>| *f.iter().max().unwrap();
        // the two looks the app offers: never quite dark, or out for the change of colour
        let (flowing, out) = (run(json!({})), run(json!({"dark": 0, "blend": 0})));
        assert!(flowing.iter().map(top).min() >= Some(20));
        assert_eq!(out.iter().map(top).min(), Some(0));
        for frames in [flowing, out] {
            let jump = frames.windows(2).flat_map(|w| [0, 1, 2].map(|i| w[0][i].abs_diff(w[1][i]))).max();
            assert!(jump <= Some(8), "{jump:?}");
            // it never stands still for long while there is light
            let still =
                frames.windows(8).filter(|w| top(&w[0]) > 3 && top(&w[0]) < 200 && w.iter().all(|f| *f == w[0]));
            assert_eq!(still.count(), 0);
        }
        // right on average, also if only every other frame arrives
        for step in [1, 2] {
            let sum: usize = (0..400).map(|i| usize::from(dithered(8.25, 0, i * step))).sum();
            assert!((3290..=3310).contains(&sum), "{sum}");
        }
    }

    #[test]
    fn twinkle_lights_up_and_keeps_its_length() {
        let zone = zone(50, vec![], "linear");
        let spec = serde_json::json!({"effect": "twinkle", "colors": ["#ff0000"], "density": 100});
        let mut e = Engine::default();
        let lit = (0..100).any(|i| {
            let f = e.render(&zone, &spec, i as f64 * 0.05, &|_| None);
            assert_eq!(f.len(), 150);
            f.iter().any(|b| *b > 0)
        });
        assert!(lit);
    }

    #[test]
    fn a_wide_sparkle_spreads_within_its_fan_or_strip() {
        for (kind, want) in [("ring", vec![8, 9, 10, 11, 15]), ("linear", vec![8, 9, 10, 11])] {
            let z = zone(24, vec![8, 8, 8], kind);
            let spec = serde_json::json!({"effect": "twinkle", "colors": ["#ffffff"], "width": 5, "density": 0});
            let mut e = Engine::default();
            e.render(&z, &spec, 0.0, &|_| None);
            e.twinkle.get_mut("z").unwrap().leds[9] = (0.5, 0); // a sparkle at its brightest: LED 2 of fan 2
            let out = e.render(&z, &spec, 0.0, &|_| None);
            let lit: Vec<usize> = (0..24).filter(|i| out[i * 3] > 0).collect();
            assert_eq!(lit, want, "{kind}: a fan wraps, a strip ends");
            assert_eq!((0..24).max_by_key(|i| out[i * 3]), Some(9));
        }
    }

    #[test]
    fn placed_fans_and_strips_take_their_spot_of_the_screen() {
        let parts = |items| crate::components::chain(&items, &json!({})).unwrap();
        let two = parts(json!([{"component": "fan_8"}, {"component": "fan_8"}]));
        let fans = Zone { id: "fans".into(), parts: two, ..zone(16, vec![8, 8], "ring") };
        let one = parts(json!([{"component": "strip", "leds": 10}]));
        let strip = Zone { id: "strip".into(), parts: one, ..zone(10, vec![10], "linear") };
        let both = [fans.clone(), strip.clone()];
        let dflt = resolve_screen_layout(&both, &Value::Null);
        assert_eq!(dflt["fans"].as_array().unwrap().len(), 2);
        assert!(dflt["strip"][0]["x0"].is_number());
        // fan 1 left, fan 2 right, the strip from right to left
        let stored = json!({"fans": [{"x": 0.2, "y": 0.5, "r": 0.1, "rot": 0}, {"x": 0.8, "y": 0.5, "r": 0.1, "rot": 0}],
                            "strip": [{"x0": 0.95, "y0": 0.1, "x1": 0.05, "y1": 0.1}]});
        let mut e = halves();
        e.layout = resolve_screen_layout(&both, &stored);
        let spec = json!({"effect": "screen", "speed": 100, "saturation": 0, "screen_area": "layout"});
        let f = settled(&mut e, &fans, &spec);
        let s = settled(&mut e, &strip, &spec);
        assert!(f[0] > 200 && f[8 * 3 + 2] > 200, "fan 1 red, fan 2 blue");
        assert!(s[2] > 200 && s[9 * 3] > 200, "the strip starts blue on the right and ends red on the left");
        // a strip's place stored for a fan: the fan gets its default
        let bad = resolve_screen_layout(
            std::slice::from_ref(&fans),
            &json!({"fans": [{"x0": 0, "y0": 0, "x1": 1, "y1": 1}]}),
        );
        assert!(bad["fans"][0]["r"].is_number());
        assert_eq!(Engine::default().render(&fans, &spec, 0.0, &|_| None).len(), 48, "no screen: dark, no crash");
    }

    #[test]
    fn parts_lie_on_the_screen_as_the_layout_editor_turned_them() {
        let pts = |shape: Value, place: Value| {
            let parts = crate::components::chain(&json!([{"shape": shape}]), &json!({})).unwrap();
            let n = parts[0].points.len();
            layout_points(&Zone { segments: vec![n], parts, ..zone(n, vec![], "linear") }, &[place])
        };
        let fan = |more: Value, rot: f64| {
            let mut s = json!({"type": "ring", "leds": 4});
            s.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            pts(s, json!({"x": 0.5, "y": 0.5, "r": 0.1, "rot": rot}))
        };
        let near = |p: (f64, f64, f64), x: f64, y: f64| {
            (p.0 - 0.5 - x * 0.1 / ASPECT).abs() < 1e-9 && (p.1 - 0.5 - y * 0.1).abs() < 1e-9
        };
        let plain = fan(json!({}), 0.0);
        assert!(near(plain[0], 0.0, -1.0) && near(plain[1], 1.0, 0.0), "from the top clockwise");
        let mirrored = fan(json!({"mirror": true}), 0.0);
        assert!(near(mirrored[0], 0.0, -1.0) && near(mirrored[1], -1.0, 0.0), "the other way round");
        assert!(near(fan(json!({"turn": 90}), 0.0)[0], 1.0, 0.0));
        assert!(near(fan(json!({"turn": 90}), 90.0)[0], 0.0, 1.0), "turned on the screen as well");
        let line = |mirror: bool| {
            pts(
                json!({"type": "line", "leds": 5, "mirror": mirror}),
                json!({"x0": 0.0, "y0": 0.5, "x1": 1.0, "y1": 0.5}),
            )
        };
        assert!((line(false)[0].0 - 0.1).abs() < 1e-9 && (line(true)[0].0 - 0.9).abs() < 1e-9);
    }

    #[test]
    fn a_fan_pulled_into_an_oval() {
        let fan = zone(4, vec![4], "ring");
        let pts = layout_points(&fan, &[json!({"x": 0.5, "y": 0.5, "r": 0.1, "ry": 0.3, "rot": 0})]);
        assert!((pts[0].1 - 0.2).abs() < 1e-9 && (pts[2].1 - 0.8).abs() < 1e-9, "LED 1 and 3 0.3 above and below");
        assert!((pts[1].0 - (0.5 + 0.1 / ASPECT)).abs() < 1e-9, "LED 2 still 0.1 to the side");
    }

    #[test]
    fn a_mixed_chain_places_each_part_by_its_kind() {
        let light =
            json!({"components": [{"id": "panel", "name": "Panel", "shape": {"type": "grid", "w": 2, "h": 1}}]});
        let items = json!([{"component": "fan_8"}, {"component": "strip", "leds": 4}, {"component": "panel"}]);
        let parts = crate::components::chain(&items, &light).unwrap();
        let z = Zone { segments: vec![8, 4, 2], parts, ..zone(14, vec![], "linear") };
        let dflt = resolve_screen_layout(std::slice::from_ref(&z), &Value::Null);
        let kinds: Vec<bool> = ["r", "x0", "w"].iter().enumerate().map(|(i, k)| dflt["z"][i][k].is_number()).collect();
        assert_eq!(kinds, [true, true, true], "a ring, a strip and a box");
        // the fan on the left, the strip on the right, the panel across the middle: red | blue
        let mut e = halves();
        e.layout = serde_json::from_value(json!({"z": [{"x": 0.2, "y": 0.5, "r": 0.1, "rot": 0},
            {"x0": 0.7, "y0": 0.5, "x1": 0.9, "y1": 0.5}, {"x": 0.5, "y": 0.5, "w": 0.6}]}))
        .unwrap();
        let spec = json!({"effect": "screen", "speed": 100, "saturation": 0, "screen_area": "layout"});
        let out = settled(&mut e, &z, &spec);
        let red = |i: usize| out[i * 3] > 200 && out[i * 3 + 2] < 50;
        let blue = |i: usize| out[i * 3 + 2] > 200 && out[i * 3] < 50;
        assert!((0..8).all(red) && (8..12).all(blue), "the fan red, the strip blue");
        assert!(red(12) && blue(13), "the panel's left LED red, its right one blue");
        // the LEDs left over have no place and stay dark
        let mut e = halves();
        e.layout = serde_json::from_value(json!({"z": [{"x": 0.2, "y": 0.5, "r": 0.1, "rot": 0},
            {"x0": 0.7, "y0": 0.5, "x1": 0.9, "y1": 0.5}, {"x": 0.5, "y": 0.5, "w": 0.6}]}))
        .unwrap();
        let mut z = z;
        z.parts[0].component = "rest".into();
        let out = settled(&mut e, &z, &spec);
        let dark = |i: usize| out[i * 3..i * 3 + 3] == [0, 0, 0];
        assert!((0..8).all(dark) && (8..12).all(blue) && red(12), "all but the rest");
    }

    #[test]
    fn an_arc_keeps_its_shape_on_the_screen() {
        let items = json!([{"shape": {"type": "arc", "leds": 5, "span": 180}}]);
        let parts = crate::components::chain(&items, &json!({})).unwrap();
        let z = Zone { segments: vec![5], parts, ..zone(5, vec![], "linear") };
        // it was placed as a strip before: the box sits there, as wide
        let old = json!({"z": [{"x0": 0.3, "y0": 0.5, "x1": 0.7, "y1": 0.5}]});
        let lay = resolve_screen_layout(std::slice::from_ref(&z), &old);
        assert_eq!(lay["z"][0], json!({"x": 0.5, "y": 0.5, "w": 0.4}));
        let pts = layout_points(&z, lay["z"].as_array().unwrap());
        assert!(pts[2].1 < pts[1].1 && pts[1].1 < pts[0].1, "the middle on top");
        assert!((pts[0].1 - pts[4].1).abs() < 1e-9 && pts[0].0 < pts[4].0, "both ends below, left to right");
        // round, not squeezed: as high as half its width
        assert!(((pts[4].0 - pts[0].0) * ASPECT / 2.0 - (pts[0].1 - pts[2].1)).abs() < 1e-3);
        let next = ((pts[1].0 - pts[0].0) * ASPECT).hypot(pts[1].1 - pts[0].1);
        assert!((pts[0].2 - next / 2.0).abs() < 1e-3, "each LED looks half the way to the next");
    }

    #[test]
    fn a_keyboard_on_the_screen_and_in_a_gradient() {
        let names: Vec<String> = ["Key: Escape", "Key: Number Pad +", ""].map(String::from).into();
        let map = keyboard::resolve(&names, None, &json!({"layout": "iso"}));
        let kb = Zone { keys: map.keys, kbsize: map.size, ..zone(3, vec![3], "matrix") };
        assert!(resolve_screen_layout(std::slice::from_ref(&kb), &Value::Null)["z"][0]["w"].is_number());
        let mut e = halves();
        for place in [json!({"x": 0.5, "y": 0.5, "w": 0.9}), json!({"x": 0.5, "y": 0.5, "w": 0.9, "h": 1.0})] {
            e.layout = serde_json::from_value(json!({"z": [place]})).unwrap();
            let spec = json!({"effect": "screen", "speed": 100, "saturation": 0, "screen_area": "layout"});
            let out = settled(&mut e, &kb, &spec);
            assert!(out[0] > 200 && out[5] > 200, "Escape on the left red, the number pad on the right blue");
        }
        // a gradient runs across the keys: Escape at the left, the number pad far right
        let pos = kb.positions();
        assert!(pos[0] < 0.05 && pos[1] > 0.9 && pos[2] == 0.0);
        assert_eq!(e.render(&kb, &json!({"effect": "rainbow", "speed": 0}), 0.0, &|_| None).len(), 9);
    }
}
