//! libratbag: what mice store themselves (DPI, polling rate, buttons, their own light).

use super::{Found, Source, Usb, text};
use crate::watch;
use ratbag_sys::{Mouse, Session};
use serde_json::{Value, json};

const KIND: &str = "mouse";

struct Known {
    mouse: Mouse,
    place: String,
}

pub struct Ratbag {
    // before the session: libratbag keeps it alive until the last mouse is gone
    mice: Vec<Known>,
    session: Session,
}

pub fn start() -> Option<Box<dyn Source>> {
    let Some(session) = Session::new() else {
        eprintln!("WARNING mice: libratbag does not start");
        return None;
    };
    Some(Box::new(Ratbag { mice: vec![], session }))
}

impl Ratbag {
    fn mouse(&self, node: &str) -> Option<&Mouse> {
        self.mice.iter().map(|k| &k.mouse).find(|m| m.node == node)
    }
}

impl Source for Ratbag {
    fn name(&self) -> &'static str {
        "libratbag"
    }

    fn scan(&mut self, _: &watch::Nodes, _: &dyn Fn(&str, &str) -> bool) {}

    fn scan_with(&mut self, nodes: &watch::Nodes, skip: &dyn Fn(&str, &str) -> bool, usb: Usb) {
        self.mice
            .retain(|k| nodes.get(&k.mouse.node).is_some_and(|(p, _)| *p == k.place) && !skip(&k.mouse.node, KIND));
        for (node, (place, _)) in nodes {
            // an excluded device is not even asked
            if self.mouse(node).is_some() || skip(node, KIND) {
                continue;
            }
            // one at a time: another source may be asking the same mouse, and the answers would mix
            let mut found = vec![];
            usb(place, &mut || found = self.session.scan(&|n| n != node));
            self.mice.extend(found.into_iter().map(|mouse| Known { mouse, place: place.clone() }));
        }
    }

    fn forget(&mut self, node: &str) {
        self.mice.retain(|k| k.mouse.node != node);
    }

    fn devices(&self) -> Vec<Found> {
        let found = |k: &Known| {
            let (vendor, product) = k.mouse.ids();
            Found {
                node: k.mouse.node.clone(),
                ids: format!("{vendor:04x}:{product:04x}"),
                name: k.mouse.name(),
                kind: KIND,
            }
        };
        self.mice.iter().map(found).collect()
    }

    fn describe(&self, node: &str) -> Vec<Value> {
        let Some(m) = self.mouse(node) else { return vec![] };
        settings(&m.describe(), &button_names(m.ids()))
    }

    fn after(&self, node: &str) -> Value {
        self.mouse(node).map_or(Value::Null, |m| after(&m.describe(), &button_names(m.ids())))
    }

    fn note(&self) -> Option<&'static str> {
        Some(text("Stored in the mouse, also works without NeoRGB. NeoRGB makes a backup before the first change."))
    }

    fn change(&mut self, node: &str, id: &str, value: &Value) -> Result<(), String> {
        let m = self.mouse(node).ok_or("The mouse is gone")?;
        m.change(&patch(&m.describe(), id, value)?)
    }

    fn backup(&self, node: &str) -> Value {
        self.mouse(node).map_or(Value::Null, Mouse::describe)
    }
}

fn mode_name(mode: &str) -> &str {
    match mode {
        "off" => text("off"),
        "on" => text("Steady"),
        "cycle" => text("Colour shift"),
        "breathing" => text("Breathing"),
        other => other,
    }
}

