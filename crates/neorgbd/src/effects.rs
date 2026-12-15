//! Software lighting effects.
//!
//! Every effect renders one zone (a chain of LEDs) into R,G,B bytes.  A zone may
//! be split into segments (one per fan or strip) so ring effects run on each fan
//! separately.  tests/effects.json holds frames of the Python version; both have
//! to produce the same bytes.

use crate::screen::{self, Capture, Frame};
use serde_json::Value;
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Arc;

type Rgb = [f64; 3];

#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub id: String,
    pub device: String,
    pub name: String,
    pub leds: usize,
    /// LEDs per sub device; ignored unless they add up to `leds`.
    pub segments: Vec<usize>,
    /// "linear", "ring" or "single".
    pub kind: &'static str,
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

    /// 0..1 position of each LED.  Rings map around the fan, strips along.
    fn positions(&self) -> Vec<f64> {
        let part = |n: usize| (0..n).map(move |i| i as f64 / n as f64);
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
    /// Latest screen thumbnail; None while there is no capture.
    pub frames: Box<dyn Fn() -> Option<Frame> + Send>,
}

impl Default for Engine {
    fn default() -> Self {
        Engine {
            twinkle: HashMap::new(),
            follow: HashMap::new(),
            samples: Samples::default(),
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
                let c = colors[cycle as usize % colors.len()];
                let v = (1.0 - (cycle.rem_euclid(1.0) * 2.0 * PI).cos()) / 2.0;
                let v = 0.03 + 0.97 * v * v;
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
        let mut out: Vec<u8> = px.iter().flatten().map(|v| (v * brightness + 0.5) as u8).collect();
        out.resize(n * 3, 0);
        let floor = num(spec, "min_brightness", 0.0).clamp(0.0, 100.0) / 100.0;
        if floor > 0.0 {
            lift(&mut out, floor, spec, colors[0]);
        }
        out
    }

    /// Colours from the screen: the whole picture, or the screen edge around each fan.
    fn screen(&mut self, zone: &Zone, spec: &Value, t: f64) -> Vec<Rgb> {
        let n = zone.leds;
        let st = self.follow.entry(zone.id.clone()).or_insert_with(|| Follow { px: vec![[0.0; 3]; n], last: t });
        st.px.resize(n, [0.0; 3]);
        let Some(frame) = (self.frames)() else { return st.px.clone() };
        if !self.samples.frame.as_ref().is_some_and(|f| Arc::ptr_eq(f, &frame)) {
            self.samples = Samples { frame: Some(frame.clone()), memo: HashMap::new() };
        }
        let memo = &mut self.samples.memo;
        let mut smp = |r: [f64; 4]| {
            let key = r.map(|v| (v * 1e4).round_ties_even() as i64);
            *memo.entry(key).or_insert_with(|| {
                let [x0, y0, x1, y1] = key.map(|k| k as f64 / 1e4);
                screen::sample(&frame, x0, y0, x1, y1)
            })
        };
        let spec_str = |k, d| spec.get(k).and_then(Value::as_str).unwrap_or(d);
        let mut target: Vec<Rgb> = if spec_str("screen_area", "edges") == "full" {
            vec![smp([0.0, 0.0, 1.0, 1.0]); n]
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
        let chance = num(spec, "density", 30.0) / 100.0 * dt * 2.0;
        let bg = hex_to_rgb(spec.get("background").and_then(Value::as_str).unwrap_or("#000000"));
        st.leds
            .iter_mut()
            .map(|(v, color)| {
                *v = (*v - fade).max(0.0);
                if *v <= 0.0 && fastrand::f64() < chance {
                    *v = 1.0;
                    *color = fastrand::usize(..colors.len());
                }
                mix(bg, colors[*color % colors.len()], if *v > 0.0 { (*v * PI).sin() } else { 0.0 })
            })
            .collect()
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
    use std::sync::Mutex;

    #[test]
    fn same_frames_as_the_python_version() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("../tests/effects.json")).unwrap();
        assert!(cases.len() > 400);
        for c in &cases {
            let z = &c["zone"];
            let zone = Zone {
                id: "z".into(),
                device: "d".into(),
                name: "n".into(),
                leds: z["leds"].as_u64().unwrap() as usize,
                segments: z["segments"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as usize).collect(),
                kind: if z["kind"] == "ring" { "ring" } else { "linear" },
            };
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
            let zone = Zone {
                id: "z".into(),
                device: "d".into(),
                name: "n".into(),
                leds: z["leds"].as_u64().unwrap() as usize,
                segments: z["segments"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as usize).collect(),
                kind: if z["kind"] == "ring" { "ring" } else { "linear" },
            };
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
    fn twinkle_lights_up_and_keeps_its_length() {
        let zone =
            Zone { id: "z".into(), device: "d".into(), name: "n".into(), leds: 50, segments: vec![], kind: "linear" };
        let spec = serde_json::json!({"effect": "twinkle", "colors": ["#ff0000"], "density": 100});
        let mut e = Engine::default();
        let lit = (0..100).any(|i| {
            let f = e.render(&zone, &spec, i as f64 * 0.05, &|_| None);
            assert_eq!(f.len(), 150);
            f.iter().any(|b| *b > 0)
        });
        assert!(lit);
    }
}
