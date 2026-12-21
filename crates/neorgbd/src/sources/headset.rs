//! HeadsetControl: what headsets store themselves (sidetone, equalizer, lights, noise
//! cancelling ...), through HeadsetControl's own library (`headsetcontrol-sys`).  Nothing is sent
//! that the library does not send itself; what it offers is mapped here, setting by setting.
//!
//! Care for the hardware:
//! - Nothing is sent that the user did not ask for, except reading.
//! - The library opens a headset for each question and closes it again with the `Discovery`
//!   that made it: a headset that keeps sending status reports must not leave stale ones in
//!   an open handle.  So no handle is kept; each command finds the headset anew.
//! - Everything read is cached.  A headset is read when found and then every few minutes (the
//!   battery).  What a headset cannot be asked for (most settings) is `"keep": true`: the last
//!   value set is remembered, and set again when the service starts.
//! - A headset that does not answer (a wireless one that is switched off) ends the round; the
//!   next try comes later and later.  Each command holds the lock of the USB device for itself.
//!
//! Only one headset of each model is driven: the library cannot tell two of a kind apart.

use super::{Found, Source, Usb, text, usb_device};
use crate::watch;
use headsetcontrol_sys as hsc;
use hsc::{Battery, ChatMix, EqualizerInfo, Error, ParametricBand, ParametricInfo, SidetoneMode, cap};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

const KIND: &str = "headset";
/// How often what can be read is read again.
const BATTERY_EVERY: Duration = Duration::from_secs(5 * 60);
/// A headset that does not answer is tried again after this, then twice as long, up to the limit.
const RETRY_FIRST: Duration = Duration::from_secs(60);
const RETRY_LIMIT: Duration = Duration::from_secs(10 * 60);
/// How long the library waits for an answer; its default is five seconds.
const TIMEOUT_MS: i32 = 2000;

const STATUS: &str = text("Status");
const SOUND: &str = text("Sound");
const MICROPHONE: &str = text("Microphone");
const EQUALIZER: &str = text("Equalizer");
const LIGHTS: &str = text("Light of the headset");
const POWER: &str = text("Power");
const NOISE: &str = text("Noise cancelling");

// ---- what a headset can do --------------------------------------------------------------------

/// What does not change while a headset is plugged in: what it can do and how its equalizers
/// are laid out.
#[derive(Clone, Debug)]
struct Layout {
    caps: u32,
    readable: u32,
    sidetone: SidetoneMode,
    presets: Vec<String>,
    eq: Option<EqualizerInfo>,
    para: Option<ParametricInfo>,
}

impl Layout {
    fn has(&self, c: u32) -> bool {
        self.caps & (1 << c) != 0
    }

    fn can_read(&self, c: u32) -> bool {
        self.has(c) && self.readable & (1 << c) != 0
    }

    /// The custom equalizer, if the headset says how many bands it has.
    fn eq(&self) -> Option<EqualizerInfo> {
        self.eq.filter(|e| self.has(cap::EQUALIZER) && e.bands > 0)
    }

    fn para(&self) -> Option<ParametricInfo> {
        self.para.filter(|p| self.has(cap::PARAMETRIC_EQUALIZER) && p.bands > 0)
    }
}

/// What was read or set last.
#[derive(Default, Debug)]
struct State {
    battery: Option<Battery>,
    chatmix: Option<ChatMix>,
    mic_muted: Option<bool>,
    mic_attached: Option<bool>,
    /// Setting id -> value, as read or as last set.
    values: BTreeMap<String, Value>,
}

/// One thing to read.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Read {
    Battery,
    ChatMix,
    MicMuted,
    MicAttached,
    Sidetone,
    Volume,
    Preset,
    NoiseFilter,
}

/// The reads for a headset, status first.
fn reads(l: &Layout) -> Vec<Read> {
    let all = [
        (cap::BATTERY_STATUS, Read::Battery, true),
        (cap::CHATMIX_STATUS, Read::ChatMix, true),
        (cap::MICROPHONE_MUTE_STATUS, Read::MicMuted, true),
        (cap::MICROPHONE_ATTACHMENT_STATUS, Read::MicAttached, true),
        (cap::SIDETONE, Read::Sidetone, false),
        (cap::HEADSET_VOLUME, Read::Volume, false),
        (cap::EQUALIZER_PRESET, Read::Preset, false),
        (cap::NOISE_FILTER, Read::NoiseFilter, false),
    ];
    // the status ones are read by nature; a setting only if the headset can say it
    all.iter().filter(|(c, _, info)| if *info { l.has(*c) } else { l.can_read(*c) }).map(|(_, r, _)| *r).collect()
}

