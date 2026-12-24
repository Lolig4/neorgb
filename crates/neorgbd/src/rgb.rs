//! The devices: detection, zones, rendering and writing the frames.

use crate::battery::{self, Charge};
use crate::components;
use crate::config::BUILTIN;
use crate::effects::{Engine, Zone, num, resolve_screen_layout};
use crate::keyboard::{self, Grid};
use crate::stored::{self, Run};
use crate::watch::{self, Watch};
use crate::wled::{self, Wled};
use crate::{CountTest, Shared, View, conflicts, lighting};
use openrgb_sys::{Color, Device, DeviceType, Error, Options, Session, ZoneType};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub struct Setup {
    /// Where the OpenRGB drivers keep their settings.
    pub dir: PathBuf,
    /// Only these detectors; empty means all enabled ones.
    pub only: Vec<String>,
    /// OpenRGB's virtual test devices (JSON), for trying things without hardware.
    pub debug_devices: Option<String>,
}

struct Dev<'s> {
    dev: Device<'s>,
    key: String,
    label: String,
    disabled: bool,
    /// Another program controls it, and we leave it alone.
    held: bool,
    direct: bool,
    /// It stores what it gets and runs its own effects; what each zone got last.
    stores: bool,
    runs: HashMap<u32, Run>,
    last_sound: Instant,
    /// Such a device as a whole, not zone by zone.
    whole: bool,
    /// Our zones with the index of the device's zone.
    zones: Vec<(u32, Zone)>,
    sent: HashMap<u32, Vec<u8>>,
    last_write: Instant,
    wled: Option<Wled>,
    /// WLED: the first LED of each own segment, from the settings; empty for WLED's own.
    split: Vec<usize>,
    /// Zone index and LED count from before a count test changed it.
    trial: Option<(u32, u32)>,
}

impl Dev<'_> {
    /// Memory sits on the slow SMBus next to its SPD chips, and its controllers have
    /// locked up before: write there at most 60 times a second and only what changed.
    fn is_ram(&self) -> bool {
        self.dev.info().device_type == DeviceType::Dram
    }

    /// The device's zones with LEDs, if one zone of ours covers them all: a mouse is one light
    /// here, though OpenRGB lists its wheel and its sides apart.
    fn joined(&self) -> Option<Vec<&openrgb_sys::Zone>> {
        let i = self.dev.info();
        let used: Vec<_> = i.zones.iter().filter(|z| z.leds_count > 0).collect();
        (joins(i.device_type, &used) || self.whole && used.len() > 1).then_some(used)
    }

    /// Whether its zones could each run an effect of their own.
    fn separable(&self) -> bool {
        let mut used = self.dev.info().zones.iter().filter(|z| z.leds_count > 0).peekable();
        self.stores && used.clone().count() > 1 && used.all(|z| !z.modes.is_empty())
    }

    /// Whether they run one together, as set up.
    fn together(&self, cfg: &Value) -> bool {
        self.stores && !(self.separable() && cfg["apart"] == json!(true))
    }

    fn min_interval(&self) -> Duration {
        Duration::from_millis(if self.is_ram() { 15 } else { 0 })
    }

    /// The LED count set up for a zone.  During a test it is as long as it can be: then the
    /// count from before.
    fn count(&self, z: &openrgb_sys::Zone) -> u32 {
        self.trial.filter(|(i, _)| *i == z.index).map_or(z.leds_count, |(_, n)| n)
    }

    fn describe(&self) -> Value {
        let i = self.dev.info();
        let zones: Vec<_> = i
            .zones
            .iter()
            .map(|z| {
                json!({"name": z.name, "count": self.count(z), "min": z.leds_min, "max": z.leds_max, "index": z.index})
            })
            .collect();
        let mut d = json!({"key": self.key, "kind": "openrgb", "name": self.label, "label": "", "firmware": i.version,
               "status": if self.disabled { "disabled" } else if self.held { "offline" } else { "ok" },
               "error": if self.held { conflicts::HELD } else { "" }, "path": i.location,
               "zones": self.zones.iter().map(|(_, z)| &z.id).collect::<Vec<_>>(), "fans": [], "orgb_zones": zones});
        if self.direct && self.separable() {
            d["apart"] = json!(!self.whole);
        }
        if let Some(w) = &self.wled {
            d["kind"] = json!("wled");
            d["host"] = json!(w.host);
            d["leds"] = json!(w.leds);
            d["path"] = json!(format!("http://{}", w.host));
            d["segs"] = json!(w.split_or_own(&self.split));
            d["wled_segs"] = json!(w.segments);
            d["split"] = json!(self.split);
        }
        d
    }
}

/// Whether the zones of a device become one: those of a mouse, one after the other in length
/// that never changes.
fn joins(kind: DeviceType, used: &[&openrgb_sys::Zone]) -> bool {
    kind == DeviceType::Mouse
        && used.len() > 1
        && used.iter().all(|z| !z.resizable() && z.zone_type != ZoneType::Matrix)
        && used.windows(2).all(|p| p[0].start_index + p[0].leds_count == p[1].start_index)
}

