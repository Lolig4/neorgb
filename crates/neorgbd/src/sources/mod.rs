//! Settings that devices store themselves (DPI, polling rate, buttons, their own light),
//! from many projects.  Each project is a [`Source`]; nothing above a source knows which.
//!
//! Every source runs in a thread of its own, so a slow or failing one never holds up
//! another (talking to a wireless mouse takes a second or two).  Their devices are merged
//! by USB device into one entry each; a change goes to the source that owns the setting.

pub mod extras;
pub mod headset;
pub mod openrazer;
pub mod ratbag;
pub mod usb;

use crate::{Shared, watch};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// For a device that was asleep.
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// How often it is checked whether something was plugged in or out.
const PLUG_EVERY: Duration = Duration::from_millis(200);

/// Says once when something was plugged in or out and all of it is there: a device gets its nodes
/// one after the other, and the permission to open them a moment later.
struct Plugs<T> {
    settled: T,
    last: T,
}

impl<T: PartialEq + Clone> Plugs<T> {
    fn new(now: T) -> Self {
        Plugs { settled: now.clone(), last: now }
    }

    fn changed(&mut self, now: T) -> bool {
        let still = now == self.last;
        self.last = now;
        let changed = still && self.last != self.settled;
        if changed {
            self.settled = self.last.clone();
        }
        changed
    }
}

/// Marks an English text the app shows, so a test can check that it has a German one.
pub const fn text(s: &'static str) -> &'static str {
    s
}

/// A device a source can talk to.
pub struct Found {
    /// Its device node, `hidraw5`.
    pub node: String,
    /// Vendor and product, `1e7d:2cb6`.
    pub ids: String,
    pub name: String,
    /// `mouse`, `keyboard`, `headset`, ...
    pub kind: &'static str,
}

/// Runs a function while holding the lock of the USB device at `place`: for a source that talks
/// to a device while it scans.  One command with its answer at a time.
pub type Usb<'a> = &'a dyn Fn(&str, &mut dyn FnMut());

/// What a device lost of the settings it does not store.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Default)]
pub enum Lost {
    #[default]
    Nothing,
    /// What `describe` now says is different.
    Different,
    /// All of it, even if it looks unchanged: the device was away.
    All,
}

/// A project that can read and change what devices store.  Made inside its own thread:
/// drivers are not `Send`.
pub trait Source {
    fn name(&self) -> &'static str;
    /// Look for devices and forget those that are gone (not in `nodes` any more, or with
    /// another place) or that `skip(node, kind)` names: an excluded device is not even asked.
    fn scan(&mut self, nodes: &watch::Nodes, skip: &dyn Fn(&str, &str) -> bool);
    /// `scan` for a source that reads from devices while it scans: it takes `usb` for each command.
    fn scan_with(&mut self, nodes: &watch::Nodes, skip: &dyn Fn(&str, &str) -> bool, _usb: Usb) {
        self.scan(nodes, skip);
    }
    /// Why the device cannot be used now, if so; shown with its settings.
    fn error(&self, _node: &str) -> Option<String> {
        None
    }
    /// Whether what `describe` and `error` say differs from what was last asked, say after a
    /// slow read in `scan`; the app is told then.
    fn updated(&mut self, _node: &str) -> bool {
        false
    }
    /// Called many times a second: follow what changes on the devices themselves.  Quick if
    /// nothing did; true if something was read.
    fn follow(&mut self, _usb: Usb) -> bool {
        false
    }
    /// Whether the device is switched off or out of reach; what `describe` says is then the last known.
    fn silent(&self, _node: &str) -> bool {
        false
    }

    /// `keep` settings that changed along with something else, on the device say, and are now what
    /// the user wants.  Said once.
    fn chosen(&mut self, _node: &str) -> Vec<(&'static str, Value)> {
        vec![]
    }

    /// Whether the device lost what it does not store, which is then set again at once.  Said once.
    fn lost(&mut self, _node: &str) -> Lost {
        Lost::Nothing
    }
    /// The computer woke up: devices may have lost what only lasts as long as their power.
    fn woke(&mut self) {}
    /// The service ends: undo what only makes sense while it runs.
    fn stop(&mut self, _usb: Usb) {}
    /// Read the device again the next time `scan` runs.
    fn forget(&mut self, node: &str);
    fn devices(&self) -> Vec<Found>;
    /// The settings of a device as in the contract, in the order shown.  One with `"keep": true`
    /// is not stored by the device: the last value set is kept here and set again when needed.
    fn describe(&self, node: &str) -> Vec<Value>;
    /// A text for the end of the device's settings.
    fn note(&self) -> Option<&'static str> {
        None
    }
    /// All settings as they will be after a change that replaces them (another profile):
    /// `{id: {value: [settings]}}`.  Shown at once, so nobody edits the values of the old one.
    fn after(&self, _node: &str) -> Value {
        Value::Null
    }
    fn change(&mut self, node: &str, id: &str, value: &Value) -> Result<(), String>;
    /// Everything the device stores, raw.  Written once before the first change.
    fn backup(&self, node: &str) -> Value;
}

