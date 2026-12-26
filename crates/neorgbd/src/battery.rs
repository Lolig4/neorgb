//! How full the batteries of the devices are: from the light driver, from what the sources
//! read, and from the kernel, which knows many more devices than we do.

use crate::Shared;
use crate::sources::usb_device;
use crate::watch;
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

/// The kernel may have to ask the device.
const EVERY: Duration = Duration::from_secs(10);

/// Some devices only tell roughly, in the words of the kernel.
const LEVELS: [&str; 5] = ["Critical", "Low", "Normal", "High", "Full"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Charge {
    Percent(u8),
    Level(&'static str),
}

impl Charge {
    /// As kept in the settings.
    fn store(self) -> Value {
        match self {
            Charge::Percent(p) => json!(p),
            Charge::Level(l) => json!(l),
        }
    }

    fn load(v: &Value) -> Option<Self> {
        match v.as_u64() {
            Some(p) => (p <= 100).then_some(Charge::Percent(p as u8)),
            None => level(v.as_str()?),
        }
    }
}

fn level(name: &str) -> Option<Charge> {
    LEVELS.iter().find(|l| **l == name).map(|l| Charge::Level(l))
}

/// What a device says now, and whether it is charging; `None` if it is silent.
pub type Reading = Option<(Charge, bool)>;

#[derive(Clone, Debug, PartialEq)]
pub struct Battery {
    pub charge: Charge,
    pub charging: bool,
    /// When the device last said so; `None`: in an earlier run, or it is known to be silent now.
    pub read: Option<Instant>,
    /// For a device that is not in the list of devices.
    pub name: Option<String>,
}

impl Battery {
    /// Whether the device is silent: asleep, switched off or out of reach.  A single answer may
    /// get lost, and the driver of the Kone XP Air asks again after a second.
    pub fn old(&self) -> bool {
        self.read.is_none_or(|t| t.elapsed().as_secs() >= 4)
    }

    /// For the app: `percent` or `level`.
    pub fn describe(&self) -> Value {
        let mut v = json!({"charging": self.charging && !self.old(), "old": self.old()});
        match self.charge {
            Charge::Percent(p) => v["percent"] = json!(p),
            Charge::Level(l) => v["level"] = json!(l),
        }
        if let Some(n) = &self.name {
            v["name"] = json!(n);
        }
        v
    }
}

/// A device with its battery, for [`Shared::charges`].
#[derive(Debug, PartialEq)]
pub struct Charged {
    pub key: String,
    /// As in [`Battery`].
    pub name: Option<String>,
    pub reading: Reading,
    /// It is known to be switched off or out of reach: not just one answer that got lost.
    pub silent: bool,
}

/// A battery of a device the kernel knows.
#[derive(Clone, Debug, PartialEq)]
struct Supply {
    /// The device in sysfs, as in [`watch::Nodes`].
    place: String,
    name: String,
    reading: Reading,
}

/// The batteries the kernel knows, asked again every few seconds.
#[derive(Default)]
pub struct Kernel {
    list: Vec<Supply>,
    read: Option<Instant>,
}

/// From the `uevent` of a power supply; `None` if it is not the battery of a device (a
/// laptop has its own).
fn supply(place: String, uevent: &str) -> Option<Supply> {
    let get = |k: &str| {
        uevent.lines().find_map(|l| l.strip_prefix("POWER_SUPPLY_")?.strip_prefix(k)?.strip_prefix('=')).map(str::trim)
    };
    if get("SCOPE") != Some("Device") || get("TYPE") != Some("Battery") {
        return None;
    }
    let status = get("STATUS").unwrap_or("Unknown");
    let percent = get("CAPACITY").and_then(|c| c.parse().ok()).filter(|p| *p <= 100);
    let charge = match percent {
        // what a driver says before it knows
        Some(0) if status == "Unknown" => None,
        Some(p) => Some(Charge::Percent(p)),
        None => get("CAPACITY_LEVEL").and_then(level),
    };
    let there = get("ONLINE") != Some("0") && get("PRESENT") != Some("0");
    Some(Supply {
        place,
        name: get("MODEL_NAME").filter(|n| !n.is_empty()).or(get("NAME"))?.into(),
        reading: charge.filter(|_| there).map(|c| (c, status == "Charging")),
    })
}

fn supplies(dir: &Path) -> Vec<Supply> {
    let list = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut list: Vec<_> = list
        .filter_map(|e| {
            let path = std::fs::canonicalize(e.path()).ok()?;
            // .../0003:046D:4085.0005/power_supply/hidpp_battery_0
            let place = path.parent()?.parent()?.to_string_lossy().into_owned();
            supply(place, &std::fs::read_to_string(path.join("uevent")).ok()?)
        })
        .collect();
    list.sort_by(|a, b| a.place.cmp(&b.place));
    list
}

/// A device of ours: its key, where it is, and what it said itself.
struct Ours {
    key: String,
    places: Vec<String>,
    reading: Reading,
    silent: bool,
}

/// Give every device its battery.  What the kernel knows and we do not comes last.
fn join(ours: Vec<Ours>, kernel: &[Supply]) -> Vec<Charged> {
    let on = |o: &Ours, usb: &str| o.places.iter().any(|p| usb_device(p) == usb);
    let belongs = |o: &Ours, s: &Supply| {
        let usb = usb_device(&s.place);
        // behind a receiver with several devices only the exact place tells which one it is
        o.places.contains(&s.place)
            || on(o, usb)
                && ours.iter().filter(|o| on(o, usb)).count() == 1
                && kernel.iter().filter(|s| usb_device(&s.place) == usb).count() == 1
    };
    let mut left: Vec<&Supply> = kernel.iter().collect();
    let mut out = vec![];
    for o in &ours {
        let mine = kernel.iter().find(|s| belongs(o, s));
        left.retain(|s| !belongs(o, s));
        let reading = o.reading.or_else(|| mine?.reading);
        out.push(Charged { key: o.key.clone(), name: None, reading, silent: o.silent });
    }
    out.extend(left.into_iter().map(|s| Charged {
        key: format!("battery:{}", s.place),
        name: Some(s.name.clone()),
        reading: s.reading,
        silent: false,
    }));
    out
}

/// What a source lists among the settings of a device: of a silent one only the last known.
fn from_settings(entry: &Value) -> Reading {
    if entry["silent"] == true {
        return None;
    }
    let value = |id: &str| entry["settings"].as_array()?.iter().find(|s| s["id"] == id).map(|s| &s["value"]);
    let percent = value("battery")?.as_u64().filter(|p| *p <= 100)?;
    Some((Charge::Percent(percent as u8), value("charging").is_some_and(|v| v == "Yes")))
}

impl Kernel {
    /// Once a second: all devices with their batteries.  `lights` are the devices with a light:
    /// key, node, what the driver says and whether it is silent.
    pub fn look(
        &mut self,
        shared: &Shared,
        nodes: &watch::Nodes,
        lights: Vec<(String, Option<String>, Reading, bool)>,
    ) -> Vec<Charged> {
        if self.read.is_none_or(|t| t.elapsed() >= EVERY) {
            self.list = supplies(Path::new("/sys/class/power_supply"));
            self.read = Some(Instant::now());
        }
        let place = |node: &str| nodes.get(node).map(|(p, _)| p.clone());
        let mut ours: Vec<Ours> = lights
            .into_iter()
            .map(|(key, node, reading, silent)| Ours {
                key,
                places: node.and_then(|n| place(&n)).into_iter().collect(),
                reading,
                silent,
            })
            .collect();
        for (key, e) in shared.settings.view() {
            let (reading, place) = (from_settings(&e), e["node"].as_str().and_then(place));
            let silent = e["silent"] == true;
            match ours.iter_mut().find(|o| o.key == key) {
                Some(o) => {
                    o.reading = o.reading.or(reading);
                    o.silent |= silent;
                    o.places.extend(place);
                }
                None => ours.push(Ours { key, places: place.into_iter().collect(), reading, silent }),
            }
        }
        join(ours, &self.list)
    }
}

impl Shared {
    /// What the devices say about their batteries now, all of them that are there.  The last
    /// charge is kept in the settings too: a mouse may be asleep when the service starts.
    pub fn charges(&self, now: Vec<Charged>) {
        // the settings before and after, not while the batteries are locked: see `Shared::cfg`
        let stored: Vec<Option<Charge>> = {
            let cfg = self.cfg.lock().unwrap();
            now.iter().map(|n| Charge::load(&cfg.device(&n.key)["battery"])).collect()
        };
        let mut news = vec![];
        let mut all = self.batteries.lock().unwrap();
        all.retain(|k, _| now.iter().any(|n| n.key == *k));
        for (Charged { key, name, reading, silent }, last) in now.into_iter().zip(stored) {
            let known = all.get(&key).map(|b| b.charge);
            let battery = match reading {
                Some((charge, charging)) => {
                    if known != Some(charge) && name.is_none() {
                        news.push((key.clone(), charge));
                    }
                    Battery { charge, charging, read: Some(Instant::now()), name }
                }
                None if known.is_some() => {
                    if let Some(b) = all.get_mut(&key).filter(|_| silent) {
                        b.read = None;
                    }
                    continue;
                }
                None => {
                    let Some(charge) = last else { continue };
                    Battery { charge, charging: false, read: None, name }
                }
            };
            all.insert(key, battery);
        }
        drop(all);
        if !news.is_empty() {
            self.change(|c| {
                for (key, charge) in news {
                    c["devices"][&key]["battery"] = charge.store();
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const G604: &str = "POWER_SUPPLY_NAME=hidpp_battery_0\nPOWER_SUPPLY_TYPE=Battery\nPOWER_SUPPLY_STATUS=Discharging\n\
        POWER_SUPPLY_ONLINE=1\nPOWER_SUPPLY_CAPACITY_LEVEL=Full\nPOWER_SUPPLY_SCOPE=Device\nPOWER_SUPPLY_MODEL_NAME=G604\n";
    const PORT: &str = "/sys/devices/usb3/3-2/3-2:1.2/0003:046D:C539.0004";

    fn read(uevent: &str) -> Reading {
        supply(String::new(), uevent).unwrap().reading
    }

    #[test]
    fn the_kernel_says_percent_or_a_level() {
        assert_eq!(read(G604), Some((Charge::Level("Full"), false)));
        let percent = format!("{G604}POWER_SUPPLY_CAPACITY=73\n").replace("Discharging", "Charging");
        assert_eq!(read(&percent), Some((Charge::Percent(73), true)));
        // out of reach, and a driver that does not know yet
        assert_eq!(read(&G604.replace("ONLINE=1", "ONLINE=0")), None);
        assert_eq!(read(&format!("{G604}POWER_SUPPLY_CAPACITY=0\n").replace("Discharging", "Unknown")), None);
        assert_eq!(read(&G604.replace("=Full", "=Unknown")), None);
        // the battery of a laptop
        assert_eq!(supply(String::new(), &G604.replace("SCOPE=Device", "SCOPE=System")), None);
    }

    fn ours(key: &str, place: &str, reading: Reading) -> Ours {
        Ours { key: key.into(), places: vec![place.into()], reading, silent: false }
    }

    fn kernel(place: &str, percent: u8) -> Supply {
        Supply { place: place.into(), name: "N".into(), reading: Some((Charge::Percent(percent), false)) }
    }

    fn joined(o: Vec<Ours>, k: &[Supply]) -> Vec<(String, Option<Charge>)> {
        join(o, k).into_iter().map(|c| (c.key, c.reading.map(|r| r.0))).collect()
    }

    #[test]
    fn a_battery_finds_its_device() {
        let (a, b) = (format!("{PORT}/0003:046D:4085.0005"), format!("{PORT}/0003:046D:4086.0006"));
        let p = |n| Some(Charge::Percent(n));
        // alone on its USB device, whichever interface we talk to; what the device says itself wins
        assert_eq!(joined(vec![ours("m", PORT, None)], &[kernel(&a, 50)]), [("m".into(), p(50))]);
        let own = Some((Charge::Percent(60), false));
        assert_eq!(joined(vec![ours("m", PORT, own)], &[kernel(&a, 50)]), [("m".into(), p(60))]);
        // two behind one receiver
        let two = || vec![ours("m", &a, None), ours("k", &b, None)];
        assert_eq!(joined(two(), &[kernel(&a, 50), kernel(&b, 70)]), [("m".into(), p(50)), ("k".into(), p(70))]);
        // not ours: shown under its own name
        let other = join(vec![ours("m", &a, None)], &[kernel(&a, 50), kernel(&b, 70)]);
        assert_eq!((other[1].name.as_deref(), other[1].reading), (Some("N"), Some((Charge::Percent(70), false))));
    }

    #[test]
    fn sources_list_it_among_the_settings() {
        let e = json!({"settings": [{"id": "battery", "value": 81}, {"id": "charging", "value": "Yes"}]});
        assert_eq!(from_settings(&e), Some((Charge::Percent(81), true)));
        let mut off = e.clone();
        off["silent"] = json!(true);
        assert_eq!(from_settings(&off), None);
        assert_eq!(from_settings(&json!({"settings": []})), None);
    }

    #[test]
    fn the_batteries_are_free_while_the_settings_are_busy() {
        let s = Shared::new(crate::config::Config::load(Path::new("/nonexistent")), Default::default());
        let say = |key: &str, reading| Charged { key: key.into(), name: None, reading, silent: false };
        std::thread::scope(|t| {
            let cfg = s.cfg.lock().unwrap();
            t.spawn(|| s.charges(vec![say("a", Some((Charge::Percent(80), false))), say("b", None)]));
            std::thread::sleep(Duration::from_millis(100));
            let free = s.batteries.try_lock().is_ok();
            drop(cfg);
            assert!(free);
        });
        assert_eq!(s.cfg.lock().unwrap().device("a")["battery"], 80);
    }
}
