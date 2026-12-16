//! The calls the app and neorgbctl make.  Names and shapes are those of the Python
//! service, so the same app works with both.

use crate::config::BUILTIN;
use crate::cooling::default_cfg;
use crate::{Shared, lighting, mouse, sensors, wled};
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

type Result<T = Value> = std::result::Result<T, String>;

fn text<'a>(p: &'a Value, key: &str) -> Result<&'a str> {
    p[key].as_str().ok_or_else(|| format!("parameter {key} is missing"))
}

fn number(p: &Value, key: &str) -> Result<f64> {
    p[key].as_f64().ok_or_else(|| format!("parameter {key} is missing"))
}

/// The entry `p.index` of a list in the settings.
fn index(list: &Value, p: &Value) -> Result<usize> {
    let i = number(p, "index")? as usize;
    if i < list.as_array().map_or(0, Vec::len) { Ok(i) } else { Err(format!("no entry {i}")) }
}

/// `v[key]` as an object/array, created if it is not there yet.
fn entry<'a>(v: &'a mut Value, key: &str, default: Value) -> &'a mut Value {
    if v[key].is_null() {
        v[key] = default;
    }
    &mut v[key]
}

/// Replace the entry with this name, or append it.
fn put_named(list: &mut Value, item: Value) {
    let Some(list) = list.as_array_mut() else { return };
    match list.iter_mut().find(|e| e["name"] == item["name"]) {
        Some(e) => *e = item,
        None => list.push(item),
    }
}

fn remove(list: &mut Value, i: usize) {
    if let Some(l) = list.as_array_mut() {
        l.remove(i);
    }
}

pub fn call(s: &Shared, method: &str, p: &Value) -> Result {
    match method {
        "state" => return Ok(state(s)),
        "frame" => {
            let want = p["zones"].as_array();
            let hex = |b: &Vec<u8>| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
            let preview = s.preview.lock().unwrap();
            let zones = preview.iter().filter(|(id, _)| want.is_none_or(|w| w.iter().any(|x| x == id.as_str())));
            return Ok(zones.map(|(id, b)| (id.clone(), Value::from(hex(b)))).collect());
        }
        "history" => {
            return Ok(s.sensors.history(text(p, "sensor")?, p["seconds"].as_f64().unwrap_or(300.0)));
        }
        "set_global" => s.change(|c| lighting::patch(&mut c["lighting"]["global"], &p["spec"])),
        "set_zone" => {
            let zone = text(p, "zone")?;
            s.change(|c| {
                let global = c["lighting"]["global"].clone();
                let z = entry(&mut c["lighting"]["zones"], zone, json!({"follow": true}));
                if let Some(f) = p["follow"].as_bool() {
                    z["follow"] = json!(f);
                }
                if p["spec"].is_object() {
                    lighting::patch(entry(z, "spec", global), &p["spec"]);
                }
            });
        }
        "set_brightness" => {
            let v = number(p, "value")?.clamp(0.0, 100.0);
            s.change(|c| c["lighting"]["brightness"] = json!(v));
        }
        "set_lighting" => {
            let fps = number(p, "fps")?.clamp(5.0, 60.0) as i64;
            s.change(|c| c["lighting"]["fps"] = json!(fps));
        }
        "save_profile" | "load_profile" | "delete_profile" => s.change(|c| profiles(&mut c["lighting"], method, p))?,
        "save_effect" | "load_effect" | "delete_effect" => {
            s.change(|c| saved_effects(&mut c["lighting"], method, p))?
        }
        "identify" => {
            let until = Instant::now() + Duration::from_secs_f64(p["seconds"].as_f64().unwrap_or(4.0).clamp(0.0, 60.0));
            s.identify.lock().unwrap().insert(text(p, "zone")?.to_string(), until);
        }
        "count_test" => {
            *s.count_test.lock().unwrap() = match p["count"].as_u64() {
                Some(n) => Some((
                    text(p, "key")?.into(),
                    number(p, "zone")? as u32,
                    n as u32,
                    Instant::now() + Duration::from_secs(60),
                )),
                None => None,
            };
        }
        "set_device" => {
            let key = text(p, "key")?;
            s.change(|c| {
                let d = entry(&mut c["devices"], key, json!({}));
                for k in ["label", "hw_effect", "disabled", "name", "kind", "fan_control"] {
                    if !p[k].is_null() {
                        d[k] = p[k].clone();
                    }
                }
                for k in ["channels", "ports"] {
                    for (id, v) in p[k].as_object().into_iter().flatten() {
                        entry(d, k, json!({}))[id] = v.clone();
                    }
                }
                if let Some(v) = p["min_brightness"].as_f64() {
                    d["min_brightness"] = json!(v.clamp(0.0, 100.0));
                }
            });
            s.cooling_changed.store(true, Ordering::Relaxed);
            if !p["disabled"].is_null() {
                s.reload.store(true, Ordering::Relaxed);
            }
        }
        "set_orgb_zone" => {
            let (key, zone, size) = (text(p, "key")?, number(p, "zone")? as u32, number(p, "size")? as u32);
            s.change(|c| {
                let d = entry(&mut c["devices"], key, json!({}));
                entry(d, "zone_sizes", json!({}))[zone.to_string()] = json!(size);
            });
            *s.count_test.lock().unwrap() = None;
            s.reload.store(true, Ordering::Relaxed);
        }
        "rescan" => s.rescan.store(true, Ordering::Relaxed),
        "save" => s.save(true),
        "quit" => s.stop.store(true, Ordering::Relaxed),
        "set_fan" | "set_curve" | "delete_curve" | "set_cooling" => {
            let pump = s.cooling.lock().unwrap().fans.iter().any(|f| f["id"] == p["fan"] && f["pump"] == json!(true));
            s.change(|c| cooling(c, method, p, pump))?;
            s.cooling_changed.store(true, Ordering::Relaxed);
        }
        "set_mouse" => {
            let key = text(p, "key")?;
            let mut mice = s.mice.lock().unwrap();
            let d = mice.get_mut(key).ok_or("Die Einstellungen der Maus sind noch nicht gelesen")?;
            if p["reload"] != true {
                mouse::expect(d, p);
            }
            s.mice_orders.lock().unwrap().push((key.into(), p.clone()));
        }
        "add_wled" | "remove_wled" | "rename_wled" => return wled::call(s, method, p),
        "led_test" | "hw_config" | "set_openrgb" => {
            return Err(format!("{method}: im neuen Dienst noch nicht eingebaut"));
        }
        _ => return Err(format!("unknown method {method}")),
    }
    Ok(json!(true))
}

