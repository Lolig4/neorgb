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
//! marked `"variable": true` (a strip, a ring of any size).  A part changed right there
//! carries its own `"shape"` instead; `component` then only says where it came from.

use crate::config::BUILTIN;
use crate::keyboard::Grid;
use serde_json::{Map, Value, json};
use std::f64::consts::PI;

/// The most LEDs one part may have.
pub const MAX_LEDS: usize = 600;

/// One part of a chain, as the effects and the app see it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub name: String,
    pub component: String,
    /// "ring", "linear" (a straight strip), "arc" or "custom".
    pub kind: &'static str,
    /// Position of each LED in the part's box, 0..1 across and down.
    pub points: Vec<[f64; 2]>,
    /// The box's proportions.
    pub size: [f64; 2],
    /// An arc: the bow from its first LED to its last, to draw it round; else empty.
    pub path: Vec<[f64; 2]>,
}

impl Part {
    pub fn leds(&self) -> usize {
        self.points.len()
    }

    /// From one LED to the next, in units of `size`: the closest pair of neighbours on the wire,
    /// at most 1 (the cell of a grid).
    pub fn gap(&self) -> f64 {
        let [w, h] = self.size;
        let apart = |p: &[[f64; 2]]| ((p[1][0] - p[0][0]) * w).hypot((p[1][1] - p[0][1]) * h);
        self.points.windows(2).map(apart).filter(|d| *d > 1e-6).fold(1.0, f64::min)
    }

    pub fn describe(&self) -> Value {
        let round = |v: f64| (v * 1e4).round() / 1e4;
        let rounded = |l: &[[f64; 2]]| l.iter().map(|p| p.map(round)).collect::<Vec<_>>();
        let mut d = json!({"name": self.name, "component": self.component, "kind": self.kind, "leds": self.leds(),
               "points": rounded(&self.points), "size": self.size});
        if !self.path.is_empty() {
            d["path"] = json!(rounded(&self.path));
        }
        d
    }
}

fn count(v: &Value, key: &str) -> Option<usize> {
    v[key].as_u64().map(|n| n as usize).filter(|n| (1..=MAX_LEDS).contains(n))
}

/// An arc of `span` degrees, open at the bottom: LED 1 at its left end, then clockwise, each
/// the angle runs from the first LED to the last.  Mirrored it runs from the right end; turned it turns on
/// its circle like a ring, by any angle.  The box fits the arc as it then lies.
fn arc(n: usize, span: f64, turn: f64, mirror: bool) -> Part {
    let at = |f: f64| {
        let a = -span / 2.0 + span * f;
        let a = (if mirror { -a } else { a } + turn).to_radians();
        [a.sin(), -a.cos()]
    };
    let pts: Vec<[f64; 2]> = (0..n).map(|i| at(if n > 1 { i as f64 / (n - 1) as f64 } else { 0.5 })).collect();
    let bow: Vec<[f64; 2]> = (0..=48).map(|i| at(i as f64 / 48.0)).collect();
    let pad = 0.15;
    let lo = |k: usize| pts.iter().map(|p| p[k]).fold(f64::MAX, f64::min) - pad;
    let hi = |k: usize| pts.iter().map(|p| p[k]).fold(f64::MIN, f64::max) + pad;
    let (x0, y0, w, h) = (lo(0), lo(1), hi(0) - lo(0), hi(1) - lo(1));
    let norm = |l: &[[f64; 2]]| l.iter().map(|p| [(p[0] - x0) / w, (p[1] - y0) / h]).collect();
    Part { kind: "arc", points: norm(&pts), path: norm(&bow), size: [w, h], ..Default::default() }
}

fn ring(n: usize, r: f64) -> impl Iterator<Item = [f64; 2]> {
    (0..n).map(move |i| {
        let a = i as f64 / n as f64 * 2.0 * PI;
        [0.5 + r * a.sin(), 0.5 - r * a.cos()]
    })
}