pub type Make = fn() -> Option<Box<dyn Source>>;

/// The sources in the order of their ranking: for a setting two of them offer, the first wins.
pub const SOURCES: [Make; 4] = [ratbag::start, openrazer::start, headset::start, extras::start];

/// Start one thread per source.  Wait for them at exit: they may be writing to a device.
pub fn spawn(shared: &Arc<Shared>, sources: &[Make]) -> Vec<std::thread::JoinHandle<()>> {
    let spawn = |(rank, make): (usize, &Make)| {
        let (shared, make) = (shared.clone(), *make);
        std::thread::spawn(move || run(&shared, rank, make))
    };
    sources.iter().enumerate().map(spawn).collect()
}

/// The USB device a node belongs to: `/sys/.../1-10.1.2/1-10.1.2:1.2/0003:...` ->
/// `/sys/.../1-10.1.2`.  Mouse, keyboard and settings interface of a receiver share it.
pub fn usb_device(place: &str) -> &str {
    let mut at = 0;
    for part in place.split('/') {
        if part.split_once(':').is_some_and(|(port, _)| place[..at].ends_with(&format!("/{port}/"))) {
            return &place[..at - 1];
        }
        at += part.len() + 1;
    }
    place
}

/// The key under which the app shows a device: that of OpenRGB's device if it drives the
/// light of the same one, else a key of our own.
fn key(node: &str, kind: &str, ids: &str, nodes: &watch::Nodes, lights: &[Value]) -> String {
    let place = |n: &str| nodes.get(hidraw(n)).map(|(p, _)| usb_device(p));
    let mine = place(node);
    let same = lights.iter().find(|d| {
        let path = d["path"].as_str().and_then(|p| p.strip_prefix("HID: /dev/"));
        mine.is_some() && path.and_then(place) == mine
    });
    match same.and_then(|d| d["key"].as_str()) {
        Some(k) => k.into(),
        None => {
            let port = mine.and_then(|p| p.rsplit('/').next()).unwrap_or(node);
            format!("{kind}:{ids}:{port}")
        }
    }
}

/// The kernel's node of a device.  Devices behind a receiver may share one: they are named
/// `hidraw5:2:b034`, with their number there and their product.
fn hidraw(node: &str) -> &str {
    node.split(':').next().unwrap_or(node)
}

/// `1e7d:2cb6` from the kernel's `0003:00001E7D:00002CB6`.
pub(crate) fn hid_ids(nodes: &watch::Nodes, node: &str) -> String {
    let id = nodes.get(hidraw(node)).map_or("", |(_, id)| id);
    let hex = |h: &str| u32::from_str_radix(h, 16).ok();
    let part = |i: usize| id.split(':').nth(i).and_then(hex).unwrap_or(0);
    format!("{:04x}:{:04x}", part(1), node.split(':').nth(2).and_then(hex).unwrap_or_else(|| part(2)))
}

struct Order {
    rank: usize,
    key: String,
    /// Setting and new value; None reads the device again.
    change: Option<(String, Value)>,
}

/// What the sources publish, their orders and their wake-up call.
#[derive(Default)]
pub struct Hub {
    /// Source rank -> device key -> entry of `state.settings`, as that source sees it.
    parts: Mutex<BTreeMap<usize, BTreeMap<String, Value>>>,
    orders: Mutex<Vec<Order>>,
    /// Counts up to make all sources look for devices now; each remembers the last number.
    scan: AtomicU64,
    /// Counts the times the computer woke up.
    woken: AtomicU64,
    /// Counts what changed in `parts`, for those who wait for news (the D-Bus service).
    version: AtomicU64,
}

