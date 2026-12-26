//! NeoRGB lighting service.
//!
//! Threads: `rgb` owns the OpenRGB session, renders the effects and writes them to
//! the devices; `cooling` talks to coolercontrold; `sensors` reads temperatures;
//! `homeassistant` flashes room lights with the screen; each app connection gets its own
//! thread in `ipc`.  They share [`Shared`]; no lock is held while talking to
//! hardware.

pub mod api;
pub mod battery;
pub mod components;
pub mod config;
pub mod conflicts;
pub mod cooling;
pub mod dbus;
pub mod effects;
pub mod homeassistant;
pub mod ipc;
pub mod keyboard;
pub mod lighting;
pub mod loudness;
pub mod mic;
pub mod razer_module;
pub mod rgb;
pub mod screen;
pub mod sensors;
pub mod sleep;
pub mod sources;
pub mod stored;
pub mod texts;
pub mod tray;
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

pub struct Shared {
    /// Do not wait for `view`, `cooling` or `batteries` while holding this one, nor for this one while
    /// holding `cooling` or `batteries`: `api::state` holds several of them at once, and threads
    /// that wait for each other stop the whole service.
    pub cfg: Mutex<config::Config>,
    pub view: Mutex<View>,
    pub cooling: Mutex<cooling::View>,
    /// Last frame of each zone, for the preview in the app.
    pub preview: Mutex<HashMap<String, Vec<u8>>>,
    /// By device key; a device that does not answer keeps its last one.
    pub batteries: Mutex<HashMap<String, battery::Battery>>,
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
    pub loudness: loudness::Loudness,
    /// The Home Assistant link, and its settings changed.
    pub ha: Mutex<homeassistant::Status>,
    pub ha_reload: AtomicBool,
    /// Device settings changed: exclusions, zone sizes.
    pub reload: AtomicBool,
    /// What hangs on a header changed, or whether zones work together: nothing to set up anew.
    pub chains: AtomicBool,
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
            loudness: Default::default(),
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
            chains: false.into(),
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