/// What one read brought.
#[derive(Debug, PartialEq)]
enum Update {
    Battery(Battery),
    ChatMix(ChatMix),
    MicMuted(bool),
    MicAttached(bool),
    Value(&'static str, Value),
}

fn read(h: &hsc::Headset, l: &Layout, r: Read) -> Result<Update, Error> {
    Ok(match r {
        Read::Battery => Update::Battery(h.battery()?),
        Read::ChatMix => Update::ChatMix(h.chatmix()?),
        Read::MicMuted => Update::MicMuted(h.mic_muted()?),
        Read::MicAttached => Update::MicAttached(h.mic_attached()?),
        Read::Sidetone => {
            let v = h.sidetone()?.value;
            Update::Value("sidetone", if l.sidetone == SidetoneMode::OnOff { json!(v > 0) } else { json!(v) })
        }
        Read::Volume => Update::Value("volume", json!(h.headset_volume()?.value)),
        Read::Preset => Update::Value("eq_preset", json!(h.equalizer_preset()?)),
        Read::NoiseFilter => Update::Value("noise_filter", json!(h.noise_filter()?)),
    })
}

impl State {
    fn absorb(&mut self, u: Update) {
        match u {
            Update::Battery(b) => self.battery = Some(b).filter(|b| b.available),
            Update::ChatMix(c) => self.chatmix = Some(c),
            Update::MicMuted(m) => self.mic_muted = Some(m),
            Update::MicAttached(a) => self.mic_attached = Some(a),
            Update::Value(id, v) => {
                self.values.insert(id.into(), v);
            }
        }
    }
}

// ---- the settings -----------------------------------------------------------------------------

fn yes_no(on: bool) -> &'static str {
    if on { text("Yes") } else { text("No") }
}

/// A float as the app gets it: no digits that only come from the float.
fn round3(v: f32) -> f64 {
    (f64::from(v) * 1000.0).round() / 1000.0
}

/// The filter types of the library, in its order, with the names of the contract.
const FILTERS: [(i32, &str); 6] = [
    (hsc::filter::LOW_SHELF, "low_shelf"),
    (hsc::filter::LOW_PASS, "lowpass"),
    (hsc::filter::PEAKING, "peaking"),
    (hsc::filter::HIGH_PASS, "highpass"),
    (hsc::filter::HIGH_SHELF, "high_shelf"),
    (hsc::filter::NOTCH, "notch"),
];

/// The names of the filter types the headset has; a headset that says nothing has peaking ones.
fn filter_names(i: &ParametricInfo) -> Vec<&'static str> {
    let has = |t: i32| i.filter_types == 0 && t == hsc::filter::PEAKING || i.filter_types & (1 << t) != 0;
    FILTERS.iter().filter(|(t, _)| has(*t)).map(|(_, n)| *n).collect()
}

/// The highest Q: a headset that gives none may take any.
fn q_max(i: &ParametricInfo) -> f64 {
    if i.q_max > 0.0 { f64::from(i.q_max) } else { f64::from(i.q_min).max(10.0) }
}

/// The bands of the parametric equalizer as long as nobody set them: spread evenly over the
/// octaves of the range, no gain, Q 0.707, a peaking filter (or the first type the headset has).
fn default_bands(i: &ParametricInfo) -> Vec<Value> {
    let n = i.bands;
    let low = f64::from(i.freq_min.max(1));
    let high = f64::from(i.freq_max).max(low + 1.0);
    let ratio = high / low;
    let q = 0.707f64.clamp(f64::from(i.q_min), q_max(i).max(f64::from(i.q_min)));
    let gain = 0.0f64.clamp(f64::from(i.gain_min), f64::from(i.gain_max).max(f64::from(i.gain_min)));
    let names = filter_names(i);
    let kind = if names.contains(&"peaking") { "peaking" } else { names.first().copied().unwrap_or("peaking") };
    (0..n)
        .map(|k| {
            let f = low * ratio.powf((k as f64 + 0.5) / n as f64);
            // two significant digits
            let unit = 10f64.powf(f.log10().floor() - 1.0);
            let f = ((f / unit).round() * unit).clamp(low, high);
            json!({"freq": f, "gain": gain, "q": round3(q as f32), "filter": kind})
        })
        .collect()
}

fn setting(id: &str, name: &str, group: &str, ty: &str, value: Value) -> Value {
    json!({"id": id, "name": name, "group": group, "type": ty, "value": value})
}

/// A setting the headset takes but cannot always say: shown as the last value set here.
fn kept(mut s: Value, keep: bool) -> Value {
    if keep {
        s["keep"] = json!(true);
    }
    s
}

