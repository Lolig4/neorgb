//! What devices can do beyond the settings of libratbag's own interface (scroll wheel, keyboard,
//! headset ...), from the part of our libratbag fork that was made from Solaar.
//!
//! Much of it is forgotten by a device that sleeps or loses its power.  It says when it is back,
//! and what the user chose is set again then.  A device that sleeps is not woken: it is looked
//! for now and then, and once open it is only listened to.

use super::{Found, Lost, Source, Usb, hid_ids, hidraw, text};
use crate::watch;
use ratbag_sys::extras::{self, Closed, Device, News};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// The kinds a device may be shown as: one that is excluded as any of them is not asked.
const KINDS: [&str; 5] = ["mouse", "keyboard", "headset", "remote", "receiver"];
/// A device that does not answer is tried again after this, each time later, up to the limit.
const RETRY: Duration = Duration::from_secs(25);
const RETRY_LIMIT: u32 = 5;

struct Known {
    node: String,
    ids: String,
    place: String,
    dev: Device,
    lost: Lost,
    /// Settings that were not taken: nobody knows what is set.
    failed: HashSet<String>,
}

#[derive(Default)]
struct Extras {
    devices: Vec<Known>,
    /// Nodes that have nothing for us, by the place they were seen in.
    not: HashMap<String, String>,
    /// Nodes that did not answer: how often, and when to try again.
    later: HashMap<String, (u32, Instant)>,
}

pub fn start() -> Option<Box<dyn Source>> {
    Some(Box::new(Extras::default()))
}

fn numbers(ids: &str) -> Option<(u16, u16)> {
    let (v, p) = ids.split_once(':')?;
    Some((u16::from_str_radix(v, 16).ok()?, u16::from_str_radix(p, 16).ok()?))
}

impl Extras {
    fn dev(&self, node: &str) -> Option<&Known> {
        self.devices.iter().find(|d| d.node == node)
    }

    fn open(&mut self, node: &str, number: Option<u8>, ids: String, place: &str, usb: Usb) {
        if self.dev(node).is_some() || self.later.get(node).is_some_and(|(_, t)| *t > Instant::now()) {
            return;
        }
        let Some((vendor, product)) = numbers(&ids) else { return };
        let mut got = Err(Closed::Now);
        usb(place, &mut || got = Device::open(hidraw(node), number, vendor, product));
        match got {
            Ok(dev) => {
                self.later.remove(node);
                if dev.describe().is_empty() {
                    self.not.insert(node.into(), place.into());
                    return;
                }
                let (node, place) = (node.into(), place.into());
                self.devices.push(Known { node, ids, place, dev, lost: Lost::Nothing, failed: HashSet::new() });
            }
            Err(Closed::Not) => {
                self.not.insert(node.into(), place.into());
            }
            Err(Closed::Now) => {
                let tries = self.later.get(node).map_or(1, |(n, _)| (n + 1).min(RETRY_LIMIT));
                self.later.insert(node.into(), (tries, Instant::now() + RETRY * tries));
            }
        }
    }
}

impl Source for Extras {
    fn name(&self) -> &'static str {
        "libratbag-extras"
    }

    fn scan(&mut self, _: &watch::Nodes, _: &dyn Fn(&str, &str) -> bool) {}

    fn scan_with(&mut self, nodes: &watch::Nodes, skip: &dyn Fn(&str, &str) -> bool, usb: Usb) {
        let same = |node: &str, place: &str| nodes.get(hidraw(node)).is_some_and(|(p, _)| p == place);
        let excluded = |node: &str| KINDS.iter().any(|k| skip(node, k));
        self.devices.retain(|d| same(&d.node, &d.place) && !excluded(&d.node));
        self.not.retain(|n, p| same(n, p));
        self.later.retain(|n, _| nodes.contains_key(hidraw(n)));
        for (node, (place, _)) in nodes {
            let ids = hid_ids(nodes, node);
            let Some((vendor, product)) = numbers(&ids).filter(|(v, _)| extras::vendor(*v)) else { continue };
            if excluded(node) {
                continue;
            }
            let mut behind = vec![];
            usb(place, &mut || behind = extras::behind(node, vendor, product));
            for (number, product) in behind {
                let node = format!("{node}:{number}:{product:04x}");
                if !excluded(&node) && !self.not.contains_key(&node) {
                    self.open(&node, Some(number), format!("{vendor:04x}:{product:04x}"), place, usb);
                }
            }
            if !self.not.contains_key(node) {
                self.open(node, None, ids, place, usb);
            }
        }
    }

    fn follow(&mut self, usb: Usb) -> bool {
        let mut any = false;
        // one that is gone goes with the next scan
        for d in &mut self.devices {
            match d.dev.news() {
                News::Back => d.lost = Lost::All,
                News::Check => {
                    let mut different = false;
                    usb(&d.place, &mut || different = d.dev.recheck());
                    if different && d.lost == Lost::Nothing {
                        d.lost = Lost::Different;
                    }
                }
                News::Nothing | News::Gone => {}
            }
            any |= d.lost != Lost::Nothing;
        }
        any
    }

    fn lost(&mut self, node: &str) -> Lost {
        let d = self.devices.iter_mut().find(|d| d.node == node);
        d.map_or(Lost::Nothing, |d| std::mem::take(&mut d.lost))
    }

    fn woke(&mut self) {
        self.later.clear();
        for d in &mut self.devices {
            d.lost = Lost::All;
        }
    }

    fn forget(&mut self, node: &str) {
        self.devices.retain(|d| d.node != node);
        self.later.remove(node);
    }

    fn devices(&self) -> Vec<Found> {
        let found =
            |d: &Known| Found { node: d.node.clone(), ids: d.ids.clone(), name: d.dev.name(), kind: d.dev.kind() };
        self.devices.iter().map(found).collect()
    }

    fn describe(&self, node: &str) -> Vec<Value> {
        let Some(d) = self.dev(node) else { return vec![] };
        let mut all = d.dev.describe();
        for s in &mut all {
            if s["id"].as_str().is_some_and(|id| d.failed.contains(id)) {
                s["value"] = Value::Null;
            }
        }
        all
    }

    fn note(&self) -> Option<&'static str> {
        Some(text("What the device forgets when it is switched off is set again by NeoRGB."))
    }

    fn change(&mut self, node: &str, id: &str, value: &Value) -> Result<(), String> {
        let d = self.devices.iter_mut().find(|d| d.node == node).ok_or(text("The device is gone"))?;
        let done = d.dev.set(id, value);
        // tried again by the next scan, if it is one the user chose
        if done.is_ok() {
            d.failed.remove(id)
        } else {
            d.failed.insert(id.into())
        };
        done
    }

    fn backup(&self, node: &str) -> Value {
        json!(self.describe(node))
    }
}
