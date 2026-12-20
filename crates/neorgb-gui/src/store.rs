//! The daemon state, split per top-level key.
//!
//! QML binds to `store.devices`, `store.fans` and so on.  A key only notifies
//! when its content really changed, so the once-a-second poll does not rebuild
//! every card, close open dropdowns or reset sliders.  Fan readings that change
//! every second live apart in `fan_live`, and `sensor_list` is `sensors`
//! without the values.

use serde_json::{Map, Value};
use std::collections::HashMap;

pub const KEYS: [&str; 23] = [
    "devices",
    "batteries",
    "settings",
    "fans",
    "fan_live",
    "zones",
    "sensors",
    "sensor_list",
    "models",
    "config",
    "active_profile",
    "screen",
    "effects",
    "effect_order",
    "presets",
    "hw_effects",
    "uptime",
    "screen_layout",
    "kb_layouts",
    "ha",
    "components",
    "razer_module",
    "conflicts",
];

const LIVE_FAN_FIELDS: [&str; 6] = ["rpm", "duty", "target", "temp", "failsafe", "why"];

#[derive(Default)]
pub struct Store {
    last: HashMap<&'static str, Value>,
}

fn list<'a>(state: &'a Value, key: &str) -> &'a [Value] {
    state[key].as_array().map_or(&[], Vec::as_slice)
}

fn without(obj: &Value, drop: &[&str]) -> Value {
    Value::Object(obj.as_object().map_or_else(Map::new, |o| {
        o.iter().filter(|(k, _)| !drop.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()
    }))
}

/// The state as the store sees it: `fans` without live readings, plus `fan_live` and `sensor_list`.
pub fn split(state: &Value) -> Value {
    let mut s = state.as_object().cloned().unwrap_or_default();
    let fans = list(state, "fans");
    let live = fans.iter().filter_map(|f| {
        let id = f["id"].as_str()?.to_string();
        Some((id, Value::Object(LIVE_FAN_FIELDS.iter().map(|k| (k.to_string(), f[*k].clone())).collect())))
    });
    s.insert("fan_live".into(), Value::Object(live.collect()));
    s.insert("fans".into(), fans.iter().map(|f| without(f, &LIVE_FAN_FIELDS)).collect());
    s.insert("sensor_list".into(), list(state, "sensors").iter().map(|x| without(x, &["value"])).collect());
    Value::Object(s)
}

impl Store {
    /// Feed a state; get back the keys that changed, with their new values.
    pub fn update(&mut self, state: &Value) -> Vec<(&'static str, Value)> {
        let state = split(state);
        let mut changed = vec![];
        for key in KEYS {
            let val = state.get(key).cloned().unwrap_or(Value::Null);
            if self.last.get(key) != Some(&val) {
                self.last.insert(key, val.clone());
                changed.push((key, val));
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(rpm: i64, value: f64) -> Value {
        json!({
            "uptime": 5.0, "devices": [{"id": "a", "name": "A"}], "effects": {"rainbow": {"name": "Regenbogen"}},
            "fans": [{"id": "f1", "label": "Lüfter 1", "rpm": rpm, "duty": 40, "curve": "quiet"}],
            "sensors": [{"id": "cpu", "label": "CPU", "value": value}],
        })
    }

    fn keys<'a>(c: &[(&'a str, Value)]) -> Vec<&'a str> {
        c.iter().map(|c| c.0).collect()
    }

    #[test]
    fn first_update_notifies_every_key() {
        let mut s = Store::default();
        assert_eq!(keys(&s.update(&state(1000, 40.0))).len(), KEYS.len());
    }

    #[test]
    fn same_state_notifies_nothing() {
        let mut s = Store::default();
        s.update(&state(1000, 40.0));
        assert!(s.update(&state(1000, 40.0)).is_empty());
    }

    #[test]
    fn only_the_changed_keys_notify() {
        let mut s = Store::default();
        s.update(&state(1000, 40.0));
        // readings move every second; fans and sensor_list (the static parts) must stay quiet
        let c = s.update(&state(1200, 41.0));
        assert_eq!(keys(&c), ["fan_live", "sensors"]);
        assert_eq!(
            c[0].1,
            json!({"f1": {"rpm": 1200, "duty": 40, "target": null, "temp": null, "failsafe": null, "why": null}})
        );
    }

    #[test]
    fn fans_lose_live_fields_and_sensor_list_loses_values() {
        let v = split(&state(1000, 40.0));
        assert_eq!(v["fans"], json!([{"id": "f1", "label": "Lüfter 1", "curve": "quiet"}]));
        assert_eq!(v["sensor_list"], json!([{"id": "cpu", "label": "CPU"}]));
        assert_eq!(v["sensors"][0]["value"], 40.0);
    }

    #[test]
    fn a_renamed_fan_notifies_fans_only() {
        let mut s = Store::default();
        let mut st = state(1000, 40.0);
        s.update(&st);
        st["fans"][0]["label"] = json!("Heck");
        assert_eq!(keys(&s.update(&st)), ["fans"]);
    }

    #[test]
    fn missing_lists_become_empty() {
        let v = split(&json!({}));
        assert_eq!((&v["fans"], &v["fan_live"], &v["sensor_list"]), (&json!([]), &json!({}), &json!([])));
    }
}
