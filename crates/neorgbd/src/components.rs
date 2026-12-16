//! What hangs on an addressable header: a chain of parts (fans, strips, own shapes).
//!
//! A part's LEDs have positions in a box of their own: fractions 0..1 across and down,
//! with the box's real proportions in `size`.  Built-in parts are in builtin.json
//! ("components"); the user's own ones in the settings (`lighting.components`).  Each
//! part is made from a shape:
//!
//! * `{"type": "ring", "leds": 8}`: a fan, LED 1 at the top, clockwise
//! * `{"type": "line", "leds": 30}`: a strip
//! * `{"type": "grid", "w": 8, "h": 4, "snake": true}`: a panel, row by row
//! * `{"type": "double", "outer": 12, "inner": 6}`: two rings, the outer one first
//! * `{"type": "free", "w": 10, "h": 6, "points": [[x, y], ...]}`: LEDs set one by one
//!   on a grid, in their order on the wire
//!
//! A chain is stored per device and zone (`devices[key].chains["<zone>"]`) as a list of
//! `{"component": id, "leds"?: n, "name"?: text}`; `leds` sets the length of a part
//! marked `"variable": true` (a strip, a ring of any size).

use crate::config::BUILTIN;
use serde_json::{Map, Value, json};
use std::f64::consts::PI;

/// The most LEDs one part may have.
pub const MAX_LEDS: usize = 600;

/// One part of a chain, as the effects and the app see it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub name: String,
    pub component: String,
    /// "ring", "linear" or "custom".
    pub kind: &'static str,
    /// Position of each LED in the part's box, 0..1 across and down.
    pub points: Vec<[f64; 2]>,
    /// The box's proportions.
    pub size: [f64; 2],
}

impl Part {
    pub fn leds(&self) -> usize {
        self.points.len()
    }

    pub fn describe(&self) -> Value {
        let round = |v: f64| (v * 1e4).round() / 1e4;
        let points: Vec<[f64; 2]> = self.points.iter().map(|p| p.map(round)).collect();
        json!({"name": self.name, "component": self.component, "kind": self.kind, "leds": self.leds(),
               "points": points, "size": self.size})
    }
}

fn count(v: &Value, key: &str) -> Option<usize> {
    v[key].as_u64().map(|n| n as usize).filter(|n| (1..=MAX_LEDS).contains(n))
}

fn ring(n: usize, r: f64) -> impl Iterator<Item = [f64; 2]> {
    (0..n).map(move |i| {
        let a = i as f64 / n as f64 * 2.0 * PI;
        [0.5 + r * a.sin(), 0.5 - r * a.cos()]
    })
}

/// The part a shape makes, still without a name; `leds` overrides the length of a ring or line.
pub fn shape(s: &Value, leds: Option<usize>) -> Result<Part, String> {
    let n = |key: &str| count(s, key).ok_or_else(|| format!("{key}: 1 bis {MAX_LEDS} LEDs"));
    let part = |kind, points, size| Ok(Part { kind, points, size, ..Default::default() });
    match s["type"].as_str().unwrap_or("") {
        "ring" => {
            let k = leds.map_or_else(|| n("leds"), Ok)?;
            part("ring", ring(k, 0.42).collect(), [1.0, 1.0])
        }
        "line" => {
            let k = leds.map_or_else(|| n("leds"), Ok)?;
            part("linear", (0..k).map(|i| [(i as f64 + 0.5) / k as f64, 0.5]).collect(), [k as f64, 1.0])
        }
        "grid" => {
            let (w, h) = (n("w")?, n("h")?);
            if w * h > MAX_LEDS {
                return Err(format!("höchstens {MAX_LEDS} LEDs"));
            }
            let snake = s["snake"] == true;
            let at = |i: usize| {
                let (row, col) = (i / w, i % w);
                let col = if snake && row % 2 == 1 { w - 1 - col } else { col };
                [(col as f64 + 0.5) / w as f64, (row as f64 + 0.5) / h as f64]
            };
            part("custom", (0..w * h).map(at).collect(), [w as f64, h as f64])
        }
        "double" => {
            let (outer, inner) = (n("outer")?, n("inner")?);
            part("custom", ring(outer, 0.45).chain(ring(inner, 0.25)).collect(), [1.0, 1.0])
        }
        "free" => {
            let (w, h) = (n("w")?, n("h")?);
            let cell = |p: &Value| Some([p[0].as_f64()?, p[1].as_f64()?]);
            let points: Vec<[f64; 2]> = s["points"].as_array().into_iter().flatten().filter_map(cell).collect();
            if points.is_empty() || points.len() > MAX_LEDS {
                return Err(format!("1 bis {MAX_LEDS} LEDs setzen"));
            }
            let inside = |p: &[f64; 2]| (0.0..w as f64).contains(&p[0]) && (0.0..h as f64).contains(&p[1]);
            if !points.iter().all(inside) {
                return Err("eine LED liegt außerhalb des Rasters".into());
            }
            let norm = points.iter().map(|p| [(p[0] + 0.5) / w as f64, (p[1] + 0.5) / h as f64]).collect();
            part("custom", norm, [w as f64, h as f64])
        }
        t => Err(format!("unbekannte Form {t:?}")),
    }
}

