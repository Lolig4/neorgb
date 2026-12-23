// SPDX-License-Identifier: GPL-2.0-or-later
//! OpenRGB's device drivers (`openrgb`, built without Qt) behind a safe Rust API.
//!
//! ```no_run
//! use openrgb_sys::{Color, Session};
//!
//! let mut s = Session::open("/tmp/neorgb-openrgb")?;
//! println!("{} detectors compiled in", s.detectors()?.len());
//! s.detect()?; // talks to hardware: USB HID, I2C, serial ...
//! for dev in s.devices()? {
//!     dev.set_direct_mode()?;
//!     dev.set_all_colors(Color::new(255, 0, 0))?;
//!     dev.update_leds()?;
//!     dev.wait_for_update()?;
//! }
//! # Ok::<(), openrgb_sys::Error>(())
//! ```
//!
//! # Threading
//!
//! OpenRGB is a process-wide singleton with its own threads: one background thread runs
//! detection, and every controller has a thread that writes colour and mode updates to the
//! hardware. The rules this crate enforces:
//!
//! * **One session per process.** [`Session::open`] succeeds once; after the session is dropped
//!   or [`Session::shutdown`] has run, OpenRGB cannot be started again in the same process.
//! * **Configuration and detection take `&mut Session`.** [`Session::detect`],
//!   [`Session::set_detector_enabled`], [`Session::set_settings`] and friends cannot overlap
//!   with each other or with any [`Device`], because every [`Device`] borrows the session
//!   (`&Session`) and detection deletes the controllers it found before. The borrow checker
//!   therefore rules out use-after-free of devices across a rescan.
//! * **Device operations take `&self` and may be called from any thread** (`Session` and
//!   `Device` are `Send + Sync`). Each call takes OpenRGB's device-list lock for its duration, so
//!   it cannot race with a controller being removed (hot unplug) and a handle to a removed
//!   device yields [`Error::StaleDevice`] instead of touching freed memory. Colour and mode
//!   setters only change the in-memory state; [`Device::update_leds`] and
//!   [`Device::update_mode`] queue the transfer on the device's own thread and return
//!   immediately; [`Device::wait_for_update`] blocks until it is written.
//! * Each device-thread serialises its own hardware access; two [`Device`]s can be updated in
//!   parallel, two threads setting colours on the *same* device interleave per colour.
//! * `wait_for_update` holds the device-list lock while it waits (OpenRGB bounds it at 60 s), so
//!   other device calls and hot-plug registration wait meanwhile.
//! * Drop order is checked by the compiler: devices borrow the session, so the session cannot be
//!   shut down while devices are alive.
//!
//! # Hardware safety
//!
//! [`Session::detect`] probes every enabled detector: it opens HID devices, scans I2C/SMBus
//! buses and USB. Some controllers lock up on unexpected traffic. Use
//! [`Session::disable_all_detectors`] and [`Session::set_detector_enabled`] to probe only what you
//! need, and never run detection against a machine on which another OpenRGB instance owns the
//! devices.
//!
//! # Licence
//!
//! This crate is GPL-2.0-or-later. The OpenRGB sources it compiles are mostly GPL-2.0-or-later;
//! a few controllers are GPL-2.0-only and are only built with the `gpl2-only-drivers` feature,
//! see [`GPL2_ONLY_DRIVERS`] and [`EXCLUDED_FOR_LICENCE`]. With that feature the resulting binary
//! is effectively GPL-2.0-only.

use std::ffi::{CStr, CString, c_char, c_int};
use std::fmt;
use std::path::Path;

mod build_info {
    include!(concat!(env!("OUT_DIR"), "/build_info.rs"));
}
pub use build_info::{
    COMPILED_SOURCES, EXCLUDED_FOR_LICENCE, GPL2_ONLY_DRIVERS, HID_HOTPLUG, PATCHED_DETECTORS,
};

/// Raw bindings to `shim/orgb.h`. Not for direct use: nothing here is checked by the compiler.
pub mod ffi {
    use super::*;

    pub const ORGB_OK: c_int = 0;
    pub const ORGB_ERR_NOT_INIT: c_int = 1;
    pub const ORGB_ERR_ALREADY_INIT: c_int = 2;
    pub const ORGB_ERR_INVALID_ARG: c_int = 3;
    pub const ORGB_ERR_STALE: c_int = 4;
    pub const ORGB_ERR_RANGE: c_int = 5;
    pub const ORGB_ERR_UNSUPPORTED: c_int = 6;
    pub const ORGB_ERR_INTERNAL: c_int = 7;

    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct orgb_dev {
        pub index: u32,
        pub serial: u64,
    }