/// Turn a part clockwise by `turn` degrees about its middle and, before that, mirror it left to
/// right (a ring then runs the other way round).  Rings turn by any angle, everything else by
/// quarter turns, so that it stays in its box.
fn orient(p: &mut Part, s: &Value) {
    if s["type"] == "arc" {
        return; // turned and mirrored as it is made
    }
    let mirror = s["mirror"] == true;
    let mut turn = s["turn"].as_f64().unwrap_or(0.0).rem_euclid(360.0);
    let round = !matches!(s["type"].as_str(), Some("ring" | "double"));
    if round {
        turn = ((turn / 90.0).round() * 90.0).rem_euclid(360.0);
    }
    if !mirror && turn == 0.0 {
        return;
    }
    let [w, h] = p.size;
    let quarter = round && (turn / 90.0).round() as i64 % 2 == 1;
    let (nw, nh) = if quarter { (h, w) } else { (w, h) };
    let (sin, cos) = turn.to_radians().sin_cos();
    for pt in &mut p.points {
        let (mut x, y) = ((pt[0] - 0.5) * w, (pt[1] - 0.5) * h);
        if mirror {
            x = -x;
        }
        // y points down, so this turns clockwise
        let (rx, ry) = (x * cos - y * sin, x * sin + y * cos);
        *pt = [rx / nw + 0.5, ry / nh + 0.5];
    }
    p.size = [nw, nh];
}

/// The part a shape makes, still without a name; `leds` overrides the length of a ring or line.
pub fn shape(s: &Value, leds: Option<usize>) -> Result<Part, String> {
    let mut part = unturned(s, leds)?;
    orient(&mut part, s);
    Ok(part)
}

