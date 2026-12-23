//! OpenRazer: what Razer devices store themselves (DPI, polling rate, battery, indicator
//! lights ...), through OpenRazer's own drivers run in user space (`openrazer-sys`).
//!
//! Everything a driver offers is a file ("attribute") of the device.  Which settings a file
//! makes is decided by one table, [`ROWS`], by the name of the file and not by device; what only
//! some devices have (the largest DPI, the polling rates, the effects a light can do) comes from
//! the model.  Every file of every model is in the table, in [`SKIPPED`] with a reason, or a light
//! (see [`classify`]); a test fails for a new one, so an update of OpenRazer cannot lose a file
//! unnoticed.
//!
//! Key blocking and the wheel tilt are done by OpenRazer's kernel module ([`module`]); where it
//! drives a keyboard, the keyboard is put into driver mode, so that its special keys work.
//!
//! What is *not* done here: pairing receivers, and the light of devices OpenRGB drives (OpenRGB does it).  The simple light of
//! the devices OpenRGB does not drive is offered as settings ([`light_only`]).
//!
//! Care for the hardware:
//! - Nothing is sent that the user did not ask for, except reading.  The light commands write to
//!   the memory of the device, so a colour or an effect is written once per change and never
//!   again.
//! - Everything read is cached.  A device is read when found, a changed value is read back, the
//!   battery is read again every few minutes.  A sleeping wireless mouse takes up to two seconds
//!   per command to not answer: the first command that is not answered ends the round, and the
//!   next try comes later and later.
//! - Each command holds the lock of the USB device for itself only (`Device` needs it for a whole
//!   command with its answer), never for a whole scan.

mod module;

use super::{Found, Lost, Source, Usb, text, usb_device};
use crate::watch;
use openrazer_sys::{Device, Error, Fault, HidrawTransport, Kind, Model, Transport, UsbDevice, model};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

/// How often the battery is read again.
const BATTERY_EVERY: Duration = Duration::from_secs(5 * 60);
/// How often what the buttons of a headset change is read again
const LIVE_EVERY: Duration = Duration::from_secs(3);
/// The same for a headset that does not answer, because it is switched off
const LIVE_SILENT: Duration = Duration::from_secs(30);
/// What a headset's own buttons change; a new preset brings its own curve.  The charging
/// state comes along on a device that has these.
const LIVE: &[&str] = &["mic_mute", "equalizer_preset"];
/// A device that does not answer is tried again after this, then twice as long, up to the limit.
const RETRY_FIRST: Duration = Duration::from_secs(60);
const RETRY_LIMIT: Duration = Duration::from_secs(10 * 60);
/// A headset needs some seconds to find its dongle after that was plugged in: so often it is asked
/// again almost without a pause first (one try alone takes the driver most of a second).
const LINK_TRIES: u32 = 20;
const LINK_EVERY: Duration = Duration::from_millis(100);
/// A headset that just connected may name another preset before its real one: only later a new
/// preset means that somebody pressed the button.
const PRESET_SETTLED: Duration = Duration::from_secs(10);

const RAZER: u16 = 0x1532;
/// What the driver takes for the DPI of the stages.
const MAX_STAGES: usize = 5;
const NORMAL_MODE: u8 = 0x00;
const DRIVER_MODE: u8 = 0x03;
/// Lowest DPI Razer's own software offers.
const DPI_MIN: u32 = 100;

// ---- the table ---------------------------------------------------------------------------------

const POWER: &str = text("Power");
const SCROLL: &str = text("Scroll wheel");
const DONGLE: &str = text("Dongle");
const INDICATORS: &str = text("Indicator lights");
const DEVICE: &str = text("Device");
const STATUS: &str = text("Status");
const SOUND: &str = text("Sound");
const EQUALIZER: &str = text("Equalizer");

/// How a file becomes a setting and back.
#[derive(Clone, Copy)]
enum Shape {
    /// Read only: the text the driver says.
    Text,
    /// Read only: 0..255 as percent.
    Percent,
    /// Read only: 0 or 1 as "Yes" or "No".
    Charging,
    /// 0 or 1, as a number in text.
    Switch,
    /// A whole number in text, from a list.
    Choice(&'static [(i64, &'static str)]),
    /// The polling rate: a number in text, from the rates of the model.
    Rate,
    /// One DPI for both axes, in the form the model takes (see [`DpiKind`]).
    Dpi,
    /// Up to five DPI stages, binary.
    Stages,
    /// Seconds until the device sleeps, 60 to 900.
    Idle,
    /// Percent of the battery at which it warns, 5 to 25, stored as 0..255.
    Threshold,
    /// One of the three bytes of the dongle's lights.
    DongleLed(usize),
    /// Minutes until a headset turns itself off, 15 to 60, or never; in seconds in text.
    PowerOff,
    /// A level from 0 (off) to the model's highest, in text.
    Level,
    /// The bands of an equalizer: one signed byte each, in dB.
    Bands,
}

struct Row {
    attr: &'static str,
    id: &'static str,
    name: &'static str,
    /// Empty: stands alone under its own name.
    group: &'static str,
    shape: Shape,
}

const fn row(attr: &'static str, id: &'static str, name: &'static str, group: &'static str, shape: Shape) -> Row {
    Row { attr, id, name, group, shape }
}

const DONGLE_MODES: &[(i64, &str)] =
    &[(1, text("Connection")), (2, text("Battery level")), (3, text("Battery warning"))];