    unsafe extern "C" {
        pub fn orgb_last_error() -> *const c_char;
        pub fn orgb_free(s: *mut c_char);
        pub fn orgb_init(
            config_dir: *const c_char,
            log_level: c_int,
            log_to_console: c_int,
        ) -> c_int;
        pub fn orgb_shutdown() -> c_int;
        pub fn orgb_set_settings(key: *const c_char, json: *const c_char) -> c_int;
        pub fn orgb_get_settings(key: *const c_char) -> *mut c_char;
        pub fn orgb_save_settings() -> c_int;
        pub fn orgb_detectors() -> *mut c_char;
        pub fn orgb_print_udev_rules() -> c_int;
        pub fn orgb_udev_rules() -> *mut c_char;
        pub fn orgb_set_device_lock(
            acquire: Option<unsafe extern "C" fn(*const c_char)>,
            release: Option<unsafe extern "C" fn(*const c_char)>,
        ) -> c_int;
        pub fn orgb_set_detector_enabled(name: *const c_char, enabled: c_int) -> c_int;
        pub fn orgb_disable_all_detectors() -> c_int;
        pub fn orgb_detect() -> c_int;
        pub fn orgb_devices() -> *mut c_char;
        pub fn orgb_set_active_mode(d: orgb_dev, mode: u32) -> c_int;
        pub fn orgb_set_mode_params(
            d: orgb_dev,
            mode: u32,
            speed: i64,
            brightness: i64,
            direction: i64,
            color_mode: i64,
            colors: *const u32,
            n: usize,
        ) -> c_int;
        pub fn orgb_update_mode(d: orgb_dev) -> c_int;
        pub fn orgb_run_mode(
            d: orgb_dev,
            zone: i64,
            mode: u32,
            speed: i64,
            brightness: i64,
            direction: i64,
            colors: *const u32,
            n: usize,
        ) -> c_int;
        pub fn orgb_uses_sound(d: orgb_dev, uses: *mut c_int) -> c_int;
        pub fn orgb_set_sound_level(d: orgb_dev, percent: u32) -> c_int;
        pub fn orgb_set_custom_mode(d: orgb_dev) -> c_int;
        pub fn orgb_set_all_colors(d: orgb_dev, color: u32) -> c_int;
        pub fn orgb_set_zone_color(d: orgb_dev, zone: u32, color: u32) -> c_int;
        pub fn orgb_set_led_color(d: orgb_dev, led: u32, color: u32) -> c_int;
        pub fn orgb_set_colors(d: orgb_dev, colors: *const u32, n: usize) -> c_int;
        pub fn orgb_set_zone_colors(d: orgb_dev, zone: u32, colors: *const u32, n: usize) -> c_int;
        pub fn orgb_update_leds(d: orgb_dev) -> c_int;
        pub fn orgb_wait_update(d: orgb_dev) -> c_int;
        pub fn orgb_updating(d: orgb_dev, updating: *mut c_int) -> c_int;
        pub fn orgb_battery(d: orgb_dev, percent: *mut c_int, charging: *mut c_int) -> c_int;
        pub fn orgb_away(d: orgb_dev, away: *mut c_int) -> c_int;
        pub fn orgb_resize_zone(d: orgb_dev, zone: u32, new_size: u32) -> c_int;
    }
}

// ---------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------

/// Errors from OpenRGB or from this wrapper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The session was not started, or was shut down.
    NotInitialised(String),
    /// OpenRGB was already started in this process.
    AlreadyInitialised,
    /// An argument was rejected (embedded NUL, malformed JSON, ...).
    InvalidArgument(String),
    /// The device was removed or the device list changed since the handle was made.
    StaleDevice,
    /// A zone, LED, mode or size is outside the range the device allows.
    OutOfRange(String),
    /// The device cannot do this (zone not resizable, no direct mode).
    Unsupported(String),
    /// A C++ exception was caught inside OpenRGB.
    Internal(String),
    /// The shim returned text this crate could not parse (a bug).
    Parse(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotInitialised(m) => write!(f, "OpenRGB not initialised: {m}"),
            Error::AlreadyInitialised => {
                write!(f, "OpenRGB is already initialised in this process")
            }
            Error::InvalidArgument(m) => write!(f, "invalid argument: {m}"),
            Error::StaleDevice => write!(f, "device is gone or the device list changed"),
            Error::OutOfRange(m) => write!(f, "out of range: {m}"),
            Error::Unsupported(m) => write!(f, "unsupported: {m}"),
            Error::Internal(m) => write!(f, "OpenRGB internal error: {m}"),
            Error::Parse(m) => write!(f, "cannot parse OpenRGB output: {m}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

fn last_error() -> String {
    // SAFETY: orgb_last_error returns a NUL-terminated string owned by the calling thread.
    unsafe { CStr::from_ptr(ffi::orgb_last_error()) }
        .to_string_lossy()
        .into_owned()
}

fn check(code: c_int) -> Result<()> {
    match code {
        ffi::ORGB_OK => Ok(()),
        ffi::ORGB_ERR_NOT_INIT => Err(Error::NotInitialised(last_error())),
        ffi::ORGB_ERR_ALREADY_INIT => Err(Error::AlreadyInitialised),
        ffi::ORGB_ERR_INVALID_ARG => Err(Error::InvalidArgument(last_error())),
        ffi::ORGB_ERR_STALE => Err(Error::StaleDevice),
        ffi::ORGB_ERR_RANGE => Err(Error::OutOfRange(last_error())),
        ffi::ORGB_ERR_UNSUPPORTED => Err(Error::Unsupported(last_error())),
        _ => Err(Error::Internal(last_error())),
    }
}

/// Takes ownership of a malloc'd string from the shim.
fn take_string(p: *mut c_char) -> Result<String> {
    if p.is_null() {
        return Err(Error::Internal(last_error()));
    }
    // SAFETY: non-null, NUL-terminated, allocated with malloc by the shim; freed exactly once.
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    unsafe { ffi::orgb_free(p) };
    Ok(s)
}

fn cstr(s: &str, what: &str) -> Result<CString> {
    CString::new(s).map_err(|_| Error::InvalidArgument(format!("{what} contains a NUL byte")))
}

// ---------------------------------------------------------------------------------------------
// Data types
// ---------------------------------------------------------------------------------------------

/// An RGB colour. OpenRGB stores it as `0x00BBGGRR`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const BLACK: Color = Color::new(0, 0, 0);
    pub const WHITE: Color = Color::new(255, 255, 255);

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Color { r, g, b }
    }

    /// OpenRGB's `RGBColor` value.
    pub const fn to_raw(self) -> u32 {
        ((self.b as u32) << 16) | ((self.g as u32) << 8) | self.r as u32
    }

    pub const fn from_raw(raw: u32) -> Self {
        Color {
            r: raw as u8,
            g: (raw >> 8) as u8,
            b: (raw >> 16) as u8,
        }
    }
}