/// `(usb path, interface)` of a sysfs device path: `.../1-10.3:1.1/0003:...` -> `1-10.3`, 1.
fn usb_port(path: &str) -> Option<(&str, u32)> {
    path.rsplit('/').find_map(|part| {
        let (port, rest) = part.split_once(':')?;
        let (bus, _) = port.split_once('-')?;
        let iface = rest.split_once('.')?.1;
        bus.parse::<u32>().ok()?;
        Some((port, iface.parse().ok()?))
    })
}

/// What identifies a device across reboots: its serial number, else the USB port
/// (hidraw numbers change between boots), else where OpenRGB found it.
fn identity(serial: &str, location: &str) -> String {
    if !serial.is_empty() {
        return serial.to_string();
    }
    if let Some(node) = location.split("/dev/").nth(1).and_then(|l| l.split_whitespace().next())
        && node.starts_with("hidraw")
        && let Ok(real) = std::fs::canonicalize(format!("/sys/class/hidraw/{node}/device"))
        && let Some((port, iface)) = usb_port(&real.to_string_lossy())
    {
        return format!("usb-{port}:{iface}");
    }
    location.to_string()
}

/// Run until the service stops.
pub fn run(shared: &Shared, setup: &Setup) -> Result<(), Error> {
    let mut session = Session::init(&Options { config_dir: &setup.dir, log_level: Some(2), log_to_console: false })?;
    // Its light needs software mode, in which the driver has to set the pump and fan speeds
    // stored in the hub itself; `false` leaves the hub alone.
    let hub = shared.cfg.lock().unwrap().data["openrgb"]["commander_core"] != json!(false);
    for name in ["Corsair Commander Core", "Corsair Commander Core XT"] {
        session.set_detector_enabled(name, hub)?;
    }
    if !setup.only.is_empty() {
        session.enable_only(&setup.only)?;
    }
    if let Some(devices) = &setup.debug_devices {
        session.set_settings("DebugDevices", devices)?;
    }
    let mut engine = Engine::with_screen(shared.screen.clone());
    let mut watch = Watch::default();
    while !shared.stopping() {
        shared.rescan.store(false, Ordering::Relaxed);
        let wleds = wled::configured(&shared.cfg.lock().unwrap().data.clone());
        session.set_settings("DDPDevices", &wled::ddp_devices(&wleds).to_string())?;
        let t = Instant::now();
        let nodes = watch::nodes();
        // before the detection: access that comes while it runs, right after the login, came too late
        let locked = watch::locked(&nodes);
        session.detect()?;
        let mut devs: Vec<Dev> = session.devices()?.into_iter().map(|d| open(d, &wleds)).collect();
        name(&mut devs);
        let keys: Vec<String> = devs.iter().map(|d| d.key.clone()).collect();
        // collected first: the settings stay locked as long as the loop's expression lives
        let moved = renamed(&shared.cfg.lock().unwrap().data, &keys);
        for (old, new) in moved {
            eprintln!("INFO settings of {old} now belong to {new}");
            shared.change(|c| move_settings(c, &old, &new));
        }
        prepare(shared, &mut devs);
        eprintln!("INFO {} devices found in {:.1} s", devs.len(), t.elapsed().as_secs_f64());
        if !locked.is_empty() {
            eprintln!("INFO no access to {} devices yet, looking again when there is", locked.len());
        }
        watch.detected(nodes, locked, devs.iter().map(|d| d.dev.info().location.as_str()));
        let mut looked = Instant::now();
        let mut kernel = battery::Kernel::default();
        let mut away: Vec<bool> = vec![];
        while !shared.stopping() && !shared.rescan.load(Ordering::Relaxed) {
            // one that is switched off or on is shown at once
            let now: Vec<bool> = devs.iter().map(|d| d.direct && d.dev.away().unwrap_or(false)).collect();
            if looked.elapsed() >= Duration::from_secs(1) || now != away {
                away = now;
                looked = Instant::now();
                let nodes = watch::nodes();
                let charge = |(d, &away): (&Dev, &bool)| {
                    let node = d.dev.info().location.strip_prefix("HID: /dev/").map(String::from);
                    let own = if d.direct { d.dev.battery().ok().flatten() } else { None };
                    (d.key.clone(), node, own.map(|(p, charging)| (Charge::Percent(p), charging)), away)
                };
                let charges = kernel.look(shared, &nodes, devs.iter().zip(&away).map(charge).collect());
                shared.charges(charges);
                let locked = watch::locked(&nodes);
                watch.rebound(watch::births(&nodes), looked);
                if watch.look(watch::uptime(), looked, nodes, locked) {
                    eprintln!("INFO standby or a change of devices: looking for devices again");
                    break;
                }
            }
            if shared.reload.swap(false, Ordering::Relaxed) {
                shared.chains.store(false, Ordering::Relaxed);
                prepare(shared, &mut devs);
            } else if shared.chains.swap(false, Ordering::Relaxed) {
                place_parts(shared, &mut devs);
            } else if shared.keymaps.swap(false, Ordering::Relaxed) {
                place_keys(shared, &mut devs);
            }
            if shared.sleeping.load(Ordering::Relaxed) {
                standby(shared, &mut devs);
                continue; // no frame if the service stops now: it would light them up again
            }
            frame(shared, &mut engine, &mut devs);
        }
    }
    *shared.view.lock().unwrap() = View::default();
    shared.batteries.lock().unwrap().clear();
    session.shutdown()
}