const DONGLE_LEDS: &[(i64, &str)] = &[
    (0, text("Off")),
    (1, text("Battery level")),
    (2, text("Connection")),
    (3, text("Polling rate")),
    (4, text("DPI")),
];
const MACRO_EFFECTS: &[(i64, &str)] = &[(0, text("Steady")), (1, text("Blinking")), (2, text("Pulsing"))];
const FN_MODES: &[(i64, &str)] = &[(0, text("F1 to F12 first")), (1, text("Media keys first"))];
const KEYSWITCH: &[(i64, &str)] = &[(0, text("Typing")), (1, text("Gaming"))];
const SCROLL_MODES: &[(i64, &str)] = &[(0, text("Notched")), (1, text("Free spinning"))];
/// What the BlackShark's `equalizer_preset` takes: the three of the device, the own curve and the
/// five of Synapse for one game each.  Their curves, read from the headset, are those Synapse
/// shows under these names (OpenRazer PR 2862).
const EQ_PRESETS: &[(i64, &str)] = &[
    (7, text("Game")),
    (8, text("Music")),
    (9, text("Movie")),
    (255, text("Custom")),
    (250, "Apex Legends"),
    (254, "Call of Duty"),
    (251, "CS:GO"),
    (253, "Fortnite"),
    (252, "Valorant"),
];
/// Those of the device itself: game, music, movie
const FIXED_PRESETS: std::ops::RangeInclusive<i64> = 7..=9;
/// The bands of the BlackShark's equalizer and the gain Synapse allows
const EQ_BANDS: &[&str] = &["31", "63", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
const EQ_LIMIT: i64 = 5;
/// The minutes a headset can turn itself off after (0: never)
const POWER_OFF_MINUTES: &[i64] = &[0, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60];

/// The settings, in the order shown.  Files that are not here are in [`SKIPPED`] or are lights.
const ROWS: &[Row] = &[
    row("poll_rate", "rate", text("Polling rate"), "", Shape::Rate),
    row("dpi", "dpi", text("DPI"), "", Shape::Dpi),
    row("dpi_stages", "dpi", text("DPI steps"), "", Shape::Stages),
    row("scroll_mode", "scroll_mode", text("Scroll mode"), SCROLL, Shape::Choice(SCROLL_MODES)),
    row("scroll_acceleration", "scroll_acceleration", text("Scroll acceleration"), SCROLL, Shape::Switch),
    row("scroll_smart_reel", "scroll_smart_reel", text("Smart reel"), SCROLL, Shape::Switch),
    row("charge_level", "battery", text("Battery"), POWER, Shape::Percent),
    row("charge_status", "charging", text("Charging"), POWER, Shape::Charging),
    row("charge_low_threshold", "low_battery", text("Low battery warning at"), POWER, Shape::Threshold),
    row("device_idle_time", "idle_time", text("Sleep after"), POWER, Shape::Idle),
    row("device_idle_time", "power_off", text("Turn off after"), POWER, Shape::PowerOff),
    row("mic_mute", "mic_muted", text("Microphone muted"), STATUS, Shape::Charging),
    row("sidetone", "sidetone", text("Sidetone"), SOUND, Shape::Level),
    row("dnd", "dnd", text("Do not disturb"), SOUND, Shape::Switch),
    row("equalizer_preset", "eq_preset", text("Equalizer preset"), EQUALIZER, Shape::Choice(EQ_PRESETS)),
    row("equalizer", "equalizer", text("Equalizer"), EQUALIZER, Shape::Bands),
    row(
        "hyperpolling_wireless_dongle_indicator_led_mode",
        "dongle_light",
        text("Dongle light"),
        DONGLE,
        Shape::Choice(DONGLE_MODES),
    ),
    row(
        "hyperpolling_wireless_dongle_multi_indicator_led_modes",
        "dongle_light_1",
        text("Dongle light 1"),
        DONGLE,
        Shape::DongleLed(0),
    ),
    row(
        "hyperpolling_wireless_dongle_multi_indicator_led_modes",
        "dongle_light_2",
        text("Dongle light 2"),
        DONGLE,
        Shape::DongleLed(1),
    ),
    row(
        "hyperpolling_wireless_dongle_multi_indicator_led_modes",
        "dongle_light_3",
        text("Dongle light 3"),
        DONGLE,
        Shape::DongleLed(2),
    ),
    row("fn_toggle", "fn_mode", text("Function keys"), "", Shape::Choice(FN_MODES)),
    row("keyswitch_optimization", "keyswitch", text("Key switch optimisation"), "", Shape::Choice(KEYSWITCH)),
    row("game_led_state", "game_light", text("Game mode light"), INDICATORS, Shape::Switch),
    row("macro_led_state", "macro_light", text("Macro light"), INDICATORS, Shape::Switch),
    row("macro_led_effect", "macro_light_effect", text("Macro light effect"), INDICATORS, Shape::Choice(MACRO_EFFECTS)),
    row("profile_led_red", "profile_light_red", text("Red profile light"), INDICATORS, Shape::Switch),
    row("profile_led_green", "profile_light_green", text("Green profile light"), INDICATORS, Shape::Switch),
    row("profile_led_blue", "profile_light_blue", text("Blue profile light"), INDICATORS, Shape::Switch),
    row("firmware_version", "firmware", text("Firmware"), DEVICE, Shape::Text),
    row("device_serial", "serial", text("Serial number"), DEVICE, Shape::Text),
];

/// Files that make no setting, and why.  Pairing is left out on purpose; the rest is not a setting of the device.
const SKIPPED: &[(&str, &str)] = &[
    ("version", "the version of the driver, not of the device"),
    ("test", "the driver's own test file"),
    ("device_type", "the name comes from the model"),
    ("hw_model", "an inner model number of the headset, nothing to show"),
    ("device_mode", "driver mode: NeoRGB switches it itself, see `drive`"),
    ("kbd_layout", "only a number; the daemon looks the name up elsewhere, nothing changes it"),
    ("hyperpolling_wireless_dongle_pair", "pairing receivers: left out on purpose"),
    ("hyperpolling_wireless_dongle_unpair", "pairing receivers: left out on purpose"),
    ("matrix_custom_frame", "light picture by picture: OpenRGB drives these"),
    ("matrix_effect_custom", "light picture by picture: OpenRGB drives these"),
    ("matrix_reactive_trigger", "triggers a software effect of the light: OpenRGB drives these"),
    ("is_mug_present", "a sensor reading of this moment, not a setting"),
    ("reset_channels", "resets the LED channels of an ARGB controller, which OpenRGB drives"),
    ("channel1_size", "LED count of an ARGB controller: its zones are OpenRGB's"),
    ("channel2_size", "LED count of an ARGB controller: its zones are OpenRGB's"),
    ("channel3_size", "LED count of an ARGB controller: its zones are OpenRGB's"),
    ("channel4_size", "LED count of an ARGB controller: its zones are OpenRGB's"),
    ("channel5_size", "LED count of an ARGB controller: its zones are OpenRGB's"),
    ("channel6_size", "LED count of an ARGB controller: its zones are OpenRGB's"),
    ("channel1_led_brightness", "light of an ARGB controller, which OpenRGB drives"),
    ("channel2_led_brightness", "light of an ARGB controller, which OpenRGB drives"),
    ("channel3_led_brightness", "light of an ARGB controller, which OpenRGB drives"),
    ("channel4_led_brightness", "light of an ARGB controller, which OpenRGB drives"),
    ("channel5_led_brightness", "light of an ARGB controller, which OpenRGB drives"),
    ("channel6_led_brightness", "light of an ARGB controller, which OpenRGB drives"),
    ("logo_led_state", "logo of a laptop: light of a device OpenRGB drives"),
    ("charge_effect", "light of a charging dock: not offered, see the tests"),
    ("charge_colour", "light of a charging dock: not offered, see the tests"),
    ("matrix_current_effect", "read by the light settings of the Kraken headsets, nothing of its own"),
];

// ---- the simple light --------------------------------------------------------------------------

/// A part of a device that has its own light (`logo_`, `scroll_` ...).
struct Zone {
    key: &'static str,
    prefix: &'static str,
    group: &'static str,
    /// The file for its brightness.
    brightness: &'static str,
}

const ZONES: &[Zone] = &[
    Zone { key: "main", prefix: "", group: text("Light"), brightness: "matrix_brightness" },
    Zone { key: "logo", prefix: "logo_", group: text("Logo light"), brightness: "logo_led_brightness" },
    Zone { key: "scroll", prefix: "scroll_", group: text("Scroll wheel light"), brightness: "scroll_led_brightness" },
    Zone { key: "backlight", prefix: "backlight_", group: text("Backlight"), brightness: "backlight_led_brightness" },
    Zone { key: "left", prefix: "left_", group: text("Left side light"), brightness: "left_led_brightness" },
    Zone { key: "right", prefix: "right_", group: text("Right side light"), brightness: "right_led_brightness" },
    Zone { key: "charging", prefix: "charging_", group: text("Charging light"), brightness: "charging_led_brightness" },
    Zone {
        key: "fast_charging",
        prefix: "fast_charging_",
        group: text("Fast charging light"),
        brightness: "fast_charging_led_brightness",
    },
    Zone {
        key: "fully_charged",
        prefix: "fully_charged_",
        group: text("Fully charged light"),
        brightness: "fully_charged_led_brightness",
    },
];

/// What an effect needs besides its name.
#[derive(Clone, Copy, PartialEq)]
enum Uses {
    Nothing,
    Colour,
    /// A colour and a speed.
    ColourSpeed,
    Direction,
}

struct Effect {
    /// The end of the file's name: `matrix_effect_<name>`.
    name: &'static str,
    label: &'static str,
    uses: Uses,
    /// Whether the settings offer it.  The others need a picture per LED, which is OpenRGB's.
    offered: bool,
}

const fn effect(name: &'static str, label: &'static str, uses: Uses, offered: bool) -> Effect {
    Effect { name, label, uses, offered }
}

const EFFECTS: &[Effect] = &[
    effect("none", text("Off"), Uses::Nothing, true),
    effect("on", text("On"), Uses::Nothing, true),
    effect("static", text("Steady"), Uses::Colour, true),
    effect("blinking", text("Blinking"), Uses::Colour, true),
    effect("breath", text("Breathing"), Uses::Colour, true),
    effect("pulsate", text("Pulsing"), Uses::Nothing, true),
    effect("spectrum", text("Colour cycle"), Uses::Nothing, true),
    effect("wave", text("Wave"), Uses::Direction, true),
    effect("reactive", text("Reactive"), Uses::ColourSpeed, true),
    effect("starlight", text("Starlight"), Uses::Nothing, false),
    effect("wheel", text("Wheel"), Uses::Nothing, false),
];

const SPEEDS: &[(i64, &str)] = &[(1, text("Slow")), (2, text("Medium")), (3, text("Fast"))];

/// What a file is.
#[derive(Debug, PartialEq)]
pub enum Class {
    Setting,
    Skipped(&'static str),
    /// The effect `effect` (an index in [`EFFECTS`]) of the zone `zone` (an index in [`ZONES`]).
    Effect {
        zone: usize,
        effect: usize,
    },
    Brightness {
        zone: usize,
    },
}

/// What a file of a device is.  `None` is a file this code has never seen.
pub fn classify(attr: &str) -> Option<Class> {
    if ROWS.iter().any(|r| r.attr == attr) || module::owns(attr) {
        return Some(Class::Setting);
    }
    if let Some((_, why)) = SKIPPED.iter().find(|(a, _)| *a == attr) {
        return Some(Class::Skipped(why));
    }
    for (z, zone) in ZONES.iter().enumerate() {
        if zone.brightness == attr {
            return Some(Class::Brightness { zone: z });
        }
        if let Some(e) = attr.strip_prefix(zone.prefix).and_then(|r| r.strip_prefix("matrix_effect_")) {
            // `matrix_effect_x` belongs to the zone without a prefix, and no other starts with it
            if let Some(effect) = EFFECTS.iter().position(|f| f.name == e) {
                return Some(Class::Effect { zone: z, effect });
            }
        }
    }
    None
}

/// The USB ids OpenRGB drives, from its udev rules; asked once.
type Ids = Vec<(u16, Option<u16>)>;

fn openrgb_ids() -> &'static Option<Ids> {
    static IDS: std::sync::OnceLock<Option<Ids>> = std::sync::OnceLock::new();
    IDS.get_or_init(|| match openrgb_sys::usb_ids() {
        Ok(ids) => Some(ids),
        Err(e) => {
            eprintln!("WARNING OpenRazer: cannot tell which devices OpenRGB drives, so no light settings: {e}");
            None
        }
    })
}

/// Whether the light of this model is offered as settings: OpenRGB has no driver for it and it
/// cannot show a picture per LED.  Without the list of OpenRGB's devices: never.
pub fn light_only(model: &Model) -> bool {
    let Some(ids) = openrgb_ids() else { return false };
    light_only_in(model, ids)
}

fn light_only_in(model: &Model, ids: &[(u16, Option<u16>)]) -> bool {
    let driven = ids.iter().any(|(v, p)| *v == model.vid && p.is_none_or(|p| p == model.pid));
    !driven && model.attribute("matrix_custom_frame").is_none()
}

// ---- reading and writing -----------------------------------------------------------------------

/// What went wrong with one command, as far as it matters for what comes next.
#[derive(Debug, Clone, PartialEq)]
enum Fail {
    /// This model does not have it.
    Unsupported,
    /// No answer: asleep, out of reach, busy.
    Silent,
    /// The system does not let us.
    Denied,
    /// The device is not there.
    Gone,
    /// A model that talks in a way hidraw cannot carry.
    Old,
    /// An answer that makes no sense, or a command that failed.
    Bad(String),
}

fn fail_of(e: &Error) -> Fail {
    match e {
        Error::UnknownAttribute(_) | Error::NotReadable(_) | Error::NotWritable(_) => Fail::Unsupported,
        // EINVAL and EOPNOTSUPP: the driver does not know the command for this model
        Error::Driver { errno: 22 | 95, .. } => Fail::Unsupported,
        Error::Device { fault, .. } => match fault {
            Fault::Status(5) | Fault::Unsupported(_) => Fail::Unsupported,
            Fault::Status(1 | 4) | Fault::NoReply | Fault::ShortReply(_) => Fail::Silent,
            // EACCES, EPERM
            Fault::Transport(13 | 1) => Fail::Denied,
            // ENODEV, ENOENT, ENXIO
            Fault::Transport(19 | 2 | 6) => Fail::Gone,
            Fault::Transport(_) => Fail::Silent,
            Fault::Status(_) | Fault::WrongReply => Fail::Bad(e.to_string()),
        },
        e => Fail::Bad(e.to_string()),
    }
}

/// The driver waited for an answer that did not come.
fn timed_out(e: &Error) -> bool {
    matches!(e, Error::Driver { errno: 110, .. })
}

/// The text the app shows for a device that cannot be talked to.
fn problem_text(f: &Fail) -> &'static str {
    match f {
        Fail::Denied => {
            text("No permission to use the device. Log in at this computer, or install NeoRGB's udev rules.")
        }
        Fail::Gone => text("The device is not connected."),
        Fail::Old => text("This old model talks in a way that hidraw does not carry, so NeoRGB cannot use it."),
        Fail::Bad(_) => text("The device answered with something that makes no sense."),
        _ => text("The device does not answer. A wireless mouse may be asleep: move it to wake it up."),
    }
}

