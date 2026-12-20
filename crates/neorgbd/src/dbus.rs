//! The public D-Bus API (`org.neorgb.NeoRGB1`, see `docs/API.md`): other programs read and change
//! the settings devices store, first of all their equalizers.
//!
//! It is a thin layer.  A change goes through `api::call("set_setting")` like the app's own, so
//! the checks, the backup before the first change and the storage of `keep` values are the same.
//! Signals come from a thread that watches the settings for news.  If the session bus is
//! missing or the name is taken, the service logs a warning and goes on without this.

use crate::{Shared, api};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;
use zbus::blocking::{Connection, connection::Builder};
use zbus::{DBusError, interface};

pub const NAME: &str = "org.neorgb.NeoRGB1";
pub const PATH: &str = "/org/neorgb/NeoRGB1";
const DEVICES: &str = "org.neorgb.NeoRGB1.Devices";
const EQUALIZERS: &str = "org.neorgb.NeoRGB1.Equalizers";
/// The version of the API; it only grows by new things, a break would be `NeoRGB2`.
pub const API_VERSION: u32 = 1;
/// How often the settings are looked at for news.
const WATCH_EVERY: Duration = Duration::from_millis(100);

/// Errors as D-Bus errors: `org.neorgb.NeoRGB1.Error.<Name>`.
#[derive(DBusError, Debug, PartialEq)]
#[zbus(prefix = "org.neorgb.NeoRGB1.Error")]
pub enum Error {
    #[zbus(error)]
    ZBus(zbus::Error),
    /// No such device (it may be switched off or not read yet).
    UnknownDevice(String),
    /// The device has no such setting, or not of this kind.
    UnknownSetting(String),
    /// The value does not fit the setting.
    InvalidValue(String),
    /// The setting is there and the value fits, but it cannot be changed now.
    Failed(String),
}

type Result<T> = std::result::Result<T, Error>;

// ---- what the calls mean, without a bus -------------------------------------------------------

/// `state.settings`: device key -> entry.
type View = Map<String, Value>;

fn entry<'a>(view: &'a View, device: &str) -> Result<&'a Value> {
    view.get(device).ok_or_else(|| Error::UnknownDevice(format!("No such device: {device}")))
}

fn setting<'a>(view: &'a View, device: &str, id: &str) -> Result<&'a Value> {
    let list = entry(view, device)?["settings"].as_array();
    list.and_then(|l| l.iter().find(|s| s["id"] == id))
        .ok_or_else(|| Error::UnknownSetting(format!("{device} has no setting {id}")))
}

/// `(key, name, kind)` of every device that has settings.
pub fn list_devices(view: &View) -> Vec<(String, String, String)> {
    let text = |e: &Value, k: &str| e[k].as_str().unwrap_or("").to_string();
    view.iter().map(|(k, e)| (k.clone(), text(e, "name"), text(e, "kind"))).collect()
}

/// The settings of a device as the app gets them, as JSON text.
pub fn settings_json(view: &View, device: &str) -> Result<String> {
    Ok(entry(view, device)?["settings"].clone().to_string())
}

/// `(device, setting id, device name, type)` of every equalizer.
pub fn list_equalizers(view: &View) -> Vec<(String, String, String, String)> {
    let mut out = vec![];
    for (device, e) in view {
        for s in e["settings"].as_array().into_iter().flatten() {
            let ty = s["type"].as_str().unwrap_or("");
            if let ("parametric_eq" | "equalizer", Some(id)) = (ty, s["id"].as_str()) {
                out.push((
                    device.clone(),
                    id.to_string(),
                    e["name"].as_str().unwrap_or("").to_string(),
                    ty.to_string(),
                ));
            }
        }
    }
    out
}

/// One equalizer setting as JSON text, with its limits.
pub fn equalizer_json(view: &View, device: &str, id: &str) -> Result<String> {
    let s = setting(view, device, id)?;
    match s["type"].as_str() {
        Some("parametric_eq" | "equalizer") => Ok(s.to_string()),
        _ => Err(Error::UnknownSetting(format!("{id} of {device} is not an equalizer"))),
    }
}

/// The value for a parametric equalizer from `(freq, gain, q, filter)` bands.
pub fn bands_value(bands: &[(f64, f64, f64, String)]) -> Value {
    bands.iter().map(|(freq, gain, q, filter)| json!({"freq": freq, "gain": gain, "q": q, "filter": filter})).collect()
}

/// The value for a fixed-band equalizer.
pub fn gains_value(gains: &[f64]) -> Value {
    gains.iter().map(|g| json!(g)).collect()
}

/// The `set_setting` call of the app's own API.
pub fn set_params(device: &str, id: &str, value: Value) -> Value {
    json!({"key": device, "id": id, "value": value})
}

/// Which of the errors of the settings layer is the caller's mistake.
fn refusal(why: String) -> Error {
    const MISTAKES: [&str; 2] = ["The value does not fit this setting", "This setting cannot be changed"];
    if MISTAKES.contains(&why.as_str()) { Error::InvalidValue(why) } else { Error::Failed(why) }
}