fn settings(l: &Layout, s: &State) -> Vec<Value> {
    let mut out = vec![];
    let value = |id: &str| s.values.get(id).cloned().unwrap_or(Value::Null);
    let keep = |c: u32| !l.can_read(c);
    let number = |id: &str, name: &str, group: &str, (min, max): (f64, f64), unit: &str, c: u32| {
        let mut n = setting(id, name, group, "number", s.values.get(id).cloned().unwrap_or(json!(min)));
        (n["min"], n["max"], n["step"]) = (json!(min), json!(max), json!(1));
        if !unit.is_empty() {
            n["unit"] = json!(unit);
        }
        kept(n, keep(c))
    };
    let choice = |id: &str, name: &str, group: &str, options: &[(i64, &str)], c: u32| {
        let options: Vec<_> = options.iter().map(|(v, n)| json!({"value": v, "name": n})).collect();
        let mut n = setting(id, name, group, "choice", value(id));
        n["options"] = json!(options);
        kept(n, keep(c))
    };
    let switch =
        |id: &str, name: &str, group: &str, c: u32| kept(setting(id, name, group, "switch", value(id)), keep(c));
    let info = |id: &str, name: &str, group: &str, v: Value, unit: &str| {
        let mut n = setting(id, name, group, "info", v);
        if !unit.is_empty() {
            n["unit"] = json!(unit);
        }
        n
    };

    // status: the battery goes under these ids, so that the app shows it with the others
    if let Some(b) = s.battery.filter(|_| l.has(cap::BATTERY_STATUS)) {
        if let Some(p) = b.percent {
            out.push(info("battery", text("Battery"), STATUS, json!(p), "%"));
        }
        out.push(info("charging", text("Charging"), STATUS, json!(yes_no(b.charging)), ""));
    }
    if let Some(c) = s.chatmix.filter(|_| l.has(cap::CHATMIX_STATUS)) {
        let v = format!("{} / {}", c.game_percent, c.chat_percent);
        out.push(info("chatmix", text("Chat mix (game / chat)"), STATUS, json!(v), "%"));
    }
    if let Some(m) = s.mic_muted.filter(|_| l.has(cap::MICROPHONE_MUTE_STATUS)) {
        out.push(info("mic_muted", text("Microphone muted"), STATUS, json!(yes_no(m)), ""));
    }
    if let Some(a) = s.mic_attached.filter(|_| l.has(cap::MICROPHONE_ATTACHMENT_STATUS)) {
        out.push(info("mic_attached", text("Boom microphone attached"), STATUS, json!(yes_no(a)), ""));
    }

    if l.has(cap::SIDETONE) {
        let name = text("Sidetone");
        if l.sidetone == SidetoneMode::OnOff {
            out.push(switch("sidetone", name, SOUND, cap::SIDETONE));
        } else {
            out.push(number("sidetone", name, SOUND, (0.0, 128.0), "", cap::SIDETONE));
        }
    }
    if l.has(cap::HEADSET_VOLUME) {
        out.push(number("volume", text("Headset volume"), SOUND, (0.0, 128.0), "", cap::HEADSET_VOLUME));
    }
    if l.has(cap::VOLUME_LIMITER) {
        out.push(switch("volume_limiter", text("Volume limiter"), SOUND, cap::VOLUME_LIMITER));
    }
    if l.has(cap::BT_CALL_VOLUME) {
        out.push(number("bt_call_volume", text("Bluetooth call volume"), SOUND, (0.0, 100.0), "", cap::BT_CALL_VOLUME));
    }
    for (id, name, sound) in
        [("notify0", text("Play notification sound 1"), 0), ("notify1", text("Play notification sound 2"), 1)]
    {
        if l.has(cap::NOTIFICATION_SOUND) {
            let mut a = setting(id, name, SOUND, "action", Value::Null);
            a["sound"] = json!(sound);
            out.push(a);
        }
    }

    if l.has(cap::EQUALIZER_PRESET) && !l.presets.is_empty() {
        let options: Vec<_> = l
            .presets
            .iter()
            .enumerate()
            .map(|(i, n)| json!({"value": i, "name": if n.is_empty() { format!("{}", i + 1) } else { n.clone() }}))
            .collect();
        let mut p = setting("eq_preset", text("Equalizer preset"), EQUALIZER, "choice", value("eq_preset"));
        p["options"] = json!(options);
        out.push(kept(p, keep(cap::EQUALIZER_PRESET)));
    }
    if let Some(e) = l.eq() {
        let flat = json!(vec![e.baseline; e.bands]);
        let bands: Vec<_> = (1..=e.bands).map(|i| i.to_string()).collect();
        let mut q = setting(
            "equalizer",
            text("Equalizer"),
            EQUALIZER,
            "equalizer",
            s.values.get("equalizer").cloned().unwrap_or_else(|| flat.clone()),
        );
        q["default"] = flat;
        (q["bands"], q["min"], q["max"], q["step"]) =
            (json!(bands), json!(e.min), json!(e.max), json!(round3(e.step.max(0.0)).max(0.1)));
        out.push(kept(q, true));
    }
    if let Some(p) = l.para() {
        // before the equalizer: set again at start, it decides what the curve after it sends
        let on = eq_on(s);
        let mut t = setting("eq_enabled", text("Equalizer on"), EQUALIZER, "switch", json!(on));
        t["part_of"] = json!("parametric_eq");
        out.push(kept(t, true));
        let step = if p.gain_step > 0.0 { p.gain_step } else { 0.5 };
        let mut q = setting(
            "parametric_eq",
            text("Equalizer"),
            EQUALIZER,
            "parametric_eq",
            s.values.get("parametric_eq").cloned().unwrap_or_else(|| json!(default_bands(&p))),
        );
        q["bands"] = json!(p.bands);
        q["freq"] = json!([p.freq_min, p.freq_max]);
        q["gain"] = json!([round3(p.gain_min), round3(p.gain_max), round3(step)]);
        q["q"] = json!([round3(p.q_min), round3(q_max(&p) as f32)]);
        q["filters"] = json!(filter_names(&p));
        (q["toggle"], q["on"], q["default"]) = (json!("eq_enabled"), json!(on), json!(default_bands(&p)));
        out.push(kept(q, true));
    }

    if l.has(cap::MICROPHONE_VOLUME) {
        out.push(number("mic_volume", text("Microphone volume"), MICROPHONE, (0.0, 128.0), "", cap::MICROPHONE_VOLUME));
    }
    if l.has(cap::NOISE_FILTER) {
        let options = [(0, text("Off")), (1, text("Low")), (2, text("High"))];
        out.push(choice("noise_filter", text("Noise filter"), MICROPHONE, &options, cap::NOISE_FILTER));
    }
    if l.has(cap::ROTATE_TO_MUTE) {
        out.push(switch(
            "rotate_to_mute",
            text("Mute when the microphone arm is raised"),
            MICROPHONE,
            cap::ROTATE_TO_MUTE,
        ));
    }
    if l.has(cap::MICROPHONE_MUTE_LED_BRIGHTNESS) {
        let n = number(
            "mic_led",
            text("Mute light brightness"),
            MICROPHONE,
            (0.0, 3.0),
            "",
            cap::MICROPHONE_MUTE_LED_BRIGHTNESS,
        );
        out.push(n);
    }

    if l.has(cap::LIGHTS) {
        let mut n = switch("lights", text("Lights"), LIGHTS, cap::LIGHTS);
        n["light"] = json!(true);
        out.push(n);
    }
    if l.has(cap::LIGHT_COLOR) {
        let mut n =
            kept(setting("light_color", text("Colour"), LIGHTS, "color", value("light_color")), keep(cap::LIGHT_COLOR));
        n["light"] = json!(true);
        out.push(n);
    }
    if l.has(cap::VOICE_PROMPTS) {
        out.push(switch("voice_prompts", text("Voice prompts"), SOUND, cap::VOICE_PROMPTS));
    }

    if l.has(cap::ANC) {
        let options = [(0, text("Off")), (1, text("Noise cancelling")), (2, text("Ambient sound"))];
        out.push(choice("anc", text("Mode"), NOISE, &options, cap::ANC));
    }
    if l.has(cap::ANC_STARTUP_MODE) {
        let options = [
            (0, text("Off")),
            (1, text("Noise cancelling")),
            (2, text("Ambient sound")),
            (3, text("As when switched off")),
        ];
        out.push(choice("anc_startup", text("Mode when switched on"), NOISE, &options, cap::ANC_STARTUP_MODE));
    }
    if l.has(cap::ANC_BUTTON_MODES) {
        out.push(switch("anc_button_off", text("Button: off"), NOISE, cap::ANC_BUTTON_MODES));
        out.push(switch("anc_button_anc", text("Button: noise cancelling"), NOISE, cap::ANC_BUTTON_MODES));
        out.push(switch("anc_button_ambient", text("Button: ambient sound"), NOISE, cap::ANC_BUTTON_MODES));
    }

    if l.has(cap::INACTIVE_TIME) {
        out.push(number(
            "inactive_time",
            text("Switch off after (0 = never)"),
            POWER,
            (0.0, 90.0),
            "min",
            cap::INACTIVE_TIME,
        ));
    }
    if l.has(cap::BT_WHEN_POWERED_ON) {
        out.push(switch("bt_power", text("Bluetooth when switched on"), POWER, cap::BT_WHEN_POWERED_ON));
    }
    out
}

