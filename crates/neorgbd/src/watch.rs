//! Notices when the devices have to be taken over again: after standby they forget that
//! we drive them, and one that was plugged in anew has a new device node.

use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

/// USB devices come back one after the other, and the hubs need a moment as well.
const SETTLE: Duration = Duration::from_secs(3);

/// Device node -> (its place in sysfs, vendor and product).  The place ends in a number
/// the kernel never uses twice, so a replugged device differs even under the same name.
pub type Nodes = BTreeMap<String, (String, String)>;

#[derive(Default)]
pub struct Watch {
    /// Seconds since boot with standby, and the clock that stands still in it.
    clocks: Option<(f64, Instant)>,
    nodes: Nodes,
    /// Products we drive or drove, and those OpenRGB did not want.
    ours: HashSet<String>,
    others: HashSet<String>,
    due: Option<Instant>,
}

pub fn nodes() -> Nodes {
    let dir = std::fs::read_dir("/sys/class/hidraw").into_iter().flatten().flatten();
    dir.filter_map(|e| {
        let place = std::fs::canonicalize(e.path().join("device")).ok()?;
        let info = std::fs::read_to_string(place.join("uevent")).unwrap_or_default();
        let id = info.lines().find_map(|l| l.strip_prefix("HID_ID="))?.to_string();
        Some((e.file_name().to_string_lossy().into_owned(), (place.to_string_lossy().into_owned(), id)))
    })
    .collect()
}

pub fn uptime() -> Option<f64> {
    std::fs::read_to_string("/proc/uptime").ok()?.split(' ').next()?.parse().ok()
}

impl Watch {
    /// After a detection that found devices at `locations` ("HID: /dev/hidraw5").
    pub fn detected<'a>(&mut self, nodes: Nodes, locations: impl Iterator<Item = &'a str>) {
        for l in locations {
            if let Some((_, id)) = l.rsplit_once('/').and_then(|(_, name)| nodes.get(name)) {
                self.ours.insert(id.clone());
            }
        }
        self.others.extend(nodes.values().map(|(_, id)| id.clone()));
        self.others.retain(|id| !self.ours.contains(id));
        self.nodes = nodes;
        self.due = None;
    }

    /// Once a second; a reason to detect again, as soon as things have settled.
    pub fn look(&mut self, uptime: Option<f64>, now: Instant, nodes: Nodes) -> bool {
        if let Some(up) = uptime {
            if let Some((up0, now0)) = self.clocks
                && up - up0 - (now - now0).as_secs_f64() > 1.0
            {
                self.due = Some(now + SETTLE);
            }
            self.clocks = Some((up, now));
        }
        if nodes != self.nodes {
            let lost = self.nodes.iter().any(|(n, v)| self.ours.contains(&v.1) && nodes.get(n) != Some(v));
            let new = nodes.iter().any(|(n, v)| !self.others.contains(&v.1) && self.nodes.get(n) != Some(v));
            if lost || new || self.due.is_some() {
                self.due = Some(now + SETTLE);
            }
            self.nodes = nodes;
        }
        let ready = self.due.is_some_and(|d| now >= d);
        if ready {
            self.due = None;
        }
        ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(list: &[(&str, &str, &str)]) -> Nodes {
        list.iter().map(|(n, place, id)| (n.to_string(), (place.to_string(), id.to_string()))).collect()
    }

    /// Seconds until a rescan, looking once a second; `None` within ten.
    fn wait(w: &mut Watch, up: f64, now: Instant, nodes: &Nodes) -> Option<u32> {
        (0..10).find(|i| w.look(Some(up + f64::from(*i)), now + Duration::from_secs(u64::from(*i)), nodes.clone()))
    }

    #[test]
    fn standby() {
        let (mut w, t) = (Watch::default(), Instant::now());
        assert_eq!(wait(&mut w, 100.0, t, &set(&[])), None);
        // nine hours passed, the other clock went on by one second
        assert_eq!(wait(&mut w, 32500.0, t + Duration::from_secs(10), &set(&[])), Some(3));
        assert_eq!(wait(&mut w, 32510.0, t + Duration::from_secs(20), &set(&[])), None);
    }

    #[test]
    fn replugged_and_new_devices() {
        let (mut w, t) = (Watch::default(), Instant::now());
        let at = |s| t + Duration::from_secs(s);
        let start = set(&[("hidraw3", "wheel.1", "W"), ("hidraw7", "dock.2", "D")]);
        w.detected(start.clone(), ["HID: /dev/hidraw7", "I2C: x"].into_iter());
        assert_eq!(wait(&mut w, 0.0, t, &start), None);
        // a wheel OpenRGB does not know may come and go
        let no_wheel = set(&[("hidraw7", "dock.2", "D")]);
        assert_eq!(wait(&mut w, 10.0, at(10), &no_wheel), None);
        assert_eq!(wait(&mut w, 20.0, at(20), &set(&[("hidraw3", "wheel.8", "W"), ("hidraw7", "dock.2", "D")])), None);
        // the dock under its old name, but plugged in anew
        let again = set(&[("hidraw3", "wheel.8", "W"), ("hidraw7", "dock.9", "D")]);
        assert_eq!(wait(&mut w, 30.0, at(30), &again), Some(3));
        // gone, not found by the detection, and back later
        assert_eq!(wait(&mut w, 40.0, at(40), &set(&[("hidraw3", "wheel.8", "W")])), Some(3));
        w.detected(set(&[("hidraw3", "wheel.8", "W")]), std::iter::empty());
        assert_eq!(wait(&mut w, 50.0, at(50), &again), Some(3));
        // something never seen: look once
        let mut pad = again.clone();
        w.detected(again, ["HID: /dev/hidraw7"].into_iter());
        pad.extend(set(&[("hidraw4", "pad.10", "P")]));
        assert_eq!(wait(&mut w, 60.0, at(60), &pad), Some(3));
    }
}