/// Change a setting the way the app does.  `want`: the types the setting may have.
fn set(shared: &Shared, device: &str, id: &str, want: &[&str], value: Value) -> Result<()> {
    let view = shared.settings.view();
    let ty = setting(&view, device, id)?["type"].as_str().unwrap_or("").to_string();
    if !want.is_empty() && !want.contains(&ty.as_str()) {
        return Err(Error::UnknownSetting(format!("{id} of {device} is of type {ty}, not {}", want.join(" or "))));
    }
    api::call(shared, "set_setting", &set_params(device, id, value)).map(drop).map_err(refusal)
}

/// What differs between two views: the devices whose settings changed (or came or went) and
/// the equalizers (device, id) among them.
pub fn changes(old: &View, new: &View) -> (Vec<String>, Vec<(String, String)>) {
    let settings = |v: &View, d: &str| v.get(d).map_or(Value::Null, |e| e["settings"].clone());
    let mut devices: Vec<String> = old.keys().chain(new.keys()).cloned().collect();
    devices.sort();
    devices.dedup();
    let (mut changed, mut eqs) = (vec![], vec![]);
    for d in devices {
        if settings(old, &d) == settings(new, &d) {
            continue;
        }
        let one = |v: &View| list_equalizers(v).into_iter().filter(|e| e.0 == d).collect::<Vec<_>>();
        let (before, after) = (one(old), one(new));
        for (_, id, ..) in after.iter().chain(&before) {
            let at = |v: &View| setting(v, &d, id).ok().cloned();
            if at(old) != at(new) && !eqs.contains(&(d.clone(), id.clone())) {
                eqs.push((d.clone(), id.clone()));
            }
        }
        changed.push(d);
    }
    (changed, eqs)
}

// ---- the objects ------------------------------------------------------------------------------

struct Devices(Arc<Shared>);

#[interface(name = "org.neorgb.NeoRGB1.Devices")]
impl Devices {
    #[zbus(property)]
    fn api_version(&self) -> u32 {
        API_VERSION
    }

    fn list_devices(&self) -> Vec<(String, String, String)> {
        list_devices(&self.0.settings.view())
    }

    fn get_settings(&self, device: &str) -> Result<String> {
        settings_json(&self.0.settings.view(), device)
    }

    fn set_setting(&self, device: &str, id: &str, value_json: &str) -> Result<()> {
        let value = serde_json::from_str(value_json).map_err(|e| Error::InvalidValue(format!("Not JSON: {e}")))?;
        set(&self.0, device, id, &[], value)
    }
}

struct Equalizers(Arc<Shared>);

#[interface(name = "org.neorgb.NeoRGB1.Equalizers")]
impl Equalizers {
    fn list(&self) -> Vec<(String, String, String, String)> {
        list_equalizers(&self.0.settings.view())
    }

    fn get(&self, device: &str, id: &str) -> Result<String> {
        equalizer_json(&self.0.settings.view(), device, id)
    }

    fn set_bands(&self, device: &str, id: &str, bands: Vec<(f64, f64, f64, String)>) -> Result<()> {
        set(&self.0, device, id, &["parametric_eq"], bands_value(&bands))
    }

    fn set_gains(&self, device: &str, id: &str, gains: Vec<f64>) -> Result<()> {
        set(&self.0, device, id, &["equalizer"], gains_value(&gains))
    }
}

// ---- the service ------------------------------------------------------------------------------

/// Take the name on the bus `bus` builds and serve the objects.
fn connect(shared: &Arc<Shared>, bus: zbus::Result<Builder<'static>>) -> zbus::Result<Connection> {
    bus?.name(NAME)?.serve_at(PATH, Devices(shared.clone()))?.serve_at(PATH, Equalizers(shared.clone()))?.build()
}

/// Tell what changed between two views.
fn announce(bus: &Connection, old: &View, new: &View) -> zbus::Result<()> {
    let (devices, eqs) = changes(old, new);
    for d in &devices {
        bus.emit_signal(None::<&str>, PATH, DEVICES, "SettingsChanged", &(d,))?;
    }
    for (d, id) in &eqs {
        bus.emit_signal(None::<&str>, PATH, EQUALIZERS, "Changed", &(d, id))?;
    }
    Ok(())
}

/// Serve until the service stops.  No lock is held while the bus is spoken to.
pub fn serve(shared: &Arc<Shared>, bus: zbus::Result<Builder<'static>>) {
    let bus = match connect(shared, bus) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("WARNING the D-Bus API ({NAME}) is not available: {e}");
            return;
        }
    };
    eprintln!("INFO D-Bus API on {NAME}");
    let (mut seen, mut known) = (View::new(), None);
    while !shared.stopping() {
        // the version first: news that comes while we look makes the next round look again
        let now = shared.settings.version();
        if known != Some(now) {
            known = Some(now);
            let view = shared.settings.view();
            if let Err(e) = announce(&bus, &seen, &view) {
                eprintln!("WARNING D-Bus signals: {e}");
            }
            seen = view;
        }
        std::thread::sleep(WATCH_EVERY);
    }
}

/// Start the service in a thread of its own, on the session bus.
pub fn start(shared: &Arc<Shared>) -> std::thread::JoinHandle<()> {
    let shared = shared.clone();
    std::thread::spawn(move || serve(&shared, Builder::session()))
}

#[cfg(test)]
mod tests;