/// How a detector finds its devices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetectorKind {
    Hid,
    HidWrapped,
    I2c,
    I2cDram,
    I2cPci,
    UsbSerial,
    /// Detectors that open their own transport (network devices, legacy USB, ...).
    Other,
    /// Detectors that register more detectors when detection first runs (QMK).
    Dynamic,
}

/// One compiled-in detector, as OpenRGB lists it in its settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detector {
    pub name: String,
    pub kind: DetectorKind,
    pub enabled_by_default: bool,
    pub enabled: bool,
}

/// OpenRGB device types (same order as `device_type` in OpenRGB).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceType {
    Motherboard,
    Dram,
    Gpu,
    Cooler,
    LedStrip,
    Keyboard,
    Mouse,
    Mousemat,
    Headset,
    HeadsetStand,
    Gamepad,
    Light,
    Speaker,
    Virtual,
    Storage,
    Case,
    Microphone,
    Accessory,
    Keypad,
    Laptop,
    Monitor,
    Unknown,
    /// A value this crate does not know (OpenRGB added a type).
    Other(i32),
}

impl DeviceType {
    pub fn from_raw(v: i32) -> Self {
        use DeviceType::*;
        match v {
            0 => Motherboard,
            1 => Dram,
            2 => Gpu,
            3 => Cooler,
            4 => LedStrip,
            5 => Keyboard,
            6 => Mouse,
            7 => Mousemat,
            8 => Headset,
            9 => HeadsetStand,
            10 => Gamepad,
            11 => Light,
            12 => Speaker,
            13 => Virtual,
            14 => Storage,
            15 => Case,
            16 => Microphone,
            17 => Accessory,
            18 => Keypad,
            19 => Laptop,
            20 => Monitor,
            21 => Unknown,
            n => Other(n),
        }
    }
}

/// Shape of a zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneType {
    Single,
    Linear,
    Matrix,
    LinearLoop,
    MatrixLoopX,
    MatrixLoopY,
    Segmented,
    Other(u32),
}

impl ZoneType {
    pub fn from_raw(v: u32) -> Self {
        match v {
            0 => ZoneType::Single,
            1 => ZoneType::Linear,
            2 => ZoneType::Matrix,
            3 => ZoneType::LinearLoop,
            4 => ZoneType::MatrixLoopX,
            5 => ZoneType::MatrixLoopY,
            6 => ZoneType::Segmented,
            n => ZoneType::Other(n),
        }
    }
}

/// A group of LEDs (a fan, a header, a keyboard matrix ...).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone {
    pub index: u32,
    pub name: String,
    pub zone_type: ZoneType,
    pub leds_count: u32,
    pub leds_min: u32,
    pub leds_max: u32,
    /// Index of the zone's first LED in the device's LED list.
    pub start_index: u32,
    pub flags: u32,
    pub matrix_height: u32,
    pub matrix_width: u32,
    /// LED of each matrix cell, row by row (`matrix_width` per row); empty without a map.
    /// The numbers count from the zone's first LED.
    pub matrix: Vec<Option<u32>>,
    /// Modes the zone can run on its own; empty if it always does what the device does.
    pub modes: Vec<Mode>,
}

impl Zone {
    pub const FLAG_RESIZABLE_EFFECTS_ONLY: u32 = 1 << 0;
    pub const FLAG_RESIZABLE: u32 = 1 << 1;

    /// Whether [`Device::resize_zone`] can change the zone's LED count.
    pub fn resizable(&self) -> bool {
        self.flags & (Self::FLAG_RESIZABLE | Self::FLAG_RESIZABLE_EFFECTS_ONLY) != 0
            && self.leds_min != self.leds_max
    }
}

/// One LED and its current (in-memory) colour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Led {
    pub index: u32,
    pub name: String,
    pub color: Color,
}

/// A lighting mode of a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mode {
    pub index: u32,
    pub name: String,
    pub flags: u32,
    pub color_mode: ColorMode,
    pub speed_min: u32,
    pub speed_max: u32,
    pub speed: u32,
    pub brightness_min: u32,
    pub brightness_max: u32,
    pub brightness: u32,
    pub direction: u32,
    pub colors_min: u32,
    pub colors_max: u32,
    pub colors: Vec<Color>,
}

impl Mode {
    pub const FLAG_HAS_SPEED: u32 = 1 << 0;
    pub const FLAG_HAS_DIRECTION_LR: u32 = 1 << 1;
    pub const FLAG_HAS_BRIGHTNESS: u32 = 1 << 4;
    pub const FLAG_HAS_PER_LED_COLOR: u32 = 1 << 5;
    pub const FLAG_HAS_MODE_SPECIFIC_COLOR: u32 = 1 << 6;
    pub const FLAG_HAS_RANDOM_COLOR: u32 = 1 << 7;
    pub const FLAG_MANUAL_SAVE: u32 = 1 << 8;
    pub const FLAG_AUTOMATIC_SAVE: u32 = 1 << 9;

    pub fn has_speed(&self) -> bool {
        self.flags & Self::FLAG_HAS_SPEED != 0
    }
    /// It moves to the left (direction 0) or to the right (1).
    pub fn has_left_right(&self) -> bool {
        self.flags & Self::FLAG_HAS_DIRECTION_LR != 0
    }
    /// The device stores every change by itself.
    pub fn saves(&self) -> bool {
        self.flags & Self::FLAG_AUTOMATIC_SAVE != 0
    }
    pub fn has_brightness(&self) -> bool {
        self.flags & Self::FLAG_HAS_BRIGHTNESS != 0
    }
    /// Per-LED colours are possible in this mode (what OpenRGB calls direct control).
    pub fn has_per_led_color(&self) -> bool {
        self.flags & Self::FLAG_HAS_PER_LED_COLOR != 0
    }
}