/// The settings of the active profile, as the app shows them, from `Mouse::describe()`.
pub fn settings(d: &Value, names: &[String]) -> Vec<Value> {
    let profiles = d["profiles"].as_array().map_or(&[][..], Vec::as_slice);
    let active = d["profile"].as_u64().unwrap_or(0) as usize;
    let Some(p) = profiles.get(active) else { return vec![] };
    let list = |k: &str| p[k].as_array().map_or(&[][..], Vec::as_slice);
    let mut out = vec![];
    if profiles.len() > 1 {
        let options: Vec<_> = (0..profiles.len()).map(|i| json!({"value": i, "name": (i + 1).to_string()})).collect();
        out.push(json!({"id": "profile", "name": text("Profile in the mouse"), "type": "choice", "value": active,
                        "options": options}));
    }
    if !list("resolutions").is_empty() {
        out.push(json!({"id": "dpi", "name": text("DPI steps"), "type": "steps", "value": p["resolutions"],
                        "min": p["dpi_min"], "max": p["dpi_max"]}));
    }
    if !list("rates").is_empty() {
        let options: Vec<_> = list("rates").iter().map(|r| json!({"value": r, "name": r.to_string()})).collect();
        out.push(
            json!({"id": "rate", "name": text("Polling rate"), "type": "choice", "unit": "Hz", "value": p["rate"],
                        "options": options}),
        );
    }
    let leds = list("leds");
    for (n, led) in leds.iter().enumerate() {
        let light = text("Light of the mouse");
        let group = if leds.len() > 1 { format!("{light} {}", n + 1) } else { light.into() };
        let modes = led["modes"].as_array().map_or(&[][..], Vec::as_slice);
        let options: Vec<_> =
            modes.iter().filter_map(Value::as_str).map(|m| json!({"value": m, "name": mode_name(m)})).collect();
        out.push(json!({"id": format!("led{n}.mode"), "name": text("Mode"), "group": group, "type": "choice",
                        "value": led["mode"], "options": options, "light": true}));
        // stays in place in the modes that have no colour of their own, so nothing jumps
        if led["mono"] != true {
            let idle = !matches!(led["mode"].as_str(), Some("on" | "breathing"));
            out.push(json!({"id": format!("led{n}.color"), "name": text("Colour"), "group": group, "type": "color",
                            "value": led["color"], "light": true, "idle": idle}));
        }
    }
    if !list("buttons").is_empty() {
        // some mice have room for more buttons than they have
        let idle = |p: &Value, i: usize| matches!(p["buttons"][i]["action"].as_str(), None | Some("none" | "unknown"));
        let mut buttons = p["buttons"].clone();
        for (i, b) in buttons.as_array_mut().into_iter().flatten().enumerate() {
            if profiles.iter().all(|p| idle(p, i)) {
                b["unused"] = json!(true);
            }
        }
        out.push(json!({"id": "buttons", "name": text("Button assignment"), "type": "buttons", "value": buttons,
                        "names": names}));
    }
    out
}

/// What the app shows as soon as another profile is chosen.
fn after(d: &Value, names: &[String]) -> Value {
    let profile = |i: usize| {
        let mut d = d.clone();
        d["profile"] = json!(i);
        (i.to_string(), json!(settings(&d, names)))
    };
    let all: serde_json::Map<_, _> = (0..d["profiles"].as_array().map_or(0, Vec::len)).map(profile).collect();
    let mut out = json!({"profile": all});
    // another light mode: whether the colour can be chosen changes at once, not when the mouse answers
    let active = d["profile"].as_u64().unwrap_or(0) as usize;
    let leds = d["profiles"][active]["leds"].as_array().map_or(0, Vec::len);
    for n in 0..leds {
        let modes = d["profiles"][active]["leds"][n]["modes"].as_array().cloned().unwrap_or_default();
        let each: serde_json::Map<_, _> = modes
            .iter()
            .filter_map(Value::as_str)
            .map(|m| {
                let mut d = d.clone();
                d["profiles"][active]["leds"][n]["mode"] = json!(m);
                (m.to_string(), json!(settings(&d, names)))
            })
            .collect();
        out[format!("led{n}.mode")] = json!(each);
    }
    out
}

