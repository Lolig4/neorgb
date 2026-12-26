//! Fans and GPU temperatures through coolercontrold.
//!
//! The daemon runs as root and drives the fans on its own: this thread only hands it
//! our curves and reads values back.  Fans therefore keep their curve while NeoRGB is
//! closed.  A curve becomes a profile plus a function (hysteresis, ramps) there.

use crate::config::BUILTIN;
use crate::effects::num;
use crate::{Shared, sensors};
use cooling_client::{
    Client, Device, DeviceStatus, DeviceType, Error, Function, FunctionKind, MixFunction, MixedSource, MixedTag,
    MixedTemp, NEORGB_TOKEN_FILE, NEORGB_URL, Profile, ProfileKind, TempSource,
};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// Pumps never run slower than this, whatever a curve says.
const PUMP_MIN: f64 = 50.0;

/// The only temperature coolercontrold lets a curve in an AMD card follow (its TEMP_FOR_FAN_CURVE).
const AMD_CURVE_TEMP: &str = "temp1";

/// What the app sees.
#[derive(Default)]
pub struct View {
    pub devices: Vec<Value>,
    pub fans: Vec<Value>,
    /// Model of the graphics card whose temperatures are shown.
    pub gpu: String,
    /// Sensors a curve can follow inside a device, by id: the ids of the fans that can.
    pub in_device: HashMap<String, Vec<String>>,
}

/// A fan header, pump or GPU fan.
#[derive(Clone)]
struct Fan {
    id: String,
    /// Our key of the device it belongs to.
    key: String,
    uid: String,
    channel: String,
    name: String,
    /// What is printed next to it on the mainboard, "" if unknown.
    header: &'static str,
    pump: bool,
    source: &'static str,
    writable: bool,
    range: (f64, f64),
    /// The device can keep a curve in its firmware and run it on its own temperature:
    /// coolercontrold's channel extension that switches it, "auto_hw_curve_enabled" for AIOs
    /// (AutoHWCurve), "hw_fan_curve_enabled" for AMD RDNA 3/4 cards; None: it cannot.
    in_device: Option<&'static str>,
}

/// What a channel is told to do.
#[derive(Clone, PartialEq, Debug)]
enum Order {
    Hardware,
    Fixed(u8),
    /// The profile, and whether the device runs it in its firmware.
    Curve(String, bool),
}

struct Link {
    client: Client,
    devices: Vec<Device>,
    fans: Vec<Fan>,
    /// Sensors that only coolercontrold can read, by our id.
    sources: HashMap<String, TempSource>,
    applied: HashMap<String, Order>,
    functions: HashMap<String, Function>,
    profiles: HashMap<String, Profile>,
    mixed: HashMap<String, MixedTemp>,
    /// Curves with a sensor that stopped answering.
    lost: Vec<String>,
    /// The daemon did not take the last settings; they are sent again on the next look.
    refused: bool,
}