/// The two DeathAdder 3.5G send "report type 0" control transfers, which no hidraw call can do:
/// the driver would answer from what it remembers, not from the device.
fn over_hidraw(m: &Model) -> bool {
    !(m.vid == RAZER && matches!(m.pid, 0x0016 | 0x0029))
}

/// Where things are: the device and the lock of its USB device, for one command at a time.
fn with_lock<T>(usb: Usb, place: &str, f: impl FnOnce() -> T) -> T {
    let (mut f, mut out) = (Some(f), None);
    usb(place, &mut || out = f.take().map(|f| f()));
    out.expect("the lock runs the command")
}

/// How the DPI of a model is written.
#[derive(Debug, Clone, Copy, PartialEq)]
enum DpiKind {
    /// "X:Y" in text, two big-endian numbers to write.
    Pair,
    /// Two bytes, 0..255 for 0..6750 DPI (the old Naga and DeathAdder).
    Byte,
    /// Only the values the model lists, one number in text.
    Listed,
}

fn dpi_kind(m: &Model) -> DpiKind {
    if !m.available_dpi.is_empty() {
        DpiKind::Listed
    } else if m.methods.contains(&"set_dpi_xy_byte") {
        DpiKind::Byte
    } else {
        DpiKind::Pair
    }
}

fn byte_dpi(dpi: u32) -> u8 {
    // like the daemon: 100..6750 on 0..255
    (f64::from(dpi.clamp(100, 6750)) / 6750.0 * 255.0).round() as u8
}

fn dpi_of_byte(b: u32) -> u32 {
    (f64::from(b) / 255.0 * 6750.0).round() as u32
}

fn int(raw: &[u8]) -> Option<i64> {
    std::str::from_utf8(raw).ok()?.trim().parse().ok()
}

fn trimmed(raw: &[u8]) -> Option<String> {
    let t = std::str::from_utf8(raw).ok()?.trim();
    (!t.is_empty() && t.chars().all(|c| !c.is_control())).then(|| t.to_string())
}

/// The DPI of "X:Y" or "X" in text.
fn dpi_pair(raw: &[u8]) -> Option<(u32, u32)> {
    let t = std::str::from_utf8(raw).ok()?.trim();
    match t.split_once(':') {
        Some((x, y)) => Some((x.trim().parse().ok()?, y.trim().parse().ok()?)),
        None => t.parse().ok().map(|x| (x, x)),
    }
}

/// The stages of the binary file: the active one (counted from 1; 0 if none) and the DPI of each.
fn stages_of(raw: &[u8]) -> Option<(usize, Vec<(u32, u32)>)> {
    let (&active, rest) = raw.split_first()?;
    if rest.len() % 4 != 0 || rest.is_empty() || rest.len() / 4 > MAX_STAGES {
        return None;
    }
    let dpi = rest.chunks(4).map(|c| (u32::from(c[0]) << 8 | u32::from(c[1]), u32::from(c[2]) << 8 | u32::from(c[3])));
    Some((usize::from(active), dpi.collect()))
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn rgb(v: &Value) -> Option<[u8; 3]> {
    let s = v.as_str()?.strip_prefix('#')?;
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(s, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// A whole number from a JSON value; 3.0 counts, 3.5 and text do not.
fn whole(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_f64().filter(|f| f.fract() == 0.0 && f.abs() < 1e12).map(|f| f as i64))
}

/// What the lights of a device were last set to here; most devices cannot say.
#[derive(Default, Clone)]
struct Memory {
    effect: HashMap<&'static str, &'static str>,
    colour: HashMap<&'static str, [u8; 3]>,
    direction: HashMap<&'static str, i64>,
    speed: HashMap<&'static str, i64>,
}

/// Why a device is not (fully) there.
#[derive(Clone)]
struct Trouble {
    fail: Fail,
    tries: u32,
    next: Instant,
}

struct Known {
    node: String,
    /// The place of the node in sysfs; changes when the device is plugged in again.
    place: String,
    ids: String,
    model: &'static Model,
    dev: Device,
    /// The raw answer of each file that was read, as the driver gave it.
    raw: BTreeMap<&'static str, Vec<u8>>,
    /// Files this model does not have although the driver lists them.
    unsupported: HashSet<String>,
    /// What was last written to a file that cannot be read.
    written: HashMap<String, Value>,
    mem: Memory,
    trouble: Option<Trouble>,
    /// Files to read again, because a read after a write did not work.
    stale: Vec<String>,
    battery_read: Option<Instant>,
    live_read: Option<Instant>,
    live_wait: Duration,
    /// The problem that was last written to the log: say it once.
    logged: Option<String>,
    first_read: bool,
    /// The drivers the mode of the device was last set for; `None` sets it again.
    mode_for: Option<module::Binding>,
    /// We put it into driver mode.
    driven: bool,
    /// Whether the headset uses its own equalizer, where it can be switched.
    own_eq: Option<bool>,
    /// How often in a row it did not say what its buttons change: from 2 on it is switched off.
    misses: u8,
    /// It was out of reach, where it forgets that its equalizer is off: look, and set it again.
    renew_eq: bool,
    /// Since when it answers without a gap.
    back: Option<Instant>,
    /// It answers again and may have lost what it does not store.
    lost: bool,
    /// The own equalizer was turned on by choosing a preset: to be remembered as the user's choice.
    chose_eq: bool,
    /// The firmware of the dongle, where it can be read (once: it only changes with an update).
    dongle: Option<openrazer_sys::DongleVersions>,
    /// The microphone, kept on for the sidetone.
    mic: Option<crate::mic::Open>,
    /// How many files were written (the tests count them).
    #[allow(dead_code)]
    writes: u32,
}

impl Known {
    fn has(&self, attr: &str) -> bool {
        self.model.attribute(attr).is_some() && !self.unsupported.contains(attr)
    }

    fn readable(&self, attr: &str) -> bool {
        self.has(attr) && self.model.attribute(attr).is_some_and(|a| a.readable)
    }

    /// The rows that apply to this device.
    fn rows(&self) -> impl Iterator<Item = &'static Row> + '_ {
        ROWS.iter().filter(|r| {
            self.has(r.attr)
                // the stages say more than the single DPI
                && !(r.attr == "dpi" && self.has("dpi_stages"))
                && !(r.attr == "dpi_stages" && stages_unusable(self))
                && !(r.attr == "mic_mute" && self.mic_mute_stuck())
                // a headset turns itself off after minutes, a mouse sleeps after seconds
                && match r.shape {
                    Shape::Idle => self.model.kind != Kind::Headset,
                    Shape::PowerOff => self.model.kind == Kind::Headset,
                    _ => true,
                }
        })
    }

    /// The files to read when the device is found, in this order.
    fn files(&self) -> Vec<&'static str> {
        let mut files: Vec<&'static str> = vec![];
        for r in self.rows().filter(|r| r.attr != "charge_level" && r.attr != "charge_status") {
            if self.readable(r.attr) && !files.contains(&r.attr) {
                files.push(r.attr);
            }
        }
        files.extend(self.battery_files());
        if light_only(self.model) {
            for z in ZONES.iter().filter(|z| self.readable(z.brightness)) {
                files.push(z.brightness);
            }
            for f in ["matrix_current_effect", "matrix_effect_static"] {
                // the Kraken headsets can say what their light does
                if self.readable(f) && self.has("matrix_current_effect") {
                    files.push(if f == "matrix_current_effect" {
                        "matrix_current_effect"
                    } else {
                        "matrix_effect_static"
                    });
                }
            }
        }
        files
    }

    /// Firmware 2.4 of the BlackShark says "muted" whatever its switch does; 2.6 is right.
    fn mic_mute_stuck(&self) -> bool {
        let version = self.raw.get("firmware_version").and_then(|r| trimmed(r));
        let number = |v: &str| -> Option<(u32, u32)> {
            let (a, b) = v.trim_start_matches('v').split_once('.')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        };
        version.as_deref().and_then(number).is_some_and(|v| v <= (2, 4))
    }

    /// The headset plays the wearer's own voice only while its microphone is in use.
    fn wants_mic(&self) -> bool {
        self.trouble.is_none() && self.raw.get("sidetone").and_then(|r| int(r)).is_some_and(|level| level > 0)
    }

    fn keep_mic(&mut self) {
        let want = self.wants_mic();
        if want != self.mic.is_some() && cfg!(not(test)) {
            self.mic = want.then(|| crate::mic::Open::new(usb_device(&self.place)));
        }
    }

    fn live_files(&self) -> Vec<&'static str> {
        let mut f: Vec<&'static str> = LIVE.iter().copied().filter(|f| self.readable(f)).collect();
        if !f.is_empty() && self.readable("charge_status") {
            f.push("charge_status");
        }
        f
    }

    fn battery_files(&self) -> Vec<&'static str> {
        ["charge_level", "charge_status"].into_iter().filter(|f| self.readable(f)).collect()
    }
}

