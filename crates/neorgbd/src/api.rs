//! The calls the app and neorgbctl make.  Names and shapes are those of the Python
//! service, so the same app works with both.

use crate::config::BUILTIN;
use crate::cooling::default_cfg;
use crate::effects::resolve_screen_layout;
use crate::homeassistant::{Client, parse_entities, test_connection};
use crate::{CountTest, Shared, components, conflicts, keyboard, lighting, screen, sensors, wled};
use serde_json::{Map, Value, json};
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
            let mut out: Map<String, Value> = zones.map(|(id, b)| (id.clone(), Value::from(hex(b)))).collect();
            // while the app places devices on the screen: the picture too, as live as the LEDs
            if let Some(f) = s.screen.watched() {
                out.insert("screen".into(), Value::from(hex(&f)));
            }
            return Ok(Value::Object(out));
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
                // switched off under Devices: dark, and not offered under Lighting
                match p["dark"].as_bool() {
                    Some(true) => z["dark"] = json!(true),
                    Some(false) => _ = z.as_object_mut().map(|o| o.remove("dark")),
                    None => {}
                }
                if p["spec"].is_object() {
                    lighting::patch(entry(z, "spec", global), &p["spec"]);
                }
            });
        }
        "set_brightness" => {
            let v = number(p, "value")?.clamp(0.0, 100.0);
            s.change(|c| {
                c["lighting"]["brightness"] = json!(v);
                c["lighting"]["dark"] = json!(false);
            });
        }
        // every LED off without a change to the effects or the brightness
        "set_dark" => {
            let dark = p["on"].as_bool().ok_or("on missing")?;
            s.change(|c| c["lighting"]["dark"] = json!(dark));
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
            // with "leds" those shine white and the rest stays dark; an empty list ends it
            let until = Instant::now() + Duration::from_secs_f64(p["seconds"].as_f64().unwrap_or(4.0).clamp(0.0, 60.0));
            let zone = text(p, "zone")?.to_string();
            let leds: Option<Vec<usize>> =
                p["leds"].as_array().map(|l| l.iter().filter_map(|v| Some(v.as_u64()? as usize)).collect());
            let mut g = s.identify.lock().unwrap();
            if leds.as_ref().is_some_and(Vec::is_empty) {
                g.remove(&zone);
            } else {
                g.insert(zone, (until, leds));
            }
        }
        "set_keymap" => {
            let zone = text(p, "zone")?;
            let layout = p["layout"].as_str();
            if layout.is_some_and(|l| !keyboard::LAYOUTS.contains(&l)) {
                return Err("unknown layout".into());
            }
            s.change(|c| keymap(entry(entry(&mut c["lighting"], "keymaps", json!({})), zone, json!({})), layout, p));
            s.keymaps.store(true, Ordering::Relaxed);
        }
        "choose_screen" => s.screen.choose_again(),
        "watch_screen" => s.screen.watch(),
        "set_screen_layout" => s.change(|c| {
            screen_layout(entry(&mut c["lighting"], "screen_layout", json!({})), p);
        }),
        "count_test" => {
            // "count": the first n LEDs light green; "parts": each part in its own colour;
            // "white": the parts all green, these LEDs white instead; "only": just this part lights;
            // neither count nor parts ends it
            let parts: Vec<u32> = match (p["count"].as_u64(), p["parts"].as_array()) {
                (Some(n), _) => vec![n as u32],
                (None, Some(l)) => l.iter().filter_map(|v| Some(v.as_u64()? as u32)).collect(),
                (None, None) => vec![],
            };
            *s.count_test.lock().unwrap() = if parts.is_empty() {
                None
            } else {
                Some(CountTest {
                    key: text(p, "key")?.into(),
                    zone: number(p, "zone")? as u32,
                    parts,
                    white: p["white"].as_array().map(|l| l.iter().filter_map(|v| Some(v.as_u64()? as u32)).collect()),
                    only: p["only"].as_u64().map(|i| i as usize),
                    until: Instant::now() + Duration::from_secs(60),
                })
            };
        }
        "set_device" => {
            let key = text(p, "key")?;
            s.change(|c| {
                let d = entry(&mut c["devices"], key, json!({}));
                for k in ["label", "hw_effect", "disabled", "name", "kind", "fan_control", "apart"] {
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
                // WLED: the first LED of each own segment
                if let Some(list) = p["split"].as_array() {
                    let mut v: Vec<u64> = list.iter().filter_map(Value::as_u64).filter(|n| *n > 0).collect();
                    v.sort_unstable();
                    v.dedup();
                    d["split"] = json!(v);
                }
            });
            s.cooling_changed.store(true, Ordering::Relaxed);
            if !p["disabled"].is_null() || !p["split"].is_null() {
                s.reload.store(true, Ordering::Relaxed);
            }
            if !p["apart"].is_null() {
                s.chains.store(true, Ordering::Relaxed); // no reload: every device would go dark for a moment
            }
        }
        "set_orgb_zone" => {
            let (key, zone, size) = (text(p, "key")?, number(p, "zone")? as u32, number(p, "size")? as u32);
            s.change(|c| {
                let d = entry(&mut c["devices"], key, json!({}));
                // the parts stay: they light again once they fit in the count
                entry(d, "zone_sizes", json!({}))[zone.to_string()] = json!(size);
            });
            *s.count_test.lock().unwrap() = None;
            s.reload.store(true, Ordering::Relaxed);
        }
        "set_chain" => {
            // {key, zone, chain: [{component?, shape?, leds?, name?}]}: what hangs on a header, at
            // most as many LEDs as it is set up for; empty clears it
            let (key, zone) = (text(p, "key")?, number(p, "zone")? as u32);
            // the LED count of the zone, else the one set up for the header, as the service reports it
            let now = {
                let view = s.view.lock().unwrap();
                let dev = view.devices.iter().find(|d| d["key"] == key).ok_or("Device not found")?;
                let z = dev["orgb_zones"].as_array().into_iter().flatten().find(|z| z["index"] == zone);
                let id = format!("{key}/z{zone}");
                let zone = view.zones.iter().find(|z| z.id == id);
                zone.map_or_else(|| z.and_then(|z| z["count"].as_u64()).unwrap_or(0) as usize, |z| z.leds)
            };
            let light = s.cfg.lock().unwrap().data["lighting"].clone();
            let (chain, total) = components::clean_chain(&p["chain"], &light)?;
            if !chain.is_empty() && total > now {
                return Err(format!("{total} LEDs do not fit, {now} are set"));
            }
            s.change(|c| {
                let d = entry(&mut c["devices"], key, json!({}));
                let chains = entry(d, "chains", json!({}));
                if chain.is_empty() {
                    chains.as_object_mut().map(|m| m.shift_remove(&zone.to_string()));
                } else {
                    chains[zone.to_string()] = json!(chain);
                }
            });
            // a running test goes on until the app sends the one for the new parts: ending it here
            // would light everything up for a moment
            s.chains.store(true, Ordering::Relaxed);
        }
        "save_component" => {
            // with "on": {key, zone, index} the part there becomes this component
            let on = &p["on"];
            let place = match (on["key"].as_str(), on["zone"].as_u64(), on["index"].as_u64()) {
                (Some(key), Some(zone), Some(i)) => {
                    let key = key.replace('~', "~0").replace('/', "~1"); // a JSON pointer's escapes
                    Some(format!("/devices/{key}/chains/{zone}/{i}"))
                }
                _ => None,
            };
            let id = s.change(|c| -> Result<String> {
                // the part is looked up first: nothing is saved for a place that is not there
                if place.as_ref().is_some_and(|at| c.pointer(at).is_none()) {
                    return Err("There is no part at this place".into());
                }
                let id = components::save_component(&mut c["lighting"], p)?;
                if let Some(item) = place.as_ref().and_then(|at| c.pointer_mut(at)) {
                    *item = json!({"component": id});
                }
                Ok(id)
            })?;
            s.chains.store(true, Ordering::Relaxed); // chains with it get its new shape
            return Ok(json!({"id": id}));
        }
        "delete_component" => s.change(|c| components::delete_component(c, text(p, "id")?))?,
        "rescan" => s.rescan.store(true, Ordering::Relaxed),
        "save" => s.save(true),
        "quit" => s.stop.store(true, Ordering::Relaxed),
        "set_fan" | "set_curve" | "delete_curve" | "set_cooling" => {
            let pump = s.cooling.lock().unwrap().fans.iter().any(|f| f["id"] == p["fan"] && f["pump"] == json!(true));
            s.change(|c| cooling(c, method, p, pump))?;
            s.cooling_changed.store(true, Ordering::Relaxed);
        }
        "set_setting" => {
            let key = text(p, "key")?;
            if p["reload"] == true {
                s.settings.reload(key)?;
            } else {
                s.settings.set(key, text(p, "id")?, &p["value"])?;
            }
        }
        "set_conflicts" => {
            let on = p["stop"].as_bool().ok_or("parameter stop is missing")?;
            s.change(|c| entry(c, "conflicts", json!({}))["stop"] = json!(on));
        }
        "stop_conflict" => conflicts::stop_system(s, text(p, "name")?)?,
        "add_wled" | "remove_wled" | "rename_wled" => return wled::call(s, method, p),
        "set_homeassistant" => {
            let link = |h: &Value| [h["url"].clone(), h["token"].clone(), h["entities"].clone()];
            let moved = s.change(|c| {
                let h = entry(c, "homeassistant", json!({}));
                let before = link(h);
                if let Some(u) = p["url"].as_str() {
                    h["url"] = json!(u.trim());
                }
                if let Some(n) = p["name"].as_str() {
                    h["name"] = json!(n.trim());
                }
                // an empty field keeps the stored token: the app never gets to see it
                if let Some(t) = p["token"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
                    h["token"] = json!(t);
                }
                if !p["entities"].is_null() {
                    h["entities"] = json!(parse_entities(&p["entities"]));
                }
                if let Some(on) = p["enabled"].as_bool() {
                    h["enabled"] = json!(on);
                }
                if let Some(v) = p["threshold"].as_f64() {
                    h["threshold"] = json!(v.clamp(5.0, 100.0));
                }
                if let Some(v) = p["max_rate"].as_f64() {
                    h["max_rate"] = json!(v.clamp(1.0, 20.0));
                }
                before != link(h)
            });
            if moved {
                s.ha_reload.store(true, Ordering::Relaxed); // other lights or another server: start over
            }
        }
        "add_homeassistant" => {
            let text = |k: &str| p[k].as_str().unwrap_or("").trim().to_string();
            let (url, token) = (text("url"), text("token"));
            if url.is_empty() || token.is_empty() {
                return Err("Please enter the address and access token".into());
            }
            // only a server that answers and takes the token becomes a device
            Client::new(&url, &token)?.ping()?;
            s.change(|c| {
                let h = entry(c, "homeassistant", json!({}));
                (h["url"], h["token"], h["name"]) = (json!(url), json!(token), json!(text("name")));
            });
            *s.ha.lock().unwrap() = Default::default();
            s.ha_reload.store(true, Ordering::Relaxed);
        }
        "remove_homeassistant" => {
            s.change(|c| {
                let h = entry(c, "homeassistant", json!({}));
                for k in ["url", "token", "name", "entities", "enabled"] {
                    h.as_object_mut().map(|h| h.shift_remove(k));
                }
            });
            *s.ha.lock().unwrap() = Default::default();
            s.ha_reload.store(true, Ordering::Relaxed); // gives the lights their old state back
        }
        "test_homeassistant" => {
            // what the app has in its fields, else what is stored
            let h = s.cfg.lock().unwrap().data["homeassistant"].clone();
            let pick = |k: &str| {
                let typed = p[k].as_str().map(str::trim).filter(|v| !v.is_empty());
                typed.or_else(|| h[k].as_str()).unwrap_or("").to_string()
            };
            let typed = !parse_entities(&p["entities"]).is_empty();
            let res =
                test_connection(&pick("url"), &pick("token"), if typed { &p["entities"] } else { &h["entities"] });
            s.ha.lock().unwrap().test = res.clone();
            return Ok(res);
        }
        "led_test" | "hw_config" | "set_openrgb" => {
            return Err(format!("{method}: not built into the new service yet"));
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
            for k in ["mode", "curve", "fixed", "label", "in_device"] {
                if !p[k].is_null() {
                    ch[k] = p[k].clone();
                }
            }
        }
        "set_curve" => {
            let pair = |v: &Value| Some((v[0].as_f64()?, v[1].as_f64()?.clamp(0.0, 100.0)));
            let mut points: Vec<_> = p["curve"]["points"].as_array().into_iter().flatten().filter_map(pair).collect();
            if points.len() < 2 {
                return Err("a curve needs at least 2 points".into());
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
                return Err("The curve is still in use".into());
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
        }
    }
    Ok(())
}

