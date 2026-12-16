//! What mice store themselves (DPI, polling rate, buttons, their own light), through
//! libratbag.  It has its own thread: talking to a wireless mouse takes a second or two.

use crate::{Shared, watch};
use ratbag_sys::{Mouse, Session};
use serde_json::{Map, Value, json};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// For a mouse that was asleep or is plugged in later.
const LOOK_AGAIN: Duration = Duration::from_secs(30);

/// The USB device a node belongs to: `/sys/.../1-10.1.2/1-10.1.2:1.2/0003:...` ->
/// `/sys/.../1-10.1.2`.  Mouse, keyboard and settings interface of a receiver share it.
fn usb_device(place: &str) -> &str {
    let mut at = 0;
    for part in place.split('/') {
        if part.split_once(':').is_some_and(|(port, _)| place[..at].ends_with(&format!("/{port}/"))) {
            return &place[..at - 1];
        }
        at += part.len() + 1;
    }
    place
}

/// The key under which the app shows a mouse: that of OpenRGB's device if it drives the
/// light of the same one, else a key of our own.
fn key(node: &str, ids: (u32, u32), nodes: &watch::Nodes, devices: &[Value]) -> String {
    let place = |n: &str| nodes.get(n).map(|(p, _)| usb_device(p));
    let mine = place(node);
    let same = devices.iter().find(|d| {
        let path = d["path"].as_str().and_then(|p| p.strip_prefix("HID: /dev/"));
        mine.is_some() && path.and_then(place) == mine
    });
    match same.and_then(|d| d["key"].as_str()) {
        Some(k) => k.into(),
        None => {
            let port = mine.and_then(|p| p.rsplit('/').next()).unwrap_or(node);
            format!("mouse:{:04x}:{:04x}:{port}", ids.0, ids.1)
        }
    }
}

struct Known {
    key: String,
    place: String,
    mouse: Mouse,
}

