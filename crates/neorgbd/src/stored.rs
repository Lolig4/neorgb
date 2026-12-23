//! Devices that store what they are told, such as graphics cards: their own effects run on them.
//!
//! Such a device writes every colour to its memory, which wears out if it gets a new one with
//! every frame.  So it gets an effect once, and only what changes afterwards.

use crate::effects::{hex_to_rgb, num};
use openrgb_sys::{Color, ColorMode, DeviceInfo, Mode, ModeParams};
use serde_json::{Map, Value, json};

/// Effects of ours and what devices call the same, the best match first.
const SAME: [(&str, &[&str]); 6] = [
    ("static", &["Static"]),
    ("breathing", &["Breathing", "Breath"]),
    ("spectrum", &["Spectrum Cycle", "Color Cycle", "Fade"]),
    ("rainbow", &["Rainbow Wave", "Rainbow"]),
    ("comet", &["Comet"]),
    ("twinkle", &["Twinkle", "Starlight", "Stars"]),
];

/// What the name of such a mode ends in.
const CIRCUIT: &str = " (circuit)";

/// A mode with its settings, ready to be sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub mode: u32,
    pub params: ModeParams,
}

/// Whether a device has no live colours and stores the ones it gets.
pub fn stores(i: &DeviceInfo) -> bool {
    let direct = i.direct_mode().and_then(|m| i.modes.iter().find(|x| x.index == m));
    direct.is_some_and(|m| m.color_mode == ColorMode::ModeSpecific && m.saves())
}

/// Our name for a mode: that of the same effect here, else one made from the device's name.
fn id(modes: &[Mode], m: &Mode) -> String {
    let ours = SAME.iter().find(|(_, names)| {
        let first = names.iter().find_map(|n| modes.iter().find(|x| x.name == *n));
        first.is_some_and(|x| x.index == m.index)
    });
    ours.map_or_else(|| format!("hw:{}", m.name), |(id, _)| id.to_string())
}

/// The same mode with all zones of the device working together, which OpenRGB lists apart.
fn circuit<'a>(modes: &'a [Mode], m: &Mode) -> Option<&'a Mode> {
    modes.iter().find(|x| x.name.strip_suffix(CIRCUIT) == Some(&m.name))
}

/// The effects to choose from, by id, as the app gets those of the service: name and settings.
pub fn effects(modes: &[Mode], ours: &Value) -> Value {
    let mut out = Map::new();
    let extra = |m: &Mode| modes.iter().any(|x| circuit(modes, x).is_some_and(|c| c.index == m.index));
    for m in modes.iter().filter(|m| !extra(m)) {
        let id = id(modes, m);
        let mut params = vec![];
        if m.color_mode == ColorMode::ModeSpecific {
            params.push(match m.colors_max {
                0 | 1 => "colors1",
                2 => "colors2",
                _ => "colors",
            });
        }
        if m.has_speed() {
            params.push("speed");
        }
        if m.has_left_right() {
            params.push("reverse");
        }
        let name = ours[&id]["name"].as_str().unwrap_or(&m.name);
        out.insert(id, json!({"name": name, "params": params, "brightness": m.has_brightness()}));
    }
    out.insert("off".into(), ours["off"].clone());
    out.into()
}

/// What to send for a spec.  An effect the device does not have, such as a global one that
/// only the service can draw, becomes its first colour.
pub fn run(modes: &[Mode], spec: &Value) -> Option<Run> {
    let effect = spec["effect"].as_str().unwrap_or("static");
    let still = || modes.iter().find(|m| id(modes, m) == "static");
    let m = if effect == "off" { still() } else { modes.iter().find(|m| id(modes, m) == effect).or_else(still) }?;
    let m = circuit(modes, m).unwrap_or(m); // only a device as a whole has these
    let percent = |v: f64, min: u32, max: u32| {
        let at = min as f64 + (max as f64 - min as f64) * v.clamp(0.0, 100.0) / 100.0;
        at.round() as u32
    };
    let bright = if effect == "off" { 0.0 } else { num(spec, "brightness", 100.0) };
    let colors = (m.color_mode == ColorMode::ModeSpecific).then(|| {
        let own = spec["colors"].as_array().map(Vec::as_slice).unwrap_or_default();
        let count = own.len().clamp(m.colors_min as usize, m.colors_max.max(m.colors_min) as usize);
        let color = |i: usize| {
            let c = match own.get(i).and_then(Value::as_str) {
                _ if effect == "off" => [0.0; 3],
                Some(hex) => hex_to_rgb(hex),
                None if i == 0 => [255.0; 3],
                None => m.colors.get(i).map_or([0.0; 3], |c| [c.r as f64, c.g as f64, c.b as f64]),
            };
            // a mode without a brightness gets darker colours instead
            let dim = if m.has_brightness() { 1.0 } else { bright.clamp(0.0, 100.0) / 100.0 };
            let [r, g, b] = c.map(|v| (v * dim).round() as u8);
            Color::new(r, g, b)
        };
        (0..count).map(color).collect()
    });
    let params = ModeParams {
        speed: m.has_speed().then(|| percent(num(spec, "speed", 50.0), m.speed_min, m.speed_max)),
        brightness: m.has_brightness().then(|| percent(bright, m.brightness_min, m.brightness_max)),
        direction: m.has_left_right().then_some(u32::from(spec["reverse"] == json!(true))),
        color_mode: None,
        colors,
    };
    Some(Run { mode: m.index, params })
}