/// How a mode takes its colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorMode {
    None,
    PerLed,
    ModeSpecific,
    Random,
    Other(u32),
}

impl ColorMode {
    pub fn from_raw(v: u32) -> Self {
        match v {
            0 => ColorMode::None,
            1 => ColorMode::PerLed,
            2 => ColorMode::ModeSpecific,
            3 => ColorMode::Random,
            n => ColorMode::Other(n),
        }
    }
    pub fn to_raw(self) -> u32 {
        match self {
            ColorMode::None => 0,
            ColorMode::PerLed => 1,
            ColorMode::ModeSpecific => 2,
            ColorMode::Random => 3,
            ColorMode::Other(n) => n,
        }
    }
}

/// Everything OpenRGB knows about a device at one instant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub name: String,
    pub vendor: String,
    pub description: String,
    pub version: String,
    pub serial: String,
    pub location: String,
    pub display_name: String,
    pub device_type: DeviceType,
    /// OpenRGB's own name for the type ("Keyboard", "LED Strip", ...).
    pub device_type_name: String,
    pub flags: u32,
    pub active_mode: i32,
    pub zones: Vec<Zone>,
    pub leds: Vec<Led>,
    pub modes: Vec<Mode>,
}

impl DeviceInfo {
    /// Index of the mode OpenRGB's "direct" control uses (`Direct`, then `Custom`, then `Static`
    /// with per-LED or mode-specific colours).
    pub fn direct_mode(&self) -> Option<u32> {
        for wanted in ["Direct", "Custom", "Static"] {
            for m in &self.modes {
                if m.name == wanted
                    && matches!(m.color_mode, ColorMode::PerLed | ColorMode::ModeSpecific)
                {
                    return Some(m.index);
                }
            }
        }
        None
    }
}

/// Mode parameters to change; `None` leaves a value alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModeParams {
    pub speed: Option<u32>,
    pub brightness: Option<u32>,
    pub direction: Option<u32>,
    pub color_mode: Option<ColorMode>,
    /// Replaces the mode-specific colour list (length must be within `colors_min..=colors_max`).
    pub colors: Option<Vec<Color>>,
}

// ---------------------------------------------------------------------------------------------
// Parsing the shim's text format
// ---------------------------------------------------------------------------------------------

fn num<T: std::str::FromStr>(s: &str, what: &str) -> Result<T> {
    s.parse()
        .map_err(|_| Error::Parse(format!("bad {what}: {s:?}")))
}

fn field<'a>(f: &[&'a str], i: usize, what: &str) -> Result<&'a str> {
    f.get(i)
        .copied()
        .ok_or_else(|| Error::Parse(format!("missing {what}")))
}

fn parse_detectors(text: &str) -> Result<Vec<Detector>> {
    text.lines()
        .map(|l| {
            let f: Vec<&str> = l.splitn(4, '\t').collect();
            let kind = match field(&f, 0, "kind")? {
                "hid" => DetectorKind::Hid,
                "hid_wrapped" => DetectorKind::HidWrapped,
                "i2c" => DetectorKind::I2c,
                "i2c_dram" => DetectorKind::I2cDram,
                "i2c_pci" => DetectorKind::I2cPci,
                "usb_serial" => DetectorKind::UsbSerial,
                "other" => DetectorKind::Other,
                "dynamic" => DetectorKind::Dynamic,
                k => return Err(Error::Parse(format!("unknown detector kind {k:?}"))),
            };
            Ok(Detector {
                kind,
                enabled_by_default: field(&f, 1, "default")? == "1",
                enabled: field(&f, 2, "enabled")? == "1",
                name: field(&f, 3, "name")?.to_string(),
            })
        })
        .collect()
}

/// A `mode` or `zone_mode` line.
fn parse_mode(f: &[&str]) -> Result<Mode> {
    let colors = field(f, 14, "colors")
        .unwrap_or("")
        .split(',')
        .filter(|s| !s.is_empty())
        .map(|s| num::<u32>(s, "mode color").map(Color::from_raw))
        .collect::<Result<Vec<_>>>()?;
    Ok(Mode {
        index: num(field(f, 1, "mode idx")?, "mode idx")?,
        name: field(f, 2, "mode name")?.to_string(),
        flags: num(field(f, 3, "mode flags")?, "mode flags")?,
        color_mode: ColorMode::from_raw(num(field(f, 4, "color mode")?, "color mode")?),
        speed_min: num(field(f, 5, "speed_min")?, "speed_min")?,
        speed_max: num(field(f, 6, "speed_max")?, "speed_max")?,
        speed: num(field(f, 7, "speed")?, "speed")?,
        brightness_min: num(field(f, 8, "brightness_min")?, "brightness_min")?,
        brightness_max: num(field(f, 9, "brightness_max")?, "brightness_max")?,
        brightness: num(field(f, 10, "brightness")?, "brightness")?,
        direction: num(field(f, 11, "direction")?, "direction")?,
        colors_min: num(field(f, 12, "colors_min")?, "colors_min")?,
        colors_max: num(field(f, 13, "colors_max")?, "colors_max")?,
        colors,
    })
}