fn unturned(s: &Value, leds: Option<usize>) -> Result<Part, String> {
    let n = |key: &str| count(s, key).ok_or_else(|| format!("{key}: 1 bis {MAX_LEDS} LEDs"));
    let part = |kind, points, size| Ok(Part { kind, points, size, ..Default::default() });
    match s["type"].as_str().unwrap_or("") {
        "ring" => {
            let k = leds.map_or_else(|| n("leds"), Ok)?;
            part("ring", ring(k, 0.42).collect(), [1.0, 1.0])
        }
        "arc" => {
            let k = leds.map_or_else(|| n("leds"), Ok)?;
            let span = s["span"].as_f64().unwrap_or(180.0).clamp(10.0, 360.0);
            Ok(arc(k, span, s["turn"].as_f64().unwrap_or(0.0), s["mirror"] == true))
        }
        "line" => {
            let k = leds.map_or_else(|| n("leds"), Ok)?;
            part("linear", (0..k).map(|i| [(i as f64 + 0.5) / k as f64, 0.5]).collect(), [k as f64, 1.0])
        }
        "grid" => {
            let (w, h) = (n("w")?, n("h")?);
            if w * h > MAX_LEDS {
                return Err(format!("at most {MAX_LEDS} LEDs"));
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
                return Err("an LED lies outside the grid".into());
            }
            let norm = points.iter().map(|p| [(p[0] + 0.5) / w as f64, (p[1] + 0.5) / h as f64]).collect();
            part("custom", norm, [w as f64, h as f64])
        }
        t => Err(format!("unknown shape {t:?}")),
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

/// Only the fields a shape has.
fn clean_shape(s: &Value) -> Value {
    let mut s: Map<String, Value> = s.as_object().cloned().unwrap_or_default();
    s.retain(|k, _| {
        ["type", "leds", "w", "h", "snake", "outer", "inner", "points", "turn", "mirror", "span"].contains(&k.as_str())
    });
    Value::Object(s)
}

/// One item of a chain as a part: its own shape, or that of its component.
fn item_part(lib: &[Value], item: &Value) -> Result<Part, String> {
    let id = item["component"].as_str().unwrap_or("");
    let comp = find(lib, id);
    let mut part = if item["shape"].is_object() {
        shape(&item["shape"], None)?
    } else {
        let comp =
            comp.ok_or_else(|| if id.is_empty() { "No part given".into() } else { format!("unknown part {id}") })?;
        shape(&comp["shape"], leds(comp, item))?
    };
    let own = item["name"].as_str().map(str::trim).filter(|n| !n.is_empty());
    part.name = own.or(comp.and_then(|c| c["name"].as_str())).unwrap_or("").to_string();
    part.component = id.to_string();
    Ok(part)
}

/// The parts of a chain; None if one of them is unknown or broken.
pub fn chain(items: &Value, lighting: &Value) -> Option<Vec<Part>> {
    let lib = library(lighting);
    let one = |item: &Value| item_part(&lib, item).ok();
    let parts: Vec<Part> = items.as_array()?.iter().map(one).collect::<Option<_>>()?;
    (!parts.is_empty()).then_some(parts)
}

/// The grid a device reports as a chain of one part set LED by LED, so that the editor shows it
/// ready made.  Null if the grid does not say where each of the `leds` LEDs sits.
pub fn of_grid(name: &str, grid: &Grid, leds: usize) -> Value {
    let at = |led: usize| {
        let cell = grid.cells.iter().position(|c| *c == Some(led as u32))?;
        Some(json!([cell % grid.width, cell / grid.width]))
    };
    let points: Option<Vec<Value>> = if grid.width > 0 { (0..leds).map(at).collect() } else { None };
    let Some(points) = points else { return Value::Null };
    let (w, h) = (grid.width, grid.cells.len().div_ceil(grid.width));
    let s = json!({"type": "free", "w": w, "h": h, "points": points});
    if shape(&s, None).is_err() {
        return Value::Null;
    }
    json!([{"name": name, "shape": s}])
}

/// A device that is one strip by itself, as a chain of that strip.
pub fn of_strip(name: &str, leds: usize) -> Value {
    json!([{"name": name, "shape": {"type": "line", "leds": leds}}])
}

/// The segments of a strip (WLED's own, or a split by address) as a chain of one strip each,
/// so that the editor starts from them.  Null for a strip in one piece.
pub fn of_segments(segments: &[usize]) -> Value {
    if segments.len() < 2 {
        return Value::Null;
    }
    let one =
        |(i, n): (usize, &usize)| json!({"name": format!("Segment {}", i + 1), "shape": {"type": "line", "leds": n}});
    Value::Array(segments.iter().enumerate().map(one).collect())
}

/// Check a chain from the app and bring it into the stored form.
pub fn clean_chain(items: &Value, lighting: &Value) -> Result<(Vec<Value>, usize), String> {
    let lib = library(lighting);
    let mut out = vec![];
    let mut total = 0;
    for item in items.as_array().ok_or("chain missing")? {
        total += item_part(&lib, item)?.leds();
        let id = item["component"].as_str().filter(|id| find(&lib, id).is_some());
        let mut v = json!({});
        if let Some(id) = id {
            v["component"] = json!(id);
        }
        if item["shape"].is_object() {
            v["shape"] = clean_shape(&item["shape"]);
        } else if let Some(n) = find(&lib, id.unwrap_or("")).and_then(|c| leds(c, item)) {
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
    let name = p["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("Please enter a name")?;
    shape(&p["shape"], None)?;
    let s = clean_shape(&p["shape"]);
    if !lighting["components"].is_array() {
        lighting["components"] = json!([]);
    }
    let list = lighting["components"].as_array_mut().unwrap();
    let id = match p["id"].as_str() {
        Some(id) if list.iter().any(|c| c["id"] == id) => id.to_string(),
        Some(id) => return Err(format!("unknown part {id}")),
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
    let list = cfg["lighting"]["components"].as_array().cloned().unwrap_or_default();
    let comp = list.iter().find(|c| c["id"] == id).ok_or("Part not found")?.clone();
    // where it hangs, the part stays as it is: with the shape and name it had
    for d in cfg["devices"].as_object_mut().into_iter().flat_map(|m| m.values_mut()) {
        for chain in d["chains"].as_object_mut().into_iter().flat_map(|m| m.values_mut()) {
            for item in chain.as_array_mut().into_iter().flatten().filter(|i| i["component"] == id) {
                if !item["shape"].is_object() {
                    item["shape"] = clean_shape(&comp["shape"]);
                }
                if item["name"].as_str().is_none_or(|n| n.trim().is_empty()) {
                    item["name"] = comp["name"].clone();
                }
                item.as_object_mut().map(|m| m.shift_remove("component"));
            }
        }
    }
    if let Some(list) = cfg["lighting"]["components"].as_array_mut() {
        list.retain(|c| c["id"] != id);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_as_a_part() {
        // LED 2 | - | LED 0 above - | LED 1 | -
        let grid = Grid { width: 3, cells: vec![Some(2), None, Some(0), None, Some(1), None] };
        let c = of_grid("Pump", &grid, 3);
        assert_eq!(c[0]["shape"], json!({"type": "free", "w": 3, "h": 2, "points": [[2, 0], [1, 1], [0, 0]]}));
        let parts = chain(&c, &json!({})).unwrap();
        assert_eq!((parts[0].name.as_str(), parts[0].kind, parts[0].size), ("Pump", "custom", [3.0, 2.0]));
        // the app may send it back as it is
        assert_eq!(clean_chain(&c, &json!({})).unwrap(), (c.as_array().unwrap().clone(), 3));
        assert!(of_grid("Pump", &grid, 4).is_null(), "an LED without a place");
    }

    #[test]
    fn segments_as_parts() {
        let c = of_segments(&[55, 41, 85]);
        let parts = chain(&c, &json!({})).unwrap();
        let got: Vec<_> = parts.iter().map(|p| (p.name.as_str(), p.leds())).collect();
        assert_eq!(got, [("Segment 1", 55), ("Segment 2", 41), ("Segment 3", 85)]);
        assert_eq!(clean_chain(&c, &json!({})).unwrap().1, 181);
        assert!(of_segments(&[252]).is_null(), "one piece needs no parts");
    }

    #[test]
    fn arcs() {
        let p = shape(&json!({"type": "arc", "leds": 3, "span": 180}), None).unwrap();
        assert_eq!((p.kind, p.leds()), ("arc", 3));
        assert!(p.points[0][0] < 0.2 && p.points[2][0] > 0.8, "from the left end to the right");
        assert!((p.points[1][0] - 0.5).abs() < 1e-9 && p.points[1][1] < p.points[0][1], "the middle on top");
        assert!(p.size[0] > p.size[1], "a half circle is wider than high");
        assert_eq!((p.path[0], p.path[24], p.path[48]), (p.points[0], p.points[1], p.points[2]), "the bow");
        assert_eq!(p.describe()["path"].as_array().unwrap().len(), 49);
        assert!(shape(&json!({"type": "ring", "leds": 3}), None).unwrap().describe()["path"].is_null());
        let p = shape(&json!({"type": "arc", "leds": 3, "span": 180, "turn": 90}), None).unwrap();
        assert!(p.points[0][1] < 0.2 && p.points[2][1] > 0.8 && p.size[1] > p.size[0], "a quarter on: top to bottom");
        let p = shape(&json!({"type": "arc", "leds": 3, "span": 180, "mirror": true}), None).unwrap();
        assert!(p.points[0][0] > 0.8, "mirrored: from the right end");
        let item = json!({"type": "arc", "leds": 3, "span": 90, "x": 1});
        assert_eq!(clean_shape(&item), json!({"type": "arc", "leds": 3, "span": 90}));
    }

    #[test]
    fn turned_and_mirrored() {
        let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9;
        let p = shape(&json!({"type": "ring", "leds": 4, "turn": 90}), None).unwrap();
        assert!(near(p.points[0], [0.92, 0.5]), "LED 1 a quarter round, on the right");
        let p = shape(&json!({"type": "ring", "leds": 4, "mirror": true}), None).unwrap();
        assert!(near(p.points[0], [0.5, 0.08]) && p.points[1][0] < 0.1, "LED 1 on top, then to the left");
        let p = shape(&json!({"type": "line", "leds": 4, "turn": 80}), None).unwrap();
        assert_eq!(p.size, [1.0, 4.0], "a strip turns by quarters and stands up");
        assert!(near(p.points[0], [0.5, 0.125]), "its LED 1 on top");
        let p = shape(&json!({"type": "grid", "w": 2, "h": 1, "mirror": true}), None).unwrap();
        assert!(near(p.points[0], [0.75, 0.5]));
        let item = json!({"shape": {"type": "ring", "leds": 8, "turn": 45, "mirror": true, "x": 1}});
        assert_eq!(clean_shape(&item["shape"]), json!({"type": "ring", "leds": 8, "turn": 45, "mirror": true}));
    }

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
        delete_component(&mut cfg, "own1").unwrap();
        assert_eq!(cfg["lighting"]["components"], json!([]));
        let kept = chain(&cfg["devices"]["d"]["chains"]["1"], &cfg["lighting"]).unwrap();
        assert_eq!(
            (kept[2].kind, kept[2].leds(), kept[2].name.as_str()),
            ("custom", 4, "Panel"),
            "still hanging there"
        );
        assert!(delete_component(&mut cfg, "fan_8").is_err(), "only own parts");
    }

    #[test]
    fn a_part_changed_on_the_wire_keeps_its_own_shape() {
        let light = json!({});
        let items = json!([{"component": "fan_8", "name": "Hinten", "shape": {"type": "double", "outer": 12, "inner": 8, "x": 1}},
                           {"shape": {"type": "line", "leds": 5}}]);
        let (stored, total) = clean_chain(&items, &light).unwrap();
        assert_eq!(total, 20 + 5);
        assert_eq!(
            stored,
            [
                json!({"component": "fan_8", "shape": {"type": "double", "outer": 12, "inner": 8}, "name": "Hinten"}),
                json!({"shape": {"type": "line", "leds": 5}})
            ]
        );
        let parts = chain(&json!(stored), &light).unwrap();
        assert_eq!(
            parts.iter().map(|p| (p.name.as_str(), p.component.as_str(), p.leds())).collect::<Vec<_>>(),
            [("Hinten", "fan_8", 20), ("", "", 5)]
        );
        assert!(clean_chain(&json!([{"shape": {"type": "ring"}}]), &light).is_err(), "a shape without LEDs");
        assert!(clean_chain(&json!([{}]), &light).is_err());
    }
}