/// Settings whose device got a new name in OpenRGB, as `(old key, new key)`.  Without this
/// an excluded device would be driven again after an update.
fn renamed(cfg: &Value, present: &[String]) -> Vec<(String, String)> {
    // "orgb:NAME:IDENTITY"; names have no colon, identities may
    let split = |k: &str| {
        let (name, id) = k.strip_prefix("orgb:")?.split_once(':')?;
        Some((name.to_string(), id.to_string()))
    };
    let mut out = vec![];
    for new in present.iter().filter(|k| cfg["devices"][k.as_str()].is_null()) {
        // a serial number of zeros identifies nothing
        let Some((_, id)) = split(new).filter(|(_, id)| id.chars().any(|c| c != '0')) else { continue };
        let same = |k: &&String| !present.contains(k) && split(k).is_some_and(|(_, i)| i == id);
        let old: Vec<_> = cfg["devices"].as_object().into_iter().flatten().map(|(k, _)| k).filter(same).collect();
        if let [old] = old[..] {
            out.push((old.clone(), new.clone()));
        }
    }
    out
}

/// Device settings and the effects of its zones; saved effects and profiles stay as they are.
fn move_settings(cfg: &mut Value, old: &str, new: &str) {
    if let Some(d) = cfg["devices"].as_object_mut().and_then(|m| m.shift_remove(old)) {
        cfg["devices"][new] = d;
    }
    // everything kept per zone: effects, keys, places on the screen
    for part in ["zones", "keymaps", "screen_layout"] {
        let Some(zones) = cfg["lighting"][part].as_object_mut() else { continue };
        let moved: Vec<String> = zones.keys().filter(|z| z.starts_with(&format!("{old}/"))).cloned().collect();
        for z in moved {
            let v = zones.shift_remove(&z).unwrap_or_default();
            zones.insert(format!("{new}{}", &z[old.len()..]), v);
        }
    }
}

fn open<'a>(dev: Device<'a>, wleds: &[Wled]) -> Dev<'a> {
    let i = dev.info();
    let wled = wled::find(wleds, &i.location).cloned();
    let key = match &wled {
        Some(w) => w.key.clone(),
        None => format!("orgb:{}:{}", i.name, identity(&i.serial, &i.location)),
    };
    let label = i.name.clone();
    let last_write = Instant::now() - Duration::from_secs(60);
    Dev {
        dev,
        key,
        label,
        disabled: false,
        held: false,
        direct: false,
        stores: false,
        runs: HashMap::new(),
        last_sound: last_write,
        whole: false,
        zones: vec![],
        sent: HashMap::new(),
        last_write,
        wled,
        split: vec![],
        trial: None,
    }
}

/// Number devices that share a name: "X", "X #2", ...
fn name(devs: &mut [Dev]) {
    let mut seen: HashMap<String, u32> = HashMap::new();
    for d in devs {
        let n = seen.entry(d.label.clone()).or_default();
        *n += 1;
        if *n > 1 {
            d.label = format!("{} #{n}", d.label);
        }
    }
}

/// Apply the device settings: exclusions, LED counts, direct mode.  Then publish.
fn prepare(shared: &Shared, devs: &mut [Dev]) {
    let light = shared.cfg.lock().unwrap().data["lighting"].clone();
    let nodes = watch::nodes();
    let hid_ids = |nodes: &watch::Nodes, location: &str| {
        location.strip_prefix("HID: /dev/").map(|n| crate::sources::hid_ids(nodes, n)).unwrap_or_default()
    };
    for d in devs.iter_mut() {
        let cfg = shared.cfg.lock().unwrap().device(&d.key).clone();
        d.disabled = cfg["disabled"] == json!(true);
        d.held = shared.conflicts.holds(&hid_ids(&nodes, &d.dev.info().location));
        d.split = cfg["split"].as_array().into_iter().flatten().filter_map(|v| Some(v.as_u64()? as usize)).collect();
        d.direct = false;
        d.zones.clear();
        d.sent.clear();
        d.runs.clear();
        if d.disabled || d.held {
            continue; // never touch an excluded device
        }
        if let Err(e) = end_trial(d) {
            eprintln!("WARNING {}: {e}", d.label);
        }
        if let Err(e) = take_over(d, &cfg, &light) {
            eprintln!("WARNING {}: {e}", d.label);
        }
    }
    publish(shared, devs);
    // only now it is known which devices have a light here, and which are excluded
    shared.settings.rescan();
}

/// Let the app see the devices and zones.
fn publish(shared: &Shared, devs: &[Dev]) {
    let mut view = shared.view.lock().unwrap();
    view.devices = devs.iter().map(Dev::describe).collect();
    view.zones = devs.iter().flat_map(|d| d.zones.iter().map(|(_, z)| z.clone())).collect();
}

/// A zone made of parts: one segment each; a ring zone only if all of them are fans.
fn apply_parts(zone: &mut Zone, parts: Vec<components::Part>) {
    zone.segments = parts.iter().map(components::Part::leds).collect();
    zone.kind = if parts.iter().all(|p| p.kind == "ring") {
        "ring"
    } else if zone.leds == 1 {
        "single"
    } else {
        "linear"
    };
    zone.parts = parts;
}