/// All parts to choose from: the built-in ones, then the user's own (`own: true`).
pub fn library(lighting: &Value) -> Vec<Value> {
    let builtin = BUILTIN["components"].as_array().into_iter().flatten().cloned();
    let own = lighting["components"].as_array().into_iter().flatten().map(|c| {
        let mut c = c.clone();
        c["own"] = json!(true);
        c
    });
    builtin.chain(own).collect()
}

/// The LED count a chain item sets, for parts whose length may vary.
fn leds(comp: &Value, item: &Value) -> Option<usize> {
    count(item, "leds").filter(|_| comp["variable"] == true)
}

fn find<'a>(lib: &'a [Value], id: &str) -> Option<&'a Value> {
    lib.iter().find(|c| c["id"] == id)
}

/// The parts of a chain; None if one of them is unknown or broken.
pub fn chain(items: &Value, lighting: &Value) -> Option<Vec<Part>> {
    let lib = library(lighting);
    let one = |item: &Value| -> Option<Part> {
        let comp = find(&lib, item["component"].as_str()?)?;
        let mut part = shape(&comp["shape"], leds(comp, item)).ok()?;
        let own = item["name"].as_str().map(str::trim).filter(|n| !n.is_empty());
        part.name = own.or(comp["name"].as_str()).unwrap_or("").to_string();
        part.component = comp["id"].as_str()?.to_string();
        Some(part)
    };
    let parts: Vec<Part> = items.as_array()?.iter().map(one).collect::<Option<_>>()?;
    (!parts.is_empty()).then_some(parts)
}

/// Check a chain from the app and bring it into the stored form.
pub fn clean_chain(items: &Value, lighting: &Value) -> Result<(Vec<Value>, usize), String> {
    let lib = library(lighting);
    let mut out = vec![];
    let mut total = 0;
    for item in items.as_array().ok_or("chain fehlt")? {
        let id = item["component"].as_str().ok_or("Bauteil fehlt")?;
        let comp = find(&lib, id).ok_or_else(|| format!("unbekanntes Bauteil {id}"))?;
        let n = leds(comp, item);
        total += shape(&comp["shape"], n)?.leds();
        let mut v = json!({"component": id});
        if let Some(n) = n {
            v["leds"] = json!(n);
        }
        if let Some(name) = item["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
            v["name"] = json!(name);
        }
        out.push(v);
    }
    Ok((out, total))
}

/// A new or changed own part: `{"id"?, "name", "shape"}`.  Returns its id.
pub fn save_component(lighting: &mut Value, p: &Value) -> Result<String, String> {
    let name = p["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("Bitte einen Namen eintragen")?;
    shape(&p["shape"], None)?;
    let mut s: Map<String, Value> = p["shape"].as_object().cloned().unwrap_or_default();
    s.retain(|k, _| ["type", "leds", "w", "h", "snake", "outer", "inner", "points"].contains(&k.as_str()));
    if !lighting["components"].is_array() {
        lighting["components"] = json!([]);
    }
    let list = lighting["components"].as_array_mut().unwrap();
    let id = match p["id"].as_str() {
        Some(id) if list.iter().any(|c| c["id"] == id) => id.to_string(),
        Some(id) => return Err(format!("unbekanntes Bauteil {id}")),
        None => {
            let n = (1..).find(|n| !list.iter().any(|c| c["id"] == format!("own{n}"))).unwrap();
            format!("own{n}")
        }
    };
    let entry = json!({"id": id, "name": name, "shape": s});
    match list.iter_mut().find(|c| c["id"] == id.as_str()) {
        Some(c) => *c = entry,
        None => list.push(entry),
    }
    Ok(id)
}

/// Remove an own part, unless a chain still uses it.
pub fn delete_component(cfg: &mut Value, id: &str) -> Result<(), String> {
    let used = cfg["devices"].as_object().into_iter().flatten().any(|(_, d)| {
        let chains = d["chains"].as_object().into_iter().flatten();
        chains.flat_map(|(_, c)| c.as_array().into_iter().flatten()).any(|i| i["component"] == id)
    });
    if used {
        return Err("Das Bauteil hängt noch an einem Anschluss".into());
    }
    if let Some(list) = cfg["lighting"]["components"].as_array_mut() {
        list.retain(|c| c["id"] != id);
    }
    Ok(())
}

/// The case places, from builtin.json ("case_slots").
pub fn slots() -> &'static [Value] {
    BUILTIN["case_slots"].as_array().map_or(&[], Vec::as_slice)
}