fn cooling(c: &mut Value, method: &str, p: &Value, pump: bool) -> Result<()> {
    let c = &mut c["cooling"];
    match method {
        "set_fan" => {
            let fan = text(p, "fan")?;
            let source = if fan.starts_with("gpu:") { "gpu" } else { "" };
            let ch = entry(&mut c["channels"], fan, default_cfg(source, pump));
            for k in ["mode", "curve", "fixed", "label"] {
                if !p[k].is_null() {
                    ch[k] = p[k].clone();
                }
            }
        }
        "set_curve" => {
            let pair = |v: &Value| Some((v[0].as_f64()?, v[1].as_f64()?.clamp(0.0, 100.0)));
            let mut points: Vec<_> = p["curve"]["points"].as_array().into_iter().flatten().filter_map(pair).collect();
            if points.len() < 2 {
                return Err("eine Kurve braucht mindestens 2 Punkte".into());
            }
            points.sort_by(|a, b| a.0.total_cmp(&b.0));
            let curve = entry(&mut c["curves"], text(p, "id")?, json!({}));
            for (k, v) in p["curve"].as_object().into_iter().flatten() {
                curve[k] = v.clone();
            }
            curve["points"] = json!(points);
            // `sensor` stays the first of `sensors`; naming only `sensor` means just that one
            if !p["curve"]["sensors"].is_null() {
                let mut list: Vec<&str> = vec![];
                for s in p["curve"]["sensors"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    if !list.contains(&s) && list.len() < 50 {
                        list.push(s);
                    }
                }
                curve["sensor"] = json!(list.first().unwrap_or(&""));
                curve["sensors"] = json!(list);
            } else if !p["curve"]["sensor"].is_null() {
                curve["sensors"] = json!([p["curve"]["sensor"]]);
            }
        }
        "delete_curve" => {
            let id = text(p, "id")?;
            if c["channels"].as_object().into_iter().flatten().any(|(_, ch)| ch["mode"] == "curve" && ch["curve"] == id)
            {
                return Err("Kurve wird noch verwendet".into());
            }
            c["curves"].as_object_mut().and_then(|m| m.shift_remove(id));
        }
        _ => {
            for (k, lo, hi) in [
                ("hysteresis", 0.0, 10.0),
                ("ramp_up", 0.5, 100.0),
                ("ramp_down", 0.5, 100.0),
                ("failsafe_duty", 0.0, 100.0),
                ("sensor_timeout", 2.0, 120.0),
            ] {
                if let Some(v) = p[k].as_f64() {
                    c["settings"][k] = json!(v.clamp(lo, hi));
                }
            }
            if let Some(v) = p["hw_fallback"].as_bool() {
                c["hw_fallback"] = json!(v);
            }
        }
    }
    Ok(())
}