/// Where the LEDs of each header sit, after the user changed its parts.  Nothing is sent to
/// the devices: taking them over anew switches their LEDs off for a moment.
fn place_parts(shared: &Shared, devs: &mut [Dev]) {
    let cfg = shared.cfg.lock().unwrap().data.clone();
    for d in devs.iter_mut().filter(|d| d.direct) {
        let own = &cfg["devices"][&d.key];
        let whole = d.together(own);
        if whole != d.whole {
            d.whole = whole;
            d.runs.clear();
        }
        d.zones = zones(d, own, &cfg["lighting"]);
    }
    publish(shared, devs);
}

/// Where the keys of each keyboard sit, after the user changed it.
fn place_keys(shared: &Shared, devs: &mut [Dev]) {
    let light = shared.cfg.lock().unwrap().data["lighting"].clone();
    for (_, z) in devs.iter_mut().flat_map(|d| d.zones.iter_mut()).filter(|(_, z)| z.kind == "matrix") {
        keys(z, &light);
    }
    publish(shared, devs);
}

fn keys(z: &mut Zone, light: &Value) {
    let map = keyboard::resolve(&z.names, z.grid.as_ref(), &light["keymaps"][&z.id]);
    (z.keys, z.kbsize, z.kblayout) = (map.keys, map.size, map.layout);
}

fn take_over(d: &mut Dev, cfg: &Value, light: &Value) -> Result<(), Error> {
    let sizes = &cfg["zone_sizes"];
    let mut resized = false;
    for z in d.dev.info().zones.clone() {
        let want = sizes[z.index.to_string()].as_u64().map(|n| n as u32);
        if let Some(n) = want.filter(|n| *n != z.leds_count && z.resizable() && (z.leds_min..=z.leds_max).contains(n)) {
            d.dev.resize_zone(z.index, n)?;
            resized = true;
        }
    }
    if resized {
        d.dev.wait_for_update()?;
        d.dev.refresh()?;
    }
    d.stores = stored::stores(d.dev.info());
    d.whole = d.together(cfg);
    if d.stores {
        d.direct = true; // the first frame says what it runs
        d.zones = zones(d, cfg, light);
        return Ok(());
    }
    match d.dev.set_direct_mode() {
        Ok(()) => d.direct = true,
        Err(Error::Unsupported(_)) => return Ok(()), // shown in the app, but not driven
        Err(e) => return Err(e),
    }
    blank(d, sizes)?;
    d.zones = zones(d, cfg, light);
    Ok(())
}

/// The zones of a device with the parts that hang on them.
fn zones(d: &Dev, cfg: &Value, light: &Value) -> Vec<(u32, Zone)> {
    let mut out = vec![];
    let info = d.dev.info();
    if let Some(all) = d.joined() {
        let leds = all.iter().map(|z| z.leds_count as usize).sum();
        let mut zone = Zone {
            id: format!("{}/z{}", d.key, all[0].index),
            device: d.key.clone(),
            name: d.label.clone(),
            leds,
            segments: vec![leds],
            kind: "linear",
            ..Default::default()
        };
        if d.stores {
            zone.effects = stored::effects(&info.modes, &BUILTIN["effects"]);
            return vec![(all[0].index, zone)];
        }
        hang(&mut zone, &cfg["chains"][all[0].index.to_string()], light);
        return vec![(all[0].index, zone)];
    }
    let used: Vec<_> = info.zones.iter().filter(|z| d.count(z) > 0).collect();
    for z in &used {
        let name = if used.len() == 1 { d.label.clone() } else { format!("{} · {}", d.label, z.name) };
        let leds = d.count(z) as usize;
        let first = z.start_index as usize;
        let names: Vec<String> = info.leds.iter().skip(first).take(leds).map(|l| l.name.clone()).collect();
        let grid = (!z.matrix.is_empty()).then(|| Grid { width: z.matrix_width as usize, cells: z.matrix.clone() });
        // a keyboard or another grid: the places come from the LED names or the matrix map
        let grid_like =
            z.zone_type == ZoneType::Matrix && leds > 1 && (grid.is_some() || names.iter().any(|n| !n.is_empty()));
        let mut zone = Zone {
            id: format!("{}/z{}", d.key, z.index),
            device: d.key.clone(),
            name,
            leds,
            segments: d.wled.as_ref().map_or_else(|| vec![leds], |w| w.split_or_own(&d.split)),
            kind: if grid_like {
                "matrix"
            } else if leds == 1 {
                "single"
            } else {
                "linear"
            },
            ..Default::default()
        };
        if d.stores {
            zone.effects = stored::effects(if d.whole { &info.modes } else { &z.modes }, &BUILTIN["effects"]);
            out.push((z.index, zone));
            continue;
        }
        if grid_like {
            zone.keyboard = keyboard::is_keyboard(info.device_type, &names);
            (zone.names, zone.grid) = (names, grid);
            keys(&mut zone, light);
            if let Some(grid) = zone.grid.as_ref().filter(|_| !zone.keyboard) {
                zone.preset = components::of_grid(&z.name, grid, leds);
            }
        }
        if d.wled.is_some() && zone.preset.is_null() {
            zone.preset = components::of_segments(&zone.segments); // a strip per segment to start from
        }
        if info.device_type == DeviceType::Dram && zone.preset.is_null() {
            zone.preset = components::of_strip(&z.name, leds); // memory is a bar of LEDs, whichever it is
        }
        hang(&mut zone, &cfg["chains"][z.index.to_string()], light);
        out.push((z.index, zone));
    }
    out
}