/// What `Mouse::change` takes for a change of one setting.  The settings are those of the
/// active profile.
pub fn patch(d: &Value, id: &str, value: &Value) -> Result<Value, String> {
    let profile = d["profile"].as_u64().unwrap_or(0);
    let led =
        id.strip_prefix("led").and_then(|r| r.split_once('.')).and_then(|(n, f)| Some((n.parse::<u64>().ok()?, f)));
    Ok(match (id, led) {
        ("profile", _) => json!({"profile": value, "active": true}),
        ("rate", _) => json!({"profile": profile, "rate": value}),
        ("buttons", _) => json!({"profile": profile, "button": value["index"], "action": value["action"]}),
        ("dpi", _) => {
            let mut p = json!({"profile": profile, "resolution": value["index"]});
            for k in ["dpi", "active", "enabled"].iter().filter(|k| !value[**k].is_null()) {
                p[*k] = value[*k].clone();
            }
            p
        }
        (_, Some((n, "mode"))) => json!({"profile": profile, "led": n, "mode": value}),
        (_, Some((n, "color"))) => json!({"profile": profile, "led": n, "color": value}),
        _ => return Err(format!("unknown setting {id}")),
    })
}

fn is_kone_xp_air(ids: (u32, u32)) -> bool {
    matches!(ids, (0x1e7d, 0x2cb6) | (0x10f5, 0x5017))
}