pub fn run(shared: &Shared) {
    let Some(session) = Session::new() else {
        eprintln!("WARNING mice: libratbag does not start");
        return;
    };
    let mut mice: Vec<Known> = vec![];
    let mut looked = Instant::now();
    while !shared.stopping() {
        let asked = shared.mice_scan.swap(false, Ordering::Relaxed);
        if asked || looked.elapsed() >= LOOK_AGAIN {
            look(shared, &session, &mut mice);
            looked = Instant::now();
        }
        let orders = std::mem::take(&mut *shared.mice_orders.lock().unwrap());
        for (key, p) in orders {
            if p["reload"] == true {
                mice.retain(|m| m.key != key);
                shared.mice.lock().unwrap().remove(&key);
                shared.mice_scan.store(true, Ordering::Relaxed);
            } else if let Some(m) = mice.iter().find(|m| m.key == key) {
                order(shared, m, &p);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn look(shared: &Shared, session: &Session, mice: &mut Vec<Known>) {
    let nodes = watch::nodes();
    let devices = shared.view.lock().unwrap().devices.clone();
    let excluded = |key: &str| shared.cfg.lock().unwrap().device(key)["disabled"] == json!(true);
    mice.retain(|m| nodes.get(&m.mouse.node).is_some_and(|(p, _)| *p == m.place) && !excluded(&m.key));
    // an excluded device is not even asked
    let skip = |node: &str| {
        let id = nodes.get(node).map_or("", |(_, id)| id);
        let part = |i: usize| id.split(':').nth(i).and_then(|h| u32::from_str_radix(h, 16).ok()).unwrap_or(0);
        mice.iter().any(|m| m.mouse.node == node) || excluded(&key(node, (part(1), part(2)), &nodes, &devices))
    };
    let found = session.scan(&skip);
    for mouse in found {
        let key = key(&mouse.node, mouse.ids(), &nodes, &devices);
        let place = nodes.get(&mouse.node).map(|(p, _)| p.clone()).unwrap_or_default();
        if !mice.iter().any(|m| m.key == key) {
            eprintln!("INFO settings of {} read", mouse.name());
            mice.push(Known { key, place, mouse });
        }
    }
    let mut view = shared.mice.lock().unwrap();
    view.retain(|k, _| mice.iter().any(|m| m.key == *k));
    for m in mice.iter() {
        if !view.contains_key(&m.key) {
            view.insert(m.key.clone(), describe(m));
        }
    }
}

fn describe(m: &Known) -> Value {
    let mut d = m.mouse.describe();
    d["names"] = json!(button_names(m.mouse.ids()));
    let (vendor, product) = m.mouse.ids();
    d["ids"] = json!(format!("{vendor:04x}:{product:04x}"));
    d["node"] = json!(m.mouse.node);
    d["error"] = Value::Null;
    d
}

fn order(shared: &Shared, m: &Known, p: &Value) {
    let dir = shared.cfg.lock().unwrap().dir().to_path_buf();
    // no backup, no change
    let done = match backup(&dir, &m.key, &m.mouse.describe()) {
        Ok(()) => m.mouse.change(p),
        Err(e) => Err(e.to_string()),
    };
    let mut d = describe(m);
    if let Err(e) = done {
        eprintln!("WARNING {}: {e}", m.mouse.name());
        d["error"] = json!(e);
    }
    let more = shared.mice_orders.lock().unwrap().iter().any(|(k, _)| *k == m.key);
    if !more || d["error"].is_string() {
        // otherwise the app already shows what comes next
        shared.mice.lock().unwrap().insert(m.key.clone(), d);
    }
}

/// Settings as they were before we ever changed them.
fn backup(dir: &Path, key: &str, now: &Value) -> std::io::Result<()> {
    let name: String = key.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let file = dir.join("backup").join(format!("{name}.json"));
    if file.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dir.join("backup"))?;
    std::fs::write(file, serde_json::to_string_pretty(now)?)
}

/// Show a change at once; the mouse confirms it a moment later.
pub fn expect(d: &mut Value, p: &Value) {
    let i = |v: &Value| v.as_u64().map(|n| n as usize);
    let n = i(&p["profile"]).unwrap_or(0);
    let Some(profile) = d["profiles"].get_mut(n) else { return };
    let copy = |to: Option<&mut Value>, keys: &[&str]| {
        if let Some(to) = to {
            for k in keys.iter().filter(|k| !p[**k].is_null()) {
                to[*k] = p[*k].clone();
            }
        }
    };
    if let Some(r) = i(&p["resolution"]) {
        copy(profile["resolutions"].get_mut(r), &["dpi", "enabled"]);
        if p["active"] == true {
            for (j, s) in profile["resolutions"].as_array_mut().into_iter().flatten().enumerate() {
                s["active"] = json!(j == r);
            }
        }
    } else if let Some(b) = i(&p["button"]) {
        copy(profile["buttons"].get_mut(b), &["action"]);
    } else if let Some(l) = i(&p["led"]) {
        copy(profile["leds"].get_mut(l), &["mode", "color", "brightness"]);
    } else if !p["rate"].is_null() {
        profile["rate"] = p["rate"].clone();
    } else if p["active"] == true {
        d["profile"] = json!(n);
        for (j, pr) in d["profiles"].as_array_mut().into_iter().flatten().enumerate() {
            pr["active"] = json!(j == n);
        }
    }
    d["error"] = Value::Null;
}

/// Mice without a light OpenRGB knows, as devices for the app.
pub fn devices(mice: &Map<String, Value>, devices: &[Value]) -> Vec<Value> {
    let new = mice.iter().filter(|(k, _)| !devices.iter().any(|d| d["key"] == k.as_str()));
    new.map(|(k, m)| {
        json!({"key": k, "kind": "mouse", "name": m["name"], "label": "", "firmware": "", "status": "ok", "error": "",
               "path": format!("/dev/{}", m["node"].as_str().unwrap_or("")), "zones": [], "fans": []})
    })
    .collect()
}

fn is_kone_xp_air(ids: (u32, u32)) -> bool {
    matches!(ids, (0x1e7d, 0x2cb6) | (0x10f5, 0x5017))
}

/// Names of the buttons where we know them; the others are counted.
fn button_names(ids: (u32, u32)) -> Vec<String> {
    const KONE_XP_AIR: [&str; 15] = [
        "Linke Taste",
        "Rechte Taste",
        "Mausrad-Klick",
        "Rad hoch",
        "Rad runter",
        "Daumentaste 1",
        "Daumentaste 2",
        "Plus-Taste",
        "Minus-Taste",
        "Daumentaste 3",
        "Daumentaste 4",
        "Rad nach links",
        "Rad nach rechts",
        "Easy-Shift-Taste",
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

    const USB: &str = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-10/1-10.1/1-10.1.2";

    #[test]
    fn interfaces_of_one_receiver_belong_together() {
        assert_eq!(usb_device(&format!("{USB}/1-10.1.2:1.2/0003:1E7D:2CB6.0016")), USB);
        assert_eq!(usb_device(&format!("{USB}/1-10.1.2:1.0/0003:1E7D:2CB6.0014")), USB);
        let bluetooth = "/sys/devices/virtual/misc/uhid/0005:046D:B023.0007";
        assert_eq!(usb_device(bluetooth), bluetooth);
    }

    #[test]
    fn shares_the_key_with_the_light() {
        let node = |i: u32| (format!("{USB}/1-10.1.2:1.{i}/0003:1E7D:2CB6.001{i}"), "0003:00001E7D:00002CB6".into());
        let nodes: watch::Nodes = [("hidraw13".to_string(), node(0)), ("hidraw17".to_string(), node(2))].into();
        let orgb = [json!({"key": "orgb:Kone", "path": "HID: /dev/hidraw17"})];
        assert_eq!(key("hidraw13", (0x1e7d, 0x2cb6), &nodes, &orgb), "orgb:Kone");
        assert_eq!(key("hidraw13", (0x1e7d, 0x2cb6), &nodes, &[]), "mouse:1e7d:2cb6:1-10.1.2");
        assert_eq!(key("hidraw99", (1, 2), &nodes, &orgb), "mouse:0001:0002:hidraw99");
    }

    #[test]
    fn changes_show_at_once() {
        let step = |dpi: u32, active: bool| json!({"dpi": dpi, "active": active, "enabled": true});
        let mut d = json!({"profile": 0, "error": "alt", "profiles": [
            {"active": true, "rate": 1000, "resolutions": [step(400, true), step(800, false)],
             "buttons": [{"action": "button:1"}], "leds": [{"mode": "off", "color": "#000000"}]},
            {"active": false}]});
        expect(&mut d, &json!({"profile": 0, "resolution": 1, "dpi": 1200, "active": true}));
        expect(&mut d, &json!({"profile": 0, "rate": 500}));
        expect(&mut d, &json!({"profile": 0, "button": 0, "action": "key:113"}));
        expect(&mut d, &json!({"profile": 0, "led": 0, "mode": "on"}));
        let p = &d["profiles"][0];
        assert_eq!(p["resolutions"], json!([step(400, false), step(1200, true)]));
        assert_eq!((&p["rate"], &p["buttons"][0]["action"]), (&json!(500), &json!("key:113")));
        assert_eq!((&p["leds"][0]["mode"], &p["leds"][0]["color"]), (&json!("on"), &json!("#000000")));
        assert_eq!(d["error"], Value::Null);
        expect(&mut d, &json!({"profile": 1, "active": true}));
        assert_eq!((&d["profile"], &d["profiles"][0]["active"]), (&json!(1), &json!(false)));
        expect(&mut d, &json!({"profile": 9, "rate": 1})); // nothing there: nothing happens
    }

    #[test]
    fn only_mice_without_a_light_are_added() {
        let mouse = |name: &str| json!({"name": name, "node": "hidraw1"});
        let mice: Map<String, Value> =
            [("a".to_string(), mouse("A")), ("b".to_string(), mouse("B"))].into_iter().collect();
        let more = devices(&mice, &[json!({"key": "a"})]);
        assert_eq!((more.len(), &more[0]["name"], &more[0]["kind"]), (1, &json!("B"), &json!("mouse")));
    }
}