/// Put the parts set up for a zone (or those its device gives) on it, if they fit in the LED
/// count; LEDs left over run as a strip.
fn hang(zone: &mut Zone, own: &Value, light: &Value) {
    let chain = if own.is_null() { &zone.preset } else { own };
    let Some(mut parts) = components::chain(chain, light).filter(|_| !zone.keyboard) else { return };
    let (used, leds) = (parts.iter().map(components::Part::leds).sum::<usize>(), zone.leds);
    if used > leds {
        eprintln!("WARNING {}: the parts need {used} of {leds} LEDs, left out", zone.name);
        return;
    }
    if used < leds {
        // marked, so the app can show it as what was not set up
        let rest = components::shape(&json!({"type": "line", "leds": leds - used}), None).ok();
        parts.extend(rest.map(|p| components::Part { component: "rest".into(), ..p }));
    }
    apply_parts(zone, parts);
}

/// Switch all lights off and wait for the PC to wake up again.  The clock stands still in
/// standby, so the limit only counts when standby does not come about and nobody says so.
/// Before shutting down there is no limit: a slow shutdown must not light them up again.
fn standby(shared: &Shared, devs: &mut [Dev]) {
    let begin = Instant::now();
    for d in devs.iter_mut().filter(|d| d.direct) {
        if d.stores {
            for (zone, _) in d.zones.clone() {
                run_on(d, zone, &json!({"effect": "off"}));
            }
            continue;
        }
        for z in d.dev.info().zones.clone() {
            let black = vec![Color::new(0, 0, 0); z.leds_count as usize];
            if let Err(e) = d.dev.set_zone_colors(z.index, &black) {
                eprintln!("WARNING {}: {e}", d.label);
            }
        }
        if let Err(e) = d.dev.update_leds() {
            eprintln!("WARNING {}: {e}", d.label);
        }
        d.sent.clear(); // all colours anew afterwards
    }
    for d in devs.iter().filter(|d| d.direct) {
        let _ = d.dev.wait_for_update();
    }
    // the mouse and its dock write from a queue of their own
    std::thread::sleep(Duration::from_millis(400));
    shared.dark.store(true, Ordering::Relaxed);
    let waiting = || shared.halting.load(Ordering::Relaxed) || begin.elapsed() < Duration::from_secs(30);
    while shared.sleeping.load(Ordering::Relaxed) && !shared.stopping() && waiting() {
        std::thread::sleep(Duration::from_millis(20));
    }
    shared.sleeping.store(false, Ordering::Relaxed);
}

/// The brightness of everything, 0 to 1.
fn master(light: &Value) -> f64 {
    if light["dark"] == true { 0.0 } else { num(light, "brightness", 100.0) / 100.0 }
}

/// Render one frame, hand it to the devices and wait for the next one.
fn frame(shared: &Shared, engine: &mut Engine, devs: &mut [Dev]) {
    let begin = Instant::now();
    let t = shared.started.elapsed().as_secs_f64();
    let light = shared.cfg.lock().unwrap().data["lighting"].clone();
    let fps = num(&light, "fps", 30.0).clamp(5.0, 60.0);
    let master = master(&light);
    let mut preview = HashMap::new();
    let test = counting(shared);
    let view = shared.view.lock().unwrap();
    if on_screen(&light, &view.zones) {
        engine.layout = resolve_screen_layout(&view.zones, &light["screen_layout"]);
    }
    drop(view);
    for d in devs.iter_mut().filter(|d| d.direct) {
        if d.stores {
            stored_frame(shared, engine, d, &light, t, test.is_some(), &mut preview);
            continue;
        }
        if let Some(t) = &test {
            test_frame(d, t, &mut preview);
            continue;
        }
        if d.trial.is_some() {
            if let Err(e) = end_trial(d) {
                eprintln!("WARNING {}: {e}", d.label);
            }
            d.sent.clear();
        }
        let dev_min = num(shared.cfg.lock().unwrap().device(&d.key), "min_brightness", 0.0);
        let mut changed = false;
        // a device still busy with its last frame skips this one, so that a slow hub or
        // keyboard does not hold up all the others
        let due = d.last_write.elapsed() >= d.min_interval() && !d.dev.is_updating().unwrap_or(false);
        for (index, zone) in &d.zones {
            let mut spec = lighting::zone_spec(&light, &zone.id).clone();
            spec["brightness"] = json!(num(&spec, "brightness", 100.0) * master);
            let floor = if light["dark"] == true { 0.0 } else { num(&spec, "min_brightness", 0.0).max(dev_min) };
            spec["min_brightness"] = json!(floor);
            let rgb = match identify(shared, &zone.id) {
                Some(Look::Leds(list)) => lit(zone.leds, &list),
                Some(Look::Blink(on)) => {
                    spec = json!({"effect": "static", "colors": [if on { "#ffffff" } else { "#000000" }]});
                    engine.render(zone, &spec, t, &|_| None)
                }
                None => engine.render(zone, &spec, t, &|id| shared.sensors.get(id)),
            };
            if due && d.sent.get(index) != Some(&rgb) {
                let colors: Vec<Color> = rgb.as_chunks().0.iter().map(|[r, g, b]| Color::new(*r, *g, *b)).collect();
                if d.joined().is_some() {
                    d.sent.clear(); // what a test sent to them one by one
                }
                let sent = match d.joined() {
                    None => d.dev.set_zone_colors(*index, &colors),
                    Some(all) => {
                        let mut left = colors.as_slice();
                        all.iter().try_for_each(|z| {
                            let (own, rest) = left.split_at(left.len().min(z.leds_count as usize));
                            left = rest;
                            d.dev.set_zone_colors(z.index, own)
                        })
                    }
                };
                match sent {
                    Ok(()) => changed = true,
                    Err(Error::StaleDevice) => shared.rescan.store(true, Ordering::Relaxed),
                    Err(e) => eprintln!("WARNING {}: {e}", zone.name),
                }
                d.sent.insert(*index, rgb.clone());
            }
            preview.insert(zone.id.clone(), rgb);
        }
        // a still picture is repeated now and then: some devices fall back otherwise
        let repeat = !d.is_ram() && d.last_write.elapsed() > Duration::from_secs(1);
        if changed || (repeat && due) {
            if let Err(e) = d.dev.update_leds() {
                eprintln!("WARNING {}: {e}", d.label);
            }
            d.last_write = Instant::now();
        }
    }
    *shared.preview.lock().unwrap() = preview;
    std::thread::sleep(Duration::from_secs_f64(1.0 / fps).saturating_sub(begin.elapsed()));
}