fn setting<'a>(entry: &'a Value, id: &str) -> Option<&'a Value> {
    entry["settings"].as_array()?.iter().find(|s| s["id"] == id)
}

/// Fold a lower ranked source's entry into the one of the same device.
fn merge(into: &mut Value, from: &Value) {
    let mut add = vec![];
    for s in from["settings"].as_array().into_iter().flatten() {
        let there = |k: &str| s[k].as_str().is_some_and(|id| setting(into, id).is_some());
        // `unless`: the same thing under another name
        if !there("id") && !there("unless") {
            add.push(s.clone());
        }
    }
    if let Some(list) = into["settings"].as_array_mut() {
        list.extend(add);
    }
    if into["error"].is_null() {
        into["error"] = from["error"].clone();
    }
    match (into["note"].as_str(), from["note"].as_str()) {
        (None, Some(n)) => into["note"] = json!(n),
        (Some(a), Some(b)) if !a.contains(b) => into["note"] = json!(format!("{a}\n{b}")),
        _ => {}
    }
}

impl Hub {
    pub fn rescan(&self) {
        self.scan.fetch_add(1, Ordering::Relaxed);
    }

    pub fn woke(&self) {
        self.woken.fetch_add(1, Ordering::Relaxed);
        self.rescan();
    }

    /// Whether the source with this rank has a device.
    pub fn any(&self, rank: usize) -> bool {
        self.parts.lock().unwrap().get(&rank).is_some_and(|p| !p.is_empty())
    }

    /// Goes up whenever what `view` shows may have changed.
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    pub(crate) fn publish(&self, rank: usize, key: &str, entry: Value) {
        self.parts.lock().unwrap().entry(rank).or_default().insert(key.into(), entry);
        self.version.fetch_add(1, Ordering::Release);
    }

    fn has(&self, rank: usize, key: &str) -> bool {
        self.parts.lock().unwrap().get(&rank).is_some_and(|p| p.contains_key(key))
    }

    /// Drop what a source published, except for `keep`.
    fn retain(&self, rank: usize, keep: impl Fn(&str) -> bool) {
        if let Some(p) = self.parts.lock().unwrap().get_mut(&rank) {
            p.retain(|k, _| keep(k));
        }
        self.version.fetch_add(1, Ordering::Release);
    }

    fn take(&self, rank: usize) -> Vec<Order> {
        let mut all = self.orders.lock().unwrap();
        let (mine, rest): (Vec<Order>, Vec<Order>) =
            std::mem::take(&mut *all).into_iter().partition(|o| o.rank == rank);
        *all = rest;
        // a whole value set again before the device got the last one (an equalizer being dragged):
        // only the newest goes out.  Changes of one entry of a list (`index`) all count.
        fn whole(o: &Order) -> Option<(&String, &String)> {
            o.change.as_ref().filter(|(_, v)| v.get("index").is_none()).map(|(id, _)| (&o.key, id))
        }
        let old: Vec<bool> = (0..mine.len())
            .map(|i| whole(&mine[i]).is_some_and(|w| mine[i + 1..].iter().any(|n| whole(n) == Some(w))))
            .collect();
        mine.into_iter().zip(old).filter(|(_, old)| !old).map(|(o, _)| o).collect()
    }

    fn queued(&self, rank: usize, key: &str) -> bool {
        self.orders.lock().unwrap().iter().any(|o| o.rank == rank && o.key == key)
    }

    /// `state.settings`: one entry per device, the sources merged.
    pub fn view(&self) -> Map<String, Value> {
        let mut out = Map::new();
        for (key, entry) in self.parts.lock().unwrap().values().flatten() {
            match out.get_mut(key) {
                Some(have) => merge(have, entry),
                None => {
                    out.insert(key.clone(), entry.clone());
                }
            }
        }
        for e in out.values_mut().filter_map(Value::as_object_mut) {
            e.shift_remove("after");
            e.shift_remove("learned");
        }
        out
    }