// ---- changes ----------------------------------------------------------------------------------

/// One call of the library.
#[derive(Debug, PartialEq)]
enum Action {
    Sidetone(u8),
    VolumeLimiter(bool),
    HeadsetVolume(u8),
    Preset(u8),
    Equalizer(Vec<f32>),
    Parametric(Vec<ParametricBand>),
    MicVolume(u8),
    MicLed(u8),
    NoiseFilter(u8),
    RotateToMute(bool),
    Lights(bool),
    LightColor(u8, u8, u8),
    VoicePrompts(bool),
    Notify(u8),
    InactiveTime(u8),
    BtPower(bool),
    BtCallVolume(u8),
    Anc(u8),
    AncStartup(u8),
    AncButtons(hsc::AncButtonModes),
}

fn refuse<T>() -> Result<T, String> {
    Err(text("The value does not fit this setting").into())
}

fn whole(v: &Value, lo: i64, hi: i64) -> Result<u8, String> {
    match v.as_i64().or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)) {
        Some(n) if (lo..=hi).contains(&n) => Ok(n as u8),
        _ => refuse(),
    }
}

fn flag(v: &Value) -> Result<bool, String> {
    v.as_bool().map_or_else(refuse, Ok)
}

fn numbers(v: &Value, count: usize, lo: f64, hi: f64) -> Result<Vec<f32>, String> {
    let list = v.as_array().filter(|l| l.len() == count).map_or_else(refuse, Ok)?;
    list.iter()
        .map(|n| n.as_f64().filter(|n| (lo..=hi).contains(n)).map(|n| n as f32).map_or_else(refuse, Ok))
        .collect()
}

