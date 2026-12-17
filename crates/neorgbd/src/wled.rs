//! WLED controllers on the network, driven by OpenRGB's DDP driver.
//!
//! The driver needs to be told the LED count, so WLED is asked for it once and the
//! answer kept in the settings: a controller that is off when the service starts
//! simply begins to glow when it comes on.  Without frames WLED falls back to its own
//! effect after a few seconds, so a stopped service leaves it in a sane state.

use crate::Shared;
use serde_json::{Value, json};
use std::net::ToSocketAddrs;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// Seconds between looks at the controllers.
const CHECK: u64 = 30;

/// One entry of `wled.devices` in the settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Wled {
    pub key: String,
    pub name: String,
    pub host: String,
    pub leds: usize,
    pub segments: Vec<usize>,
}

impl Wled {
    /// LEDs per segment: our own split by LED address if the user set one, else WLED's.
    pub fn split_or_own(&self, split: &[usize]) -> Vec<usize> {
        if !split.is_empty() {
            split_lengths(split, self.leds)
        } else if self.segments.iter().sum::<usize>() == self.leds {
            self.segments.clone()
        } else {
            vec![self.leds]
        }
    }
}

/// Segment lengths from the first LED of each segment; 0 always starts one.
pub fn split_lengths(starts: &[usize], leds: usize) -> Vec<usize> {
    let mut edges: Vec<usize> = starts.iter().copied().filter(|s| *s > 0 && *s < leds).collect();
    edges.sort_unstable();
    edges.dedup();
    edges.insert(0, 0);
    edges.push(leds);
    let out: Vec<usize> = edges.windows(2).map(|w| w[1] - w[0]).collect();
    if out.is_empty() || leds == 0 { vec![leds] } else { out }
}

/// `http://wled.local/settings` -> `wled.local`
pub fn normalize(host: &str) -> String {
    let h = host.trim();
    let h = h.strip_prefix("http://").or_else(|| h.strip_prefix("https://")).unwrap_or(h);
    h.split('/').next().unwrap_or("").to_string()
}

fn http(host: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(3))).build().into();
    let url = format!("http://{host}{path}");
    let reply = match body {
        Some(b) => agent.post(&url).header("Content-Type", "application/json").send(b.to_string()),
        None => agent.get(&url).call(),
    };
    let text = reply.and_then(|mut r| r.body_mut().read_to_string()).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

/// Ask a controller who it is.  The error is meant for the user.
fn probe(host: &str) -> Result<(Value, Vec<usize>), String> {
    let info = http(host, "/json/info", None).map_err(|e| format!("WLED unter {host} nicht erreichbar ({e})"))?;
    if info["leds"]["count"].as_u64().is_none() {
        return Err(format!("{host} ist kein WLED-Gerät"));
    }
    let state = http(host, "/json/state", None).unwrap_or_default();
    let segment = |s: &Value| s["stop"].as_u64()?.checked_sub(s["start"].as_u64()?).filter(|n| *n > 0);
    let segments = state["seg"].as_array().into_iter().flatten().filter_map(segment).map(|n| n as usize).collect();
    // frames stay dark while WLED itself is switched off
    if state["on"] == json!(false) {
        let _ = http(host, "/json/state", Some(json!({"on": true})));
    }
    Ok((info, segments))
}

pub fn configured(cfg: &Value) -> Vec<Wled> {
    let one = |d: &Value| {
        let host = normalize(d["host"].as_str()?);
        let segments = d["segments"].as_array().into_iter().flatten().filter_map(|n| Some(n.as_u64()? as usize));
        Some(Wled {
            key: d["key"].as_str().map_or_else(|| format!("wled:{host}"), String::from),
            name: d["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&host).to_string(),
            leds: d["leds"].as_u64().unwrap_or(0) as usize,
            segments: segments.collect(),
            host,
        })
    };
    cfg["wled"]["devices"].as_array().into_iter().flatten().filter_map(one).collect()
}

/// Settings for the DDP driver.
pub fn ddp_devices(list: &[Wled]) -> Value {
    let one = |w: &Wled| json!({"name": w.name, "ip": address(&w.host), "num_leds": w.leds});
    json!({"devices": list.iter().filter(|w| w.leds > 0).map(one).collect::<Vec<_>>()})
}

/// The driver takes addresses only; a name that cannot be resolved stays as it is.
fn address(host: &str) -> String {
    let found = (host, 0).to_socket_addrs().ok().and_then(|mut a| a.find(|a| a.is_ipv4()));
    found.map_or_else(|| host.to_string(), |a| a.ip().to_string())
}

/// The controller behind a location of the driver, `DDP: 10.0.5.120:4048`.
pub fn find<'a>(list: &'a [Wled], location: &str) -> Option<&'a Wled> {
    let (ip, _) = location.strip_prefix("DDP: ")?.rsplit_once(':')?;
    list.iter().find(|w| w.host == ip || address(&w.host) == ip)
}