/// The stages need the largest DPI of the model to be checked against.
fn stages_unusable(k: &Known) -> bool {
    k.model.dpi_max.is_none()
}

/// Gives the way to a device: the USB device is known, which interface is asked is up to the driver.
type Opener = Box<dyn Fn(&'static Model, &UsbDevice) -> Box<dyn Transport>>;

/// A USB device's nodes: (interface, node, place).
type Found3<'a> = Vec<(u32, &'a String, &'a String)>;

pub struct OpenRazer {
    devices: Vec<Known>,
    /// How a device is reached: the USB device, which interface is asked is up to the driver.
    open: Opener,
    /// Which description the app was given last, to tell it when something changed.
    shown: RefCell<HashMap<String, String>>,
}

pub fn start() -> Option<Box<dyn Source>> {
    openrazer_sys::models(); // the drivers are probed once, here
    Some(Box::new(OpenRazer::new(Box::new(|_, usb| Box::new(HidrawTransport::new(usb.clone()))))))
}

impl OpenRazer {
    fn new(open: Opener) -> Self {
        OpenRazer { devices: vec![], open, shown: RefCell::new(HashMap::new()) }
    }

    fn known(&self, node: &str) -> Option<&Known> {
        self.devices.iter().find(|k| k.node == node)
    }

    fn known_mut(&mut self, node: &str) -> Option<&mut Known> {
        self.devices.iter_mut().find(|k| k.node == node)
    }

    /// Open what is new in `nodes`.  `skip` is asked before a device is touched.
    fn find(&mut self, nodes: &watch::Nodes, skip: &dyn Fn(&str, &str) -> bool, usb: Usb) {
        // USB device -> its nodes with the interface each sits on
        let mut found: BTreeMap<String, (&'static Model, Found3)> = BTreeMap::new();
        for (node, (place, id)) in nodes {
            let Some((vid, pid)) = hid_ids(id).filter(|(v, _)| *v == RAZER) else { continue };
            let Some(m) = model(vid, pid) else { continue };
            let intf = interface_of(place);
            found.entry(usb_device(place).to_string()).or_insert((m, vec![])).1.push((intf, node, place));
        }
        for (sysfs, (m, mut at)) in found {
            at.sort();
            let (_, node, place) = at[0];
            if self.devices.iter().any(|k| usb_device(&k.place) == sysfs) || skip(node, kind_name(m)) {
                continue;
            }
            let usb_dev = UsbDevice { sysfs: sysfs.clone().into(), vid: m.vid, pid: m.pid };
            let transport = (self.open)(m, &usb_dev);
            let known = self.add(m, node, place, transport);
            let Some(mut known) = known else { continue };
            // a node of this device we may not open
            if at.iter().all(|(_, n, _)| !openable(n)) && cfg!(not(test)) {
                known.trouble = Some(Trouble { fail: Fail::Denied, tries: 1, next: Instant::now() + RETRY_FIRST });
            } else {
                round(&mut known, usb, Round::All);
            }
            drive(&mut known, usb);
            report(&mut known);
            self.devices.push(known);
        }
    }

    /// A device for `node`, nothing sent to it.
    fn add(&self, m: &'static Model, node: &str, place: &str, transport: Box<dyn Transport>) -> Option<Known> {
        let dev = match Device::open(m, transport) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("WARNING {}: the OpenRazer driver does not take it: {e}", m.name);
                return None;
            }
        };
        Some(Known {
            node: node.to_string(),
            place: place.to_string(),
            ids: format!("{:04x}:{:04x}", m.vid, m.pid),
            model: m,
            dev,
            raw: BTreeMap::new(),
            unsupported: HashSet::new(),
            written: HashMap::new(),
            mem: Memory::default(),
            trouble: None,
            stale: vec![],
            battery_read: None,
            live_read: None,
            live_wait: LIVE_EVERY,
            logged: None,
            first_read: true,
            mode_for: None,
            driven: false,
            own_eq: None,
            misses: 0,
            renew_eq: true,
            back: None,
            lost: false,
            chose_eq: false,
            dongle: None,
            mic: None,
            writes: 0,
        })
    }

    /// What to do now for each device that is already known: look again where nothing answered,
    /// read what is stale, read the battery.
    fn tend(&mut self, usb: Usb) {
        let now = Instant::now();
        for k in &mut self.devices {
            let what = if let Some(t) = &k.trouble {
                if now < t.next {
                    continue;
                }
                Some(Round::All)
            } else if !k.stale.is_empty() {
                Some(Round::Stale)
            } else if !k.battery_files().is_empty()
                && k.battery_read.is_some_and(|t| now.duration_since(t) >= BATTERY_EVERY)
            {
                Some(Round::Battery)
            } else {
                None
            };
            if let Some(what) = what {
                // a wireless device may have been switched off meanwhile, which resets its mode
                if what != Round::Stale {
                    k.mode_for = None;
                }
                round(k, usb, what);
            }
            drive(k, usb);
            report(k);
        }
    }
}

/// Put a device into the mode OpenRazer uses it in: driver mode while the kernel module
/// translates its special keys, normal mode without it, where those keys would be dead.  The
/// module itself sets normal mode each time it takes a device.  Only for the models where
/// OpenRazer's service does it too, and only written if the device says something else.
fn drive(k: &mut Known, usb: Usb) {
    if !k.model.driver_mode || !k.has("device_mode") || module::laptop(k.model) || k.trouble.is_some() {
        return;
    }
    let now = module::binding(usb_device(&k.place));
    if k.mode_for.as_ref() == Some(&now) {
        return;
    }
    let want = if now.complete { DRIVER_MODE } else { NORMAL_MODE };
    let place = k.place.clone();
    let result = with_lock(usb, &place, || k.dev.read("device_mode")).and_then(|raw| {
        if raw.first() == Some(&want) {
            return Ok(());
        }
        eprintln!("INFO {}: {} mode", k.model.name, if now.complete { "driver" } else { "normal" });
        with_lock(usb, &place, || k.dev.write("device_mode", &[want, 0]))
    });
    match result.map_err(|e| fail_of(&e)) {
        Ok(()) => {
            k.driven = now.complete;
            k.mode_for = Some(now);
        }
        Err(Fail::Unsupported) => k.mode_for = Some(now),
        Err(f @ (Fail::Silent | Fail::Gone | Fail::Denied)) => settle(k, Some(f)),
        Err(_) => {} // next time
    }
}

fn kind_name(m: &Model) -> &'static str {
    match m.kind {
        Kind::Mouse => "mouse",
        Kind::Keyboard => "keyboard",
        Kind::Headset => "headset",
        Kind::Accessory => "accessory",
    }
}

/// `(vendor, product)` of the kernel's `0003:00001532:00000043`.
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

#[derive(Clone, Copy, PartialEq)]
enum Round {
    /// Everything that can be read, from the start.
    All,
    Battery,
    /// What a read after a change could not get.
    Stale,
    /// What the device's own buttons change.
    Live,
}