/// What the app draws in place of an effect that runs on the device, where nobody can look.
pub fn stand_in(effects: &Value, spec: &Value) -> Value {
    let effect = spec["effect"].as_str().unwrap_or("static");
    let mut out = spec.clone();
    let known = !effects[effect].is_null();
    let has = |p: &str| effects[effect]["params"].as_array().is_some_and(|l| l.contains(&json!(p)));
    if known && !["colors", "colors1", "colors2"].into_iter().any(has) {
        out["colors"] = json!(["#ff0000", "#ffd000", "#00ff00", "#00c8ff", "#0000ff", "#ff00ff"]); // the device picks them
    }
    if known && !effect.starts_with("hw:") {
        return out;
    }
    out["effect"] = json!(match () {
        _ if !known => "static",
        _ if has("colors2") || has("colors") => "gradient",
        _ if has("colors1") => "breathing",
        _ => "rainbow",
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::BUILTIN;

    fn mode(index: u32, name: &str, flags: u32, colors: u32) -> Mode {
        Mode {
            index,
            name: name.into(),
            flags: flags | Mode::FLAG_AUTOMATIC_SAVE,
            color_mode: if colors > 0 { ColorMode::ModeSpecific } else { ColorMode::None },
            speed_min: 200,
            speed_max: 0,
            speed: 20,
            brightness_min: 0,
            brightness_max: 100,
            brightness: 100,
            direction: 0,
            colors_min: colors,
            colors_max: colors,
            colors: vec![Color::new(1, 2, 3); colors as usize],
        }
    }

    fn modes() -> Vec<Mode> {
        use Mode as M;
        vec![
            mode(0, "Static", M::FLAG_HAS_BRIGHTNESS, 1),
            mode(1, "Fade", M::FLAG_HAS_SPEED, 0),
            mode(2, "Duet", M::FLAG_HAS_SPEED | M::FLAG_HAS_DIRECTION_LR, 2),
            mode(3, "Stars", M::FLAG_HAS_SPEED | M::FLAG_HAS_BRIGHTNESS, 1),
            mode(4, "Duet (circuit)", M::FLAG_HAS_SPEED | M::FLAG_HAS_DIRECTION_LR, 2),
        ]
    }

    #[test]
    fn the_same_effect_has_our_name() {
        let e = effects(&modes(), &BUILTIN["effects"]);
        let ids: Vec<_> = e.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(ids, ["static", "spectrum", "hw:Duet", "twinkle", "off"]);
        assert_eq!(e["twinkle"], json!({"name": "Twinkle", "params": ["colors1", "speed"], "brightness": true}));
        assert_eq!(e["hw:Duet"]["params"], json!(["colors2", "speed", "reverse"]));
    }

    #[test]
    fn a_spec_becomes_a_mode() {
        let r = |spec: Value| run(&modes(), &spec).unwrap();
        let duet =
            r(json!({"effect": "hw:Duet", "colors": ["#ff0000"], "speed": 75, "reverse": true, "brightness": 50}));
        assert_eq!(
            (duet.mode, duet.params.speed, duet.params.direction),
            (4, Some(50), Some(1)),
            "zones work together"
        );
        // no brightness of its own: darker colours; the missing one is the device's
        assert_eq!(duet.params.colors, Some(vec![Color::new(128, 0, 0), Color::new(1, 1, 2)]));
        assert_eq!(r(json!({"effect": "twinkle"})).mode, 3, "it has no such variant");
        let off = r(json!({"effect": "off", "colors": ["#ff0000"]}));
        assert_eq!((off.mode, off.params.brightness, off.params.colors), (0, Some(0), Some(vec![Color::new(0, 0, 0)])));
        // only the service can draw this one
        let screen = r(json!({"effect": "gradient", "colors": ["#00ff00", "#0000ff"]}));
        assert_eq!((screen.mode, screen.params.colors), (0, Some(vec![Color::new(0, 255, 0)])));
    }

    #[test]
    fn the_app_shows_something_like_it() {
        let e = effects(&modes(), &BUILTIN["effects"]);
        let shown = |id: &str| stand_in(&e, &json!({"effect": id}))["effect"].clone();
        assert_eq!([shown("twinkle"), shown("hw:Duet"), shown("screen")], ["twinkle", "gradient", "static"]);
    }
}
