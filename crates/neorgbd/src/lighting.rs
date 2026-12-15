//! Lighting specs (an effect with its settings), saved effects and profiles.

use serde_json::{Map, Value, json};

/// Settings every effect shares.  Everything else (colours, speed, ...) belongs to
/// the active effect and is parked in "by_effect" on a switch.
const SHARED: [&str; 3] = ["effect", "by_effect", "min_brightness"];

fn object(v: &mut Value) -> &mut Map<String, Value> {
    if !v.is_object() {
        *v = json!({});
    }
    v.as_object_mut().unwrap()
}

fn effect(spec: &Value) -> String {
    spec["effect"].as_str().unwrap_or("static").to_string()
}

/// Apply a change from the GUI.  Switching the effect parks the old one's settings
/// and brings back those the new effect had last time.
pub fn patch(spec: &mut Value, change: &Value) {
    let old = effect(spec);
    let new = change["effect"].as_str().unwrap_or(&old).to_string();
    let s = object(spec);
    if new != old {
        let parked: Map<_, _> =
            s.iter().filter(|(k, _)| !SHARED.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
        let per = object(s.entry("by_effect").or_insert(Value::Null));
        per.insert(old, parked.into());
        let back = per.get(&new).and_then(Value::as_object).cloned().unwrap_or_default();
        s.extend(back);
        s.insert("effect".into(), new.into());
    }
    for (k, v) in change.as_object().into_iter().flatten() {
        if k != "effect" && k != "by_effect" {
            s.insert(k.clone(), v.clone());
        }
    }
}

/// The active effect with its settings, without the parked ones.
pub fn snapshot(spec: &Value) -> Value {
    let mut s = spec.clone();
    object(&mut s).shift_remove("by_effect");
    s
}

/// Bring back a saved effect; the active one is parked as on a switch.
pub fn load(spec: &mut Value, snap: &Value) {
    patch(spec, &json!({"effect": effect(snap)}));
    let s = object(spec);
    s.retain(|k, _| SHARED.contains(&k.as_str()));
    for (k, v) in snap.as_object().into_iter().flatten() {
        if k != "by_effect" {
            s.insert(k.clone(), v.clone());
        }
    }
}

/// The spec a zone runs: its own, or the global one.
pub fn zone_spec<'a>(lighting: &'a Value, zone: &str) -> &'a Value {
    let z = &lighting["zones"][zone];
    if z["follow"] == json!(false) && z["spec"].is_object() { &z["spec"] } else { &lighting["global"] }
}

/// Every zone's effect at once: the global one, and which zones run their own.
pub fn profile(lighting: &Value, name: &str) -> Value {
    let zones: Map<_, _> = lighting["zones"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(id, z)| {
            let own = z["follow"] == json!(false);
            let spec = if own && z["spec"].is_object() { snapshot(&z["spec"]) } else { Value::Null };
            (id.clone(), json!({"follow": !own, "spec": spec}))
        })
        .collect();
    json!({"name": name, "global": snapshot(&lighting["global"]), "zones": zones})
}

/// Switch all zones to a profile.
pub fn load_profile(lighting: &mut Value, prof: &Value) {
    load(&mut lighting["global"], &prof["global"]);
    let global = lighting["global"].clone();
    let zones = object(&mut lighting["zones"]);
    for id in prof["zones"].as_object().into_iter().flatten().map(|(k, _)| k) {
        zones.entry(id).or_insert_with(|| json!({"follow": true}));
    }
    for (id, z) in zones {
        let p = &prof["zones"][id];
        z["follow"] = json!(p["follow"] != json!(false));
        if p["spec"].is_object() {
            if !z["spec"].is_object() {
                z["spec"] = global.clone();
            }
            load(&mut z["spec"], &p["spec"]);
        }
    }
}

/// Name of the profile that matches the current lighting, or "".
pub fn active_profile(lighting: &Value) -> String {
    // zones that follow the global effect do not matter, whether listed or not
    let own = |p: &Value| -> Vec<(String, Value)> {
        let zones = p["zones"].as_object().into_iter().flatten();
        let mut v: Vec<_> =
            zones.filter(|(_, z)| z["follow"] == json!(false)).map(|(k, z)| (k.clone(), z["spec"].clone())).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    };
    let now = profile(lighting, "");
    let hit = lighting["profiles"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["global"] == now["global"] && own(p) == own(&now));
    hit.and_then(|p| p["name"].as_str()).unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_effect_keeps_its_own_settings() {
        let mut s = json!({"effect": "static", "colors": ["#ff0000"], "min_brightness": 5});
        patch(&mut s, &json!({"effect": "rainbow"}));
        patch(&mut s, &json!({"speed": 80}));
        patch(&mut s, &json!({"effect": "static"}));
        assert_eq!(
            (&s["effect"], &s["colors"], &s["min_brightness"]),
            (&json!("static"), &json!(["#ff0000"]), &json!(5))
        );
        patch(&mut s, &json!({"effect": "rainbow"}));
        assert_eq!(s["speed"], 80);
        assert!(snapshot(&s).get("by_effect").is_none());
    }

    #[test]
    fn profile_round_trip() {
        let mut l = json!({"global": {"effect": "static", "colors": ["#ff0000"]},
                           "zones": {"a": {"follow": false, "spec": {"effect": "rainbow", "speed": 10}}}});
        let p = profile(&l, "Rot");
        l["profiles"] = json!([p]);
        assert_eq!(active_profile(&l), "Rot");
        patch(&mut l["global"], &json!({"colors": ["#00ff00"]}));
        l["zones"]["a"]["follow"] = json!(true);
        l["zones"]["b"] = json!({"follow": true});
        assert_eq!(active_profile(&l), "");
        let p = l["profiles"][0].clone();
        load_profile(&mut l, &p);
        assert_eq!(active_profile(&l), "Rot");
        assert_eq!(zone_spec(&l, "a")["effect"], "rainbow");
        assert_eq!(zone_spec(&l, "b")["effect"], "static");
    }
}