/// `set_keymap`: the layout of a keyboard (which drops the corrections, they belong to
/// one layout), positions of single LEDs (`[x, y, w, h]`, or null for no key), or reset.
fn keymap(km: &mut Value, layout: Option<&str>, p: &Value) {
    if p["reset"] == true {
        *km = json!({});
    }
    if let Some(l) = layout {
        *km = json!({"layout": l});
    }
    for (idx, pos) in p["keys"].as_object().into_iter().flatten() {
        let Ok(i) = idx.parse::<usize>() else { continue };
        let nums: Vec<f64> = pos.as_array().into_iter().flatten().filter_map(Value::as_f64).collect();
        entry(km, "keys", json!({}))[i.to_string()] = match nums[..] {
            [x, y, w, h] if w > 0.0 && h > 0.0 => json!([x, y, w, h].map(|v| (v * 1000.0).round() / 1000.0)),
            _ => Value::Null,
        };
    }
}

/// `set_screen_layout`: `{"layout": {zone: [place per segment]}, "reset": [zone]}`.  Merged,
/// so zones that are not around right now keep their place.
fn screen_layout(lay: &mut Value, p: &Value) {
    const KEYS: [&str; 12] = ["x", "y", "r", "ry", "rot", "x0", "y0", "x1", "y1", "w", "h", "lock"];
    let Some(lay) = lay.as_object_mut() else { return };
    for zone in p["reset"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        lay.shift_remove(zone);
    }
    for (zone, items) in p["layout"].as_object().into_iter().flatten() {
        let clean = |it: &Value| -> Option<Value> {
            let o = it.as_object()?;
            let kept = o.iter().filter(|(k, _)| KEYS.contains(&k.as_str()));
            Some(kept.filter_map(|(k, v)| Some((k.clone(), json!((v.as_f64()? * 1e4).round() / 1e4)))).collect())
        };
        lay.insert(zone.clone(), items.as_array().into_iter().flatten().filter_map(clean).collect());
    }
}