fn parse_devices(text: &str) -> Result<Vec<(ffi::orgb_dev, DeviceInfo)>> {
    let mut out = Vec::new();
    let mut cur: Option<(ffi::orgb_dev, DeviceInfo)> = None;
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f[0] {
            "device" => {
                let handle = ffi::orgb_dev {
                    index: num(field(&f, 1, "index")?, "index")?,
                    serial: num(field(&f, 2, "serial")?, "serial")?,
                };
                let info = DeviceInfo {
                    name: String::new(),
                    vendor: String::new(),
                    description: String::new(),
                    version: String::new(),
                    serial: String::new(),
                    location: String::new(),
                    display_name: String::new(),
                    device_type: DeviceType::Unknown,
                    device_type_name: String::new(),
                    flags: 0,
                    active_mode: 0,
                    zones: Vec::new(),
                    leds: Vec::new(),
                    modes: Vec::new(),
                };
                cur = Some((handle, info));
            }
            "end" => out.extend(cur.take()),
            key => {
                let (_, d) = cur
                    .as_mut()
                    .ok_or_else(|| Error::Parse(format!("{key} outside device")))?;
                let text = |i| field(&f, i, key).map(str::to_string);
                match key {
                    "name" => d.name = text(1)?,
                    "vendor" => d.vendor = text(1)?,
                    "description" => d.description = text(1)?,
                    "version" => d.version = text(1)?,
                    "serial" => d.serial = text(1)?,
                    "location" => d.location = text(1)?,
                    "display_name" => d.display_name = text(1)?,
                    "type" => {
                        d.device_type = DeviceType::from_raw(num(field(&f, 1, "type")?, "type")?);
                        d.device_type_name = text(2)?;
                    }
                    "flags" => d.flags = num(field(&f, 1, "flags")?, "flags")?,
                    "active_mode" => {
                        d.active_mode = num(field(&f, 1, "active_mode")?, "active_mode")?
                    }
                    "zone" => d.zones.push(Zone {
                        index: num(field(&f, 1, "zone idx")?, "zone idx")?,
                        name: text(2)?,
                        zone_type: ZoneType::from_raw(num(
                            field(&f, 3, "zone type")?,
                            "zone type",
                        )?),
                        leds_count: num(field(&f, 4, "leds")?, "leds")?,
                        leds_min: num(field(&f, 5, "min")?, "min")?,
                        leds_max: num(field(&f, 6, "max")?, "max")?,
                        start_index: num(field(&f, 7, "start")?, "start")?,
                        flags: num(field(&f, 8, "flags")?, "zone flags")?,
                        matrix_height: num(field(&f, 9, "mat_h")?, "mat_h")?,
                        matrix_width: num(field(&f, 10, "mat_w")?, "mat_w")?,
                        matrix: f
                            .get(11)
                            .unwrap_or(&"")
                            .split(',')
                            .filter(|c| !c.is_empty())
                            .map(|c| {
                                if c == "-" {
                                    Ok(None)
                                } else {
                                    num(c, "matrix cell").map(Some)
                                }
                            })
                            .collect::<Result<Vec<_>>>()?,
                        modes: vec![],
                    }),
                    "led" => d.leds.push(Led {
                        index: num(field(&f, 1, "led idx")?, "led idx")?,
                        name: text(2)?,
                        color: Color::from_raw(num(field(&f, 3, "color")?, "color")?),
                    }),
                    "mode" => d.modes.push(parse_mode(&f)?),
                    "zone_mode" => {
                        let at: usize = num(field(&f, 15, "mode zone")?, "mode zone")?;
                        let zone = d
                            .zones
                            .get_mut(at)
                            .ok_or_else(|| Error::Parse("mode of no zone".into()))?;
                        zone.modes.push(parse_mode(&f)?);
                    }
                    other => return Err(Error::Parse(format!("unknown key {other:?}"))),
                }
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Detector list without a session
// ---------------------------------------------------------------------------------------------

/// All detectors compiled into this build, each name once, sorted. Needs no session and does not
/// touch hardware or any configuration directory. `enabled` is the default here.
pub fn compiled_detectors() -> Result<Vec<Detector>> {
    // SAFETY: orgb_detectors may be called at any time.
    parse_detectors(&take_string(unsafe { ffi::orgb_detectors() })?)
}

/// Prints udev rules that give the logged-in user access to every device this build knows.
/// Needs no session.
pub fn print_udev_rules() -> Result<()> {
    // SAFETY: only reads tables filled by static initialisers.
    check(unsafe { ffi::orgb_print_udev_rules() })
}

// ---------------------------------------------------------------------------------------------
// Device lock
// ---------------------------------------------------------------------------------------------

/// What the program that hosts the drivers does so that nobody else talks to a device while a
/// driver does.  A driver calls `acquire` before a command and `release` after its answer, on
/// its own threads.  `path` is the device's HID node, `/dev/hidraw5`.  `acquire` may block; a
/// thread that holds the lock does not ask again before it has released.
pub trait DeviceLock: Send + Sync {
    fn acquire(&self, path: &str);
    fn release(&self, path: &str);
}

static DEVICE_LOCK: std::sync::OnceLock<&'static dyn DeviceLock> = std::sync::OnceLock::new();

/// Runs `f` with the registered lock and the path.  A panic stops here: it must not reach C++.
fn with_lock(path: *const c_char, f: fn(&dyn DeviceLock, &str)) {
    let Some(lock) = DEVICE_LOCK.get() else {
        return;
    };
    // SAFETY: the drivers pass a NUL-terminated path that lives through the call.
    let path = unsafe { CStr::from_ptr(path) }.to_string_lossy();
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(*lock, &path)));
}

unsafe extern "C" fn lock_acquire(path: *const c_char) {
    with_lock(path, |l, p| l.acquire(p));
}

unsafe extern "C" fn lock_release(path: *const c_char) {
    with_lock(path, |l, p| l.release(p));
}

/// Makes the drivers take `lock` around every command and its answer.  Without it they do not
/// lock.  Call it once, before [`Session::init`]; a second call fails.
pub fn set_device_lock(lock: &'static dyn DeviceLock) -> Result<()> {
    DEVICE_LOCK
        .set(lock)
        .map_err(|_| Error::InvalidArgument("the device lock is already set".into()))?;
    // SAFETY: both are functions of this crate that live as long as the process.
    check(unsafe { ffi::orgb_set_device_lock(Some(lock_acquire), Some(lock_release)) })
}

/// The USB devices this build drives, as `(vendor, product)`; a product of `None` stands for
/// any of that vendor.  Read from the udev rules, which list every compiled-in HID and
/// libusb device, so a new OpenRGB version is covered without a list of ours.  Needs no
/// session.
pub fn usb_ids() -> Result<Vec<(u16, Option<u16>)>> {
    // SAFETY: only reads tables filled by static initialisers.
    let rules = take_string(unsafe { ffi::orgb_udev_rules() })?;
    Ok(parse_usb_ids(&rules))
}

fn parse_usb_ids(rules: &str) -> Vec<(u16, Option<u16>)> {
    let value = |line: &str, key: &str| {
        let rest = line
            .split_once(key)?
            .1
            .trim_start()
            .strip_prefix("==")?
            .trim_start()
            .strip_prefix('"')?;
        u16::from_str_radix(rest.split('"').next()?, 16).ok()
    };
    let mut ids: Vec<_> = rules
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| Some((value(l, "ATTRS{idVendor}")?, value(l, "ATTRS{idProduct}"))))
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

// ---------------------------------------------------------------------------------------------
// Session
// ---------------------------------------------------------------------------------------------

/// Start-up options for [`Session::init`].
#[derive(Clone, Debug)]
pub struct Options<'a> {
    /// Where OpenRGB keeps its settings (`OpenRGB.json`), profiles and logs. Created if missing.
    /// OpenRGB's own `~/.config/OpenRGB` is never touched unless you pass it here.
    pub config_dir: &'a Path,
    /// 0 (fatal) to 6 (trace); `None` keeps OpenRGB's default (3, info).
    pub log_level: Option<u8>,
    /// Also print OpenRGB's log to stdout.
    pub log_to_console: bool,
}