fn profiles(l: &mut Value, method: &str, p: &Value) -> Result<()> {
    entry(l, "profiles", json!([]));
    if method == "save_profile" {
        let n = l["profiles"].as_array().map_or(0, Vec::len) + 1;
        let name = p["name"].as_str().map(str::trim).filter(|n| !n.is_empty());
        let prof = lighting::profile(l, &name.map_or_else(|| format!("Profil {n}"), String::from));
        put_named(&mut l["profiles"], prof);
        return Ok(());
    }
    let i = index(&l["profiles"], p)?;
    if method == "load_profile" {
        let prof = l["profiles"][i].clone();
        lighting::load_profile(l, &prof);
    } else {
        remove(&mut l["profiles"], i);
    }
    Ok(())
}

/// Saved effects of one zone, or of the global effect when `target` is empty.
fn saved_effects(l: &mut Value, method: &str, p: &Value) -> Result<()> {
    let zone = p["target"].as_str().filter(|t| !t.is_empty());
    let slot = zone.unwrap_or("global");
    let saved = entry(entry(l, "saved", json!({})), slot, json!([]));
    if method == "delete_effect" {
        let i = index(saved, p)?;
        remove(saved, i);
        return Ok(());
    }
    if method == "load_effect" {
        let i = index(saved, p)?;
        let snap = saved[i]["spec"].clone();
        let global = l["global"].clone();
        let Some(zone) = zone else {
            lighting::load(&mut l["global"], &snap);
            return Ok(());
        };
        let z = entry(&mut l["zones"], zone, json!({"follow": true}));
        lighting::load(entry(z, "spec", global), &snap);
        z["follow"] = json!(false);
        return Ok(());
    }
    let own = zone.map(|z| &l["zones"][z]["spec"]).filter(|s| s.is_object());
    let spec = lighting::snapshot(own.unwrap_or(&l["global"]));
    let effect = BUILTIN["effects"][spec["effect"].as_str().unwrap_or("")]["name"].as_str().unwrap_or("Effekt");
    let name = p["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(effect);
    let item = json!({"name": name, "spec": spec});
    put_named(&mut l["saved"][slot], item);
    Ok(())
}

fn state(s: &Shared) -> Value {
    let config = s.cfg.lock().unwrap().data.clone();
    let view = s.view.lock().unwrap();
    let cooling = s.cooling.lock().unwrap();
    let mut devices = [view.devices.clone(), cooling.devices.clone()].concat();
    let mice = s.mice.lock().unwrap().clone();
    devices.extend(mouse::devices(&mice, &devices));
    // the fans were read up to a second ago, their settings must not be that old
    let mut fans = cooling.fans.clone();
    for f in &mut fans {
        let stored = f["id"].as_str().map_or(&Value::Null, |id| &config["cooling"]["channels"][id]);
        if stored.is_object() {
            f["cfg"] = stored.clone();
        }
    }
    let errors = s.wled_errors.lock().unwrap();
    for d in devices.iter_mut().filter(|d| d["kind"] == "wled" && d["status"] == "ok") {
        if let Some(e) = d["key"].as_str().and_then(|k| errors.get(k)).filter(|e| !e.is_empty()) {
            d["error"] = json!(e);
            d["status"] = json!("offline");
        }
    }
    // excluded devices that are not listed otherwise, so they can be switched back on
    for (key, d) in config["devices"].as_object().into_iter().flatten() {
        if d["disabled"] == json!(true) && !devices.iter().any(|x| x["key"] == key.as_str()) {
            devices.push(json!({"key": key, "kind": d["kind"].as_str().unwrap_or(""),
                "name": d["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(key), "label": "", "firmware": "",
                "status": "disabled", "error": "", "path": "", "zones": [], "fans": []}));
        }
    }
    devices.sort_by_key(|d| d["status"] == "disabled"); // excluded ones last, the rest keeps its order
    let zones: Vec<_> = view
        .zones
        .iter()
        .map(|z| {
            let cfg = &config["lighting"]["zones"][&z.id];
            let cfg = if cfg.is_null() { json!({"follow": true}) } else { cfg.clone() };
            json!({"id": z.id, "device": z.device, "name": z.name, "leds": z.leds, "segments": z.segs(),
                   "kind": z.kind, "cfg": cfg})
        })
        .collect();
    let effects = &BUILTIN["effects"];
    let screen = s.screen.status();
    let charge = |(k, (percent, charging)): (&String, &(u8, bool))| {
        (k.clone(), json!({"percent": percent, "charging": charging}))
    };
    let batteries: serde_json::Map<_, _> = s.batteries.lock().unwrap().iter().map(charge).collect();
    json!({
        "batteries": batteries, "mice": mice, "devices": devices, "fans": fans,
        "models": {"cpu": sensors::cpu_model(), "gpu": cooling.gpu}, "zones": zones, "sensors": s.sensors.listing(),
        "effects": effects, "effect_order": effects.as_object().unwrap().keys().collect::<Vec<_>>(),
        "screen": {"running": screen.running, "live": screen.live, "error": screen.error},
        "active_profile": lighting::active_profile(&config["lighting"]), "presets": BUILTIN["presets"],
        "hw_effects": BUILTIN["hw_effects"], "uptime": s.started.elapsed().as_secs_f64(), "config": config,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn shared() -> std::sync::Arc<Shared> {
        Shared::new(Config::load(std::path::Path::new("/nonexistent")), Default::default())
    }

    #[test]
    fn batteries_are_listed_by_device() {
        let s = shared();
        assert_eq!(call(&s, "state", &json!({})).unwrap()["batteries"], json!({}));
        s.batteries.lock().unwrap().insert("mouse".into(), (80, true));
        let state = call(&s, "state", &json!({})).unwrap();
        assert_eq!(state["batteries"], json!({"mouse": {"percent": 80, "charging": true}}));
    }

    #[test]
    fn excluded_devices_come_last() {
        let s = shared();
        let dev = |key: &str, status: &str| json!({"key": key, "status": status});
        s.cooling.lock().unwrap().devices = vec![dev("a", "disabled"), dev("c", "ok"), dev("b", "ok")];
        call(&s, "set_device", &json!({"key": "0", "disabled": true, "name": "RAM"})).unwrap();
        let state = call(&s, "state", &json!({})).unwrap();
        let keys: Vec<_> = state["devices"].as_array().unwrap().iter().map(|d| d["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["c", "b", "a", "0"]);
    }

    #[test]
    fn lighting_calls() {
        let s = shared();
        let run = |m: &str, p: Value| call(&s, m, &p);
        run("set_global", json!({"spec": {"effect": "static", "colors": ["#ff0000"]}})).unwrap();
        run("set_zone", json!({"zone": "a", "follow": false, "spec": {"effect": "spectrum"}})).unwrap();
        run("save_profile", json!({"name": " Rot "})).unwrap();
        run("save_effect", json!({"target": ""})).unwrap();
        run("save_effect", json!({"target": "b", "name": "Meins"})).unwrap();
        let st = run("state", json!({})).unwrap();
        assert_eq!(st["active_profile"], "Rot");
        assert_eq!(st["config"]["lighting"]["saved"]["global"][0]["name"], "Statisch");
        run("set_global", json!({"spec": {"effect": "rainbow"}})).unwrap();
        run("load_effect", json!({"target": "b", "index": 0})).unwrap();
        let st = run("state", json!({})).unwrap();
        assert_eq!(st["active_profile"], "");
        assert_eq!(st["config"]["lighting"]["zones"]["b"]["spec"]["colors"], json!(["#ff0000"]));
        run("load_profile", json!({"index": 0})).unwrap();
        run("delete_effect", json!({"index": 0})).unwrap();
        run("set_brightness", json!({"value": 170})).unwrap();
        assert_eq!(s.cfg.lock().unwrap().data["lighting"]["brightness"], 100.0);
        assert!(run("load_profile", json!({"index": 5})).is_err());
        assert!(run("set_zone", json!({})).is_err());
        assert!(run("gibtsnicht", json!({})).is_err());
    }

    #[test]
    fn cooling_calls() {
        let s = shared();
        let run = |m: &str, p: Value| call(&s, m, &p);
        assert!(run("set_curve", json!({"id": "x", "curve": {"points": [[1, 2]]}})).is_err());
        run("set_curve", json!({"id": "x", "curve": {"sensor": "gpu", "points": [[60, 170], [30, 20]]}})).unwrap();
        run("set_fan", json!({"fan": "hwmon:nct6798/fan1", "mode": "curve", "curve": "x"})).unwrap();
        let sensors = |v: Value| {
            run("set_curve", json!({"id": "x", "curve": {"points": [[1, 2], [3, 4]], "sensors": v}}))?;
            let c = s.cfg.lock().unwrap().data["cooling"]["curves"]["x"].clone();
            Ok::<_, String>((c["sensor"].clone(), c["sensors"].clone()))
        };
        assert_eq!(sensors(json!(["cpu", "gpu", "cpu"])).unwrap(), (json!("cpu"), json!(["cpu", "gpu"])));
        assert_eq!(sensors(json!([])).unwrap(), (json!(""), json!([])));
        run("set_curve", json!({"id": "x", "curve": {"sensor": "gpu", "points": [[1, 2], [3, 4]]}})).unwrap();
        assert_eq!(s.cfg.lock().unwrap().data["cooling"]["curves"]["x"]["sensors"], json!(["gpu"]));
        run("set_cooling", json!({"hysteresis": 99})).unwrap();
        assert!(s.cooling_changed.load(Ordering::Relaxed));
        assert!(run("delete_curve", json!({"id": "x"})).is_err());
        // a fan that only once used it does not hold it
        run("set_fan", json!({"fan": "hwmon:nct6798/fan1", "mode": "hardware"})).unwrap();
        run("delete_curve", json!({"id": "x"})).unwrap();
        run("set_fan", json!({"fan": "hwmon:nct6798/fan1", "mode": "curve", "curve": "cpu"})).unwrap();
        // the state has a new setting at once, not after the next look at the fans
        s.cooling.lock().unwrap().fans = vec![json!({"id": "hwmon:nct6798/fan1", "cfg": {"mode": "hardware"}})];
        assert_eq!(run("state", json!({})).unwrap()["fans"][0]["cfg"]["mode"], "curve");
        let c = s.cfg.lock().unwrap().data["cooling"].clone();
        assert_eq!(c["channels"]["hwmon:nct6798/fan1"], json!({"mode": "curve", "curve": "cpu", "fixed": 50}));
        assert_eq!((&c["settings"]["hysteresis"], &c["curves"]["x"]), (&json!(10.0), &Value::Null));
    }

    #[test]
    fn device_calls() {
        let s = shared();
        call(&s, "count_test", &json!({"key": "k", "zone": 2, "count": 8})).unwrap();
        assert_eq!(s.count_test.lock().unwrap().as_ref().map(|t| (t.0.as_str(), t.1, t.2)), Some(("k", 2, 8)));
        call(&s, "set_orgb_zone", &json!({"key": "k", "zone": 2, "size": 60})).unwrap();
        assert!(s.count_test.lock().unwrap().is_none(), "applying ends the test");
        assert!(s.reload.swap(false, Ordering::Relaxed));
        call(&s, "set_device", &json!({"key": "k", "disabled": true, "name": "Board", "restart": false})).unwrap();
        assert!(s.reload.load(Ordering::Relaxed));
        let st = call(&s, "state", &json!({})).unwrap();
        assert_eq!(st["config"]["devices"]["k"]["zone_sizes"]["2"], 60);
        assert_eq!((&st["devices"][0]["name"], &st["devices"][0]["status"]), (&json!("Board"), &json!("disabled")));
    }
}