/// Run until the service stops: notice controllers that come, go or change.
pub fn run(shared: &Shared) {
    while !shared.stopping() {
        // not in the loop's expression: the settings would stay locked while asking the network
        let list = configured(&shared.cfg.lock().unwrap().data);
        for w in list {
            let seen = probe(&w.host);
            let error = seen.as_ref().err().cloned().unwrap_or_default();
            shared.wled_errors.lock().unwrap().insert(w.key.clone(), error);
            let Ok((info, segments)) = seen else { continue };
            let leds = info["leds"]["count"].as_u64().unwrap_or(0) as usize;
            if (leds, &segments) == (w.leds, &w.segments) {
                continue;
            }
            eprintln!("INFO WLED {}: {leds} LEDs", w.host);
            shared.change(|c| {
                for d in c["wled"]["devices"].as_array_mut().into_iter().flatten() {
                    if normalize(d["host"].as_str().unwrap_or("")) == w.host {
                        d["leds"] = json!(leds);
                        d["segments"] = json!(segments);
                    }
                }
            });
            shared.rescan.store(true, Ordering::Relaxed);
        }
        for _ in 0..CHECK * 5 {
            if shared.stopping() {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// `add_wled`, `remove_wled` and `rename_wled`.
pub fn call(shared: &Shared, method: &str, p: &Value) -> Result<Value, String> {
    let text = |k: &str| p[k].as_str().unwrap_or("").trim().to_string();
    let done = match method {
        "add_wled" => add(shared, &normalize(&text("host")), &text("name"))?,
        "remove_wled" => {
            let key = text("key");
            shared.change(|c| {
                if let Some(l) = c["wled"]["devices"].as_array_mut() {
                    l.retain(|d| d["key"] != key.as_str());
                }
                let zone = format!("{key}/z0");
                for (map, k) in [("/devices", &key), ("/lighting/zones", &zone), ("/lighting/screen_layout", &zone)] {
                    c.pointer_mut(map).and_then(Value::as_object_mut).and_then(|m| m.shift_remove(k));
                }
            });
            json!(true)
        }
        _ => {
            let (key, name) = (text("key"), text("name"));
            shared.change(|c| {
                for d in c["wled"]["devices"].as_array_mut().into_iter().flatten().filter(|d| d["key"] == key.as_str())
                {
                    d["name"] = if name.is_empty() { d["host"].clone() } else { json!(name) };
                }
            });
            json!(true)
        }
    };
    shared.rescan.store(true, Ordering::Relaxed);
    Ok(done)
}

fn add(shared: &Shared, host: &str, name: &str) -> Result<Value, String> {
    if host.is_empty() {
        return Err("Bitte eine IP-Adresse oder einen Hostnamen eintragen".into());
    }
    let (info, segments) = probe(host)?;
    let key = format!("wled:{}", info["mac"].as_str().filter(|m| !m.is_empty()).unwrap_or(host));
    let own = info["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(host);
    let name = if name.is_empty() { own } else { name };
    let leds = info["leds"]["count"].clone();
    shared.change(|c| {
        if !c["wled"]["devices"].is_array() {
            c["wled"]["devices"] = json!([]);
        }
        let list = c["wled"]["devices"].as_array_mut().unwrap();
        if list.iter().any(|d| d["key"] == key.as_str() || d["host"] == host) {
            return Err(format!("{host} ist schon eingetragen"));
        }
        list.push(json!({"host": host, "key": key, "name": name, "leds": leds, "segments": segments}));
        Ok(())
    })?;
    Ok(json!({"key": key, "name": name, "leds": leds}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_become_driver_devices() {
        assert_eq!(normalize(" http://10.0.0.9/settings "), "10.0.0.9");
        let cfg = json!({"wled": {"devices": [
            {"host": "10.0.0.9", "key": "wled:ab", "name": "Regal", "leds": 60, "segments": [20, 40]},
            {"host": "10.0.0.10", "key": "wled:cd", "name": ""}]}});
        let list = configured(&cfg);
        assert_eq!((list[1].name.as_str(), list[1].leds), ("10.0.0.10", 0));
        let ddp = ddp_devices(&list);
        assert_eq!(ddp, json!({"devices": [{"name": "Regal", "ip": "10.0.0.9", "num_leds": 60}]}));
        assert_eq!(find(&list, "DDP: 10.0.0.9:4048"), Some(&list[0]));
        assert_eq!(find(&list, "HID: /dev/hidraw1"), None);
    }

    #[test]
    fn a_strip_split_by_address() {
        assert_eq!(split_lengths(&[45, 90], 120), [45, 45, 30]);
        assert_eq!(split_lengths(&[0, 300, 45, 45], 120), [45, 75], "out of range and doubles are ignored");
        assert_eq!(split_lengths(&[], 10), [10]);
        let w = Wled {
            leds: 60,
            segments: vec![20, 40],
            ..configured(&json!({"wled": {"devices": [{"host": "a"}]}}))[0].clone()
        };
        assert_eq!((w.split_or_own(&[]), w.split_or_own(&[30])), (vec![20, 40], vec![30, 30]));
        assert_eq!(Wled { segments: vec![5], ..w }.split_or_own(&[]), [60], "WLED's segments do not cover the strip");
    }
}