    /// Change a setting: check it, show it at once and queue it for the source that owns it.
    pub fn set(&self, key: &str, id: &str, value: &Value) -> Result<(), String> {
        let mut parts = self.parts.lock().unwrap();
        let mut known = false;
        for (rank, part) in parts.iter_mut() {
            let Some(entry) = part.get_mut(key) else { continue };
            known = true;
            let Some(s) = setting(entry, id) else { continue };
            if let Some(why) = s["needs"].as_str() {
                return Err(why.into());
            }
            let all = entry["settings"].as_array().map_or(&[][..], Vec::as_slice);
            validate(&complete(s, all), value)?;
            let learned = entry["learned"].clone();
            let after = value.as_str().map_or_else(|| value.to_string(), String::from);
            if let Some(all) = entry["after"][id].get(&after).cloned() {
                entry["settings"] = all;
            } else if let Some(s) = entry["settings"].as_array_mut().and_then(|l| l.iter_mut().find(|s| s["id"] == id))
            {
                expect(s, value);
            }
            // what follows this setting, as it was when this value was last chosen
            for f in entry["settings"].as_array_mut().into_iter().flatten().filter(|f| f["follows"] == id) {
                let known = f["id"].as_str().map_or(&Value::Null, |f| &learned[f][&after]);
                if validate(f, known).is_ok() {
                    f["value"] = known.clone();
                }
            }
            entry["error"] = Value::Null;
            self.version.fetch_add(1, Ordering::Release);
            self.orders.lock().unwrap().push(Order {
                rank: *rank,
                key: key.into(),
                change: Some((id.into(), value.clone())),
            });
            return Ok(());
        }
        Err(if known {
            text("There is no such setting")
        } else {
            text("The settings of this device have not been read yet")
        }
        .into())
    }

    /// Read a device again: every source that has it forgets it and looks anew.
    pub fn reload(&self, key: &str) -> Result<(), String> {
        let ranks: Vec<_> =
            self.parts.lock().unwrap().iter().filter(|(_, p)| p.contains_key(key)).map(|(r, _)| *r).collect();
        if ranks.is_empty() {
            return Err(text("The settings of this device have not been read yet").into());
        }
        let mut orders = self.orders.lock().unwrap();
        orders.extend(ranks.into_iter().map(|rank| Order { rank, key: key.into(), change: None }));
        Ok(())
    }

    /// Devices without a light OpenRGB knows, as devices for the app.
    pub fn devices(&self, lights: &[Value]) -> Vec<Value> {
        let view = self.view();
        let new = view.iter().filter(|(k, _)| !lights.iter().any(|d| d["key"] == k.as_str()));
        new.map(|(k, e)| {
            json!({"key": k, "kind": e["kind"], "name": e["name"], "label": "", "firmware": "", "status": "ok", "error": "",
                   "path": format!("/dev/{}", hidraw(e["node"].as_str().unwrap_or(""))), "zones": [], "fans": []})
        })
        .collect()
    }
}

/// A setting with its own list of options: several with the same long one name the one that has it
/// in `options_of`.
fn complete(s: &Value, all: &[Value]) -> Value {
    let mut s = s.clone();
    if let Some(o) = all.iter().find(|o| !s["options_of"].is_null() && o["id"] == s["options_of"]) {
        s["options"] = o["options"].clone();
    }
    s
}