/// Run until the service stops.
pub fn run(shared: &Shared) {
    let mut link: Option<Link> = None;
    let mut last_error = String::new();
    while !shared.stopping() {
        let done = match &mut link {
            Some(l) => tick(shared, l),
            None => connect().map(|l| {
                eprintln!("INFO cooling: {} fans", l.fans.len());
                last_error.clear();
                let mut cfg = shared.cfg.lock().unwrap();
                if fit_presets(&mut cfg.data["cooling"], l.sources.contains_key("liquid")) {
                    cfg.dirty = true;
                }
                drop(cfg);
                link = Some(l);
                shared.cooling_changed.store(true, Ordering::Relaxed);
            }),
        };
        let mut wait = 1;
        if let Err(e) = done {
            link = None;
            *shared.cooling.lock().unwrap() = View::default();
            let e = e.to_string();
            if e != last_error {
                eprintln!("WARNING cooling: {e}"); // once, not on every attempt
                last_error = e;
            }
            wait = 5;
        }
        // a new setting goes out at once; one that was just refused waits its turn
        for _ in 0..wait * 50 {
            if shared.stopping() {
                return;
            }
            if link.as_ref().is_some_and(|l| !l.refused) && shared.cooling_changed.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn connect() -> Result<Link, Error> {
    let url = std::env::var("NEORGB_COOLING_URL").unwrap_or_else(|_| NEORGB_URL.into());
    let file = std::env::var("NEORGB_COOLING_TOKEN_FILE").unwrap_or_else(|_| NEORGB_TOKEN_FILE.into());
    let token = std::fs::read_to_string(&file).map_err(|e| Error::Transport(format!("{file}: {e}")))?;
    let client = Client::new(&url).with_token(token.trim());
    let devices = client.devices()?;
    let vendor = std::fs::read_to_string("/sys/class/dmi/id/board_vendor").unwrap_or_default();
    let (fans, sources) = (fans(&devices, vendor.trim()), extra_sources(&devices));
    let mut applied = HashMap::new();
    for f in &fans {
        // a channel we drove last time has to be told again, also to let go of it
        let set = client.device_settings(&f.uid)?;
        if set.iter().any(|s| s.channel_name == f.channel && s.reset_to_default != Some(true)) {
            applied.insert(f.id.clone(), Order::Curve(String::new(), false));
        }
    }
    let functions = client.functions()?.into_iter().map(|f| (f.uid.clone(), f)).collect();
    let profiles = client.profiles()?.into_iter().map(|p| (p.uid.clone(), p)).collect();
    let mixed = client.mixed_temps()?.into_iter().map(|m| (m.id.clone(), m)).collect();
    Ok(Link { client, devices, fans, sources, applied, functions, profiles, mixed, lost: vec![], refused: false })
}

/// Digits at the end of "fan3"; 0 if there are none.
fn port(channel: &str) -> u32 {
    channel.trim_start_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0)
}

/// Mainboards do not tell which header a channel is.  ASUS wires its Nuvoton chips the
/// same way on many boards: name and header for channel `n`.
fn asus_header(vendor: &str, chip: &str, n: u32) -> Option<(&'static str, &'static str)> {
    if !vendor.starts_with("ASUS") || !["nct6796", "nct6797", "nct6798", "nct6799"].contains(&chip) {
        return None;
    }
    Some(match n {
        1 => ("Case fan 1", "CHA_FAN1"),
        2 => ("CPU fan", "CPU_FAN"),
        3 => ("Case fan 2", "CHA_FAN2"),
        4 => ("Case fan 3", "CHA_FAN3"),
        5 => ("Case fan 4", "CHA_FAN4"),
        6 => ("Wasserpumpe", "W_PUMP+"),
        7 => ("AIO pump", "AIO_PUMP"),
        _ => return None,
    })
}

fn fans(devices: &[Device], vendor: &str) -> Vec<Fan> {
    let mut out = vec![];
    for d in devices {
        let nvidia = d.device_type == DeviceType::Gpu && d.name.to_lowercase().contains("nvidia");
        let (key, source) = match d.device_type {
            // the Python version's key: fan settings stay valid
            DeviceType::Hwmon => (format!("hwmon:{}", d.name), "board"),
            DeviceType::Gpu => {
                let at = d.info.driver_info.locations.first().unwrap_or(&d.uid);
                (format!("gpu:{at}"), if nvidia { "nvidia" } else { "gpu" })
            }
            _ => (format!("aio:{}", d.uid), "aio"),
        };
        for (channel, info) in &d.info.channels {
            let Some(speed) = &info.speed_options else { continue };
            let n = port(channel);
            let known = asus_header(vendor, &d.name, n).filter(|_| source == "board");
            let header = known.map_or("", |(_, h)| h);
            let pump = channel.to_lowercase().contains("pump") || header.contains("PUMP");
            // a label that only repeats the channel says nothing
            let label = info.label.as_ref().filter(|l| *l != channel);
            let name = match (label, source) {
                (Some(l), _) => l.clone(),
                (_, "board") => known.map_or_else(|| format!("Mainboard {n}"), |(name, _)| name.into()),
                (_, "nvidia" | "gpu") => format!("GPU fan {}", n.max(1)),
                _ if pump => "Pump".into(),
                _ => format!("Fan {n}"),
            };
            out.push(Fan {
                id: format!("{key}/{channel}"),
                key: key.clone(),
                uid: d.uid.clone(),
                channel: channel.clone(),
                name,
                header,
                pump,
                source,
                writable: speed.fixed_enabled,
                range: (f64::from(speed.min_duty), f64::from(speed.max_duty)),
                in_device: match speed.extension.as_deref() {
                    Some("AutoHWCurve") => Some("auto_hw_curve_enabled"),
                    Some("AmdRdnaGpu") => Some("hw_fan_curve_enabled"),
                    _ => None,
                },
            });
        }
    }
    // AIO and pumps, CPU, graphics card, then the case
    let group = |f: &Fan| match f.source {
        "aio" => 0,
        _ if f.pump => 0,
        _ if f.header == "CPU_FAN" => 1,
        "gpu" | "nvidia" => 2,
        _ => 3,
    };
    out.sort_by_cached_key(|f| (group(f), !f.pump, f.key.clone(), port(&f.channel)));
    out
}

/// Temperatures hwmon does not have: those of NVIDIA cards and of AIOs.  `gpu` is the hotspot if
/// the card reports one, as it is for AMD cards.
fn extra_sources(devices: &[Device]) -> HashMap<String, TempSource> {
    let mut out = HashMap::new();
    let cards = devices.iter().filter(|d| d.device_type == DeviceType::Gpu);
    // AMD cards have their hwmon directory here and are read there
    for d in cards.filter(|d| !d.info.driver_info.locations.iter().any(|l| l.contains("/hwmon"))) {
        let mut add = |id: &str, temp: &str| {
            if d.info.temps.contains_key(temp) {
                let src = TempSource { device_uid: d.uid.clone(), temp_name: temp.into() };
                out.entry(id.to_string()).or_insert(src);
            }
        };
        add("gpu", "GPU Temp Hotspot");
        add("gpu", "GPU Temp");
        add("gpu:core", "GPU Temp");
        add("gpu:hotspot", "GPU Temp Hotspot");
        add("gpu:memory", "GPU Temp Memory");
    }
    // the liquid of an AIO, under whatever name its driver gives it
    for d in devices.iter().filter(|d| d.device_type == DeviceType::Liquidctl) {
        let mut names: Vec<_> = d.info.temps.keys().collect();
        names.sort();
        let is = |n: &&&String| ["liquid", "water", "coolant"].iter().any(|w| n.to_lowercase().contains(w));
        if let Some(n) = names.iter().find(is) {
            let src = TempSource { device_uid: d.uid.clone(), temp_name: n.to_string() };
            out.entry("liquid".into()).or_insert(src);
        }
    }
    out
}

fn reading(status: &[DeviceStatus], src: &TempSource) -> Option<f64> {
    let s = status.iter().find(|d| d.uid == src.device_uid)?.latest()?;
    s.temps.iter().find(|t| t.name == src.temp_name).map(|t| t.temp)
}

fn tick(shared: &Shared, l: &mut Link) -> Result<(), Error> {
    let status = l.client.status()?;
    for (id, src) in &l.sources {
        let label = match id.as_str() {
            "gpu" if src.temp_name.ends_with("Hotspot") => "GPU (Hotspot)",
            "gpu:core" => "GPU Chip",
            "gpu:hotspot" => "GPU Hotspot",
            "gpu:memory" => "GPU memory",
            "liquid" => "Liquid (AIO)",
            _ => "GPU",
        };
        shared.sensors.push(id, label, id == "gpu" || id == "liquid", reading(&status, src));
    }
    let lost = {
        let cfg = shared.cfg.lock().unwrap();
        shared.sensors.set_max_age(num(&cfg.data["cooling"]["settings"], "sensor_timeout", 10.0));
        let curves = cfg.data["cooling"]["curves"].as_object().into_iter().flatten();
        let lost = curves.filter(|(_, c)| curve_sensors(c).into_iter().any(|s| shared.sensors.lost(s)));
        lost.map(|(id, _)| id.clone()).collect::<Vec<_>>()
    };
    if lost != l.lost {
        l.lost = lost;
        shared.cooling_changed.store(true, Ordering::Relaxed);
    }
    l.refused = false;
    if shared.cooling_changed.swap(false, Ordering::Relaxed)
        && let Err(e) = apply(shared, l)
    {
        l.refused = true;
        shared.cooling_changed.store(true, Ordering::Relaxed); // once more next time
        match e {
            Error::Status { .. } => eprintln!("WARNING cooling: {e}"), // one refused setting: go on
            e => return Err(e),
        }
    }
    publish(shared, l, &status);
    Ok(())
}

/// Our settings for a fan; BIOS or graphics card control if there are none.
fn fan_cfg(cfg: &Value, f: &Fan) -> Value {
    let c = &cfg["cooling"]["channels"][&f.id];
    let mut c = if c.is_object() { c.clone() } else { default_cfg(f.source, f.pump) };
    if cfg["devices"][&f.key]["fan_control"] == json!(false) {
        c["mode"] = json!("hardware");
    }
    c
}

pub fn default_cfg(source: &str, pump: bool) -> Value {
    let curve = match source {
        "gpu" | "nvidia" => "gpu",
        _ if pump => "pump_balanced",
        _ => "balanced",
    };
    json!({"mode": "hardware", "curve": curve, "fixed": if pump { 70 } else { 50 }})
}

/// The temperature a curve follows, as coolercontrold names it.
fn source(sensors: &sensors::Sensors, l: &Link, id: &str) -> Option<TempSource> {
    if let Some(s) = l.sources.get(id) {
        return Some(s.clone());
    }
    let path = sensors.path(id)?; // /sys/class/hwmon/hwmon3/temp1_input
    let chip = path.parent()?.to_str()?;
    let temp = path.file_name()?.to_str()?.strip_suffix("_input")?;
    let d = l.devices.iter().find(|d| d.info.driver_info.locations.iter().any(|x| x == chip))?;
    d.info.temps.contains_key(temp).then(|| TempSource { device_uid: d.uid.clone(), temp_name: temp.into() })
}

/// The sensors a curve follows.
pub fn curve_sensors(curve: &Value) -> Vec<&str> {
    match curve["sensors"].as_array() {
        Some(many) => many.iter().filter_map(Value::as_str).collect(),
        None => curve["sensor"].as_str().into_iter().filter(|s| !s.is_empty()).collect(),
    }
}

/// The curves we ship follow the liquid if a cooler reports it and the CPU otherwise.
/// Only those nobody changed are switched; a fan that runs by one keeps it as long as it works.
fn fit_presets(cooling: &mut Value, liquid: bool) -> bool {
    let (cpu, wet) = (&BUILTIN["config"]["cooling"]["curves"], &BUILTIN["liquid_curves"]);
    let (from, to) = if liquid { (cpu, wet) } else { (wet, cpu) };
    let points = |c: &Value| -> Vec<(Option<f64>, Option<f64>)> {
        c["points"].as_array().into_iter().flatten().map(|p| (p[0].as_f64(), p[1].as_f64())).collect()
    };
    let mut changed = false;
    for id in BUILTIN["liquid_curves"].as_object().into_iter().flatten().map(|(id, _)| id) {
        let channels = cooling["channels"].as_object().into_iter().flatten();
        let used = channels.filter(|(_, c)| c["mode"] == "curve").any(|(_, c)| c["curve"] == id.as_str());
        let curve = &cooling["curves"][id];
        let same = curve_sensors(curve) == curve_sensors(&from[id]) && points(curve) == points(&from[id]);
        if same && !(liquid && used) {
            let curve = &mut cooling["curves"][id];
            curve["sensor"] = to[id]["sensor"].clone();
            curve["sensors"] = json!([to[id]["sensor"]]);
            curve["points"] = to[id]["points"].clone();
            changed = true;
        }
    }
    changed
}

/// What a curve goes by: the average of its sensors or the hottest one.  None if one is missing.
fn curve_temp(sensors: &sensors::Sensors, curve: &Value) -> Option<f64> {
    let temps: Vec<f64> = curve_sensors(curve).into_iter().map(|s| sensors.get(s)).collect::<Option<_>>()?;
    if temps.is_empty() {
        return None;
    }
    Some(match hottest(curve) {
        true => temps.into_iter().fold(f64::MIN, f64::max),
        false => temps.iter().sum::<f64>() / temps.len() as f64,
    })
}

fn hottest(curve: &Value) -> bool {
    curve["mix"] == "max"
}

/// The temperature curve `id` follows in the daemon.  Several sensors become one there, so
/// that the curve goes on without us.
fn curve_source(
    sensors: &sensors::Sensors,
    l: &Link,
    id: &str,
    curve: &Value,
) -> Option<(TempSource, Option<MixedTemp>)> {
    let mut all: Vec<TempSource> =
        curve_sensors(curve).into_iter().map(|s| source(sensors, l, s)).collect::<Option<_>>()?;
    if all.len() == 1 {
        return Some((all.remove(0), None));
    }
    let device = l.devices.iter().find(|d| d.device_type == DeviceType::CustomSensors)?;
    let name = format!("neorgb-{id}");
    let mixed = MixedTemp {
        id: name.clone(),
        cs_type: MixedTag::Mix,
        mix_function: if hottest(curve) { MixFunction::Max } else { MixFunction::Avg },
        sources: all.into_iter().map(|temp_source| MixedSource { temp_source, weight: 1 }).collect(),
    };
    Some((TempSource { device_uid: device.uid.clone(), temp_name: name }, Some(mixed)))
}

fn order(sensors: &sensors::Sensors, l: &Link, cfg: &Value, f: &Fan) -> Order {
    let c = fan_cfg(cfg, f);
    let low = f.range.0.max(if f.pump { PUMP_MIN } else { 0.0 });
    let fixed = |d: f64| Order::Fixed(d.clamp(low, f.range.1.max(low)).round() as u8);
    match c["mode"].as_str() {
        Some("fixed") => fixed(num(&c, "fixed", 50.0)),
        Some("curve") => {
            let id = c["curve"].as_str().unwrap_or("balanced");
            let curve = &cfg["cooling"]["curves"][id];
            if curve_sensors(curve).is_empty() {
                return Order::Hardware; // nothing to go by: leave the fan to the BIOS or the card
            }
            // the daemon alone would count a lost sensor as 100 °C, or keep the last value of a CPU
            match curve_source(sensors, l, id, curve).filter(|_| !l.lost.iter().any(|x| x == id)) {
                Some((src, _)) => {
                    let firmware = in_device(f, &c, &src);
                    Order::Curve(if f.pump { format!("{id}-pump") } else { id.into() }, firmware)
                }
                None => fixed(num(&cfg["cooling"]["settings"], "failsafe_duty", 100.0)),
            }
        }
        _ => Order::Hardware,
    }
}

/// Whether the curve goes into the device's firmware: the user switched it on, the device
/// can, and the curve follows the device's own temperature alone (the firmware knows no
/// other).  Ramps and hysteresis are then the firmware's.
fn in_device(f: &Fan, c: &Value, src: &TempSource) -> bool {
    c["in_device"] == json!(true) && knows(f, src)
}

/// Whether the firmware behind a fan can follow this temperature: one of its own, and on AMD
/// cards only `AMD_CURVE_TEMP`.
fn knows(f: &Fan, src: &TempSource) -> bool {
    let amd = f.in_device == Some("hw_fan_curve_enabled");
    f.in_device.is_some() && src.device_uid == f.uid && (!amd || src.temp_name == AMD_CURVE_TEMP)
}

/// The sensors that suit a curve in a device.  An input without a probe is left out: a
/// fan that follows it would never speed up, or never slow down.
fn in_device_sensors(shared: &Shared, l: &Link, cfg: &Value) -> HashMap<String, Vec<String>> {
    let managed = |f: &&Fan| f.writable && cfg["devices"][&f.key]["fan_control"] != json!(false);
    let fans: Vec<&Fan> = l.fans.iter().filter(|f| f.in_device.is_some()).filter(managed).collect();
    let mut out = HashMap::new();
    if fans.is_empty() {
        return out;
    }
    for id in shared.sensors.valid_ids() {
        let Some(src) = source(&shared.sensors, l, &id) else { continue };
        let able: Vec<_> = fans.iter().filter(|f| knows(f, &src)).map(|f| f.id.clone()).collect();
        if !able.is_empty() {
            out.insert(id, able);
        }
    }
    out
}

/// Switch the device's firmware curve for a channel on or off in coolercontrold's settings
/// of the device; the channel's profile has to be sent again afterwards.
fn firmware_curve(l: &Link, f: &Fan, on: bool) -> Result<(), Error> {
    let Some(key) = f.in_device else { return Ok(()) };
    let mut s = l.client.cc_device(&f.uid)?;
    let ch = &mut s["channel_settings"][&f.channel];
    if ch["extension"][key] == json!(on) {
        return Ok(());
    }
    if !ch.is_object() {
        *ch = json!({"label": null, "disabled": false});
    }
    ch["extension"] = json!({ key: on });
    l.client.update_cc_device(&f.uid, &s)
}

/// Curve `id` as a function and a profile.
fn translate(cfg: &Value, id: &str, src: TempSource, pump: bool) -> (Function, Profile) {
    let (curve, set) = (&cfg["cooling"]["curves"][id], &cfg["cooling"]["settings"]);
    let uid = format!("neorgb-{id}{}", if pump { "-pump" } else { "" });
    let step = |key: &str, default: f64| num(set, key, default).round().clamp(1.0, 100.0) as u8;
    let function = Function {
        uid: uid.clone(),
        name: uid.clone(),
        duty_minimum: 1,
        duty_maximum: step("ramp_up", 8.0), // the daemon looks once a second
        step_size_min_decreasing: 1,
        step_size_max_decreasing: step("ramp_down", 3.0),
        threshold_hopping: true, // reach the target even if the last step is tiny
        bypass_min_at_extremes: true,
        kind: FunctionKind::Standard {
            deviance: Some(num(set, "hysteresis", 1.5).clamp(0.0, 10.0)),
            only_downward: Some(true), // warmer: react at once
            response_delay: Some(num(curve, "average", 0.0).clamp(0.0, 30.0) as u8),
        },
    };
    let low = if pump { PUMP_MIN } else { 0.0 };
    let mut points: Vec<(f64, u8)> = vec![];
    for p in curve["points"].as_array().into_iter().flatten() {
        let (t, d) = (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(100.0));
        points.push((t, d.clamp(low, 100.0).round() as u8));
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    let kind =
        ProfileKind::Graph { speed_profile: Some(points), temp_source: Some(src), temp_min: None, temp_max: None };
    (function, Profile { uid: uid.clone(), name: uid.clone(), function_uid: uid, kind })
}

/// Bring the daemon in line with our settings; sends only what differs.
fn apply(shared: &Shared, l: &mut Link) -> Result<(), Error> {
    let cfg = shared.cfg.lock().unwrap().data.clone();
    let mut refused = None;
    for f in l.fans.clone().iter().filter(|f| f.writable) {
        let want = order(&shared.sensors, l, &cfg, f);
        if let Order::Curve(name, _) = &want {
            let id = name.strip_suffix("-pump").filter(|_| f.pump).unwrap_or(name);
            let curve = &cfg["cooling"]["curves"][id];
            let Some((src, mixed)) = curve_source(&shared.sensors, l, id, curve) else { continue };
            let (function, profile) = translate(&cfg, id, src, f.pump);
            if let Err(e) = mixed.map_or(Ok(()), |m| put_mixed(l, m)).and_then(|()| put_curve(l, function, profile)) {
                refused = Some(refuse(e, f)?);
                continue;
            }
        }
        if l.applied.get(&f.id).unwrap_or(&Order::Hardware) == &want {
            continue;
        }
        let firmware = matches!(want, Order::Curve(_, true));
        let switched = firmware_curve(l, f, firmware);
        let sent = switched.and_then(|()| match &want {
            Order::Hardware => l.client.reset_channel(&f.uid, &f.channel),
            Order::Fixed(d) => l.client.set_manual_duty(&f.uid, &f.channel, *d),
            Order::Curve(id, _) => l.client.set_channel_profile(&f.uid, &f.channel, &format!("neorgb-{id}")),
        });
        match sent {
            Ok(()) => drop(l.applied.insert(f.id.clone(), want)),
            Err(e) => refused = Some(refuse(e, f)?),
        }
    }
    refused.map_or(Ok(()), Err)
}

/// A setting the daemon refuses must not keep the other fans from getting theirs;
/// a lost connection ends the round.
fn refuse(e: Error, f: &Fan) -> Result<Error, Error> {
    match e {
        Error::Status { status, body } => Ok(Error::Status { status, body: format!("{}: {body}", f.name) }),
        e => Err(e),
    }
}

fn put_mixed(l: &mut Link, mixed: MixedTemp) -> Result<(), Error> {
    match l.mixed.get(&mixed.id) {
        Some(old) if *old == mixed => return Ok(()),
        Some(_) => l.client.update_mixed_temp(&mixed)?,
        None => l.client.create_mixed_temp(&mixed)?,
    }
    l.mixed.insert(mixed.id.clone(), mixed);
    Ok(())
}

fn put_curve(l: &mut Link, function: Function, profile: Profile) -> Result<(), Error> {
    match l.functions.get(&function.uid) {
        Some(old) if *old == function => {}
        Some(_) => l.client.update_function(&function)?,
        None => l.client.create_function(&function)?,
    }
    l.functions.insert(function.uid.clone(), function);
    match l.profiles.get(&profile.uid) {
        Some(old) if *old == profile => {}
        Some(_) => l.client.update_profile(&profile)?,
        None => l.client.create_profile(&profile)?,
    }
    l.profiles.insert(profile.uid.clone(), profile);
    Ok(())
}

fn publish(shared: &Shared, l: &Link, status: &[DeviceStatus]) {
    let mut cfg = shared.cfg.lock().unwrap();
    let mut view = View::default();
    let mut by_key: Map<String, Value> = Map::new();
    for f in &l.fans {
        let now = status.iter().find(|d| d.uid == f.uid).and_then(|d| d.latest());
        let now = now.and_then(|s| s.channels.iter().find(|c| c.name == f.channel));
        let rpm = now.and_then(|c| c.rpm).unwrap_or(0);
        by_key.entry(&f.key).or_insert(json!([]));
        if may_be_empty(f) && !seen(&mut cfg, f, rpm) {
            continue; // nothing ever spun on this connector
        }
        let c = fan_cfg(&cfg.data, f);
        let curve = &cfg.data["cooling"]["curves"][c["curve"].as_str().unwrap_or("")];
        let follows = c["mode"] == json!("curve");
        let temp = follows.then(|| curve_temp(&shared.sensors, curve)).flatten();
        let failsafe = follows && temp.is_none() && !curve_sensors(curve).is_empty();
        let gone = curve_sensors(curve).into_iter().find(|s| shared.sensors.get(s).is_none());
        let why = gone.filter(|_| failsafe).map(|s| format!("{} missing", shared.sensors.label(s)));
        let stored = &cfg.data["cooling"]["channels"][&f.id];
        view.fans.push(json!({
            "id": f.id, "port": port(&f.channel), "pump": f.pump, "name": f.name, "header": f.header, "rpm": rpm,
            "duty": now.and_then(|c| c.duty).map(f64::round), "source": f.source,
            "hw_name": match f.source { "board" => "BIOS", "aio" => "AIO", _ => "GPU" },
            "writable": f.writable, "target": null, "temp": temp, "failsafe": failsafe, "why": why.unwrap_or_default(),
            "cfg": if stored.is_object() { stored.clone() } else { default_cfg(f.source, f.pump) },
            "managed": cfg.data["devices"][&f.key]["fan_control"] != json!(false),
            // the device can keep the curve; "in_device_now": it runs it there right now
            "in_device": f.in_device.is_some(),
            "in_device_now": matches!(l.applied.get(&f.id), Some(Order::Curve(_, true))),
            // the curve follows one of the device's own temperatures alone: only then can it go in
            "in_device_fits": follows
                && curve_source(&shared.sensors, l, c["curve"].as_str().unwrap_or(""), curve)
                    .is_some_and(|(src, _)| knows(f, &src)),
        }));
        by_key[&f.key].as_array_mut().unwrap().push(json!(f.id));
    }
    for (key, ids) in by_key {
        let Some(f) = l.fans.iter().find(|f| f.key == key) else { continue };
        let Some(d) = l.devices.iter().find(|d| d.uid == f.uid) else { continue };
        let (kind, name) = match f.source {
            "board" => ("hwmon_fans", format!("Mainboard fans · {}", d.name.to_uppercase())),
            "gpu" => ("amdgpu_fan", card_name(d)),
            "nvidia" => ("nvidia_fan", card_name(d)),
            _ => ("aio_fan", d.name.clone()),
        };
        view.devices.push(json!({"key": key, "kind": kind, "name": name, "label": "", "firmware": "", "status": "ok",
            "error": "", "path": d.info.driver_info.locations.first(), "zones": [], "fans": ids}));
    }
    // the card `extra_sources` reads, or else the first one with a fan: not the one in the CPU
    let card = |d: &&Device| d.device_type == DeviceType::Gpu;
    let fan = |d: &&Device| card(d) && l.fans.iter().any(|f| f.uid == d.uid);
    let read = |d: &&Device| l.sources.get("gpu").is_some_and(|s| s.device_uid == d.uid);
    let gpu =
        l.devices.iter().find(read).or_else(|| l.devices.iter().find(fan)).or_else(|| l.devices.iter().find(card));
    view.gpu = gpu.map(card_name).unwrap_or_default();
    view.in_device = in_device_sensors(shared, l, &cfg.data);
    drop(cfg); // see `Shared::cfg`
    *shared.cooling.lock().unwrap() = view;
}

/// "AMD Radeon RX 9070 XT" from libdrm's list: device, revision and name, with commas between.
fn amd_name(ids: &str, device: &str, revision: &str) -> Option<String> {
    let hex = |s: &str| u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok();
    let want = (hex(device)?, hex(revision)?);
    ids.lines().find_map(|l| {
        let mut part = l.splitn(3, ',');
        let id = (hex(part.next()?)?, hex(part.next()?)?);
        (id == want).then_some(part.next()?.trim().to_string()).filter(|n| !n.is_empty())
    })
}

/// What a graphics card is called: coolercontrold names those of AMD after their driver.
fn card_name(d: &Device) -> String {
    let amd = || {
        let read = |f: &str| {
            let at = |l: &String| std::fs::read_to_string(std::path::Path::new(l).join("device").join(f)).ok();
            d.info.driver_info.locations.iter().find_map(at)
        };
        let ids = std::fs::read_to_string("/usr/share/libdrm/amdgpu.ids").ok()?;
        amd_name(&ids, &read("device")?, &read("revision")?)
    };
    if d.name != "amdgpu" {
        return d.name.clone();
    }
    amd().or_else(|| d.info.model.clone().filter(|m| !m.is_empty())).unwrap_or_else(|| d.name.clone())
}

/// Mainboards and the hubs of AIOs report all their connectors, also those with nothing on them.
/// A pump is always there.
fn may_be_empty(f: &Fan) -> bool {
    f.source == "board" || f.source == "aio" && !f.pump
}

/// Whether a fan ever turned on this connector; remembered in the settings.
fn seen(cfg: &mut crate::config::Config, f: &Fan, rpm: u32) -> bool {
    let n = json!(port(&f.channel));
    let ports = &cfg.data["devices"][&f.key]["seen_ports"];
    if ports.as_array().is_some_and(|p| p.contains(&n)) {
        return true;
    }
    if rpm == 0 {
        return false;
    }
    let mut ports = ports.as_array().cloned().unwrap_or_default();
    ports.push(n);
    cfg.data["devices"][&f.key]["seen_ports"] = json!(ports);
    cfg.dirty = true;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(v: Value) -> Device {
        serde_json::from_value(v).unwrap()
    }

    fn nvidia() -> Device {
        let t = |l: &str| json!({"label": l, "number": 1});
        device(
            json!({"uid": "G", "name": "NVIDIA GeForce RTX 4070 Ti", "system_name": "", "type": "GPU", "type_index": 1,
            "info": {"channels": {"fan1": {"label": "fan1", "speed_options": {"min_duty": 30, "max_duty": 100, "fixed_enabled": true}},
                                  "GPU Load": {"label": null, "speed_options": null}},
                     "temps": {"GPU Temp": t("GPU Temp"), "GPU Temp Hotspot": t("Hotspot")}, "model": null,
                     "driver_info": {"drv_type": "NVML", "name": null, "version": null, "locations": ["00000000:01:00.0"]},
                     "temp_min": 0, "temp_max": 100}}),
        )
    }

    #[test]
    fn amd_cards_have_a_name() {
        let ids = "# List of AMDGPU IDs\n1.0.0\n7550,\tC0,\tAMD Radeon RX 9070 XT\n7550,\tC3,\tAMD Radeon RX 9070\n";
        assert_eq!(amd_name(ids, "0x7550\n", "0xc0\n").as_deref(), Some("AMD Radeon RX 9070 XT"));
        assert_eq!(amd_name(ids, "0x7550\n", "0xc3\n").as_deref(), Some("AMD Radeon RX 9070"));
        assert_eq!(amd_name(ids, "0x7551\n", "0xc0\n"), None);
    }

    #[test]
    fn gpu_fans_and_sensors() {
        let d = [nvidia()];
        let f = fans(&d, "");
        assert_eq!((f.len(), f[0].id.as_str(), f[0].source), (1, "gpu:00000000:01:00.0/fan1", "nvidia"));
        assert_eq!(f[0].name, "GPU fan 1");
        let s = extra_sources(&d);
        assert_eq!(s["gpu"].temp_name, "GPU Temp Hotspot");
        assert_eq!(s["gpu:core"].temp_name, "GPU Temp");
        assert!(!s.contains_key("gpu:memory"));
    }

    #[test]
    fn curves_with_several_sensors() {
        let s = sensors::Sensors::default();
        s.push("cpu", "CPU", true, Some(50.0));
        s.push("gpu", "GPU", true, Some(80.0));
        assert_eq!(curve_temp(&s, &json!({"sensor": "cpu"})), Some(50.0));
        assert_eq!(curve_temp(&s, &json!({"sensor": "cpu", "sensors": ["cpu", "gpu"]})), Some(65.0));
        assert_eq!(curve_temp(&s, &json!({"sensors": ["cpu", "gpu"], "mix": "max"})), Some(80.0));
        assert_eq!(curve_temp(&s, &json!({"sensors": ["cpu", "liquid"]})), None);
        assert_eq!(curve_temp(&s, &json!({})), None);
        assert_eq!(curve_temp(&s, &json!({"sensor": "cpu", "sensors": []})), None);
    }

    #[test]
    fn presets_fit_the_cooler() {
        let fresh = || json!({"curves": BUILTIN["config"]["cooling"]["curves"], "channels": {}});
        let mut c = fresh();
        assert!(!fit_presets(&mut c, false));
        assert!(fit_presets(&mut c, true));
        assert_eq!(c["curves"]["quiet"]["points"][0], json!([25, 20]));
        assert_eq!(curve_sensors(&c["curves"]["quiet"]), ["liquid"]);
        assert_eq!(curve_sensors(&c["curves"]["cpu"]), ["cpu"]);
        // no AIO: back to the CPU, but not what the user made of it, and nothing deleted returns
        c["curves"]["balanced"]["points"][0] = json!([26, 20]);
        c["curves"].as_object_mut().unwrap().shift_remove("performance");
        assert!(fit_presets(&mut c, false));
        assert_eq!(curve_sensors(&c["curves"]["quiet"]), ["cpu"]);
        assert_eq!(curve_sensors(&c["curves"]["balanced"]), ["liquid"]);
        assert!(c["curves"].get("performance").is_none());
        // a fan in use keeps its curve
        let mut c = fresh();
        c["channels"]["f"] = json!({"mode": "curve", "curve": "quiet"});
        fit_presets(&mut c, true);
        assert_eq!(curve_sensors(&c["curves"]["quiet"]), ["cpu"]);
    }

    #[test]
    fn liquid_of_an_aio() {
        let d = device(json!({"uid": "A", "name": "Kraken", "system_name": "", "type": "Liquidctl", "type_index": 1,
            "info": {"channels": {}, "temps": {"liquid": {"label": "Liquid", "number": 1}}, "model": null, "temp_min": 0, "temp_max": 60,
                     "driver_info": {"drv_type": "Liquidctl", "name": null, "version": null, "locations": []}}}));
        assert_eq!(extra_sources(&[d])["liquid"].temp_name, "liquid");
    }

    #[test]
    fn a_curve_goes_into_the_aio_only_on_its_own_liquid() {
        let speed = |ext: Value| {
            json!({"label": null, "speed_options":
            {"min_duty": 20, "max_duty": 100, "fixed_enabled": true, "extension": ext}})
        };
        let d = device(json!({"uid": "A", "name": "Kraken", "system_name": "", "type": "Liquidctl", "type_index": 1,
            "info": {"channels": {"pump": speed(json!("AutoHWCurve")), "fan": speed(Value::Null)},
                     "temps": {"liquid": {"label": "Liquid", "number": 1}}, "model": null, "temp_min": 0, "temp_max": 60,
                     "driver_info": {"drv_type": "Liquidctl", "name": null, "version": null, "locations": []}}}));
        let all = fans(std::slice::from_ref(&d), "");
        let (pump, fan) = (all.iter().find(|f| f.pump).unwrap(), all.iter().find(|f| !f.pump).unwrap());
        assert!(!may_be_empty(pump) && may_be_empty(fan));
        assert!(pump.in_device.is_some() && fan.in_device.is_none(), "only the channel the firmware offers it for");
        let liquid = extra_sources(std::slice::from_ref(&d))["liquid"].clone();
        let cpu = TempSource { device_uid: "hwmon-k10temp".into(), temp_name: "temp1".into() };
        let on = json!({"in_device": true});
        assert!(in_device(pump, &on, &liquid));
        assert!(!in_device(pump, &json!({}), &liquid), "off unless switched on");
        assert!(!in_device(pump, &on, &cpu), "the firmware only knows its own liquid");
        assert!(!in_device(fan, &on, &liquid));
    }

    #[test]
    fn a_curve_in_an_amd_card_follows_only_one_temperature() {
        let d = device(json!({"uid": "A", "name": "Radeon", "system_name": "", "type": "GPU", "type_index": 1,
            "info": {"channels": {"fan1": {"label": null, "speed_options":
                        {"min_duty": 0, "max_duty": 100, "fixed_enabled": true, "extension": "AmdRdnaGpu"}}},
                     "temps": {}, "model": null, "temp_min": 0, "temp_max": 100,
                     "driver_info": {"drv_type": "Kernel", "name": null, "version": null, "locations": []}}}));
        let fan = &fans(&[d], "")[0];
        let temp = |n: &str| TempSource { device_uid: "A".into(), temp_name: n.into() };
        assert!(knows(fan, &temp(AMD_CURVE_TEMP)));
        assert!(!knows(fan, &temp("temp2")), "the daemon refuses the others");
    }

    #[test]
    fn asus_headers_have_names() {
        let speed = json!({"label": null, "speed_options": {"min_duty": 0, "max_duty": 100, "fixed_enabled": true}});
        let d = [
            device(json!({"uid": "N", "name": "nct6798", "system_name": "", "type": "Hwmon", "type_index": 1,
            "info": {"channels": {"fan1": speed, "fan2": speed, "fan7": speed}, "temps": {}, "model": null, "temp_min": 0, "temp_max": 100,
                     "driver_info": {"drv_type": "Kernel", "name": null, "version": null, "locations": []}}})),
            nvidia(),
        ];
        let names = |v| fans(&d, v).iter().map(|f| (f.name.clone(), f.pump)).collect::<Vec<_>>();
        let asus = [("AIO pump", true), ("CPU fan", false), ("GPU fan 1", false), ("Case fan 1", false)];
        assert_eq!(names("ASUSTeK COMPUTER INC."), asus.map(|(n, p)| (n.to_string(), p)));
        let other = ["GPU fan 1", "Mainboard 1", "Mainboard 2", "Mainboard 7"];
        assert_eq!(names("Micro-Star"), other.map(|n| (n.to_string(), false)));
    }

    #[test]
    fn pump_curves_never_go_below_the_minimum() {
        let cfg = crate::config::BUILTIN["config"].clone();
        let src = || TempSource { device_uid: "x".into(), temp_name: "temp1".into() };
        let points = |pump| match translate(&cfg, "quiet", src(), pump).1.kind {
            ProfileKind::Graph { speed_profile: Some(p), .. } => p,
            k => panic!("{k:?}"),
        };
        assert_eq!(points(false)[0], (40.0, 20));
        assert!(points(true).iter().all(|p| p.1 >= 50));
    }

    #[test]
    fn the_settings_are_free_while_the_fans_are_busy() {
        let s = Shared::new(crate::config::Config::load(std::path::Path::new("/nonexistent")), Default::default());
        let link = Link {
            client: Client::new("http://127.0.0.1:1"),
            devices: vec![nvidia()],
            fans: vec![],
            sources: Default::default(),
            applied: Default::default(),
            functions: Default::default(),
            profiles: Default::default(),
            mixed: Default::default(),
            lost: vec![],
            refused: false,
        };
        std::thread::scope(|t| {
            let fans = s.cooling.lock().unwrap();
            t.spawn(|| publish(&s, &link, &[]));
            std::thread::sleep(std::time::Duration::from_millis(100));
            let free = s.cfg.try_lock().is_ok();
            drop(fans);
            assert!(free);
        });
        assert_eq!(s.cooling.lock().unwrap().gpu, "NVIDIA GeForce RTX 4070 Ti");
    }
}