fn colour(v: &Value) -> Result<(u8, u8, u8), String> {
    let hex = v.as_str().filter(|c| c.len() == 7 && c.starts_with('#')).map_or_else(refuse, Ok)?;
    let part = |i: usize| {
        u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| text("The value does not fit this setting").to_string())
    };
    Ok((part(1)?, part(3)?, part(5)?))
}

/// The bands of the library from the objects of the contract: every field in its range, the
/// gain on the headset's step, the filter one the headset has.
fn para_bands(p: &ParametricInfo, v: &Value) -> Result<Vec<ParametricBand>, String> {
    let list = v.as_array().filter(|l| l.len() == p.bands).map_or_else(refuse, Ok)?;
    let names = filter_names(p);
    let num =
        |b: &Value, k: &str, lo: f64, hi: f64| b[k].as_f64().filter(|n| (lo..=hi).contains(n)).map_or_else(refuse, Ok);
    list.iter()
        .map(|b| {
            let freq = num(b, "freq", f64::from(p.freq_min), f64::from(p.freq_max))?;
            let mut gain = num(b, "gain", f64::from(p.gain_min), f64::from(p.gain_max))?;
            let q = num(b, "q", f64::from(p.q_min), q_max(p))?;
            let name = b["filter"].as_str().filter(|n| names.contains(n)).map_or_else(refuse, Ok)?;
            if p.gain_step > 0.0 {
                let step = f64::from(p.gain_step);
                gain = ((gain / step).round() * step).clamp(f64::from(p.gain_min), f64::from(p.gain_max));
            }
            let kind = FILTERS.iter().find(|(_, n)| *n == name).map_or(hsc::filter::PEAKING, |(t, _)| *t);
            Ok(ParametricBand { frequency: freq as f32, gain: gain as f32, q_factor: q as f32, kind })
        })
        .collect()
}

/// Whether the parametric equalizer is on.  Off, the headset gets the bands without gain and the
/// curve stays here, for when it is switched on again.
fn eq_on(s: &State) -> bool {
    s.values.get("eq_enabled").and_then(Value::as_bool).unwrap_or(true)
}

fn switched(mut bands: Vec<ParametricBand>, on: bool) -> Vec<ParametricBand> {
    if !on {
        bands.iter_mut().for_each(|b| b.gain = 0.0);
    }
    bands
}

/// The call that makes `id` take `value`.
fn plan(l: &Layout, s: &State, id: &str, value: &Value) -> Result<Action, String> {
    let need = |c: u32| if l.has(c) { Ok(()) } else { Err(text("There is no such setting").to_string()) };
    Ok(match id {
        "sidetone" => {
            need(cap::SIDETONE)?;
            if l.sidetone == SidetoneMode::OnOff {
                // zero is off, all else is on
                Action::Sidetone(if flag(value)? { 128 } else { 0 })
            } else {
                Action::Sidetone(whole(value, 0, 128)?)
            }
        }
        "volume" => {
            need(cap::HEADSET_VOLUME)?;
            Action::HeadsetVolume(whole(value, 0, 128)?)
        }
        "volume_limiter" => {
            need(cap::VOLUME_LIMITER)?;
            Action::VolumeLimiter(flag(value)?)
        }
        "bt_call_volume" => {
            need(cap::BT_CALL_VOLUME)?;
            Action::BtCallVolume(whole(value, 0, 100)?)
        }
        "notify0" | "notify1" => {
            need(cap::NOTIFICATION_SOUND)?;
            Action::Notify(u8::from(id == "notify1"))
        }
        "eq_preset" => {
            need(cap::EQUALIZER_PRESET)?;
            Action::Preset(whole(value, 0, l.presets.len().saturating_sub(1) as i64)?)
        }
        "equalizer" => {
            let e = l.eq().ok_or(text("There is no such setting"))?;
            Action::Equalizer(numbers(value, e.bands, f64::from(e.min), f64::from(e.max))?)
        }
        "parametric_eq" => {
            let p = l.para().ok_or(text("There is no such setting"))?;
            Action::Parametric(switched(para_bands(&p, value)?, eq_on(s)))
        }
        "eq_enabled" => {
            let p = l.para().ok_or(text("There is no such setting"))?;
            let curve = s.values.get("parametric_eq").cloned().unwrap_or_else(|| json!(default_bands(&p)));
            Action::Parametric(switched(para_bands(&p, &curve)?, flag(value)?))
        }
        "mic_volume" => {
            need(cap::MICROPHONE_VOLUME)?;
            Action::MicVolume(whole(value, 0, 128)?)
        }
        "mic_led" => {
            need(cap::MICROPHONE_MUTE_LED_BRIGHTNESS)?;
            Action::MicLed(whole(value, 0, 3)?)
        }
        "noise_filter" => {
            need(cap::NOISE_FILTER)?;
            Action::NoiseFilter(whole(value, 0, 2)?)
        }
        "rotate_to_mute" => {
            need(cap::ROTATE_TO_MUTE)?;
            Action::RotateToMute(flag(value)?)
        }
        "lights" => {
            need(cap::LIGHTS)?;
            Action::Lights(flag(value)?)
        }
        "light_color" => {
            need(cap::LIGHT_COLOR)?;
            let (r, g, b) = colour(value)?;
            Action::LightColor(r, g, b)
        }
        "voice_prompts" => {
            need(cap::VOICE_PROMPTS)?;
            Action::VoicePrompts(flag(value)?)
        }
        "inactive_time" => {
            need(cap::INACTIVE_TIME)?;
            Action::InactiveTime(whole(value, 0, 90)?)
        }
        "bt_power" => {
            need(cap::BT_WHEN_POWERED_ON)?;
            Action::BtPower(flag(value)?)
        }
        "anc" => {
            need(cap::ANC)?;
            Action::Anc(whole(value, 0, 2)?)
        }
        "anc_startup" => {
            need(cap::ANC_STARTUP_MODE)?;
            Action::AncStartup(whole(value, 0, 3)?)
        }
        "anc_button_off" | "anc_button_anc" | "anc_button_ambient" => {
            need(cap::ANC_BUTTON_MODES)?;
            // the library sets all three together: the others stay as last set here, on at first
            let now = |k: &str| {
                if k == id { flag(value) } else { Ok(s.values.get(k).and_then(Value::as_bool).unwrap_or(true)) }
            };
            let modes = hsc::AncButtonModes {
                off: now("anc_button_off")?,
                anc: now("anc_button_anc")?,
                ambient: now("anc_button_ambient")?,
            };
            if !(modes.off || modes.anc || modes.ambient) {
                return Err(text("One mode must stay on").into());
            }
            Action::AncButtons(modes)
        }
        _ => return Err(text("There is no such setting").into()),
    })
}