/// Tell a device that stores its effects what a zone runs, if that is something new.
fn run_on(d: &mut Dev, zone: u32, spec: &Value) {
    let info = d.dev.info();
    let modes = if d.whole { &info.modes } else { &info.zones[zone as usize].modes };
    let Some(run) = stored::run(modes, spec).filter(|r| d.runs.get(&zone) != Some(r)) else { return };
    d.last_write = Instant::now();
    if let Err(e) = d.dev.run_mode((!d.whole).then_some(zone), run.mode, &run.params) {
        eprintln!("WARNING {}: {e}", d.label);
    }
    d.runs.insert(zone, run);
}

/// A frame of a device that stores its effects: nothing to send unless a setting changed.
fn stored_frame(
    shared: &Shared,
    engine: &mut Engine,
    d: &mut Dev,
    light: &Value,
    t: f64,
    test: bool,
    preview: &mut HashMap<String, Vec<u8>>,
) {
    let master = master(light);
    // a slider that is being moved must not write all the time
    let due = d.last_write.elapsed() >= Duration::from_millis(200) && !d.dev.is_updating().unwrap_or(false);
    for (index, zone) in d.zones.clone() {
        let mut spec = lighting::zone_spec(light, &zone.id).clone();
        spec["brightness"] = json!(num(&spec, "brightness", 100.0) * master);
        if test {
            spec = json!({"effect": "off"}); // another device is being set up
        }
        match identify(shared, &zone.id) {
            Some(Look::Blink(false)) => spec = json!({"effect": "off"}),
            Some(_) => spec = json!({"effect": "static", "colors": ["#ffffff"]}),
            None => {}
        }
        if due {
            run_on(d, index, &spec);
        }
        let shown = stored::stand_in(&zone.effects, &spec);
        preview.insert(zone.id.clone(), engine.render(&zone, &shown, t, &|_| None));
    }
    if d.last_sound.elapsed() >= Duration::from_millis(200) && d.dev.uses_sound().unwrap_or(false) {
        d.last_sound = Instant::now();
        if let Err(e) = d.dev.set_sound_level(shared.loudness.level()) {
            eprintln!("WARNING {}: {e}", d.label);
        }
    }
}

/// The running count test as (device key, zone index, LEDs per part), if there is one.
fn counting(shared: &Shared) -> Option<CountTest> {
    let mut g = shared.count_test.lock().unwrap();
    if g.as_ref().is_some_and(|t| t.until <= Instant::now()) {
        *g = None;
    }
    g.clone()
}

/// One colour per part: green first, then as the app lists them.
pub const PART_COLORS: [[u8; 3]; 8] = [
    [0, 255, 0],
    [255, 0, 0],
    [0, 60, 255],
    [255, 200, 0],
    [220, 0, 255],
    [0, 230, 230],
    [255, 255, 255],
    [255, 80, 0],
];

/// The colours of a zone during a test: each part in its colour, the LEDs behind them off.
/// With `white`, the parts are all green and those LEDs white, to find them one by one.
/// With `only`, just that part lights.
fn test_colors(leds: u32, parts: &[u32], white: Option<&[u32]>, only: Option<usize>) -> Vec<u8> {
    let mut out = vec![0; leds as usize * 3];
    let mut at = 0usize;
    for (i, n) in parts.iter().enumerate() {
        let lit = at..(at + *n as usize).min(leds as usize);
        at += *n as usize;
        if only.is_some_and(|o| o != i) {
            continue;
        }
        let color = if white.is_some() { PART_COLORS[0] } else { PART_COLORS[i % PART_COLORS.len()] };
        for led in lit.clone() {
            out[led * 3..led * 3 + 3].copy_from_slice(&color);
        }
        for led in white.unwrap_or(&[]).iter().map(|l| *l as usize).filter(|l| lit.contains(l)) {
            out[led * 3..led * 3 + 3].copy_from_slice(&[255, 255, 255]);
        }
    }
    out
}

