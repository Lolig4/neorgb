//! NeoRGB lighting service.
//!
//! Threads: `rgb` owns the OpenRGB session, renders the effects and writes them to
//! the devices; `cooling` talks to coolercontrold; `sensors` reads temperatures; each app connection gets its own
//! thread in `ipc`.  They share [`Shared`]; no lock is held while talking to
//! hardware.

pub mod api;
pub mod config;
pub mod cooling;
pub mod effects;
pub mod ipc;
pub mod lighting;
pub mod mouse;
pub mod rgb;
pub mod screen;
pub mod sensors;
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

pub struct Shared {
    pub cfg: Mutex<config::Config>,
    pub view: Mutex<View>,
    pub cooling: Mutex<cooling::View>,
    /// Last frame of each zone, for the preview in the app.
    pub preview: Mutex<HashMap<String, Vec<u8>>>,
    /// Charge in percent and whether it is charging, by device key.
    pub batteries: Mutex<HashMap<String, (u8, bool)>>,
    /// What mice store, by device key, and changes on their way to them.
    pub mice: Mutex<serde_json::Map<String, serde_json::Value>>,
    pub mice_orders: Mutex<Vec<(String, serde_json::Value)>>,
    /// Look for mice now.
    pub mice_scan: AtomicBool,
    /// Zones that blink so the user can find them, and until when.
    pub identify: Mutex<HashMap<String, Instant>>,
    /// While the LED count of a zone is being set: device key, zone index, count, until when.
    /// Its first LEDs light green, everything else stays dark.
    pub count_test: Mutex<Option<(String, u32, u32, Instant)>>,
    pub sensors: sensors::Sensors,
    /// Why a WLED controller does not answer, by device key; empty if it does.
    pub wled_errors: Mutex<HashMap<String, String>>,
    pub screen: Arc<screen::Capture>,
    /// Device settings changed: exclusions, zone sizes.
    pub reload: AtomicBool,
    /// Fan settings or curves changed.
    pub cooling_changed: AtomicBool,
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
            mice: Default::default(),
            mice_orders: Default::default(),
            mice_scan: false.into(),
            identify: Default::default(),
            count_test: Default::default(),
            sensors,
            wled_errors: Default::default(),
            reload: false.into(),
            cooling_changed: false.into(),
            rescan: false.into(),
            stop: Default::default(),
            started: Instant::now(),
            last_change: Mutex::new(Instant::now()),
        })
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