/// Put a fan on a case place (`lighting.case[slot] = {"zone", "part"}`), or free the place.
/// A fan sits on one place only.
pub fn set_slot(lighting: &mut Value, slot: &str, zone: Option<&str>, part: usize) -> Result<(), String> {
    if !slots().iter().any(|s| s["id"] == slot) {
        return Err(format!("unbekannter Platz {slot}"));
    }
    if !lighting["case"].is_object() {
        lighting["case"] = json!({});
    }
    let case = lighting["case"].as_object_mut().unwrap();
    case.shift_remove(slot);
    if let Some(zone) = zone {
        case.retain(|_, v| !(v["zone"] == zone && v["part"] == part));
        case.insert(slot.to_string(), json!({"zone": zone, "part": part}));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes() {
        let p = shape(&json!({"type": "ring", "leds": 4}), None).unwrap();
        let (kind, pts, size) = (p.kind, p.points, p.size);
        assert_eq!((kind, size, pts.len()), ("ring", [1.0, 1.0], 4));
        assert!((pts[0][0] - 0.5).abs() < 1e-9 && pts[0][1] < 0.1, "LED 1 at the top");
        assert!(pts[1][0] > 0.9, "then clockwise to the right");
        let p = shape(&json!({"type": "line", "leds": 5}), Some(3)).unwrap();
        assert_eq!((p.kind, p.size, p.leds()), ("linear", [3.0, 1.0], 3));
        let pts = shape(&json!({"type": "grid", "w": 3, "h": 2, "snake": true}), None).unwrap().points;
        assert!(pts[3][0] > pts[5][0], "the second row runs back");
        assert_eq!(shape(&json!({"type": "double", "outer": 8, "inner": 4}), None).unwrap().leds(), 12);
        let free = json!({"type": "free", "w": 4, "h": 2, "points": [[0, 0], [3, 1]]});
        assert_eq!(shape(&free, None).unwrap().points, [[0.125, 0.25], [0.875, 0.75]]);
        assert!(shape(&json!({"type": "free", "w": 2, "h": 2, "points": [[5, 0]]}), None).is_err());
        assert!(shape(&json!({"type": "ring", "leds": 0}), None).is_err());
        assert!(shape(&json!({"type": "blob"}), None).is_err());
    }

    #[test]
    fn every_builtin_part_works_and_has_a_unique_id() {
        let lib = library(&Value::Null);
        assert!(lib.len() > 5);
        for (i, c) in lib.iter().enumerate() {
            shape(&c["shape"], None).unwrap_or_else(|e| panic!("{c}: {e}"));
            assert!(c["name"].is_string() && !lib[..i].iter().any(|o| o["id"] == c["id"]), "{c}");
        }
    }

    #[test]
    fn chains_and_own_parts() {
        let mut light = json!({});
        let id =
            save_component(&mut light, &json!({"name": " Panel ", "shape": {"type": "grid", "w": 2, "h": 2, "x": 1}}))
                .unwrap();
        assert_eq!(
            light["components"][0],
            json!({"id": "own1", "name": "Panel", "shape": {"type": "grid", "w": 2, "h": 2}})
        );
        assert!(save_component(&mut light, &json!({"name": "x", "shape": {"type": "ring"}})).is_err());
        let items = json!([{"component": "fan_8", "leds": 99}, {"component": "strip", "leds": 20, "name": "Unten", "slot": "x"},
                           {"component": id}]);
        let (stored, total) = clean_chain(&items, &light).unwrap();
        assert_eq!(total, 8 + 20 + 4);
        assert_eq!(stored[0], json!({"component": "fan_8"}), "a fan has its own count");
        assert_eq!(stored[1], json!({"component": "strip", "leds": 20, "name": "Unten"}));
        let parts = chain(&json!(stored), &light).unwrap();
        assert_eq!(
            parts.iter().map(|p| (p.kind, p.leds())).collect::<Vec<_>>(),
            [("ring", 8), ("linear", 20), ("custom", 4)]
        );
        assert_eq!((parts[1].name.as_str(), parts[2].name.as_str()), ("Unten", "Panel"));
        assert!(clean_chain(&json!([{"component": "nope"}]), &light).is_err());
        assert_eq!(chain(&json!([{"component": "nope"}]), &light), None);
        let mut cfg = json!({"lighting": light, "devices": {"d": {"chains": {"1": stored}}}});
        assert!(delete_component(&mut cfg, "own1").is_err(), "still in use");
        cfg["devices"]["d"]["chains"]["1"] = json!([]);
        delete_component(&mut cfg, "own1").unwrap();
        assert_eq!(cfg["lighting"]["components"], json!([]));
    }

    #[test]
    fn a_fan_sits_on_one_place() {
        let mut light = json!({});
        let (a, b) = (slots()[0]["id"].as_str().unwrap(), slots()[1]["id"].as_str().unwrap());
        set_slot(&mut light, a, Some("z"), 0).unwrap();
        set_slot(&mut light, b, Some("z"), 0).unwrap();
        assert_eq!(light["case"], json!({b: {"zone": "z", "part": 0}}));
        set_slot(&mut light, b, None, 0).unwrap();
        assert_eq!(light["case"], json!({}));
        assert!(set_slot(&mut light, "dach", Some("z"), 0).is_err());
    }
}