fn apply(h: &hsc::Headset, a: &Action) -> Result<(), Error> {
    match a {
        Action::Sidetone(v) => h.set_sidetone(*v),
        Action::VolumeLimiter(v) => h.set_volume_limiter(*v),
        Action::HeadsetVolume(v) => h.set_headset_volume(*v),
        Action::Preset(v) => h.set_equalizer_preset(*v),
        Action::Equalizer(b) => h.set_equalizer(b),
        Action::Parametric(b) => h.set_parametric_equalizer(b),
        Action::MicVolume(v) => h.set_mic_volume(*v),
        Action::MicLed(v) => h.set_mic_mute_led_brightness(*v),
        Action::NoiseFilter(v) => h.set_noise_filter(*v),
        Action::RotateToMute(v) => h.set_rotate_to_mute(*v),
        Action::Lights(v) => h.set_lights(*v),
        Action::LightColor(r, g, b) => h.set_light_color(*r, *g, *b),
        Action::VoicePrompts(v) => h.set_voice_prompts(*v),
        Action::Notify(v) => h.play_notification_sound(*v),
        Action::InactiveTime(v) => h.set_inactive_time(*v),
        Action::BtPower(v) => h.set_bluetooth_when_powered_on(*v),
        Action::BtCallVolume(v) => h.set_bluetooth_call_volume(*v),
        Action::Anc(v) => h.set_anc(*v),
        Action::AncStartup(v) => h.set_anc_startup_mode(*v),
        Action::AncButtons(m) => h.set_anc_button_modes(*m),
    }
}

fn error_text(e: Error) -> &'static str {
    match e {
        Error::NotSupported => text("The headset does not support this"),
        Error::Offline => text("The headset is switched off or out of reach"),
        Error::Timeout => text("The headset did not answer"),
        Error::Hid => text("Talking to the headset failed"),
        Error::InvalidParameter => text("The headset does not take this value"),
        Error::Failed => text("The headset reported an error"),
    }
}

/// What the cache holds after a change that went through.
fn remember(l: &Layout, s: &mut State, id: &str, value: &Value) {
    if matches!(id, "notify0" | "notify1") {
        return;
    }
    s.values.insert(id.into(), value.clone());
    // a colour switches the lights on
    if id == "light_color" && l.has(cap::LIGHTS) {
        s.values.insert("lights".into(), json!(true));
    }
}

// ---- finding and reading ----------------------------------------------------------------------

/// Why a headset cannot be used now.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Fail {
    /// No answer: switched off, out of reach, busy.
    Silent,
    Denied,
    Gone,
}

struct Trouble {
    fail: Fail,
    tries: u32,
    next: Instant,
}

fn problem_text(f: Fail) -> &'static str {
    match f {
        Fail::Denied => {
            text("No permission to use the device. Log in at this computer, or install NeoRGB's udev rules.")
        }
        Fail::Gone => text("The device is not connected."),
        Fail::Silent => text("The headset does not answer. A wireless headset may be switched off."),
    }
}