/// The running OpenRGB instance. At most one exists per process; see the crate docs for the
/// threading rules. Dropping it shuts OpenRGB down (waits for detection, deletes the devices).
#[derive(Debug)]
pub struct Session {
    live: bool,
}

impl Session {
    /// Starts OpenRGB with `config_dir` and default options. Does not detect anything.
    pub fn open(config_dir: impl AsRef<Path>) -> Result<Session> {
        Session::init(&Options {
            config_dir: config_dir.as_ref(),
            log_level: None,
            log_to_console: false,
        })
    }

    pub fn init(opts: &Options<'_>) -> Result<Session> {
        let dir = opts
            .config_dir
            .to_str()
            .ok_or_else(|| Error::InvalidArgument("config_dir is not UTF-8".into()))?;
        let dir = cstr(dir, "config_dir")?;
        let level = opts.log_level.map(c_int::from).unwrap_or(-1);
        // SAFETY: valid NUL-terminated string.
        check(unsafe { ffi::orgb_init(dir.as_ptr(), level, opts.log_to_console as c_int) })?;
        Ok(Session { live: true })
    }

    /// Detectors compiled in, with their enabled state in this session's settings.
    pub fn detectors(&self) -> Result<Vec<Detector>> {
        compiled_detectors()
    }

    /// Enables or disables a detector by name, effective for the next [`Session::detect`].
    /// Fails with [`Error::OutOfRange`] for names that are not compiled in.
    pub fn set_detector_enabled(&mut self, name: &str, enabled: bool) -> Result<()> {
        let n = cstr(name, "detector name")?;
        // SAFETY: valid string; &mut self excludes concurrent detection.
        check(unsafe { ffi::orgb_set_detector_enabled(n.as_ptr(), enabled as c_int) })
    }

    /// Disables every detector.
    pub fn disable_all_detectors(&mut self) -> Result<()> {
        // SAFETY: &mut self excludes concurrent detection.
        check(unsafe { ffi::orgb_disable_all_detectors() })
    }

    /// Disables everything except the named detectors.
    pub fn enable_only<S: AsRef<str>>(&mut self, names: &[S]) -> Result<()> {
        self.disable_all_detectors()?;
        for n in names {
            self.set_detector_enabled(n.as_ref(), true)?;
        }
        Ok(())
    }

    /// Replaces a section of OpenRGB's settings (e.g. `"Detectors"`, `"DebugDevices"`) with the
    /// given JSON object. In memory only, until [`Session::save_settings`] (OpenRGB also writes
    /// the file itself when detection starts).
    pub fn set_settings(&mut self, key: &str, json: &str) -> Result<()> {
        let (k, j) = (cstr(key, "key")?, cstr(json, "json")?);
        // SAFETY: valid strings; &mut self excludes concurrent detection.
        check(unsafe { ffi::orgb_set_settings(k.as_ptr(), j.as_ptr()) })
    }

    /// A settings section as JSON text (`{}` when empty).
    pub fn settings(&self, key: &str) -> Result<String> {
        let k = cstr(key, "key")?;
        // SAFETY: valid string.
        take_string(unsafe { ffi::orgb_get_settings(k.as_ptr()) })
    }

    pub fn save_settings(&mut self) -> Result<()> {
        // SAFETY: &mut self excludes concurrent detection.
        check(unsafe { ffi::orgb_save_settings() })
    }

    /// Runs device detection with the enabled detectors and waits for it to finish. This
    /// *talks to hardware*. Devices from an earlier call are deleted first, which is why it
    /// needs `&mut self`: no [`Device`] can be alive across it.
    pub fn detect(&mut self) -> Result<()> {
        // SAFETY: &mut self: no Device borrows exist, no other detection runs.
        check(unsafe { ffi::orgb_detect() })
    }

