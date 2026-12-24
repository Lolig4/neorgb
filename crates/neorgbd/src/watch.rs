//! Notices when the devices have to be taken over again: after standby they forget that
//! we drive them, one that was plugged in anew has a new device node, and one we may not
//! open yet becomes ours once the user logs in at the screen.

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
    /// Nodes we may not open, as `locked()` gives them.
    locked: HashSet<String>,
    due: Option<Instant>,
    /// What tells a node from an earlier one with the same name, see [`births`].
    births: BTreeMap<String, u64>,
}

/// A number per node that is new when the node was made anew.  Another kernel driver that takes
/// over a device gives it a new node with the old name in the old place; handles to the old one
/// are dead.
pub fn births(nodes: &Nodes) -> BTreeMap<String, u64> {
    use std::os::unix::fs::MetadataExt;
    let born = |n: &String| Some((n.clone(), std::fs::symlink_metadata(format!("/sys/class/hidraw/{n}")).ok()?.ino()));
    nodes.keys().filter_map(born).collect()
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

/// Nodes we may not read and write.  Access to them comes with the login at the screen
/// (udev's uaccess), so a service started earlier, say by an SSH login, sees none.
pub fn locked(nodes: &Nodes) -> HashSet<String> {
    nodes.keys().filter(|n| denied(n)).cloned().collect()
}

/// The nodes there are, with the number of [`births`], and whether we may open them.  Different as
/// soon as something is plugged in or out; cheap enough to look several times a second.
pub fn present() -> BTreeMap<String, (u64, bool)> {
    use std::os::unix::fs::DirEntryExt;
    let dir = std::fs::read_dir("/sys/class/hidraw").into_iter().flatten().flatten();
    let nodes = dir.map(|e| (e.file_name().to_string_lossy().into_owned(), e.ino()));
    nodes.map(|(n, born)| (n.clone(), (born, !denied(&n)))).collect()
}

fn denied(node: &str) -> bool {
    let Ok(path) = std::ffi::CString::new(format!("/dev/{node}")) else { return false };
    // SAFETY: a valid C string; access() only looks at the permissions
    unsafe { libc::access(path.as_ptr(), libc::R_OK | libc::W_OK) != 0 }
}

pub fn uptime() -> Option<f64> {
    std::fs::read_to_string("/proc/uptime").ok()?.split(' ').next()?.parse().ok()
}

impl Watch {
    /// After a detection that found devices at `locations` ("HID: /dev/hidraw5").
    /// `nodes` and `locked` are from before it.
    pub fn detected<'a>(&mut self, nodes: Nodes, locked: HashSet<String>, locations: impl Iterator<Item = &'a str>) {
        for l in locations {
            if let Some((_, id)) = l.rsplit_once('/').and_then(|(_, name)| nodes.get(name)) {
                self.ours.insert(id.clone());
            }
        }
        // OpenRGB could not look at a locked one: it may still be ours
        let seen = nodes.iter().filter(|(n, _)| !locked.contains(*n));
        self.others.extend(seen.map(|(_, (_, id))| id.clone()));
        self.others.retain(|id| !self.ours.contains(id));
        self.nodes = nodes;
        self.locked = locked;
        self.due = None;
    }

    /// Once a second, before `look`: whether one of our devices got another kernel driver.
    pub fn rebound(&mut self, births: BTreeMap<String, u64>, now: Instant) {
        let ours = |n: &String| self.nodes.get(n).is_some_and(|(_, id)| self.ours.contains(id));
        if births.iter().any(|(n, b)| self.births.get(n).is_some_and(|old| old != b) && ours(n)) {
            self.due = Some(now + SETTLE);
        }
        self.births = births;
    }

    /// Once a second; a reason to detect again, as soon as things have settled.
    pub fn look(&mut self, uptime: Option<f64>, now: Instant, nodes: Nodes, locked: HashSet<String>) -> bool {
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
        if self.locked.iter().any(|n| !locked.contains(n) && self.nodes.contains_key(n)) {
            self.due = Some(now + SETTLE);
        }
        self.locked = locked;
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
        wait_locked(w, up, now, nodes, &[])
    }

    fn wait_locked(w: &mut Watch, up: f64, now: Instant, nodes: &Nodes, locked: &[&str]) -> Option<u32> {
        let locked: HashSet<String> = locked.iter().map(|n| n.to_string()).collect();
        let at = |i: u32| now + Duration::from_secs(u64::from(i));
        (0..10).find(|i| w.look(Some(up + f64::from(*i)), at(*i), nodes.clone(), locked.clone()))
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
        w.detected(start.clone(), HashSet::new(), ["HID: /dev/hidraw7", "I2C: x"].into_iter());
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
        w.detected(set(&[("hidraw3", "wheel.8", "W")]), HashSet::new(), std::iter::empty());
        assert_eq!(wait(&mut w, 50.0, at(50), &again), Some(3));
        // something never seen: look once
        let mut pad = again.clone();
        w.detected(again, HashSet::new(), ["HID: /dev/hidraw7"].into_iter());
        pad.extend(set(&[("hidraw4", "pad.10", "P")]));
        assert_eq!(wait(&mut w, 60.0, at(60), &pad), Some(3));
    }

    #[test]
    fn another_kernel_driver_under_the_same_name() {
        let (mut w, t) = (Watch::default(), Instant::now());
        let at = |s| t + Duration::from_secs(s);
        let all = set(&[("hidraw1", "kb.1", "K"), ("hidraw2", "wheel.2", "W")]);
        let born = |a, b| BTreeMap::from([("hidraw1".to_string(), a), ("hidraw2".to_string(), b)]);
        w.detected(all.clone(), HashSet::new(), ["HID: /dev/hidraw1"].into_iter());
        w.rebound(born(10, 11), t);
        assert_eq!(wait(&mut w, 0.0, t, &all), None);
        w.rebound(born(10, 12), at(10)); // not ours
        assert_eq!(wait(&mut w, 10.0, at(10), &all), None);
        w.rebound(born(13, 12), at(20));
        assert_eq!(wait(&mut w, 20.0, at(20), &all), Some(3));
        w.rebound(born(13, 12), at(30));
        assert_eq!(wait(&mut w, 30.0, at(30), &all), None);
    }

    #[test]
    fn access_after_login_at_the_screen() {
        let (mut w, t) = (Watch::default(), Instant::now());
        let at = |s| t + Duration::from_secs(s);
        let all = set(&[("hidraw1", "kb.1", "K"), ("hidraw2", "mouse.2", "M")]);
        // started before the login: nothing found, nothing could be opened
        let both: HashSet<String> = ["hidraw1", "hidraw2"].map(String::from).into();
        w.detected(all.clone(), both, std::iter::empty());
        assert_eq!(wait_locked(&mut w, 0.0, t, &all, &["hidraw1", "hidraw2"]), None);
        // the login gives access
        assert_eq!(wait_locked(&mut w, 10.0, at(10), &all, &[]), Some(3));
        // a node that stays locked is no reason to look again
        w.detected(all.clone(), ["hidraw2".to_string()].into(), std::iter::empty());
        assert_eq!(wait_locked(&mut w, 20.0, at(20), &all, &["hidraw2"]), None);
    }
}