struct Dev {
    node: String,
    place: String,
    ids: String,
    name: String,
    vid: u16,
    pid: u16,
    layout: Layout,
    state: State,
    read: Option<Instant>,
    trouble: Option<Trouble>,
}

/// The ids HeadsetControl supports, asked once.
fn supported() -> &'static HashSet<(u16, u16)> {
    static IDS: std::sync::OnceLock<HashSet<(u16, u16)>> = std::sync::OnceLock::new();
    IDS.get_or_init(|| hsc::supported_ids().iter().map(|d| (d.vendor, d.product)).collect())
}

/// `(vendor, product)` of the kernel's `0003:0000046D:00000B1C`.
fn hid_ids(id: &str) -> Option<(u16, u16)> {
    let mut part = id.split(':').skip(1).map(|h| u32::from_str_radix(h, 16).ok());
    let (v, p) = (part.next()??, part.next()??);
    Some((u16::try_from(v).ok()?, u16::try_from(p).ok()?))
}

/// The USB interface of a node from its place: `.../1-2:1.3/0003:...` is 3.
fn interface_of(place: &str) -> u32 {
    let intf = place.rsplit('/').nth(1).unwrap_or("");
    intf.rsplit_once('.').and_then(|(_, n)| n.parse().ok()).unwrap_or(0)
}

fn openable(node: &str) -> bool {
    let Ok(path) = std::ffi::CString::new(format!("/dev/{node}")) else { return false };
    // SAFETY: a valid C string; access() only looks at the permissions
    unsafe { libc::access(path.as_ptr(), libc::R_OK | libc::W_OK) == 0 }
}

/// Run `f` on the headset with these ids, found anew; `None` if it is not there.  The headset
/// is closed again when this returns.
fn with_headset<T>(vid: u16, pid: u16, f: impl FnOnce(&hsc::Headset) -> T) -> Option<T> {
    let found = hsc::Discovery::new();
    let all = found.headsets();
    let h = all.iter().find(|h| h.vendor_id() == vid && h.product_id() == pid)?;
    Some(f(h))
}

/// Run `f` while holding the lock of the USB device at `place`.
fn with_lock<T>(usb: Usb, place: &str, f: impl FnOnce() -> T) -> T {
    let (mut f, mut out) = (Some(f), None);
    usb(place, &mut || out = f.take().map(|f| f()));
    out.expect("the lock runs the command")
}

fn layout_of(h: &hsc::Headset) -> Layout {
    // none of this talks to the headset
    Layout {
        caps: h.capabilities(),
        readable: h.readable(),
        sidetone: h.sidetone_mode(),
        presets: h.preset_names(),
        eq: h.equalizer_info().ok(),
        para: h.parametric_info().ok(),
    }
}

pub struct Headset {
    devices: Vec<Dev>,
    /// What `describe` and `error` said last, to tell `updated` of news.
    shown: RefCell<HashMap<String, String>>,
}

pub fn start() -> Option<Box<dyn Source>> {
    hsc::set_timeout_ms(TIMEOUT_MS);
    Some(Box::new(Headset { devices: vec![], shown: RefCell::new(HashMap::new()) }))
}

impl Headset {
    fn dev(&self, node: &str) -> Option<&Dev> {
        self.devices.iter().find(|d| d.node == node)
    }

    /// Open what is new in `nodes`.  `skip` is asked before a device is touched.
    fn find(&mut self, nodes: &watch::Nodes, skip: &dyn Fn(&str, &str) -> bool) {
        // USB device -> the node on its lowest interface
        let mut found: BTreeMap<&str, (u32, &str, &str, u16, u16)> = BTreeMap::new();
        for (node, (place, id)) in nodes {
            let Some((vid, pid)) = hid_ids(id).filter(|i| supported().contains(i)) else { continue };
            let at = (interface_of(place), node.as_str());
            let entry = found.entry(usb_device(place)).or_insert((at.0, at.1, place, vid, pid));
            if at < (entry.0, entry.1) {
                *entry = (at.0, at.1, place, vid, pid);
            }
        }
        for (usb, (_, node, place, vid, pid)) in found {
            // the library cannot tell two headsets of a model apart
            let known = self.devices.iter().any(|d| usb_device(&d.place) == usb || (d.vid, d.pid) == (vid, pid));
            if known || skip(node, KIND) {
                continue;
            }
            let Some((name, layout)) = with_headset(vid, pid, |h| (h.name(), layout_of(h))) else { continue };
            self.devices.push(Dev {
                node: node.into(),
                place: place.into(),
                ids: format!("{vid:04x}:{pid:04x}"),
                name,
                vid,
                pid,
                layout,
                state: State::default(),
                read: None,
                trouble: None,
            });
        }
    }

    /// Read what is due: a headset that is new, one that did not answer and may now, and all of
    /// them every few minutes.
    fn tend(&mut self, usb: Usb) {
        let now = Instant::now();
        for d in &mut self.devices {
            let due = match (&d.trouble, d.read) {
                (Some(t), _) => now >= t.next,
                (None, Some(t)) => now.duration_since(t) >= BATTERY_EVERY,
                (None, None) => true,
            };
            if due {
                round(d, usb);
            }
        }
    }
}