fn profiles(l: &mut Value, method: &str, p: &Value) -> Result<()> {
    entry(l, "profiles", json!([]));
    if method == "save_profile" {
        let n = l["profiles"].as_array().map_or(0, Vec::len) + 1;
        let name = p["name"].as_str().map(str::trim).filter(|n| !n.is_empty());
        let prof = lighting::profile(l, &name.map_or_else(|| format!("Profile {n}"), String::from));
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
    let id = spec["effect"].as_str().unwrap_or("");
    let effect = BUILTIN["effects"][id]["name"].as_str().or(id.strip_prefix("hw:")).unwrap_or("Effect");
    let name = p["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(effect);
    let item = json!({"name": name, "spec": spec});
    put_named(&mut l["saved"][slot], item);
    Ok(())
}

fn state(s: &Shared) -> Value {
    let (mut config, conflicts_on) = {
        let c = s.cfg.lock().unwrap();
        (c.data.clone(), conflicts::enabled(&c))
    };
    // the token stays in the service
    let ha = &mut config["homeassistant"];
    ha["has_token"] = json!(ha["token"].as_str().is_some_and(|t| !t.is_empty()));
    ha.as_object_mut().map(|h| h.shift_remove("token"));
    let view = s.view.lock().unwrap();
    let cooling = s.cooling.lock().unwrap();
    let mut devices = [view.devices.clone(), cooling.devices.clone()].concat();
    let settings = s.settings.view();
    devices.extend(s.settings.devices(&devices));
    // the fans were read up to a second ago, their settings must not be that old
    let mut fans = cooling.fans.clone();
    for f in &mut fans {
        let stored = f["id"].as_str().map_or(&Value::Null, |id| &config["cooling"]["channels"][id]);
        if stored.is_object() {
            f["cfg"] = stored.clone();
        }
    }
    let mut temps = s.sensors.listing();
    for t in temps.as_array_mut().into_iter().flatten() {
        // the fans whose device can run a curve on this sensor itself
        let fans = t["id"].as_str().and_then(|id| cooling.in_device.get(id));
        t["in_device"] = json!(fans.map_or(&[][..], |f| f));
    }
    let errors = s.wled_errors.lock().unwrap();
    for d in devices.iter_mut().filter(|d| d["kind"] == "wled" && d["status"] == "ok") {
        if let Some(e) = d["key"].as_str().and_then(|k| errors.get(k)).filter(|e| !e.is_empty()) {
            d["error"] = json!(e);
            d["status"] = json!("offline");
        }
    }
    // Home Assistant is a device like WLED, once it is added
    let ha = &config["homeassistant"];
    if let Some(url) = ha["url"].as_str().filter(|u| !u.is_empty() && ha["has_token"] == true) {
        let link = s.ha.lock().unwrap();
        let name = ha["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Home Assistant");
        let status = if !link.error.is_empty() {
            "offline"
        } else if link.reachable {
            "ok"
        } else {
            "starting"
        };
        devices.push(json!({"key": "homeassistant", "kind": "homeassistant", "name": name, "label": "",
            "firmware": "", "status": status, "error": link.error, "path": url, "zones": [], "fans": []}));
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
            let mut v = json!({"id": z.id, "device": z.device, "name": z.name, "leds": z.leds, "segments": z.segs(),
                   "kind": z.kind, "cfg": cfg});
            if z.kind == "matrix" {
                v["keyboard"] = json!(z.keyboard);
                (v["keys"], v["kbsize"], v["names"], v["layout"]) =
                    (json!(z.keys), json!(z.kbsize), json!(z.names), json!(z.kblayout));
            }
            if let Some(own) = z.effects.as_object() {
                v["effects"] = z.effects.clone();
                v["effect_order"] = own.keys().cloned().collect();
            }
            if !z.preset.is_null() {
                v["preset"] = z.preset.clone();
            }
            if !z.parts.is_empty() {
                v["parts"] = z.parts.iter().map(components::Part::describe).collect();
            }
            v
        })
        .collect();
    let effects = &BUILTIN["effects"];
    let screen = s.screen.status();
    // a small picture of the screen for the layout page
    let thumb: String = s.screen.latest().map(|f| f.iter().map(|b| format!("{b:02x}")).collect()).unwrap_or_default();
    let batteries: serde_json::Map<_, _> =
        s.batteries.lock().unwrap().iter().map(|(k, b)| (k.clone(), b.describe())).collect();
    json!({
        "batteries": batteries, "settings": settings, "devices": devices, "fans": fans,
        "models": {"cpu": sensors::cpu_model(), "gpu": cooling.gpu}, "zones": zones, "sensors": temps,
        "effects": effects, "effect_order": effects.as_object().unwrap().keys().collect::<Vec<_>>(),
        "screen": {"running": screen.running, "live": screen.live, "error": screen.error,
                   "thumb": thumb, "w": screen::W, "h": screen::H},
        "screen_layout": resolve_screen_layout(&view.zones, &config["lighting"]["screen_layout"]),
        "kb_layouts": BUILTIN["kb_layouts"], "components": components::library(&config["lighting"]),
        "ha": s.ha.lock().unwrap().describe(&screen.error),
        "active_profile": lighting::active_profile(&config["lighting"]), "presets": BUILTIN["presets"],
        "hw_effects": BUILTIN["hw_effects"], "uptime": s.started.elapsed().as_secs_f64(), "config": config,
        "conflicts": {"stop": conflicts_on, "programs": s.conflicts.describe()},
        "razer_module": crate::razer_module::describe(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battery::{Charge, Charged};
    use crate::config::Config;

    fn shared() -> std::sync::Arc<Shared> {
        Shared::new(Config::load(std::path::Path::new("/nonexistent")), Default::default())
    }

    #[test]
    fn batteries_are_listed_by_device() {
        let s = shared();
        assert_eq!(call(&s, "state", &json!({})).unwrap()["batteries"], json!({}));
        let shown = |s: &Shared| call(s, "state", &json!({})).unwrap()["batteries"].clone();
        let say = |key: &str, reading| Charged { key: key.into(), name: None, reading, silent: false };
        s.charges(vec![say("mouse", Some((Charge::Percent(80), true))), say("keyboard", None)]);
        assert_eq!(shown(&s), json!({"mouse": {"percent": 80, "charging": true, "old": false}}));
        // one answer that got lost changes nothing, silence does
        s.charges(vec![say("mouse", None)]);
        assert_eq!(shown(&s)["mouse"]["old"], false);
        // known to be switched off: at once
        s.charges(vec![Charged { silent: true, ..say("mouse", None) }]);
        assert_eq!(shown(&s)["mouse"]["old"], true);
        s.charges(vec![say("mouse", Some((Charge::Percent(80), true)))]);
        assert_eq!(shown(&s)["mouse"]["old"], false);
        s.batteries.lock().unwrap().get_mut("mouse").unwrap().read =
            Instant::now().checked_sub(Duration::from_secs(20));
        assert_eq!(shown(&s), json!({"mouse": {"percent": 80, "charging": false, "old": true}}));
        // gone, and back asleep after a restart of the service
        s.charges(vec![]);
        assert_eq!(shown(&s), json!({}));
        s.charges(vec![say("mouse", None)]);
        assert_eq!(shown(&s), json!({"mouse": {"percent": 80, "charging": false, "old": true}}));
        // one that only knows a level, and one that is not in the list of devices
        let full = Some((Charge::Level("Full"), false));
        s.charges(vec![
            say("mouse", full),
            Charged { key: "battery:x".into(), name: Some("Pad".into()), reading: full, silent: false },
        ]);
        assert_eq!(shown(&s)["mouse"], json!({"level": "Full", "charging": false, "old": false}));
        assert_eq!(shown(&s)["battery:x"]["name"], "Pad");
        assert_eq!(s.cfg.lock().unwrap().device("mouse")["battery"], "Full");
        assert!(s.cfg.lock().unwrap().device("battery:x").is_null());
    }

    #[test]
    fn excluded_devices_come_last() {
        let s = shared();
        let dev = |key: &str, status: &str| json!({"key": key, "status": status});
        s.cooling.lock().unwrap().devices = vec![dev("a", "disabled"), dev("c", "ok"), dev("b", "ok")];
        call(&s, "set_device", &json!({"key": "0", "apart": true})).unwrap();
        assert!(s.chains.load(Ordering::Relaxed) && !s.reload.load(Ordering::Relaxed));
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
        assert_eq!(st["config"]["lighting"]["saved"]["global"][0]["name"], "Static");
        run("set_global", json!({"spec": {"effect": "rainbow"}})).unwrap();
        run("load_effect", json!({"target": "b", "index": 0})).unwrap();
        let st = run("state", json!({})).unwrap();
        assert_eq!(st["active_profile"], "");
        assert_eq!(st["config"]["lighting"]["zones"]["b"]["spec"]["colors"], json!(["#ff0000"]));
        run("load_profile", json!({"index": 0})).unwrap();
        run("delete_effect", json!({"index": 0})).unwrap();
        run("set_dark", json!({"on": true})).unwrap();
        assert_eq!(s.cfg.lock().unwrap().data["lighting"]["dark"], true);
        run("set_brightness", json!({"value": 170})).unwrap();
        assert_eq!(s.cfg.lock().unwrap().data["lighting"]["dark"], false, "a brightness brings the light back");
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
        assert_eq!(
            s.count_test.lock().unwrap().as_ref().map(|t| (t.key.as_str(), t.zone, t.parts.clone(), t.white.clone())),
            Some(("k", 2, vec![8], None))
        );
        call(&s, "count_test", &json!({"key": "k", "zone": 2, "parts": [8, 30], "white": [0, 9], "only": 1})).unwrap();
        assert_eq!(
            s.count_test.lock().unwrap().as_ref().map(|t| (t.parts.clone(), t.white.clone(), t.only)),
            Some((vec![8, 30], Some(vec![0, 9]), Some(1)))
        );
        call(&s, "set_orgb_zone", &json!({"key": "k", "zone": 2, "size": 60})).unwrap();
        assert!(s.count_test.lock().unwrap().is_none(), "applying ends the test");
        assert!(s.reload.swap(false, Ordering::Relaxed));
        call(&s, "set_device", &json!({"key": "k", "disabled": true, "name": "Board", "restart": false})).unwrap();
        assert!(s.reload.load(Ordering::Relaxed));
        let st = call(&s, "state", &json!({})).unwrap();
        assert_eq!(st["config"]["devices"]["k"]["zone_sizes"]["2"], 60);
        assert_eq!((&st["devices"][0]["name"], &st["devices"][0]["status"]), (&json!("Board"), &json!("disabled")));
        s.reload.store(false, Ordering::Relaxed);
        call(&s, "set_device", &json!({"key": "w", "split": [90, 0, 45, 45]})).unwrap();
        assert_eq!(s.cfg.lock().unwrap().data["devices"]["w"]["split"], json!([45, 90]));
        assert!(s.reload.load(Ordering::Relaxed), "new segments are new zones");
    }

    #[test]
    fn chains_of_parts() {
        let s = shared();
        let run = |m: &str, p: Value| call(&s, m, &p);
        s.view.lock().unwrap().devices = vec![json!({"key": "z", "orgb_zones": [
            {"index": 1, "min": 0, "max": 60, "count": 40}, {"index": 2, "min": 12, "max": 12, "count": 12}]})];
        // the count set up is what the parts may use; it stays as it was
        let chain = json!([{"component": "fan_8"}, {"component": "strip", "leds": 30}]);
        run("count_test", json!({"key": "z", "zone": 1, "parts": [8]})).unwrap();
        run("set_chain", json!({"key": "z", "zone": 1, "chain": chain})).unwrap();
        assert!(s.chains.swap(false, Ordering::Relaxed));
        assert!(!s.reload.load(Ordering::Relaxed), "taking the devices over anew makes them flash");
        assert!(s.count_test.lock().unwrap().is_some(), "so does ending the test");
        let d = s.cfg.lock().unwrap().data["devices"]["z"].clone();
        assert_eq!((&d["zone_sizes"]["1"], d["chains"]["1"].as_array().unwrap().len()), (&Value::Null, 2));
        let too_long = json!([{"component": "strip", "leds": 41}]);
        assert!(run("set_chain", json!({"key": "z", "zone": 1, "chain": too_long})).unwrap_err().contains("40"));
        assert!(
            run(
                "set_chain",
                json!({"key": "z", "zone": 2, "chain": [{"component": "fan_12"}, {"component": "fan_8"}]})
            )
            .is_err()
        );
        run("set_chain", json!({"key": "z", "zone": 2, "chain": [{"component": "fan_8"}]})).unwrap();
        run("set_chain", json!({"key": "z", "zone": 2, "chain": []})).unwrap();
        assert!(s.cfg.lock().unwrap().data["devices"]["z"]["chains"]["2"].is_null());
        run("set_orgb_zone", json!({"key": "z", "zone": 1, "size": 30})).unwrap();
        assert!(
            s.cfg.lock().unwrap().data["devices"]["z"]["chains"]["1"].is_array(),
            "a count set by hand keeps the parts"
        );
        let id = run(
            "save_component",
            json!({"name": "Kreuz", "shape": {"type": "free", "w": 3, "h": 3,
            "points": [[1, 0], [0, 1], [1, 1], [2, 1], [1, 2]]}}),
        )
        .unwrap()["id"]
            .clone();
        run("set_chain", json!({"key": "z", "zone": 1, "chain": [{"component": id}]})).unwrap();
        let st = run("state", json!({})).unwrap();
        assert!(st["components"].as_array().unwrap().iter().any(|c| c["id"] == id && c["own"] == true));
        // changed on the wire, then saved as a new part: the wire then uses that part
        let changed = json!([{"component": id, "shape": {"type": "line", "leds": 5}}]);
        run("set_chain", json!({"key": "z", "zone": 1, "chain": changed})).unwrap();
        let on = json!({"key": "z", "zone": 1, "index": 0});
        let new =
            run("save_component", json!({"name": "Kurz", "shape": {"type": "line", "leds": 5}, "on": on})).unwrap();
        assert_ne!(new["id"], id);
        assert_eq!(s.cfg.lock().unwrap().data["devices"]["z"]["chains"]["1"], json!([{"component": new["id"]}]));
        let bad = json!({"name": "X", "shape": {"type": "line", "leds": 5}, "on": {"key": "z", "zone": 1, "index": 9}});
        assert!(run("save_component", bad).is_err());
        let own = s.cfg.lock().unwrap().data["lighting"]["components"].as_array().unwrap().len();
        assert_eq!(own, 2, "nothing saved for a part that is not there");
        // deleted while it hangs on a header: it stays there as it was
        run("delete_component", json!({"id": new["id"]})).unwrap();
        let d = s.cfg.lock().unwrap().data.clone();
        assert_eq!(d["devices"]["z"]["chains"]["1"], json!([{"shape": {"type": "line", "leds": 5}, "name": "Kurz"}]));
        assert_eq!(d["lighting"]["components"].as_array().unwrap().len(), 1);
        assert!(run("delete_component", json!({"id": new["id"]})).is_err());
    }

    #[test]
    fn keyboard_and_screen_calls() {
        let s = shared();
        let run = |m: &str, p: Value| call(&s, m, &p);
        run("identify", json!({"zone": "k", "leds": [3], "seconds": 30})).unwrap();
        assert_eq!(s.identify.lock().unwrap()["k"].1, Some(vec![3]));
        run("identify", json!({"zone": "k", "leds": []})).unwrap();
        assert!(s.identify.lock().unwrap().is_empty(), "an empty list ends it");
        assert!(run("set_keymap", json!({"zone": "k", "layout": "dvorak"})).is_err());
        run("set_keymap", json!({"zone": "k", "keys": {"4": [1, 2, 1.25, 1], "5": null, "x": [1, 1, 1, 1]}})).unwrap();
        assert!(s.keymaps.swap(false, Ordering::Relaxed));
        let km = || s.cfg.lock().unwrap().data["lighting"]["keymaps"]["k"].clone();
        assert_eq!(km(), json!({"keys": {"4": [1.0, 2.0, 1.25, 1.0], "5": null}}));
        run("set_keymap", json!({"zone": "k", "layout": "ansi"})).unwrap();
        assert_eq!(km(), json!({"layout": "ansi"}), "corrections belong to one layout");
        run("set_keymap", json!({"zone": "k", "reset": true})).unwrap();
        assert_eq!(km(), json!({}));
        run(
            "set_screen_layout",
            json!({"layout": {"a": [{"x": 0.123456, "y": 0.5, "r": 0.1, "evil": 1}, 7]}, "reset": []}),
        )
        .unwrap();
        run("set_screen_layout", json!({"layout": {"b": [{"x0": 0, "y0": 0, "x1": 1, "y1": 1}]}})).unwrap();
        let lay = s.cfg.lock().unwrap().data["lighting"]["screen_layout"].clone();
        assert_eq!(lay["a"], json!([{"x": 0.1235, "y": 0.5, "r": 0.1}]));
        run("set_screen_layout", json!({"reset": ["a"]})).unwrap();
        let lay = s.cfg.lock().unwrap().data["lighting"]["screen_layout"].clone();
        assert!(lay["a"].is_null() && lay["b"].is_array(), "other zones keep their place");
        assert_eq!(run("state", json!({})).unwrap()["kb_layouts"]["iso"], "ISO (Europe)");
    }

    #[test]
    fn home_assistant_calls_keep_the_token_inside() {
        let s = shared();
        let run = |m: &str, p: Value| call(&s, m, &p);
        let st = run("state", json!({})).unwrap();
        assert_eq!(st["config"]["homeassistant"]["has_token"], false);
        run(
            "set_homeassistant",
            json!({"url": " http://ha:8123 ", "token": "geheim", "entities": "switch.a, light.b",
                                       "threshold": 200, "max_rate": 0}),
        )
        .unwrap();
        assert!(s.ha_reload.swap(false, Ordering::Relaxed));
        run("set_homeassistant", json!({"token": "  ", "enabled": true})).unwrap();
        assert!(!s.ha_reload.load(Ordering::Relaxed), "switching on, or an empty token field, needs no new connection");
        let h = s.cfg.lock().unwrap().data["homeassistant"].clone();
        assert_eq!(
            (&h["url"], &h["token"], &h["entities"]),
            (&json!("http://ha:8123"), &json!("geheim"), &json!(["switch.a", "light.b"]))
        );
        assert_eq!((&h["threshold"], &h["max_rate"], &h["enabled"]), (&json!(100.0), &json!(1.0), &json!(true)));
        let st = run("state", json!({})).unwrap();
        assert_eq!(st["config"]["homeassistant"]["has_token"], true);
        assert!(!st.to_string().contains("geheim"));
        let res = run("test_homeassistant", json!({"url": "https://ha"})).unwrap();
        assert_eq!(res["ok"], false);
        assert_eq!(run("state", json!({})).unwrap()["ha"]["test"], res);
        let kinds =
            |st: &Value| st["devices"].as_array().unwrap().iter().filter(|d| d["kind"] == "homeassistant").count();
        assert_eq!(kinds(&run("state", json!({})).unwrap()), 1, "listed among the devices");
        assert!(run("add_homeassistant", json!({"url": "http://ha:8123"})).is_err(), "no token");
        assert!(run("add_homeassistant", json!({"url": "https://ha", "token": "x"})).is_err(), "no answer");
        run("remove_homeassistant", json!({})).unwrap();
        let h = s.cfg.lock().unwrap().data["homeassistant"].clone();
        assert!(
            h["url"].is_null() && h["token"].is_null() && h["entities"].is_null() && h["threshold"] == json!(100.0)
        );
        assert_eq!(kinds(&run("state", json!({})).unwrap()), 0);
    }
}