/// Whether `value` fits the setting `s`; refused before any source sees it.
fn validate(s: &Value, value: &Value) -> Result<(), String> {
    let bad = || Err::<(), String>(text("The value does not fit this setting").into());
    let n = |v: &Value| v.as_f64();
    let index = |len: usize| value["index"].as_u64().is_some_and(|i| (i as usize) < len);
    let len = s["value"].as_array().map_or(0, Vec::len);
    let fits = match s["type"].as_str().unwrap_or("") {
        "switch" => value.is_boolean(),
        "choice" => s["options"].as_array().is_some_and(|o| o.iter().any(|o| o["value"] == *value)),
        "number" => {
            n(value).is_some_and(|v| n(&s["min"]).is_none_or(|m| v >= m) && n(&s["max"]).is_none_or(|m| v <= m))
        }
        "color" => value
            .as_str()
            .is_some_and(|c| c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())),
        "steps" => {
            let dpi_ok = |k: &str| {
                value[k].is_null()
                    || n(&value[k]).is_some_and(|v| {
                        v > 0.0 && n(&s["min"]).is_none_or(|m| v >= m) && n(&s["max"]).is_none_or(|m| v <= m)
                    })
            };
            let flag_ok = |k: &str| value[k].is_null() || value[k].is_boolean();
            let any = ["dpi", "dpi_y", "active", "enabled"].iter().any(|k| !value[*k].is_null());
            index(len) && any && dpi_ok("dpi") && dpi_ok("dpi_y") && flag_ok("active") && flag_ok("enabled")
        }
        "buttons" => index(len) && value["action"].as_str().is_some_and(|a| !a.is_empty()),
        "action" => value.is_null(),
        "equalizer" => {
            let bands = s["bands"].as_array().map_or(0, Vec::len);
            let band = |v: &Value| {
                n(v).is_some_and(|v| n(&s["min"]).is_none_or(|m| v >= m) && n(&s["max"]).is_none_or(|m| v <= m))
            };
            value.as_array().is_some_and(|l| l.len() == bands && l.iter().all(band))
        }
        "parametric_eq" => {
            let range = |k: &str, i: usize| n(&s[k][i]);
            let within = |v: &Value, k: &str, lo: Option<f64>, hi: Option<f64>| {
                n(&v[k]).is_some_and(|v| lo.is_none_or(|m| v >= m) && hi.is_none_or(|m| v <= m))
            };
            let band = |b: &Value| {
                within(b, "freq", range("freq", 0), range("freq", 1))
                    && within(b, "gain", range("gain", 0), range("gain", 1))
                    && within(b, "q", range("q", 0), range("q", 1))
                    && b["filter"]
                        .as_str()
                        .is_some_and(|f| s["filters"].as_array().is_some_and(|l| l.iter().any(|x| x == f)))
            };
            value.as_array().is_some_and(|l| l.len() as u64 == s["bands"].as_u64().unwrap_or(0) && l.iter().all(band))
        }
        // info is read-only, and what a newer source sends may be unknown here
        _ => return Err(text("This setting cannot be changed").into()),
    };
    if fits { Ok(()) } else { bad() }
}

/// Show a change at once; the device confirms it a moment later.
fn expect(s: &mut Value, value: &Value) {
    match s["type"].as_str().unwrap_or("") {
        "steps" => {
            let i = value["index"].as_u64().unwrap_or(0) as usize;
            let Some(list) = s["value"].as_array_mut() else { return };
            if let Some(step) = list.get_mut(i) {
                for k in ["dpi", "dpi_y", "enabled"].iter().filter(|k| !value[**k].is_null()) {
                    step[*k] = value[*k].clone();
                }
            }
            if value["active"] == true {
                for (j, step) in list.iter_mut().enumerate() {
                    step["active"] = json!(j == i);
                }
            }
        }
        "buttons" => {
            let i = value["index"].as_u64().unwrap_or(0) as usize;
            if let Some(b) = s["value"].get_mut(i) {
                b["action"] = value["action"].clone();
            }
        }
        "action" => {}
        _ => s["value"] = value.clone(),
    }
}

impl Shared {
    /// One lock per USB device, held for a whole command with its answer: the interfaces
    /// of a receiver must not talk at once.  The light drivers take the same one.
    pub fn usb_lock(&self, place: &str) -> Arc<usb::UsbLock> {
        self.usb
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(usb_device(place).into())
            .or_default()
            .clone()
    }
}

/// Takes back what a source published when its thread ends, however it ends.
struct Retract<'a>(&'a Shared, usize);

impl Drop for Retract<'_> {
    fn drop(&mut self) {
        self.0.settings.retain(self.1, |_| false);
    }
}

struct Known {
    key: String,
    place: String,
    found: Found,
}

fn entry(src: &dyn Source, f: &Found, error: Option<&str>) -> Value {
    let error = error.map(String::from).or_else(|| src.error(&f.node));
    let mut e = json!({"name": f.name, "ids": f.ids, "node": f.node, "kind": f.kind, "error": error});
    if let Some(n) = src.note() {
        e["note"] = json!(n);
    }
    e["settings"] = json!(src.describe(&f.node));
    e["after"] = src.after(&f.node); // not for the app: `view` takes it out
    e
}