/// Read everything that can be read, one command at a time, each with the lock.  The first one
/// nobody answers ends the round.
fn round(d: &mut Dev, usb: Usb) {
    let place = d.place.clone();
    let mut stopped = None;
    if !openable(&d.node) {
        stopped = Some(Fail::Denied);
    } else {
        for r in reads(&d.layout) {
            let (vid, pid, layout) = (d.vid, d.pid, d.layout.clone());
            match with_lock(usb, &place, || with_headset(vid, pid, |h| read(h, &layout, r))) {
                None => {
                    stopped = Some(Fail::Gone);
                    break;
                }
                Some(Ok(u)) => d.state.absorb(u),
                Some(Err(Error::Offline | Error::Timeout | Error::Hid)) => {
                    stopped = Some(Fail::Silent);
                    break;
                }
                // this model does not say it, or says something odd: the others may still be right
                Some(Err(_)) => {}
            }
        }
    }
    d.read = Some(Instant::now());
    settle(d, stopped);
}

/// Note whether the headset answers, and when to ask again if not.
fn settle(d: &mut Dev, fail: Option<Fail>) {
    let now = Instant::now();
    d.trouble = fail.map(|fail| {
        let tries = d.trouble.as_ref().map_or(1, |t| t.tries + 1);
        let wait = RETRY_FIRST.saturating_mul(1 << (tries - 1).min(4)).min(RETRY_LIMIT);
        Trouble { fail, tries, next: now + wait }
    });
}

impl Source for Headset {
    fn name(&self) -> &'static str {
        "headsetcontrol"
    }

    fn scan(&mut self, nodes: &watch::Nodes, skip: &dyn Fn(&str, &str) -> bool) {
        self.scan_with(nodes, skip, &|_, f| f());
    }

    fn scan_with(&mut self, nodes: &watch::Nodes, skip: &dyn Fn(&str, &str) -> bool, usb: Usb) {
        self.devices.retain(|d| nodes.get(&d.node).is_some_and(|(p, _)| *p == d.place) && !skip(&d.node, KIND));
        let present: HashSet<String> = self.devices.iter().map(|d| d.node.clone()).collect();
        self.shown.borrow_mut().retain(|n, _| present.contains(n));
        self.find(nodes, skip);
        self.tend(usb);
    }

    fn woke(&mut self) {
        for d in &mut self.devices {
            // it did not answer because the computer slept
            if let Some(t) = &mut d.trouble {
                t.next = Instant::now();
            }
            d.read = None;
        }
    }

    fn forget(&mut self, node: &str) {
        self.devices.retain(|d| d.node != node);
    }

    fn devices(&self) -> Vec<Found> {
        let found = |d: &Dev| Found { node: d.node.clone(), ids: d.ids.clone(), name: d.name.clone(), kind: KIND };
        self.devices.iter().map(found).collect()
    }

    fn error(&self, node: &str) -> Option<String> {
        self.dev(node)?.trouble.as_ref().map(|t| problem_text(t.fail).to_string())
    }

    fn updated(&mut self, node: &str) -> bool {
        let Some(d) = self.dev(node) else { return false };
        let now = json!([settings(&d.layout, &d.state), self.error(node)]).to_string();
        self.shown.borrow().get(node).is_none_or(|s| *s != now)
    }

    fn describe(&self, node: &str) -> Vec<Value> {
        let Some(d) = self.dev(node) else { return vec![] };
        let s = settings(&d.layout, &d.state);
        self.shown.borrow_mut().insert(node.into(), json!([s, self.error(node)]).to_string());
        s
    }

    fn note(&self) -> Option<&'static str> {
        Some(text(
            "Sent to the headset. What it cannot say is remembered by NeoRGB and sent again at start. NeoRGB makes a backup before the first change.",
        ))
    }

    fn change(&mut self, node: &str, id: &str, value: &Value) -> Result<(), String> {
        let d = self.devices.iter_mut().find(|d| d.node == node).ok_or(text("The headset is gone"))?;
        let action = plan(&d.layout, &d.state, id, value)?;
        // the lock of the USB device is held by the caller for the whole change
        match with_headset(d.vid, d.pid, |h| apply(h, &action)) {
            None => return Err(text("The headset is gone").into()),
            Some(Err(e)) => return Err(error_text(e).into()),
            Some(Ok(())) => {}
        }
        remember(&d.layout, &mut d.state, id, value);
        Ok(())
    }

    fn backup(&self, node: &str) -> Value {
        let Some(d) = self.dev(node) else { return Value::Null };
        // the headsets say little of what they hold: this is what we know
        json!({"model": d.name, "ids": d.ids, "capabilities": d.layout.caps, "readable": d.layout.readable,
               "values": d.state.values, "battery": d.state.battery.and_then(|b| b.percent)})
    }
}

#[cfg(test)]
mod tests;