/// Read some files of a device, one command at a time, each with the lock.  The first command
/// nobody answers ends the round.
fn round(k: &mut Known, usb: Usb, what: Round) {
    if !over_hidraw(k.model) {
        k.first_read = false;
        return settle(k, Some(Fail::Old));
    }
    let files: Vec<&'static str> = match what {
        Round::All => k.files(),
        Round::Battery => k.battery_files(),
        Round::Stale => {
            let stale = std::mem::take(&mut k.stale);
            k.files().into_iter().filter(|f| stale.iter().any(|s| s == f)).collect()
        }
        Round::Live => k.live_files(),
    };
    let (preset, charging) = (k.raw.get("equalizer_preset").cloned(), k.raw.get("charge_status").cloned());
    let (mut asked, mut bad) = (0, 0);
    let mut stopped: Option<Fail> = None;
    for attr in files {
        let place = k.place.clone();
        let result = with_lock(usb, &place, || k.dev.read(attr));
        asked += 1;
        match result {
            Ok(raw) => {
                k.raw.insert(attr, raw);
            }
            Err(e) => match fail_of(&e) {
                Fail::Unsupported => {
                    k.unsupported.insert(attr.to_string());
                    k.raw.remove(attr);
                }
                // not ready yet or switched off: read everything again soon
                Fail::Bad(_) if what == Round::All && timed_out(&e) => {
                    stopped = Some(Fail::Silent);
                    break;
                }
                Fail::Bad(_) => {
                    bad += 1;
                    // the first one says whether the headset is on
                    if what == Round::Live {
                        break;
                    }
                }
                f => {
                    stopped = Some(f);
                    break;
                }
            },
        }
    }
    if what == Round::All && stopped.is_none() && k.dev.has_own_equalizer_switch() {
        let place = k.place.clone();
        if let Ok(on) = with_lock(usb, &place, || k.dev.own_equalizer_on()) {
            // "off" is kept: `renew_equalizer` sets it again
            if !(k.renew_eq && k.own_eq == Some(false)) {
                k.own_eq = Some(on);
            }
        }
        if k.dongle.is_none() {
            k.dongle = with_lock(usb, &place, || k.dev.dongle_versions()).ok();
        }
    }
    if matches!(what, Round::All | Round::Battery) {
        k.battery_read = Some(Instant::now());
    }
    k.live_read = Some(Instant::now());
    let failed = bad > 0 || stopped.is_some();
    match what {
        Round::Live if failed => k.misses = (k.misses + 1).min(2),
        Round::Live | Round::All if !failed => k.misses = 0,
        _ => {}
    }
    // a single answer may get lost
    let lost = what == Round::Live && k.misses < 2;
    k.live_wait = if failed && !lost { LIVE_SILENT } else { LIVE_EVERY };
    if failed {
        k.renew_eq = true;
        k.back = None;
    } else {
        k.back.get_or_insert_with(Instant::now);
        k.lost |= k.trouble.is_some();
        renew_equalizer(k, usb);
    }
    let settled = k.back.is_some_and(|b| b.elapsed() >= PRESET_SETTLED);
    // another preset was chosen on the headset: whoever presses the button wants to hear it
    if what == Round::Live && settled && stopped.is_none() && k.raw.get("equalizer_preset") != preset.as_ref() {
        eprintln!("INFO {}: another preset was chosen on the headset", k.model.name);
        own_equalizer_on(k, usb);
    }
    // and its curve comes with it
    if what == Round::Live
        && stopped.is_none()
        && k.raw.get("equalizer_preset") != preset.as_ref()
        && k.readable("equalizer")
    {
        let place = k.place.clone();
        match with_lock(usb, &place, || k.dev.read("equalizer")) {
            Ok(raw) => {
                k.raw.insert("equalizer", raw);
            }
            Err(_) => k.stale.push("equalizer".into()),
        }
    }
    // plugged in or out: the level changes from now on
    if what == Round::Live
        && stopped.is_none()
        && k.raw.get("charge_status") != charging.as_ref()
        && k.readable("charge_level")
    {
        let place = k.place.clone();
        if let Ok(raw) = with_lock(usb, &place, || k.dev.read("charge_level")) {
            k.raw.insert("charge_level", raw);
        }
    }
    k.first_read = false;
    let nothing = asked > 0 && bad == asked && k.raw.is_empty();
    match (stopped, nothing) {
        (Some(f), _) => settle(k, Some(f)),
        (None, true) => settle(k, Some(Fail::Bad("nothing could be read".into()))),
        _ => settle(k, None),
    }
}

/// Turn the headset's own equalizer off again after it was out of reach.
fn renew_equalizer(k: &mut Known, usb: Usb) {
    if !k.renew_eq || k.own_eq.is_none() {
        return;
    }
    if k.own_eq == Some(false) {
        let place = k.place.clone();
        match with_lock(usb, &place, || k.dev.own_equalizer_on()) {
            Ok(false) => {}
            Ok(true) if with_lock(usb, &place, || k.dev.own_equalizer(false)).is_ok() => {
                eprintln!("INFO {}: equalizer in the headset turned off again", k.model.name);
            }
            _ => return, // next time
        }
    }
    k.renew_eq = false;
}

/// Turn the headset's own equalizer on if it is off: a preset was chosen.
fn own_equalizer_on(k: &mut Known, usb: Usb) {
    if k.own_eq != Some(false) {
        return;
    }
    let place = k.place.clone();
    match with_lock(usb, &place, || k.dev.own_equalizer(true)) {
        Ok(()) => (k.own_eq, k.chose_eq) = (Some(true), true),
        Err(e) => eprintln!("WARNING {}: equalizer stays off: {e}", k.model.name),
    }
}

/// Note whether the device answers, and when to ask again if not.
fn settle(k: &mut Known, fail: Option<Fail>) {
    let now = Instant::now();
    k.trouble = fail.map(|fail| {
        let tries = k.trouble.as_ref().map_or(1, |t| t.tries + 1);
        let wait = RETRY_FIRST.saturating_mul(1 << (tries - 1).min(4)).min(RETRY_LIMIT);
        Trouble { fail, tries, next: now + wait }
    });
}

/// What follows from what was read: the microphone, and a problem or its end once in the log.
fn report(k: &mut Known) {
    k.keep_mic();
    let now = k.trouble.as_ref().map(|t| problem_text(&t.fail).to_string());
    if now != k.logged {
        match &now {
            Some(t) => eprintln!("WARNING {}: {t}", k.model.name),
            None if k.logged.is_some() => eprintln!("INFO {} answers again", k.model.name),
            None => {}
        }
        k.logged = now;
    }
}

// ---- what the app is shown ---------------------------------------------------------------------

fn options(list: &[(i64, &str)]) -> Value {
    json!(list.iter().map(|(v, n)| json!({"value": v, "name": n})).collect::<Vec<_>>())
}

fn base(r: &Row, kind: &str, value: Value) -> Value {
    let mut s = json!({"id": r.id, "name": r.name, "type": kind, "value": value});
    if !r.group.is_empty() {
        s["group"] = json!(r.group);
    }
    s
}

impl Known {
    /// The settings of a row, or nothing if the device did not give what they need.
    fn setting(&self, r: &Row) -> Option<Value> {
        let raw = self.raw.get(r.attr);
        let m = self.model;
        match r.shape {
            Shape::Text => Some(base(r, "info", json!(trimmed(raw?)?))),
            Shape::Percent => {
                let v = int(raw?).filter(|v| (0..=255).contains(v))?;
                let mut s = base(r, "info", json!((v * 100 + 127) / 255));
                s["unit"] = json!("%");
                Some(s)
            }
            Shape::Charging => {
                let on = int(raw?).filter(|v| (0..=1).contains(v))? == 1;
                Some(base(r, "info", json!(if on { text("Yes") } else { text("No") })))
            }
            Shape::Switch => Some(base(r, "switch", json!(int(raw?).filter(|v| (0..=1).contains(v))? == 1))),
            Shape::Choice(list) => {
                let value = if self.readable(r.attr) {
                    let v = int(raw?)?;
                    list.iter().any(|(n, _)| *n == v).then_some(json!(v))?
                } else {
                    // the device cannot tell: what was last set here, or nothing yet
                    self.written.get(r.id).cloned().unwrap_or(Value::Null)
                };
                let mut s = base(r, "choice", value);
                s["options"] = options(list);
                if !self.readable(r.attr) {
                    s["hint"] =
                        json!(text("The device cannot say which one is set: this shows what was last set here."));
                }
                Some(s)
            }
            Shape::Rate => {
                let v = int(raw?).filter(|v| *v > 0)?;
                if m.poll_rates.is_empty() {
                    let mut s = base(r, "info", json!(v));
                    s["unit"] = json!("Hz");
                    return Some(s);
                }
                let list: Vec<_> = m.poll_rates.iter().map(|n| json!({"value": n, "name": n.to_string()})).collect();
                let mut s = base(r, "choice", json!(v));
                s["options"] = json!(list);
                s["unit"] = json!("Hz");
                Some(s)
            }
            Shape::Dpi => {
                let max = m.dpi_max?;
                let (x, y) = match dpi_kind(m) {
                    DpiKind::Byte => {
                        let (x, y) = dpi_pair(raw?)?;
                        (dpi_of_byte(x), dpi_of_byte(y))
                    }
                    _ => dpi_pair(raw?)?,
                };
                // the driver reads the old DeathAdder 1800 in another form than it writes it: what
                // is no DPI of this model is no answer
                if [x, y].iter().any(|d| *d == 0 || *d > max) {
                    return None;
                }
                if dpi_kind(m) == DpiKind::Listed {
                    let list: Vec<_> =
                        m.available_dpi.iter().map(|n| json!({"value": n, "name": n.to_string()})).collect();
                    let mut s = base(r, "choice", json!(x));
                    s["options"] = json!(list);
                    return Some(s);
                }
                let mut s = base(r, "number", json!(x));
                (s["min"], s["max"], s["step"]) = (json!(DPI_MIN), json!(max), json!(50));
                if x != y {
                    s["hint"] = json!(text("The vertical DPI is different. Setting a value sets both."));
                }
                Some(s)
            }
            Shape::Stages => {
                let max = m.dpi_max?;
                let (active, stages) = stages_of(raw?)?;
                let value: Vec<_> = stages
                    .iter()
                    .enumerate()
                    .map(|(i, (x, y))| {
                        let mut s = json!({"dpi": x, "active": active == i + 1, "enabled": true, "switchable": false});
                        if x != y {
                            s["dpi_y"] = json!(y);
                        }
                        s
                    })
                    .collect();
                let mut s = base(r, "steps", json!(value));
                (s["min"], s["max"]) = (json!(DPI_MIN), json!(max));
                Some(s)
            }
            Shape::Idle => {
                let v = int(raw?).filter(|v| *v >= 0)?;
                let mut s = base(r, "number", json!(v));
                (s["min"], s["max"], s["step"], s["unit"]) = (json!(60), json!(900), json!(60), json!("s"));
                Some(s)
            }
            Shape::Threshold => {
                let v = int(raw?).filter(|v| (0..=255).contains(v))?;
                let mut s = base(r, "number", json!((v * 100 + 127) / 255));
                (s["min"], s["max"], s["step"], s["unit"]) = (json!(5), json!(25), json!(1), json!("%"));
                Some(s)
            }
            Shape::PowerOff => {
                let v = int(raw?).filter(|v| *v >= 0)?;
                let mut list: Vec<i64> = POWER_OFF_MINUTES.to_vec();
                if !list.contains(&(v / 60)) {
                    list.push(v / 60); // set elsewhere to a minute between the steps
                    list.sort_unstable();
                }
                let o: Vec<_> = list
                    .iter()
                    .map(|n| {
                        let name = if *n == 0 { json!(text("Never")) } else { json!(format!("{n} min")) };
                        json!({"value": n * 60, "name": name})
                    })
                    .collect();
                let mut s = base(r, "choice", json!(v / 60 * 60));
                s["options"] = json!(o);
                Some(s)
            }
            Shape::Level => {
                let max = i64::from(m.sidetone_max.unwrap_or(10));
                let v = int(raw?).filter(|v| (0..=max).contains(v))?;
                let mut s = base(r, "number", json!(v));
                (s["min"], s["max"], s["step"]) = (json!(0), json!(max), json!(1));
                Some(s)
            }
            Shape::Bands => {
                let raw = raw?;
                (raw.len() == EQ_BANDS.len()).then_some(())?;
                let v: Vec<i64> = raw.iter().map(|b| i64::from(*b as i8).clamp(-EQ_LIMIT, EQ_LIMIT)).collect();
                let mut s = base(r, "equalizer", json!(v));
                (s["bands"], s["min"], s["max"], s["step"], s["unit"]) =
                    (json!(EQ_BANDS), json!(-EQ_LIMIT), json!(EQ_LIMIT), json!(1), json!("dB"));
                s["default"] = json!(vec![0; EQ_BANDS.len()]);
                if self.has("equalizer_preset") && !self.stale.iter().any(|f| f == r.attr) {
                    s["follows"] = json!("eq_preset");
                }
                Some(s)
            }
            Shape::DongleLed(i) => {
                let raw = raw?;
                let v = i64::from(*raw.get(i).filter(|_| raw.len() == 3)?);
                DONGLE_LEDS.iter().any(|(n, _)| *n == v).then_some(())?;
                let mut s = base(r, "choice", json!(v));
                s["options"] = options(DONGLE_LEDS);
                Some(s)
            }
        }
    }