/// One frame of a count test: the zone under test gets as many LEDs as it can have, of which
/// the counted ones light up; all other LEDs of all devices stay dark.
fn test_frame(d: &mut Dev, t: &CountTest, preview: &mut HashMap<String, Vec<u8>>) {
    let (key, zone) = (&t.key, &t.zone);
    // the test moved on to another zone: the one before gets its count back
    if d.trial.is_some_and(|(i, _)| d.key != *key || i != *zone) {
        if let Err(e) = end_trial(d) {
            eprintln!("WARNING {}: {e}", d.label);
        }
        d.sent.clear();
    }
    if d.key == *key
        && let Some(z) = d.dev.info().zones.iter().find(|z| z.index == *zone).cloned()
    {
        // only a count above the one set up needs a longer zone (the LEDs behind it are dark since
        // the device was taken over), then as long as the app allows
        let n = longest(&z);
        let more = d.trial.is_some_and(|(i, _)| i == *zone) || t.parts.iter().sum::<u32>() > z.leds_count;
        if z.resizable() && z.leds_count != n && more {
            d.trial.get_or_insert((z.index, z.leds_count));
            let resized = d
                .dev
                .resize_zone(z.index, n)
                .and_then(|()| d.dev.wait_for_update())
                .and_then(|()| d.dev.refresh().map(|_| ()));
            if let Err(e) = resized {
                eprintln!("WARNING {}: {e}", d.label);
            }
            d.sent.clear();
        }
    }
    let mut changed = false;
    // several zones that are one here are tested as one
    let whole = d.joined().and_then(|_| d.zones.first()).map(|(i, z)| (*i, z.id.clone(), z.leds as u32));
    let mut at = 0;
    for z in d.dev.info().zones.clone().iter().filter(|z| z.leds_count > 0) {
        let (first, id, leds) =
            whole.clone().unwrap_or_else(|| (z.index, format!("{}/z{}", d.key, z.index), z.leds_count));
        let ours = d.key == *key && first == *zone;
        let lit = if ours { t.parts.as_slice() } else { &[] };
        let all = test_colors(leds, lit, t.white.as_deref().filter(|_| ours), t.only);
        let rgb: Vec<u8> = all.into_iter().skip(at).take(z.leds_count as usize * 3).collect();
        at += if whole.is_some() { rgb.len() } else { 0 };
        if d.sent.get(&z.index) != Some(&rgb) {
            let colors: Vec<Color> = rgb.as_chunks().0.iter().map(|[r, g, b]| Color::new(*r, *g, *b)).collect();
            match d.dev.set_zone_colors(z.index, &colors) {
                Ok(()) => changed = true,
                Err(e) => eprintln!("WARNING {}: {e}", d.label),
            }
            d.sent.insert(z.index, rgb.clone());
        }
        preview.entry(id).or_default().extend(rgb);
    }
    if changed || d.last_write.elapsed() > Duration::from_secs(1) {
        if let Err(e) = d.dev.update_leds() {
            eprintln!("WARNING {}: {e}", d.label);
        }
        d.last_write = Instant::now();
    }
}

/// The most LEDs a header may have here, as many as the app lets one enter.
fn longest(z: &openrgb_sys::Zone) -> u32 {
    z.leds_max.min(300).max(z.leds_min)
}

/// Switch off the LEDs behind the set count of each header.  They get no data any more and
/// would keep the last colour they had.  A header without LEDs is left alone, unless the
/// user set it to 0.
fn blank(d: &mut Dev, sizes: &Value) -> Result<(), Error> {
    let zones = d.dev.info().zones.clone();
    let short: Vec<_> = zones
        .into_iter()
        .filter(|z| {
            z.resizable() && (z.leds_count > 0 || sizes[z.index.to_string()].is_u64()) && z.leds_count < longest(z)
        })
        .collect();
    if short.is_empty() {
        return Ok(());
    }
    for z in &short {
        d.dev.resize_zone(z.index, longest(z))?;
    }
    d.dev.wait_for_update()?;
    let dark = d.dev.set_all_colors(Color::new(0, 0, 0)).and_then(|()| d.dev.update_leds());
    d.dev.wait_for_update()?;
    for z in &short {
        d.dev.resize_zone(z.index, z.leds_count)?; // also when switching off failed
    }
    d.dev.wait_for_update()?;
    d.dev.refresh()?;
    d.sent.clear();
    dark
}

/// Give the zone of a count test its old LED count back.
fn end_trial(d: &mut Dev) -> Result<(), Error> {
    let Some((zone, count)) = d.trial.take() else { return Ok(()) };
    // what the test lit behind the old count must not stay on
    d.dev.set_zone_color(zone, Color::new(0, 0, 0))?;
    d.dev.update_leds()?;
    d.dev.wait_for_update()?;
    if d.dev.info().zones.iter().any(|z| z.index == zone && z.leds_count != count) {
        d.dev.resize_zone(zone, count)?;
        d.dev.wait_for_update()?;
        d.dev.refresh()?;
    }
    Ok(())
}

/// Whether some zone takes its colours from a spot the user placed it on.
fn on_screen(light: &Value, zones: &[Zone]) -> bool {
    zones.iter().any(|z| {
        let spec = lighting::zone_spec(light, &z.id);
        spec["effect"] == "screen" && spec["screen_area"] == "layout"
    })
}