/// The entry of a device, with what is known of settings that follow another one: `follows` names
/// it (the curve follows the equalizer preset).  A device needs a second to switch and to say its
/// new value; the one it said last time is shown until then.
fn shown(shared: &Shared, src: &dyn Source, d: &Known, error: Option<&str>) -> Value {
    let mut e = entry(src, &d.found, error);
    let list = e["settings"].as_array().map_or(&[][..], Vec::as_slice);
    let mut learned = shared.cfg.lock().unwrap().device(&d.key)["learned"].clone();
    let before = learned.clone();
    for s in list {
        let (Some(id), Some(of)) = (s["id"].as_str(), s["follows"].as_str()) else { continue };
        let Some(v) = list.iter().find(|o| o["id"] == of).map(|o| &o["value"]).filter(|v| !v.is_null()) else {
            continue;
        };
        let v = v.as_str().map_or_else(|| v.to_string(), String::from);
        learned[id][v] = s["value"].clone();
    }
    if learned != before {
        shared.change(|c| c["devices"][&d.key]["learned"] = learned.clone());
    }
    e["learned"] = learned;
    e["silent"] = json!(src.silent(&d.found.node));
    e
}

/// The worker of one source.
pub fn run(shared: &Shared, rank: usize, make: Make) {
    let Some(mut src) = make() else { return };
    let _retract = Retract(shared, rank);
    let hub = &shared.settings;
    let mut known: Vec<Known> = vec![];
    let mut again: Vec<String> = vec![];
    let (mut seen, mut woken, mut looked) = (0, hub.woken.load(Ordering::Relaxed), Instant::now());
    let (mut plugs, mut plugs_seen) = (Plugs::new(watch::present()), Instant::now());
    while !shared.stopping() {
        let wakes = hub.woken.load(Ordering::Relaxed);
        if wakes != woken {
            woken = wakes;
            src.woke();
        }
        let asked = hub.scan.load(Ordering::Relaxed);
        let mut plugged = false;
        if plugs_seen.elapsed() >= PLUG_EVERY {
            plugged = plugs.changed(watch::present());
            plugs_seen = Instant::now();
        }
        if plugged || asked != seen || looked.elapsed() >= LOOK_AGAIN {
            seen = asked;
            look(shared, rank, src.as_mut(), &mut known, &mut again);
            looked = Instant::now();
        }
        if src.follow(&|place, f| locked(shared, place, f)) {
            news(shared, rank, src.as_mut(), &known);
            for d in &known {
                remember(shared, src.as_mut(), d);
                if hub.queued(rank, &d.key) {
                    continue;
                }
                let lost = src.lost(&d.found.node);
                if lost != Lost::Nothing {
                    restore(shared, rank, src.as_mut(), d, lost == Lost::All);
                    shared.settings.publish(rank, &d.key, shown(shared, src.as_ref(), d, None));
                }
            }
        }
        // what followed a change that failed was meant for a state the device never got to
        let mut failed: Vec<String> = vec![];
        for order in hub.take(rank) {
            if order.change.is_some() && failed.contains(&order.key) {
                continue;
            }
            let Some(i) = known.iter().position(|k| k.key == order.key) else { continue };
            match order.change {
                None => {
                    // what is shown stays until the new answer is there
                    src.forget(&known[i].found.node);
                    again.push(order.key);
                    known.remove(i);
                    hub.rescan();
                }
                Some((id, value)) => {
                    if !change(shared, rank, src.as_mut(), &known[i], &id, &value) {
                        failed.push(order.key);
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    src.stop(&|place, f| locked(shared, place, f));
}

/// Run `f` while holding the lock of the USB device at `place`.
fn locked(shared: &Shared, place: &str, f: &mut dyn FnMut()) {
    let lock = shared.usb_lock(place);
    let _usb = lock.lock();
    f();
}

/// `again`: the devices whose settings are read anew although they are shown already.
fn look(shared: &Shared, rank: usize, src: &mut dyn Source, known: &mut Vec<Known>, again: &mut Vec<String>) {
    let nodes = watch::nodes();
    let lights = shared.view.lock().unwrap().devices.clone();
    let excluded = |key: &str| shared.cfg.lock().unwrap().device(key)["disabled"] == json!(true);
    let skip = |node: &str, kind: &str| {
        let ids = hid_ids(&nodes, node);
        shared.conflicts.holds(&ids) || excluded(&key(node, kind, &ids, &nodes, &lights))
    };
    src.scan_with(&nodes, &skip, &|place, f| locked(shared, place, f));
    *known = src
        .devices()
        .into_iter()
        .map(|found| {
            let key = key(&found.node, found.kind, &found.ids, &nodes, &lights);
            let place = nodes.get(hidraw(&found.node)).map(|(p, _)| p.clone()).unwrap_or_default();
            Known { key, place, found }
        })
        .collect();
    shared.settings.retain(rank, |k| known.iter().any(|d| d.key == k));
    let again = std::mem::take(again);
    for d in known.iter().filter(|d| again.contains(&d.key) || !shared.settings.has(rank, &d.key)) {
        eprintln!("INFO settings of {} read", d.found.name);
        shared.settings.publish(rank, &d.key, shown(shared, src, d, None));
    }
    news(shared, rank, src, known);
    for d in known.iter() {
        restore(shared, rank, src, d, false);
    }
}

/// Remember what was chosen along with something else.
fn remember(shared: &Shared, src: &mut dyn Source, d: &Known) {
    for (id, value) in src.chosen(&d.found.node) {
        shared.change(|c| c["devices"][&d.key]["settings"][id] = value);
    }
}

/// Publish what a read brought; what the user just changed stays as shown.
fn news(shared: &Shared, rank: usize, src: &mut dyn Source, known: &[Known]) {
    for d in known.iter().filter(|d| shared.settings.has(rank, &d.key)) {
        if src.updated(&d.found.node) && !shared.settings.queued(rank, &d.key) {
            shared.settings.publish(rank, &d.key, shown(shared, src, d, None));
        }
    }
}

/// Set again what the user chose and the device does not store, if it is different now (`all`:
/// in any case).
fn restore(shared: &Shared, rank: usize, src: &mut dyn Source, d: &Known, all: bool) {
    let wanted = shared.cfg.lock().unwrap().device(&d.key)["settings"].clone();
    let Some(wanted) = wanted.as_object().filter(|w| !w.is_empty()) else { return };
    if shared.settings.queued(rank, &d.key) {
        return;
    }
    let mut done = false;
    let list = src.describe(&d.found.node);
    for s in &list {
        let Some((id, value)) = s["id"].as_str().and_then(|id| Some((id, wanted.get(id)?))) else { continue };
        if s["keep"] != true
            || !s["needs"].is_null()
            || !all && s["value"] == *value
            || validate(&complete(s, &list), value).is_err()
        {
            continue;
        }
        let mut result = Ok(());
        locked(shared, &d.place, &mut || result = src.change(&d.found.node, id, value));
        match result {
            Ok(()) => eprintln!("INFO {}: {id} set again", d.found.name),
            Err(e) => eprintln!("WARNING {}: {id} could not be set again: {e}", d.found.name),
        }
        done = true;
    }
    // `describe` above counts as shown, so what it said has to reach the app
    if done {
        shared.settings.publish(rank, &d.key, shown(shared, src, d, None));
    }
}

fn change(shared: &Shared, rank: usize, src: &mut dyn Source, d: &Known, id: &str, value: &Value) -> bool {
    let dir = shared.cfg.lock().unwrap().dir().to_path_buf();
    let lock = shared.usb_lock(&d.place);
    let _usb = lock.lock();
    // no backup, no change
    let done = match backup(&dir, &d.key, rank, src.name(), &src.backup(&d.found.node)) {
        Ok(()) => src.change(&d.found.node, id, value),
        Err(e) => Err(e.to_string()),
    };
    let error = done.err();
    remember(shared, src, d);
    if let Some(e) = &error {
        eprintln!("WARNING {}: {e}", d.found.name);
    }
    let e = shown(shared, src, d, error.as_deref());
    if error.is_none() && setting(&e, id).is_some_and(|s| s["keep"] == true) {
        shared.change(|c| c["devices"][&d.key]["settings"][id] = value.clone());
    }
    // otherwise the app already shows what comes next
    if error.is_some() || !shared.settings.queued(rank, &d.key) {
        shared.settings.publish(rank, &d.key, e);
    }
    error.is_none()
}

/// Settings as they were before we ever changed them.  libratbag, the first source, keeps the
/// name that older versions gave the file; the others get their own.
fn backup(dir: &Path, key: &str, rank: usize, source: &str, now: &Value) -> std::io::Result<()> {
    let name: String = key.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let file = if rank == 0 { format!("{name}.json") } else { format!("{name}.{source}.json") };
    let file = dir.join("backup").join(file);
    if file.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dir.join("backup"))?;
    std::fs::write(file, serde_json::to_string_pretty(now)?)
}

#[cfg(test)]
mod tests;