    /// The effects of a zone that the device has and the settings offer.
    fn effects(&self, zone: &Zone) -> Vec<&'static Effect> {
        EFFECTS.iter().filter(|e| e.offered && self.has(&format!("{}matrix_effect_{}", zone.prefix, e.name))).collect()
    }

    fn uses_colour(&self, e: &Effect) -> bool {
        // the old keyboards cannot choose the colour of "steady"
        matches!(e.uses, Uses::Colour | Uses::ColourSpeed)
            && !(e.name == "static" && self.model.methods.contains(&"bw_set_static"))
    }

    fn light(&self) -> Vec<Value> {
        let mut out = vec![];
        for zone in ZONES {
            let effects = self.effects(zone);
            let group = zone.group;
            let key = zone.key;
            let field = |f: &str, name: &str, kind: &str, value: Value| json!({"id": format!("light.{key}.{f}"), "name": name, "group": group, "type": kind, "value": value});
            if !effects.is_empty() {
                let list: Vec<_> = effects.iter().map(|e| json!({"value": e.name, "name": e.label})).collect();
                let current = self.mem.effect.get(key).map_or(Value::Null, |e| json!(e));
                let mut s = field("effect", text("Effect"), "choice", current);
                s["options"] = json!(list);
                if !self.has("matrix_current_effect") {
                    s["hint"] =
                        json!(text("The device cannot say which effect is set: this shows what was last set here."));
                }
                out.push(s);
            }
            if effects.iter().any(|e| self.uses_colour(e)) {
                let c = self.mem.colour.get(key).copied().unwrap_or([255, 255, 255]);
                let mut s = field("color", text("Colour"), "color", json!(hex(c)));
                if !self.has("matrix_effect_static") || !self.readable("matrix_effect_static") {
                    s["hint"] = json!(text("The device cannot say its colour: this shows what was last set here."));
                }
                out.push(s);
            }
            if effects.iter().any(|e| e.uses == Uses::Direction) {
                let d = self.direction(key);
                let names = |d: &u32| match d {
                    1 => text("Left to right"),
                    2 => text("Right to left"),
                    _ => "",
                };
                let list: Vec<_> = self
                    .model
                    .wave_dirs
                    .iter()
                    .map(|d| json!({"value": d, "name": if names(d).is_empty() { d.to_string() } else { names(d).to_string() }}))
                    .collect();
                let mut s = field("direction", text("Direction"), "choice", json!(d));
                s["options"] = json!(list);
                out.push(s);
            }
            if effects.iter().any(|e| e.uses == Uses::ColourSpeed) {
                let v = self.mem.speed.get(key).copied().unwrap_or(2);
                let mut s = field("speed", text("Speed"), "choice", json!(v));
                s["options"] = options(SPEEDS);
                out.push(s);
            }
            let shown = self.raw.get(zone.brightness).filter(|_| self.readable(zone.brightness));
            if let Some(v) = shown.and_then(|raw| int(raw)).filter(|v| (0..=255).contains(v)) {
                let mut s = field("brightness", text("Brightness"), "number", json!((v * 100 + 127) / 255));
                (s["min"], s["max"], s["step"], s["unit"]) = (json!(0), json!(100), json!(1), json!("%"));
                out.push(s);
            }
        }
        out
    }

    fn direction(&self, zone: &str) -> i64 {
        self.mem
            .direction
            .get(zone)
            .copied()
            .unwrap_or_else(|| i64::from(self.model.wave_dirs.first().copied().unwrap_or(1)))
    }

    fn settings(&self) -> Vec<Value> {
        let all = self.all_settings();
        let preset = by_id(&all, "eq_preset").and_then(|s| s["value"].as_i64());
        with_preset(all, preset)
    }

    /// What is shown as soon as another equalizer preset is chosen: the curve comes and goes at once.
    fn after(&self) -> Value {
        if !self.has("equalizer_preset") {
            return Value::Null;
        }
        let all = self.all_settings();
        let switched = |on: bool| {
            let mut all = all.clone();
            if let Some(s) = all.iter_mut().find(|s| s["id"] == "own_equalizer") {
                s["value"] = json!(on);
            }
            all
        };
        // a preset chosen turns the equalizer on
        let each = |(p, _): &(i64, &str)| (p.to_string(), json!(with_preset(switched(true), Some(*p))));
        let mut after = json!({"eq_preset": EQ_PRESETS.iter().map(each).collect::<serde_json::Map<_, _>>()});
        if self.own_eq.is_some() {
            let preset = by_id(&all, "eq_preset").and_then(|s| s["value"].as_i64());
            after["own_equalizer"] =
                json!({"true": with_preset(switched(true), preset), "false": with_preset(switched(false), preset)});
        }
        after
    }

    /// The settings with nothing left out for the chosen preset.
    fn all_settings(&self) -> Vec<Value> {
        if !over_hidraw(self.model) {
            return vec![];
        }
        let mut out: Vec<Value> = self.rows().filter_map(|r| self.setting(r)).collect();
        if let Some(on) = self.own_eq {
            // the switch first, the preset next to it
            let at = out.iter().position(|s| s["id"] == "eq_preset").unwrap_or(out.len());
            let s = json!({"id": "own_equalizer", "name": text("Equalizer in the headset"), "type": "switch",
                "value": on, "group": EQUALIZER, "keep": true,
                "hint": text("It makes the sound tinny. Off, the presets and the curve do nothing and are hidden.")});
            out.insert(at, s);
        }
        if let Some(v) = &self.dongle {
            let usb = match (&v.usb_version, &v.usb_firmware) {
                (Some(v), Some(f)) => Some(format!("{v} ({f})")),
                (v, f) => v.clone().or(f.clone()),
            };
            let at = out.iter().position(|s| s["id"] == "firmware").map_or(out.len(), |i| i + 1);
            let rows = [
                ("dongle_firmware", text("Dongle firmware"), v.radio.clone()),
                ("usb_bridge_firmware", text("Dongle USB firmware"), usb),
            ];
            for (n, (id, name, value)) in rows.into_iter().filter(|r| r.2.is_some()).enumerate() {
                out.insert(at + n, json!({"id": id, "name": name, "type": "info", "value": value, "group": DEVICE}));
            }
        }
        let mut more = module::settings(self.model, usb_device(&self.place));
        if light_only(self.model) {
            more.extend(self.light());
        }
        // the info at the end stays at the end
        let at = out.iter().position(|s| s["group"] == DEVICE).unwrap_or(out.len());
        out.splice(at..at, more);
        out
    }
}

fn by_id<'a>(s: &'a [Value], id: &str) -> Option<&'a Value> {
    s.iter().find(|s| s["id"] == id)
}

/// The settings as they are with this equalizer preset.  The curves of the headset's own three
/// cannot be read (it answers with the custom one) nor changed: no curve is shown for them.
fn with_preset(mut all: Vec<Value>, preset: Option<i64>) -> Vec<Value> {
    if let Some(p) = preset {
        if let Some(s) = all.iter_mut().find(|s| s["id"] == "eq_preset") {
            s["value"] = json!(p);
        }
        if FIXED_PRESETS.contains(&p) {
            all.retain(|s| s["id"] != "equalizer");
        }
    }
    // the presets and the curve do nothing while the headset's own equalizer is off
    if by_id(&all, "own_equalizer").is_some_and(|s| s["value"] == false) {
        all.retain(|s| s["id"] != "equalizer" && s["id"] != "eq_preset");
    }
    all
}

