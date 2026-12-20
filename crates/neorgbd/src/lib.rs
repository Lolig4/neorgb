//! NeoRGB lighting service.
//!
//! Threads: `rgb` owns the OpenRGB session, renders the effects and writes them to
//! the devices; `cooling` talks to coolercontrold; `sensors` reads temperatures;
//! `homeassistant` flashes room lights with the screen; each app connection gets its own
//! thread in `ipc`.  They share [`Shared`]; no lock is held while talking to
//! hardware.

pub mod api;
pub mod components;
pub mod config;
pub mod conflicts;
pub mod cooling;
pub mod effects;
pub mod homeassistant;
pub mod ipc;
pub mod keyboard;
pub mod lighting;
pub mod razer_module;
pub mod rgb;
pub mod screen;
pub mod sensors;
pub mod sleep;
pub mod sources;
pub mod watch;
pub mod wled;

use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// What the rgb thread publishes about the devices.
#[derive(Default)]
pub struct View {
    pub devices: Vec<Value>,
    pub zones: Vec<effects::Zone>,
}

/// Until when a zone lights up, and which LEDs: None makes all of them blink, a list
/// lets those shine white while the rest stays dark.
pub type Identify = (Instant, Option<Vec<usize>>);

/// Device key, zone index, LEDs per part, until when.  The parts light up one after the
/// other in their own colour, the first one green; everything else stays dark.
/// A zone lit for counting or for finding its LEDs, everything else dark.
#[derive(Clone, Debug, PartialEq)]
pub struct CountTest {
    pub key: String,
    pub zone: u32,
    /// LEDs per part, from the start of the zone.
    pub parts: Vec<u32>,
    /// Finding LEDs: all of the parts green, these (by position) white.  None: each part
    /// in its own colour.
    pub white: Option<Vec<u32>>,
    /// Only this part (by position) lights, the others stay dark.
    pub only: Option<usize>,
    pub until: Instant,
}

/// The charge of a device.
#[derive(Clone, Debug, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    /// When the device last said so; `None`: in an earlier run.
    pub read: Option<Instant>,
}

impl Battery {
    /// Whether the device is silent: asleep, switched off or out of reach.  A single answer may
    /// get lost, and the driver of the Kone XP Air asks again after five seconds.
    pub fn old(&self) -> bool {
        self.read.is_none_or(|t| t.elapsed().as_secs() >= 12)
    }
}

pub struct Shared {
    pub cfg: Mutex<config::Config>,
    pub view: Mutex<View>,
    pub cooling: Mutex<cooling::View>,
    /// Last frame of each zone, for the preview in the app.
    pub preview: Mutex<HashMap<String, Vec<u8>>>,
    /// By device key; a device that does not answer keeps its last one.
    pub batteries: Mutex<HashMap<String, Battery>>,
    /// What devices store themselves, from all sources, and changes on their way to them.
    pub settings: sources::Hub,
    /// Other programs that control the same devices.
    pub conflicts: conflicts::Conflicts,
    /// One mutex per USB device, see `usb_lock`.
    usb: Mutex<HashMap<String, Arc<sources::usb::UsbLock>>>,
    /// Zones that light up so the user can find them, by zone id.
    pub identify: Mutex<HashMap<String, Identify>>,
    /// While the LEDs of a zone are being counted or its parts checked.
    pub count_test: Mutex<Option<CountTest>>,
    pub sensors: sensors::Sensors,
    /// Why a WLED controller does not answer, by device key; empty if it does.
    pub wled_errors: Mutex<HashMap<String, String>>,
    pub screen: Arc<screen::Capture>,
    /// The Home Assistant link, and its settings changed.
    pub ha: Mutex<homeassistant::Status>,
    pub ha_reload: AtomicBool,
    /// Device settings changed: exclusions, zone sizes.
    pub reload: AtomicBool,
    /// Where the keys of a keyboard sit changed.
    pub keymaps: AtomicBool,
    /// Fan settings or curves changed.
    pub cooling_changed: AtomicBool,
    /// The PC is about to sleep: lights off.  `dark` answers that they are.
    pub sleeping: AtomicBool,
    /// It is about to shut down or restart: lights off until the service stops.
    pub halting: AtomicBool,
    pub dark: AtomicBool,
    /// Look for devices again.
    pub rescan: AtomicBool,
    pub stop: Arc<AtomicBool>,
    pub started: Instant,
    last_change: Mutex<Instant>,
}

impl Shared {
    pub fn new(cfg: config::Config, sensors: sensors::Sensors) -> Arc<Self> {
        Arc::new(Shared {
            screen: screen::Capture::new(cfg.dir()),
            cfg: Mutex::new(cfg),
            view: Default::default(),
            cooling: Default::default(),
            preview: Default::default(),
            batteries: Default::default(),
            settings: Default::default(),
            conflicts: Default::default(),
            usb: Default::default(),
            identify: Default::default(),
            count_test: Default::default(),
            sensors,
            wled_errors: Default::default(),
            ha: Default::default(),
            ha_reload: false.into(),
            reload: false.into(),
            keymaps: false.into(),
            cooling_changed: false.into(),
            sleeping: false.into(),
            halting: false.into(),
            dark: false.into(),
            rescan: false.into(),
            stop: Default::default(),
            started: Instant::now(),
            last_change: Mutex::new(Instant::now()),
        })
    }

    /// What the devices say about their batteries now, all of them that are there.  The last
    /// charge is kept in the settings too: a mouse may be asleep when the service starts.
    pub fn charges(&self, now: Vec<(String, Option<(u8, bool)>)>) {
        let mut all = self.batteries.lock().unwrap();
        all.retain(|k, _| now.iter().any(|(n, _)| n == k));
        for (key, reading) in now {
            let known = all.get(&key).map(|b| b.percent);
            let battery = match reading {
                Some((percent, charging)) => {
                    if known != Some(percent) {
                        self.change(|c| c["devices"][&key]["battery"] = percent.into());
                    }
                    Battery { percent, charging, read: Some(Instant::now()) }
                }
                None if known.is_some() => continue,
                None => {
                    let last = self.cfg.lock().unwrap().device(&key)["battery"].as_u64();
                    let Some(percent) = last.filter(|p| *p <= 100) else { continue };
                    Battery { percent: percent as u8, charging: false, read: None }
                }
            };
            all.insert(key, battery);
        }
    }

    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Change the settings; they are saved a moment later.
    pub fn change<T>(&self, f: impl FnOnce(&mut Value) -> T) -> T {
        let mut c = self.cfg.lock().unwrap();
        c.dirty = true;
        *self.last_change.lock().unwrap() = Instant::now();
        f(&mut c.data)
    }

    /// Save pending changes once they have been quiet for a moment, or right away.
    pub fn save(&self, now: bool) {
        let mut c = self.cfg.lock().unwrap();
        let quiet = self.last_change.lock().unwrap().elapsed().as_millis() > 1500;
        if !c.dirty || !(now || quiet) {
            return;
        }
        if let Err(e) = c.save() {
            eprintln!("WARNING cannot save the settings: {e}");
            *self.last_change.lock().unwrap() = Instant::now(); // try again later
        }
    }
}