    /// The devices found by the last detection (and hot-plugged since, if HID hotplug is built in).
    pub fn devices(&self) -> Result<Vec<Device<'_>>> {
        // SAFETY: always callable on a running session.
        let text = take_string(unsafe { ffi::orgb_devices() })?;
        Ok(parse_devices(&text)?
            .into_iter()
            .map(|(handle, info)| Device {
                session: self,
                handle,
                info,
            })
            .collect())
    }

    /// Shuts OpenRGB down and reports errors (dropping the session does the same silently).
    pub fn shutdown(mut self) -> Result<()> {
        self.live = false;
        // SAFETY: consuming self: no Device borrows exist.
        check(unsafe { ffi::orgb_shutdown() })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.live {
            // SAFETY: Drop runs only when no Device borrows exist.
            let _ = unsafe { ffi::orgb_shutdown() };
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Device
// ---------------------------------------------------------------------------------------------

/// A detected device. Holds a snapshot ([`Device::info`]) taken when it was listed; colour and
/// mode changes are not reflected in it until [`Device::refresh`].
#[derive(Debug)]
pub struct Device<'s> {
    session: &'s Session,
    handle: ffi::orgb_dev,
    info: DeviceInfo,
}

impl Device<'_> {
    pub fn info(&self) -> &DeviceInfo {
        &self.info
    }

    pub fn name(&self) -> &str {
        &self.info.name
    }

    /// Re-reads the device (colours, active mode, zone sizes). [`Error::StaleDevice`] if gone.
    pub fn refresh(&mut self) -> Result<&DeviceInfo> {
        // SAFETY: always callable on a running session.
        let text = take_string(unsafe { ffi::orgb_devices() })?;
        let found = parse_devices(&text)?
            .into_iter()
            .find(|(h, _)| h.serial == self.handle.serial);
        match found {
            Some((h, info)) => {
                self.handle = h;
                self.info = info;
                Ok(&self.info)
            }
            None => Err(Error::StaleDevice),
        }
    }

    /// Sets the active mode (does not send; follow with [`Device::update_mode`]).
    pub fn set_active_mode(&self, mode: u32) -> Result<()> {
        // SAFETY: handle is validated by the shim under the device-list lock.
        check(unsafe { ffi::orgb_set_active_mode(self.handle, mode) })
    }

    /// Changes mode parameters; values are checked against the mode's limits. Does not send.
    pub fn set_mode_params(&self, mode: u32, p: &ModeParams) -> Result<()> {
        let colors: Vec<u32> = p
            .colors
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|c| c.to_raw())
            .collect();
        let opt = |v: Option<u32>| v.map(i64::from).unwrap_or(-1);
        // SAFETY: pointer/length of a live Vec; handle validated by the shim.
        check(unsafe {
            ffi::orgb_set_mode_params(
                self.handle,
                mode,
                opt(p.speed),
                opt(p.brightness),
                opt(p.direction),
                p.color_mode.map(|c| i64::from(c.to_raw())).unwrap_or(-1),
                if colors.is_empty() {
                    std::ptr::null()
                } else {
                    colors.as_ptr()
                },
                colors.len(),
            )
        })
    }

    /// Queues the active mode on the device thread and returns.
    pub fn update_mode(&self) -> Result<()> {
        // SAFETY: handle validated by the shim.
        check(unsafe { ffi::orgb_update_mode(self.handle) })
    }

    /// Runs a mode on one zone, with the index of one of its own modes, or with `None` on the
    /// whole device, so that no zone keeps a mode of its own.  `color_mode` is not used.
    pub fn run_mode(&self, zone: Option<u32>, mode: u32, p: &ModeParams) -> Result<()> {
        let colors: Vec<u32> = p
            .colors
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|c| c.to_raw())
            .collect();
        let opt = |v: Option<u32>| v.map_or(-1, i64::from);
        // SAFETY: pointer/length of a live Vec; handle validated by the shim.
        check(unsafe {
            ffi::orgb_run_mode(
                self.handle,
                opt(zone),
                mode,
                opt(p.speed),
                opt(p.brightness),
                opt(p.direction),
                colors.as_ptr(),
                colors.len(),
            )
        })
    }

    /// Whether a mode runs that follows the sound and needs [`Device::set_sound_level`].
    pub fn uses_sound(&self) -> Result<bool> {
        let mut uses = 0;
        // SAFETY: handle validated by the shim, the pointer is valid for the call.
        check(unsafe { ffi::orgb_uses_sound(self.handle, &mut uses) })?;
        Ok(uses != 0)
    }

    /// How loud it is right now, in percent.
    pub fn set_sound_level(&self, percent: u32) -> Result<()> {
        // SAFETY: handle validated by the shim.
        check(unsafe { ffi::orgb_set_sound_level(self.handle, percent) })
    }

    /// Switches to the device's per-LED mode (Direct, else Custom, else Static) and queues the
    /// change. [`Error::Unsupported`] if there is none.
    pub fn set_direct_mode(&self) -> Result<()> {
        // SAFETY: handle validated by the shim.
        check(unsafe { ffi::orgb_set_custom_mode(self.handle) })
    }

    pub fn set_all_colors(&self, color: Color) -> Result<()> {
        // SAFETY: handle validated by the shim.
        check(unsafe { ffi::orgb_set_all_colors(self.handle, color.to_raw()) })
    }

    pub fn set_zone_color(&self, zone: u32, color: Color) -> Result<()> {
        // SAFETY: handle validated by the shim.
        check(unsafe { ffi::orgb_set_zone_color(self.handle, zone, color.to_raw()) })
    }

    pub fn set_led_color(&self, led: u32, color: Color) -> Result<()> {
        // SAFETY: handle validated by the shim.
        check(unsafe { ffi::orgb_set_led_color(self.handle, led, color.to_raw()) })
    }

    /// Sets the first `colors.len()` LEDs of the device in LED order.
    pub fn set_colors(&self, colors: &[Color]) -> Result<()> {
        let raw: Vec<u32> = colors.iter().map(|c| c.to_raw()).collect();
        // SAFETY: pointer/length of a live Vec; handle validated by the shim.
        check(unsafe { ffi::orgb_set_colors(self.handle, raw.as_ptr(), raw.len()) })
    }

    /// Sets the first `colors.len()` LEDs of one zone.
    pub fn set_zone_colors(&self, zone: u32, colors: &[Color]) -> Result<()> {
        let raw: Vec<u32> = colors.iter().map(|c| c.to_raw()).collect();
        // SAFETY: pointer/length of a live Vec; handle validated by the shim.
        check(unsafe { ffi::orgb_set_zone_colors(self.handle, zone, raw.as_ptr(), raw.len()) })
    }

    /// Queues the current colours on the device thread and returns.
    pub fn update_leds(&self) -> Result<()> {
        // SAFETY: handle validated by the shim.
        check(unsafe { ffi::orgb_update_leds(self.handle) })
    }

    /// Blocks until queued updates are written to the hardware (see the crate docs for the lock
    /// this holds).
    pub fn wait_for_update(&self) -> Result<()> {
        // SAFETY: handle validated by the shim.
        check(unsafe { ffi::orgb_wait_update(self.handle) })
    }

    /// Whether an update is still queued or being written; setting colours would wait for it.
    pub fn is_updating(&self) -> Result<bool> {
        let mut updating = 0;
        // SAFETY: handle validated by the shim, the pointer is valid for the call.
        check(unsafe { ffi::orgb_updating(self.handle, &mut updating) })?;
        Ok(updating != 0)
    }

    /// Charge in percent and whether it is charging; `None` without a battery or a reading.
    pub fn battery(&self) -> Result<Option<(u8, bool)>> {
        let (mut percent, mut charging) = (-1, 0);
        // SAFETY: handle validated by the shim, both pointers are valid for the call.
        check(unsafe { ffi::orgb_battery(self.handle, &mut percent, &mut charging) })?;
        Ok(u8::try_from(percent).ok().map(|p| (p, charging != 0)))
    }

    /// Whether the device is known to be switched off, asleep or out of reach.
    pub fn away(&self) -> Result<bool> {
        let mut away = 0;
        // SAFETY: handle validated by the shim, the pointer is valid for the call.
        check(unsafe { ffi::orgb_away(self.handle, &mut away) })?;
        Ok(away != 0)
    }

    /// Changes the LED count of a resizable zone, within the zone's `leds_min..=leds_max`.
    /// The device's LED list changes: call [`Device::refresh`] afterwards.
    pub fn resize_zone(&self, zone: u32, new_size: u32) -> Result<()> {
        // SAFETY: handle validated by the shim.
        check(unsafe { ffi::orgb_resize_zone(self.handle, zone, new_size) })
    }

    /// The session this device belongs to.
    pub fn session(&self) -> &Session {
        self.session
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn color_roundtrip() {
        let c = Color::new(1, 2, 3);
        assert_eq!(c.to_raw(), 0x0003_0201);
        assert_eq!(Color::from_raw(c.to_raw()), c);
    }

    #[test]
    fn parses_device_text() {
        let t = "device\t0\t7\nname\tX\nvendor\tV\ndescription\tD\nversion\t1\nserial\tS\nlocation\tL\ndisplay_name\t\n\
                 type\t5\tKeyboard\nflags\t1\nactive_mode\t0\n\
                 zone\t0\tZ\t2\t2\t2\t2\t0\t0\t1\t3\t1,-,0\nzone\t1\tY\t1\t0\t0\t9\t2\t2\t0\t0\n\
                 led\t0\tA\t0\nled\t1\tB\t66051\n\
                 mode\t0\tDirect\t32\t1\t0\t0\t0\t0\t0\t0\t0\t0\t0\t\nend\n";
        let v = parse_devices(t).unwrap();
        assert_eq!(v.len(), 1);
        let (h, d) = &v[0];
        assert_eq!((h.index, h.serial), (0, 7));
        assert_eq!(d.device_type, DeviceType::Keyboard);
        assert_eq!(d.leds[1].color, Color::new(3, 2, 1));
        assert_eq!(d.direct_mode(), Some(0));
        assert_eq!(d.zones[0].matrix, [Some(1), None, Some(0)]);
        assert_eq!((d.zones[1].matrix_width, d.zones[1].matrix.len()), (0, 0));
    }
    struct Log(std::sync::Mutex<Vec<String>>);

    impl DeviceLock for Log {
        fn acquire(&self, path: &str) {
            self.0.lock().unwrap().push(format!("acquire {path}"));
            if path == "/dev/panics" {
                panic!("a hook failed");
            }
        }

        fn release(&self, path: &str) {
            self.0.lock().unwrap().push(format!("release {path}"));
        }
    }

    #[test]
    fn the_device_lock_reaches_the_hooks_and_stops_panics() {
        // nothing set: the drivers' calls do nothing
        // SAFETY: C strings that live through the call
        unsafe {
            lock_acquire(c"/dev/hidraw1".as_ptr());
            lock_release(c"/dev/hidraw1".as_ptr());
        }
        let log: &'static Log = Box::leak(Box::new(Log(Default::default())));
        set_device_lock(log).unwrap();
        // SAFETY: as above
        unsafe {
            lock_acquire(c"/dev/hidraw1".as_ptr());
            lock_release(c"/dev/hidraw1".as_ptr());
            lock_acquire(c"/dev/panics".as_ptr()); // must not unwind into the caller
        }
        assert_eq!(
            *log.0.lock().unwrap(),
            [
                "acquire /dev/hidraw1",
                "release /dev/hidraw1",
                "acquire /dev/panics"
            ]
        );
        assert!(set_device_lock(log).is_err(), "only once");
    }
}