impl Source for OpenRazer {
    fn name(&self) -> &'static str {
        "OpenRazer"
    }

    fn scan(&mut self, nodes: &watch::Nodes, skip: &dyn Fn(&str, &str) -> bool) {
        self.scan_with(nodes, skip, &|_, f| f());
    }

    fn scan_with(&mut self, nodes: &watch::Nodes, skip: &dyn Fn(&str, &str) -> bool, usb: Usb) {
        self.devices
            .retain(|k| nodes.get(&k.node).is_some_and(|(p, _)| *p == k.place) && !skip(&k.node, kind_name(k.model)));
        let present: HashSet<String> = self.devices.iter().map(|k| k.node.clone()).collect();
        self.shown.borrow_mut().retain(|n, _| present.contains(n));
        self.find(nodes, skip, usb);
        self.tend(usb);
    }

    fn follow(&mut self, usb: Usb) -> bool {
        let mut read = false;
        for k in &mut self.devices {
            let Some(last) = k.live_read.filter(|_| !k.live_files().is_empty()) else { continue };
            let told = k.dev.told();
            if told {
                k.misses = k.misses.max(1); // no answer now means that it was switched off
            }
            let what = match &k.trouble {
                Some(_) if told => Round::All, // it is back
                Some(t) if t.fail == Fail::Silent && t.tries < LINK_TRIES && last.elapsed() >= LINK_EVERY => Round::All,
                None if told || last.elapsed() >= k.live_wait => Round::Live,
                _ => continue,
            };
            round(k, usb, what);
            report(k);
            read = true;
        }
        read
    }

    fn silent(&self, node: &str) -> bool {
        self.known(node).is_some_and(|k| k.misses >= 2)
    }

    fn chosen(&mut self, node: &str) -> Vec<(&'static str, Value)> {
        let chose = self.known_mut(node).is_some_and(|k| std::mem::take(&mut k.chose_eq));
        if chose { vec![("own_equalizer", json!(true))] } else { vec![] }
    }

    fn lost(&mut self, node: &str) -> Lost {
        match self.known_mut(node).is_some_and(|k| std::mem::take(&mut k.lost)) {
            true => Lost::Different,
            false => Lost::Nothing,
        }
    }

    fn woke(&mut self) {
        for k in &mut self.devices {
            k.mode_for = None;
            k.renew_eq = true; // its dongle had no power
            k.back = None;
            // it did not answer because the computer slept
            if let Some(t) = &mut k.trouble {
                t.next = Instant::now();
            }
        }
    }

    /// Without us nobody puts the module's translation to use: give the keys back.
    fn stop(&mut self, usb: Usb) {
        for k in self.devices.iter_mut().filter(|k| k.driven) {
            let place = k.place.clone();
            if let Err(e) = with_lock(usb, &place, || k.dev.write("device_mode", &[NORMAL_MODE, 0])) {
                eprintln!("WARNING {}: stays in driver mode: {e}", k.model.name);
            }
        }
    }

    fn forget(&mut self, node: &str) {
        self.devices.retain(|k| k.node != node);
        self.shown.borrow_mut().remove(node);
    }

    fn devices(&self) -> Vec<Found> {
        let found = |k: &Known| Found {
            node: k.node.clone(),
            ids: k.ids.clone(),
            name: k.model.name.clone(),
            kind: kind_name(k.model),
        };
        self.devices.iter().map(found).collect()
    }

    fn describe(&self, node: &str) -> Vec<Value> {
        let Some(k) = self.known(node) else { return vec![] };
        let settings = k.settings();
        self.shown
            .borrow_mut()
            .insert(node.to_string(), json!([settings, self.error(node), self.silent(node)]).to_string());
        settings
    }

    fn after(&self, node: &str) -> Value {
        self.known(node).map_or(Value::Null, Known::after)
    }

    fn error(&self, node: &str) -> Option<String> {
        self.known(node)?.trouble.as_ref().map(|t| problem_text(&t.fail).to_string())
    }

    fn updated(&mut self, node: &str) -> bool {
        let Some(k) = self.known(node) else { return false };
        let now = json!([k.settings(), self.error(node), self.silent(node)]).to_string();
        self.shown.borrow().get(node).is_none_or(|s| *s != now)
    }

    fn note(&self) -> Option<&'static str> {
        Some(text(
            "Sent to the device and kept there, as far as the device does that. NeoRGB makes a backup before the first change.",
        ))
    }

    fn change(&mut self, node: &str, id: &str, value: &Value) -> Result<(), String> {
        let k = self.known_mut(node).ok_or(text("The device is gone"))?;
        // the lock of the USB device is held by the caller for the whole change
        let result = change(k, id, value);
        k.keep_mic();
        result
    }

    fn backup(&self, node: &str) -> Value {
        let Some(k) = self.known(node) else { return Value::Null };
        let raw = |b: &Vec<u8>| match trimmed(b) {
            Some(t) => json!(t),
            None => json!(format!("hex:{}", b.iter().map(|b| format!("{b:02x}")).collect::<String>())),
        };
        json!({"model": k.model.name, "ids": k.ids, "files": k.raw.iter().map(|(a, b)| (a.to_string(), raw(b))).collect::<serde_json::Map<_, _>>()})
    }
}

// ---- changes -----------------------------------------------------------------------------------

/// One file and the bytes to write to it.
struct Write {
    attr: &'static str,
    bytes: Vec<u8>,
    /// For a file that cannot be read: what to show afterwards.
    remember: Option<(String, Value)>,
}

fn change(k: &mut Known, id: &str, value: &Value) -> Result<(), String> {
    if id == "own_equalizer" && k.own_eq.is_some() {
        let on = value.as_bool().ok_or(text("The value does not fit this setting"))?;
        k.writes += 1;
        k.dev.own_equalizer(on).map_err(|e| problem_text(&fail_of(&e)).to_string())?;
        k.own_eq = Some(on);
        return Ok(());
    }
    if id == "eq_preset" {
        own_equalizer_on(k, &|_, f| f()); // the caller holds the lock
    }
    if module::owns(id) {
        return module::change(usb_device(&k.place), id, value);
    }
    let before = k.mem.clone();
    let plan = match id.strip_prefix("light.") {
        Some(rest) => light_plan(k, rest, value)?,
        None => plan(k, id, value)?,
    };
    let Some(w) = plan else { return Ok(()) };
    k.writes += 1;
    if let Err(e) = k.dev.write(w.attr, &w.bytes) {
        k.mem = before; // the light is as it was
        return Err(match fail_of(&e) {
            Fail::Unsupported => {
                // this model does not know the command, whatever the driver lists
                k.unsupported.insert(w.attr.to_string());
                text("This device does not take this setting").to_string()
            }
            Fail::Bad(_) => e.to_string(),
            f => problem_text(&f).to_string(),
        });
    }
    if let Some((id, v)) = w.remember {
        k.written.insert(id, v);
    }
    // read it back: the device may have taken another value
    if k.readable(w.attr) && is_row(w.attr) {
        match k.dev.read(w.attr) {
            Ok(raw) => {
                k.raw.insert(w.attr, raw);
            }
            Err(_) => {
                k.stale.push(w.attr.to_string());
                return Err(text("The change was sent, but the device did not confirm it").into());
            }
        }
    }
    // a curve makes the preset "custom", a preset brings its own curve
    let other = match w.attr {
        "equalizer" => Some("equalizer_preset"),
        "equalizer_preset" => Some("equalizer"),
        _ => None,
    };
    if let Some(o) = other.filter(|o| k.readable(o)) {
        match k.dev.read(o) {
            Ok(raw) => {
                k.raw.insert(o, raw);
            }
            Err(_) => k.stale.push(o.to_string()),
        }
    }
    if let Some(z) = ZONES.iter().find(|z| z.brightness == w.attr) {
        if let Ok(raw) = k.dev.read(z.brightness) {
            k.raw.insert(z.brightness, raw);
        } else {
            k.stale.push(z.brightness.to_string());
        }
    }
    Ok(())
}

fn is_row(attr: &str) -> bool {
    ROWS.iter().any(|r| r.attr == attr)
}

fn refuse<T>() -> Result<T, String> {
    Err(text("The value does not fit this setting").into())
}