/// Names of the buttons where we know them; the others are counted.
fn button_names(ids: (u32, u32)) -> Vec<String> {
    const KONE_XP_AIR: [&str; 15] = [
        "Left button",
        "Right button",
        "Wheel click",
        "Wheel up",
        "Wheel down",
        "Daumentaste 1",
        "Daumentaste 2",
        "Plus button",
        "Minus button",
        "Daumentaste 3",
        "Daumentaste 4",
        "Wheel left",
        "Wheel right",
        "Easy-Shift button",
        "Profiltaste",
    ];
    if !is_kone_xp_air(ids) {
        return vec![];
    }
    let shifted = KONE_XP_AIR.iter().map(|n| format!("Easy-Shift + {n}"));
    KONE_XP_AIR.iter().map(|n| n.to_string()).chain(shifted).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mouse() -> Value {
        let step = |dpi: u32, active: bool| json!({"dpi": dpi, "active": active, "enabled": true, "switchable": true});
        let can = json!({"none": true, "button": true, "special": true, "key": true});
        let led = |mode: &str| json!({"mode": mode, "modes": ["off", "on", "cycle", "breathing"], "color": "#ff6a00", "brightness": 255});
        let profile = |active: bool| {
            json!({"active": active, "enabled": true, "rate": 1000, "rates": [500, 1000],
                   "resolutions": [step(400, false), step(800, true)], "dpi_min": 50, "dpi_max": 19000,
                   "buttons": [{"action": "button:1", "can": can}], "leds": [led("on")]})
        };
        json!({"name": "M", "profile": 1, "profiles": [profile(false), profile(true)]})
    }

    fn by_id<'a>(s: &'a [Value], id: &str) -> &'a Value {
        s.iter().find(|s| s["id"] == id).unwrap_or(&Value::Null)
    }

    fn ids(s: &[Value]) -> Vec<&str> {
        s.iter().map(|s| s["id"].as_str().unwrap()).collect()
    }

    #[test]
    fn the_active_profile_becomes_settings() {
        let s = settings(&mouse(), &["Left button".into()]);
        assert_eq!(ids(&s), ["profile", "dpi", "rate", "led0.mode", "led0.color", "buttons"]);
        assert_eq!(by_id(&s, "profile")["value"], 1);
        assert_eq!(by_id(&s, "profile")["options"][1], json!({"value": 1, "name": "2"}));
        assert_eq!((&by_id(&s, "dpi")["type"], &by_id(&s, "dpi")["max"]), (&json!("steps"), &json!(19000)));
        assert_eq!(by_id(&s, "dpi")["value"][1]["active"], true);
        assert_eq!((&by_id(&s, "rate")["unit"], &by_id(&s, "rate")["value"]), (&json!("Hz"), &json!(1000)));
        assert_eq!(by_id(&s, "led0.mode")["options"][1], json!({"value": "on", "name": "Steady"}));
        assert_eq!(by_id(&s, "led0.color")["group"], "Light of the mouse");
        assert_eq!(by_id(&s, "led0.color")["idle"], false);
        assert_eq!(by_id(&s, "buttons")["names"], json!(["Left button"]));
    }

    #[test]
    fn a_button_is_unused_if_no_profile_uses_it() {
        let mut m = mouse();
        let list = |a: &str| json!([{"action": "button:1"}, {"action": a}, {"action": "unknown"}]);
        m["profiles"][0]["buttons"] = list("key:30");
        m["profiles"][1]["buttons"] = list("none");
        let s = settings(&m, &[]);
        let unused: Vec<_> = (0..3).map(|i| by_id(&s, "buttons")["value"][i]["unused"] == true).collect();
        assert_eq!(unused, [false, false, true]);
    }

    #[test]
    fn another_profile_shows_its_own_values() {
        let mut m = mouse();
        m["profiles"][0]["rate"] = json!(500);
        let a = after(&m, &[]);
        let first = a["profile"]["0"].as_array().unwrap();
        assert_eq!((&by_id(first, "profile")["value"], &by_id(first, "rate")["value"]), (&json!(0), &json!(500)));
    }

    #[test]
    fn another_light_mode_shows_at_once_whether_the_colour_counts() {
        let mut m = mouse();
        m["profiles"][1]["leds"][0]["mode"] = json!("off");
        let a = after(&m, &[]);
        let on = a["led0.mode"]["on"].as_array().unwrap();
        assert_eq!((&by_id(on, "led0.mode")["value"], &by_id(on, "led0.color")["idle"]), (&json!("on"), &json!(false)));
        let off = a["led0.mode"]["off"].as_array().unwrap();
        assert_eq!(by_id(off, "led0.color")["idle"], true);
    }

    #[test]
    fn what_the_mouse_cannot_do_is_left_out() {
        let mut m = mouse();
        m["profiles"] = json!([m["profiles"][1].clone()]);
        m["profile"] = json!(0);
        m["profiles"][0]["leds"][0]["mode"] = json!("cycle");
        m["profiles"][0]["rates"] = json!([]);
        assert_eq!(ids(&settings(&m, &[])), ["dpi", "led0.mode", "led0.color", "buttons"]);
        assert_eq!(by_id(&settings(&m, &[]), "led0.color")["idle"], true);
        m["profiles"][0]["leds"][0]["mono"] = json!(true);
        assert_eq!(ids(&settings(&m, &[])), ["dpi", "led0.mode", "buttons"]);
        m["profiles"][0]["leds"] = json!([m["profiles"][0]["leds"][0].clone(), m["profiles"][0]["leds"][0].clone()]);
        assert_eq!(by_id(&settings(&m, &[]), "led1.mode")["group"], "Light of the mouse 2");
        assert_eq!(settings(&json!({"profiles": []}), &[]), Vec::<Value>::new());
    }

    #[test]
    fn changes_go_to_the_active_profile() {
        let m = mouse();
        let p = |id: &str, v: Value| patch(&m, id, &v).unwrap();
        assert_eq!(p("profile", json!(0)), json!({"profile": 0, "active": true}));
        assert_eq!(p("rate", json!(500)), json!({"profile": 1, "rate": 500}));
        assert_eq!(
            p("dpi", json!({"index": 1, "dpi": 1200, "active": true})),
            json!({"profile": 1, "resolution": 1, "dpi": 1200, "active": true})
        );
        assert_eq!(
            p("buttons", json!({"index": 0, "action": "key:113"})),
            json!({"profile": 1, "button": 0, "action": "key:113"})
        );
        assert_eq!(p("led0.mode", json!("off")), json!({"profile": 1, "led": 0, "mode": "off"}));
        assert_eq!(p("led0.color", json!("#00ff00")), json!({"profile": 1, "led": 0, "color": "#00ff00"}));
        assert!(patch(&m, "led.mode", &json!("on")).is_err());
    }

    #[test]
    fn the_kone_has_names_for_both_layers() {
        assert_eq!(button_names((0x1e7d, 0x2cb6)).len(), 30);
        assert_eq!(button_names((0x1e7d, 0x2cb6))[15], "Easy-Shift + Left button");
        assert!(button_names((1, 2)).is_empty());
    }
}