/// How a zone looks while it is being identified.
enum Look {
    /// The whole zone blinks: on or off right now.
    Blink(bool),
    /// These LEDs shine white, the others stay dark.
    Leds(Vec<usize>),
}

fn identify(shared: &Shared, zone: &str) -> Option<Look> {
    let mut g = shared.identify.lock().unwrap();
    let (until, leds) = g.get(zone)?;
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() {
        g.remove(zone);
        return None;
    }
    Some(match leds {
        Some(list) => Look::Leds(list.clone()),
        None => Look::Blink((left.as_millis() / 250).is_multiple_of(2)),
    })
}

/// The listed LEDs white, the others off.
fn lit(leds: usize, list: &[usize]) -> Vec<u8> {
    let mut rgb = vec![0; leds * 3];
    for i in list.iter().filter(|i| **i < leds) {
        rgb[i * 3..i * 3 + 3].fill(255);
    }
    rgb
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_name_keeps_the_settings() {
        let ram = |name: &str, at: &str| format!("orgb:{name}:I2C: SMBus (/dev/i2c-3), address {at}");
        let (old, new) = (ram("Corsair Vengeance Pro RGB", "0x5B"), ram("Corsair Vengeance RGB Pro DDR4", "0x5B"));
        let mut cfg = json!({"devices": {}, "lighting": {"zones": {}}});
        cfg["devices"][&old] = json!({"disabled": true});
        cfg["devices"][ram("Corsair Vengeance Pro RGB", "0x59")] = json!({"disabled": false});
        cfg["lighting"]["zones"][format!("{old}/z0")] = json!({"follow": true});
        let present = [new.clone(), "orgb:Dock:0000".to_string()];
        let moves = renamed(&cfg, &present);
        assert_eq!(moves, [(old.clone(), new.clone())]);
        move_settings(&mut cfg, &old, &new);
        assert_eq!(cfg["devices"][&new]["disabled"], true);
        assert!(cfg["devices"][&old].is_null() && cfg["lighting"]["zones"][format!("{new}/z0")].is_object());
        assert_eq!(renamed(&cfg, &present), []);
        // the old name is still around: not a rename
        assert_eq!(renamed(&json!({"devices": {"orgb:A:1": {}}}), &["orgb:A:1".into(), "orgb:B:1".into()]), []);
    }

    #[test]
    fn the_lights_of_a_mouse_are_one_zone() {
        let zone = |index, start_index, leds_count| openrgb_sys::Zone {
            index,
            name: String::new(),
            zone_type: ZoneType::Linear,
            leds_count,
            leds_min: leds_count,
            leds_max: leds_count,
            start_index,
            flags: 0,
            matrix_height: 0,
            matrix_width: 0,
            matrix: vec![],
            modes: vec![],
        };
        let (wheel, sides) = (zone(0, 0, 1), zone(1, 1, 4));
        assert!(joins(DeviceType::Mouse, &[&wheel, &sides]));
        assert!(!joins(DeviceType::Mouse, &[&wheel]) && !joins(DeviceType::Motherboard, &[&wheel, &sides]));
        assert!(!joins(DeviceType::Mouse, &[&sides, &wheel]), "not in the order of the LEDs");
        let header = openrgb_sys::Zone { leds_max: 9, flags: openrgb_sys::Zone::FLAG_RESIZABLE, ..zone(1, 1, 4) };
        assert!(!joins(DeviceType::Mouse, &[&wheel, &header]));
    }

    #[test]
    fn a_count_test_lights_the_first_leds_green() {
        assert_eq!(test_colors(3, &[2], None, None), [0, 255, 0, 0, 255, 0, 0, 0, 0]);
        assert_eq!(test_colors(2, &[], None, None), [0; 6]);
        assert_eq!(test_colors(2, &[5], None, None), [0, 255, 0, 0, 255, 0]);
        assert_eq!(
            test_colors(4, &[1, 2], None, None),
            [0, 255, 0, 255, 0, 0, 255, 0, 0, 0, 0, 0],
            "each part its colour"
        );
        assert_eq!(
            test_colors(5, &[1, 2], Some(&[0, 2, 4]), None),
            [255, 255, 255, 0, 255, 0, 255, 255, 255, 0, 0, 0, 0, 0, 0],
            "finding LEDs: green, the picked ones white, nothing behind the parts"
        );
        assert_eq!(
            test_colors(5, &[1, 2], Some(&[0, 2]), Some(1)),
            [0, 0, 0, 0, 255, 0, 255, 255, 255, 0, 0, 0, 0, 0, 0],
            "only the picked part"
        );
    }

    #[test]
    fn identities_match_the_python_version() {
        let p = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-10/1-10.3/1-10.3:1.1/0003:1E7D:311A.0005";
        assert_eq!(usb_port(p), Some(("1-10.3", 1)));
        assert_eq!(usb_port("/sys/devices/pci0000:00/0000:00:1f.4/i2c-3"), None);
        assert_eq!(identity("123", "HID: /dev/hidraw4"), "123");
        let ram = "I2C: SMBus I801 adapter at 0000:00:1f.4 (/dev/i2c-3), address 0x5B";
        assert_eq!(identity("", ram), ram);
    }
}