/// The bytes a change of a row writes.  `None`: nothing to do.
fn plan(k: &Known, id: &str, value: &Value) -> Result<Option<Write>, String> {
    let Some(r) = k.rows().find(|r| r.id == id) else { return Err(text("There is no such setting").into()) };
    let m = k.model;
    let text_of = |n: i64| format!("{n}\n").into_bytes();
    let bytes = match r.shape {
        Shape::Text | Shape::Percent | Shape::Charging => return Err(text("This setting cannot be changed").into()),
        Shape::Switch => match value.as_bool() {
            Some(b) => text_of(i64::from(b)),
            None => return refuse(),
        },
        Shape::Choice(list) => match whole(value).filter(|n| list.iter().any(|(v, _)| v == n)) {
            Some(n) if r.attr == "fn_toggle" || r.attr == "keyswitch_optimization" => text_of(n),
            Some(n) if r.attr.starts_with("hyperpolling") => text_of(n),
            Some(n) => text_of(n),
            None => return refuse(),
        },
        Shape::Rate => match whole(value).filter(|n| m.poll_rates.iter().any(|r| i64::from(*r) == *n)) {
            Some(n) => text_of(n),
            None => return refuse(),
        },
        Shape::Dpi => {
            let max = m.dpi_max.ok_or(text("The value does not fit this setting"))?;
            match (dpi_kind(m), whole(value)) {
                (DpiKind::Listed, Some(n)) if m.available_dpi.iter().any(|d| i64::from(*d) == n) => {
                    (n as u16).to_be_bytes().to_vec()
                }
                (DpiKind::Pair, Some(n)) if (i64::from(DPI_MIN)..=i64::from(max)).contains(&n) => {
                    (n as u16).to_be_bytes().to_vec()
                }
                (DpiKind::Byte, Some(n)) if (i64::from(DPI_MIN)..=i64::from(max)).contains(&n) => {
                    let b = byte_dpi(n as u32);
                    vec![b, b]
                }
                _ => return refuse(),
            }
        }
        Shape::Stages => stages_bytes(k, value)?,
        Shape::Idle => match whole(value).filter(|n| (60..=900).contains(n)) {
            Some(n) => text_of(n),
            None => return refuse(),
        },
        Shape::Threshold => match whole(value).filter(|n| (5..=25).contains(n)) {
            // as the daemon does: percent of 255, rounded down
            Some(n) => text_of(n * 255 / 100),
            None => return refuse(),
        },
        Shape::PowerOff => match whole(value).filter(|n| n % 60 == 0 && POWER_OFF_MINUTES.contains(&(n / 60))) {
            Some(n) => text_of(n),
            None => return refuse(),
        },
        Shape::Level => match whole(value).filter(|n| (0..=i64::from(m.sidetone_max.unwrap_or(10))).contains(n)) {
            Some(n) => text_of(n),
            None => return refuse(),
        },
        Shape::Bands => {
            let gains: Option<Vec<u8>> = value.as_array().filter(|a| a.len() == EQ_BANDS.len()).and_then(|a| {
                a.iter().map(|g| whole(g).filter(|g| g.abs() <= EQ_LIMIT).map(|g| g as i8 as u8)).collect()
            });
            match gains {
                Some(g) => g,
                None => return refuse(),
            }
        }
        Shape::DongleLed(i) => {
            let n = whole(value).filter(|n| DONGLE_LEDS.iter().any(|(v, _)| v == n));
            let Some(n) = n else { return refuse() };
            // all three are written together: the others stay as they are
            let Some(now) = k.raw.get(r.attr).filter(|r| r.len() == 3) else {
                return Err(text("The device has not said what its lights do yet").into());
            };
            let mut all = [now[0], now[1], now[2]];
            all[i] = n as u8;
            all.to_vec()
        }
    };
    let remember = (!k.readable(r.attr)).then(|| (r.id.to_string(), value.clone()));
    Ok(Some(Write { attr: r.attr, bytes, remember }))
}

/// The bytes of the `dpi_stages` file after one change: 1 + 4 per stage, each checked.  The
/// driver reads what is there however long it is, so the length is right or nothing is sent.
fn stages_bytes(k: &Known, value: &Value) -> Result<Vec<u8>, String> {
    let max = k.model.dpi_max.ok_or(text("The value does not fit this setting"))?;
    let Some((mut active, mut stages)) = k.raw.get("dpi_stages").and_then(|r| stages_of(r)) else {
        return Err(text("The device has not said its DPI steps yet").into());
    };
    let Some(i) = value["index"].as_u64().map(|i| i as usize).filter(|i| *i < stages.len()) else { return refuse() };
    let dpi = |v: &Value| -> Result<Option<u32>, String> {
        if v.is_null() {
            return Ok(None);
        }
        match whole(v).filter(|n| (i64::from(DPI_MIN)..=i64::from(max)).contains(n)) {
            Some(n) => Ok(Some(n as u32)),
            None => refuse(),
        }
    };
    let (x, y) = (dpi(&value["dpi"])?, dpi(&value["dpi_y"])?);
    let switch = |v: &Value| if v.is_null() { Ok(None) } else { v.as_bool().map_or_else(refuse, |b| Ok(Some(b))) };
    let (act, enabled) = (switch(&value["active"])?, switch(&value["enabled"])?);
    if enabled == Some(false) {
        return Err(text("This device always uses all its DPI steps").into());
    }
    if x.is_none() && y.is_none() && act.is_none() && enabled.is_none() {
        return refuse();
    }
    if let Some(x) = x {
        // a stage with the same DPI on both axes stays so
        if stages[i].0 == stages[i].1 && y.is_none() {
            stages[i].1 = x;
        }
        stages[i].0 = x;
    }
    if let Some(y) = y {
        stages[i].1 = y;
    }
    match act {
        Some(true) => active = i + 1,
        Some(false) => return Err(text("One step must stay active: activate another one").into()),
        None => {}
    }
    if !(1..=stages.len()).contains(&active) {
        // the device said no step is active: the first one is
        active = 1;
    }
    let mut bytes = vec![active as u8];
    for (x, y) in &stages {
        bytes.extend(u16::try_from(*x).map_err(|_| text("The value does not fit this setting"))?.to_be_bytes());
        bytes.extend(u16::try_from(*y).map_err(|_| text("The value does not fit this setting"))?.to_be_bytes());
    }
    debug_assert_eq!(bytes.len(), 1 + 4 * stages.len());
    Ok(bytes)
}

fn zone_of(key: &str) -> Option<&'static Zone> {
    ZONES.iter().find(|z| z.key == key)
}

/// The change of a light setting (`light.<zone>.<field>`).  An effect is written once, with the
/// colour that is set at that moment; nothing else ever writes it again.
fn light_plan(k: &mut Known, rest: &str, value: &Value) -> Result<Option<Write>, String> {
    if !light_only(k.model) {
        return Err(text("There is no such setting").into());
    }
    let Some((zone, field)) = rest.split_once('.').and_then(|(z, f)| Some((zone_of(z)?, f))) else {
        return Err(text("There is no such setting").into());
    };
    let key = zone.key;
    let effects = k.effects(zone);
    let current = k.mem.effect.get(key).and_then(|n| effects.iter().find(|e| e.name == *n)).copied();
    let colour = k.mem.colour.get(key).copied().unwrap_or([255, 255, 255]);
    let direction = k.direction(key);
    let speed = k.mem.speed.get(key).copied().unwrap_or(2);
    let to_write =
        |k: &mut Known, e: &'static Effect, c: [u8; 3], dir: i64, speed: i64| -> Result<Option<Write>, String> {
            let attr: &'static str = leak_name(zone, e);
            let bytes = match e.uses {
                Uses::Nothing => b"1".to_vec(),
                Uses::Colour if k.uses_colour(e) => c.to_vec(),
                Uses::Colour => b"1".to_vec(),
                Uses::ColourSpeed => vec![speed as u8, c[0], c[1], c[2]],
                Uses::Direction => format!("{dir}").into_bytes(),
            };
            k.mem.effect.insert(key, e.name);
            k.mem.colour.insert(key, c);
            k.mem.direction.insert(key, dir);
            k.mem.speed.insert(key, speed);
            Ok(Some(Write { attr, bytes, remember: None }))
        };
    match field {
        "effect" => {
            let Some(e) = value.as_str().and_then(|n| effects.iter().find(|e| e.name == n)).copied() else {
                return refuse();
            };
            to_write(k, e, colour, direction, speed)
        }
        "color" => {
            let Some(c) = rgb(value) else { return refuse() };
            // a colour only means something to an effect that has one: otherwise "steady"
            let e = current.filter(|e| k.uses_colour(e)).or_else(|| {
                let has = |n: &str| effects.iter().find(|e| e.name == n).copied().filter(|e| k.uses_colour(e));
                has("static").or_else(|| effects.iter().find(|e| k.uses_colour(e)).copied())
            });
            match e {
                Some(e) => to_write(k, e, c, direction, speed),
                None => refuse(),
            }
        }
        "direction" => {
            let Some(d) = whole(value).filter(|d| k.model.wave_dirs.iter().any(|w| i64::from(*w) == *d)) else {
                return refuse();
            };
            match current.filter(|e| e.uses == Uses::Direction) {
                Some(e) => to_write(k, e, colour, d, speed),
                None => {
                    k.mem.direction.insert(key, d);
                    Ok(None)
                }
            }
        }
        "speed" => {
            let Some(s) = whole(value).filter(|s| SPEEDS.iter().any(|(v, _)| v == s)) else { return refuse() };
            match current.filter(|e| e.uses == Uses::ColourSpeed) {
                Some(e) => to_write(k, e, colour, direction, s),
                None => {
                    k.mem.speed.insert(key, s);
                    Ok(None)
                }
            }
        }
        "brightness" => {
            let Some(p) = whole(value).filter(|p| (0..=100).contains(p)) else { return refuse() };
            if !k.has(zone.brightness) {
                return Err(text("There is no such setting").into());
            }
            Ok(Some(Write {
                attr: zone.brightness,
                bytes: format!("{}\n", (p * 255 + 50) / 100).into_bytes(),
                remember: None,
            }))
        }
        _ => Err(text("There is no such setting").into()),
    }
}

/// The name of the file of an effect.  The names are few and fixed; each is made once.
fn leak_name(zone: &Zone, e: &Effect) -> &'static str {
    static NAMES: std::sync::Mutex<BTreeMap<String, &'static str>> = std::sync::Mutex::new(BTreeMap::new());
    let name = format!("{}matrix_effect_{}", zone.prefix, e.name);
    let mut names = NAMES.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(n) = names.get(&name) {
        return n;
    }
    let leaked: &'static str = Box::leak(name.clone().into_boxed_str());
    names.insert(name, leaked);
    leaked
}

#[cfg(test)]
mod tests;
