//! Settings that mice store themselves (DPI, polling rate, buttons, their own light), through
//! libratbag.  The library is not thread safe: one [`Session`] with its [`Mouse`]s stays on one
//! thread, which the raw pointers in both make sure of.

pub mod extras;

use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::{Path, PathBuf};

#[allow(non_camel_case_types)]
mod ffi {
    use super::*;
    use std::marker::{PhantomData, PhantomPinned};
    macro_rules! opaque {
        ($($name:ident)*) => { $(#[repr(C)] pub struct $name { _p: [u8; 0], _m: PhantomData<(*mut u8, PhantomPinned)> })* };
    }
    opaque!(ratbag ratbag_device ratbag_profile ratbag_resolution ratbag_button ratbag_button_macro ratbag_led udev udev_device udev_enumerate udev_list_entry);

    #[repr(C)]
    pub struct ratbag_interface {
        pub open_restricted: extern "C" fn(*const c_char, c_int, *mut c_void) -> c_int,
        pub close_restricted: extern "C" fn(c_int, *mut c_void),
    }
    // SAFETY: two function pointers, never changed.
    unsafe impl Sync for ratbag_interface {}

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct ratbag_color {
        pub red: c_uint,
        pub green: c_uint,
        pub blue: c_uint,
    }

    unsafe extern "C" {
        pub fn open(path: *const c_char, flags: c_int, ...) -> c_int;
        pub fn close(fd: c_int) -> c_int;

        pub fn udev_new() -> *mut udev;
        pub fn udev_unref(u: *mut udev) -> *mut udev;
        pub fn udev_enumerate_new(u: *mut udev) -> *mut udev_enumerate;
        pub fn udev_enumerate_unref(e: *mut udev_enumerate) -> *mut udev_enumerate;
        pub fn udev_enumerate_add_match_subsystem(
            e: *mut udev_enumerate,
            s: *const c_char,
        ) -> c_int;
        pub fn udev_enumerate_scan_devices(e: *mut udev_enumerate) -> c_int;
        pub fn udev_enumerate_get_list_entry(e: *mut udev_enumerate) -> *mut udev_list_entry;
        pub fn udev_list_entry_get_next(l: *mut udev_list_entry) -> *mut udev_list_entry;
        pub fn udev_list_entry_get_name(l: *mut udev_list_entry) -> *const c_char;
        pub fn udev_device_new_from_syspath(u: *mut udev, path: *const c_char) -> *mut udev_device;
        pub fn udev_device_unref(d: *mut udev_device) -> *mut udev_device;
        pub fn udev_device_get_sysname(d: *mut udev_device) -> *const c_char;

        pub fn ratbag_create_context(i: *const ratbag_interface, data: *mut c_void) -> *mut ratbag;
        pub fn ratbag_unref(r: *mut ratbag) -> *mut ratbag;
        pub fn ratbag_device_new_from_udev_device(
            r: *mut ratbag,
            u: *mut udev_device,
            out: *mut *mut ratbag_device,
        ) -> c_int;
        pub fn ratbag_device_unref(d: *mut ratbag_device) -> *mut ratbag_device;
        pub fn ratbag_device_get_name(d: *const ratbag_device) -> *const c_char;
        pub fn ratbag_device_get_device_type(d: *const ratbag_device) -> c_int;
        pub fn ratbag_device_get_vendor_id(d: *const ratbag_device) -> u32;
        pub fn ratbag_device_get_product_id(d: *const ratbag_device) -> u32;
        pub fn ratbag_device_commit(d: *mut ratbag_device) -> c_int;
        pub fn ratbag_device_get_num_profiles(d: *const ratbag_device) -> c_uint;
        pub fn ratbag_device_get_num_buttons(d: *const ratbag_device) -> c_uint;
        pub fn ratbag_device_get_num_leds(d: *const ratbag_device) -> c_uint;
        pub fn ratbag_device_get_profile(d: *mut ratbag_device, i: c_uint) -> *mut ratbag_profile;

        pub fn ratbag_profile_unref(p: *mut ratbag_profile) -> *mut ratbag_profile;
        pub fn ratbag_profile_has_capability(p: *const ratbag_profile, cap: c_int) -> bool;
        pub fn ratbag_profile_is_enabled(p: *const ratbag_profile) -> bool;
        pub fn ratbag_profile_is_active(p: *const ratbag_profile) -> bool;
        pub fn ratbag_profile_set_active(p: *mut ratbag_profile) -> c_int;
        pub fn ratbag_profile_get_report_rate(p: *const ratbag_profile) -> c_int;
        pub fn ratbag_profile_set_report_rate(p: *mut ratbag_profile, hz: c_uint) -> c_int;
        pub fn ratbag_profile_get_report_rate_list(
            p: *const ratbag_profile,
            r: *mut c_uint,
            n: usize,
        ) -> usize;
        pub fn ratbag_profile_get_num_resolutions(p: *const ratbag_profile) -> c_uint;
        pub fn ratbag_profile_get_resolution(
            p: *mut ratbag_profile,
            i: c_uint,
        ) -> *mut ratbag_resolution;
        pub fn ratbag_profile_get_button(p: *mut ratbag_profile, i: c_uint) -> *mut ratbag_button;
        pub fn ratbag_profile_get_led(p: *mut ratbag_profile, i: c_uint) -> *mut ratbag_led;

        pub fn ratbag_resolution_unref(r: *mut ratbag_resolution) -> *mut ratbag_resolution;
        pub fn ratbag_resolution_has_capability(r: *const ratbag_resolution, cap: c_int) -> bool;
        pub fn ratbag_resolution_set_dpi(r: *mut ratbag_resolution, dpi: c_uint) -> c_int;
        pub fn ratbag_resolution_get_dpi(r: *const ratbag_resolution) -> c_int;
        pub fn ratbag_resolution_get_dpi_list(
            r: *const ratbag_resolution,
            l: *mut c_uint,
            n: usize,
        ) -> usize;
        pub fn ratbag_resolution_is_active(r: *const ratbag_resolution) -> bool;
        pub fn ratbag_resolution_set_active(r: *mut ratbag_resolution) -> c_int;
        pub fn ratbag_resolution_is_default(r: *const ratbag_resolution) -> bool;
        pub fn ratbag_resolution_set_default(r: *mut ratbag_resolution) -> c_int;
        pub fn ratbag_resolution_is_disabled(r: *const ratbag_resolution) -> bool;
        pub fn ratbag_resolution_set_disabled(r: *mut ratbag_resolution, off: bool) -> c_int;

        pub fn ratbag_button_unref(b: *mut ratbag_button) -> *mut ratbag_button;
        pub fn ratbag_button_get_action_type(b: *const ratbag_button) -> c_int;
        pub fn ratbag_button_has_action_type(b: *const ratbag_button, t: c_int) -> bool;
        pub fn ratbag_button_get_button(b: *const ratbag_button) -> c_uint;
        pub fn ratbag_button_set_button(b: *mut ratbag_button, n: c_uint) -> c_int;
        pub fn ratbag_button_get_special(b: *const ratbag_button) -> c_int;
        pub fn ratbag_button_set_special(b: *mut ratbag_button, s: c_int) -> c_int;
        pub fn ratbag_button_get_key(b: *const ratbag_button) -> c_uint;
        pub fn ratbag_button_set_key(b: *mut ratbag_button, key: c_uint) -> c_int;
        pub fn ratbag_button_disable(b: *mut ratbag_button) -> c_int;
        pub fn ratbag_button_get_macro(b: *mut ratbag_button) -> *mut ratbag_button_macro;
        pub fn ratbag_button_set_macro(
            b: *mut ratbag_button,
            m: *const ratbag_button_macro,
        ) -> c_int;
        pub fn ratbag_button_macro_new(name: *const c_char) -> *mut ratbag_button_macro;
        pub fn ratbag_button_macro_unref(m: *mut ratbag_button_macro) -> *mut ratbag_button_macro;
        pub fn ratbag_button_macro_set_event(
            m: *mut ratbag_button_macro,
            i: c_uint,
            t: c_int,
            data: c_uint,
        ) -> c_int;
        pub fn ratbag_button_macro_get_event_type(
            m: *const ratbag_button_macro,
            i: c_uint,
        ) -> c_int;
        pub fn ratbag_button_macro_get_event_key(m: *const ratbag_button_macro, i: c_uint)
        -> c_int;
        pub fn ratbag_button_macro_get_event_timeout(
            m: *const ratbag_button_macro,
            i: c_uint,
        ) -> c_int;

        pub fn ratbag_led_unref(l: *mut ratbag_led) -> *mut ratbag_led;
        pub fn ratbag_led_has_mode(l: *const ratbag_led, m: c_int) -> bool;
        pub fn ratbag_led_get_mode(l: *const ratbag_led) -> c_int;
        pub fn ratbag_led_set_mode(l: *mut ratbag_led, m: c_int) -> c_int;
        pub fn ratbag_led_get_color(l: *const ratbag_led) -> ratbag_color;
        pub fn ratbag_led_get_colordepth(l: *const ratbag_led) -> c_int;
        pub fn ratbag_led_set_color(l: *mut ratbag_led, c: ratbag_color) -> c_int;
        pub fn ratbag_led_get_brightness(l: *const ratbag_led) -> c_uint;
        pub fn ratbag_led_set_brightness(l: *mut ratbag_led, b: c_uint) -> c_int;
    }
}

extern "C" fn open_restricted(path: *const c_char, flags: c_int, _: *mut c_void) -> c_int {
    const O_CLOEXEC: c_int = 0o2000000;
    // SAFETY: libratbag passes a valid path.
    let fd = unsafe { ffi::open(path, flags | O_CLOEXEC) };
    if fd < 0 {
        -std::io::Error::last_os_error().raw_os_error().unwrap_or(5)
    } else {
        fd
    }
}

extern "C" fn close_restricted(fd: c_int, _: *mut c_void) {
    // SAFETY: an fd from `open_restricted`, closed once.
    unsafe { ffi::close(fd) };
}

static INTERFACE: ffi::ratbag_interface = ffi::ratbag_interface {
    open_restricted,
    close_restricted,
};

/// Where libratbag.c looks for its .device files (see the config.h in build.rs).
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
static mut neorgb_ratbag_data_dir: *const c_char = c"/usr/share/neorgb/mice".as_ptr();

/// The .device files: installed ones, for a development build those in the source.
pub fn data_dir() -> PathBuf {
    let dir = if cfg!(debug_assertions) {
        env!("RATBAG_SOURCE_DATA")
    } else {
        "/usr/share/neorgb/mice"
    };
    std::env::var_os("NEORGB_MICE_DIR").map_or_else(|| dir.into(), PathBuf::from)
}

const NONE: c_int = 0;
const BUTTON: c_int = 1;
const SPECIAL: c_int = 2;
const KEY: c_int = 3;
const MACRO: c_int = 4;
const PRESS: c_int = 1;
const RELEASE: c_int = 2;
const WAIT: c_int = 3;
const MACRO_EVENTS: c_uint = 256;
/// Ctrl, Shift, Alt and Super, left and right.
const MODIFIERS: [c_uint; 8] = [29, 42, 56, 125, 97, 54, 100, 126];
const CAP_RESOLUTION_DISABLE: c_int = 2;
const CAP_WRITE_ONLY: c_int = 103;
const TYPE_KEYBOARD: c_int = 3;

/// libratbag's special actions, from `RATBAG_BUTTON_ACTION_SPECIAL_UNKNOWN` + 1 on.
const SPECIALS: [&str; 18] = [
    "doubleclick",
    "wheel_left",
    "wheel_right",
    "wheel_up",
    "wheel_down",
    "ratchet",
    "dpi_cycle_up",
    "dpi_cycle_down",
    "dpi_up",
    "dpi_down",
    "dpi_alternate",
    "dpi_default",
    "profile_cycle_up",
    "profile_cycle_down",
    "profile_up",
    "profile_down",
    "second_mode",
    "battery",
];
const SPECIAL_BASE: c_int = (1 << 30) + 1;
const MONOCHROME: c_int = 0;
const LED_MODES: [&str; 4] = ["off", "on", "cycle", "breathing"];

fn check(rc: c_int) -> Result<(), String> {
    match rc {
        0 => Ok(()),
        -1001 => Err("This mouse cannot do that".into()),
        -1002 => Err("The mouse does not take this value".into()),
        rc => Err(format!("The mouse did not take the setting ({rc})")),
    }
}

pub struct Session {
    ratbag: *mut ffi::ratbag,
}

impl Session {
    pub fn new() -> Option<Self> {
        let dir = CString::new(data_dir().to_string_lossy().into_owned()).ok()?;
        // SAFETY: set before the library is used; the string is kept for good.
        unsafe { neorgb_ratbag_data_dir = dir.into_raw() };
        // SAFETY: INTERFACE is static.
        let ratbag = unsafe { ffi::ratbag_create_context(&INTERFACE, std::ptr::null_mut()) };
        (!ratbag.is_null()).then_some(Session { ratbag })
    }

    /// All supported mice that answer, except those whose node (`hidraw5`) is in `known`.
    /// Talking to a mouse can take seconds.
    pub fn scan(&self, known: &dyn Fn(&str) -> bool) -> Vec<Mouse> {
        let mut found = vec![];
        // SAFETY: plain libudev enumeration, everything is released below; the strings are
        // copied before their owner goes.
        unsafe {
            let udev = ffi::udev_new();
            let list = ffi::udev_enumerate_new(udev);
            ffi::udev_enumerate_add_match_subsystem(list, c"hidraw".as_ptr());
            ffi::udev_enumerate_scan_devices(list);
            let mut entry = ffi::udev_enumerate_get_list_entry(list);
            while !entry.is_null() {
                let dev =
                    ffi::udev_device_new_from_syspath(udev, ffi::udev_list_entry_get_name(entry));
                entry = ffi::udev_list_entry_get_next(entry);
                if dev.is_null() {
                    continue;
                }
                let node = CStr::from_ptr(ffi::udev_device_get_sysname(dev))
                    .to_string_lossy()
                    .into_owned();
                let mut mouse = std::ptr::null_mut();
                if !known(&node)
                    && ffi::ratbag_device_new_from_udev_device(self.ratbag, dev, &mut mouse) == 0
                {
                    let mouse = Mouse { dev: mouse, node };
                    if ffi::ratbag_device_get_device_type(mouse.dev) != TYPE_KEYBOARD {
                        found.push(mouse);
                    }
                }
                ffi::udev_device_unref(dev);
            }
            ffi::udev_enumerate_unref(list);
            ffi::udev_unref(udev);
        }
        found
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: from ratbag_create_context, released once.
        unsafe { ffi::ratbag_unref(self.ratbag) };
    }
}

/// A part of a mouse with its own reference, given back when dropped.
struct Part<T>(*mut T, unsafe extern "C" fn(*mut T) -> *mut T);

impl<T> Drop for Part<T> {
    fn drop(&mut self) {
        // SAFETY: the getter gave us this reference.
        unsafe { (self.1)(self.0) };
    }
}

/// Drop it before its [`Session`]; libratbag keeps the session alive until then anyway.
pub struct Mouse {
    dev: *mut ffi::ratbag_device,
    /// Its device node, `hidraw5`.
    pub node: String,
}

impl Drop for Mouse {
    fn drop(&mut self) {
        // SAFETY: from ratbag_device_new_from_udev_device, released once.
        unsafe { ffi::ratbag_device_unref(self.dev) };
    }
}

impl Mouse {
    pub fn name(&self) -> String {
        // SAFETY: a string that lives as long as the device.
        unsafe { CStr::from_ptr(ffi::ratbag_device_get_name(self.dev)) }
            .to_string_lossy()
            .into_owned()
    }

    /// Vendor and product.
    pub fn ids(&self) -> (u32, u32) {
        // SAFETY: valid device.
        unsafe {
            (
                ffi::ratbag_device_get_vendor_id(self.dev),
                ffi::ratbag_device_get_product_id(self.dev),
            )
        }
    }

    fn profile(&self, i: u32) -> Result<Part<ffi::ratbag_profile>, String> {
        // SAFETY: checked index.
        unsafe {
            if i >= ffi::ratbag_device_get_num_profiles(self.dev) {
                return Err(format!("no profile {i}"));
            }
            Ok(Part(
                ffi::ratbag_device_get_profile(self.dev, i),
                ffi::ratbag_profile_unref,
            ))
        }
    }

    /// Everything the app shows.
    pub fn describe(&self) -> Value {
        // SAFETY: valid device; the getters only read.
        let (profiles, buttons, leds) = unsafe {
            (
                ffi::ratbag_device_get_num_profiles(self.dev),
                ffi::ratbag_device_get_num_buttons(self.dev),
                ffi::ratbag_device_get_num_leds(self.dev),
            )
        };
        let all: Vec<Value> = (0..profiles)
            .filter_map(|i| Some(describe_profile(self.profile(i).ok()?.0, buttons, leds)))
            .collect();
        let active = all.iter().position(|p| p["active"] == true).unwrap_or(0);
        json!({"name": self.name(), "profiles": all, "profile": active})
    }

    /// Change settings of profile `p.profile` and store them in the mouse.  One of:
    /// `active`, `rate`, `resolution` with `dpi`/`active`/`enabled`, `button` with `action`,
    /// `led` with `mode`/`color`/`brightness`.
    pub fn change(&self, p: &Value) -> Result<(), String> {
        let index = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
        let profile = self.profile(index(&p["profile"]).unwrap_or(0))?;
        // SAFETY: indices are checked before use; the setters validate values themselves.
        unsafe {
            let (pr, dev) = (profile.0, self.dev);
            if let Some(i) = index(&p["resolution"]) {
                if i >= ffi::ratbag_profile_get_num_resolutions(pr) {
                    return Err(format!("no resolution {i}"));
                }
                let r = Part(
                    ffi::ratbag_profile_get_resolution(pr, i),
                    ffi::ratbag_resolution_unref,
                );
                if let Some(dpi) = index(&p["dpi"]) {
                    check(ffi::ratbag_resolution_set_dpi(
                        r.0,
                        nearest(dpi, &dpi_list(r.0)),
                    ))?;
                }
                if let Some(on) = p["enabled"].as_bool() {
                    if !on && ffi::ratbag_resolution_is_active(r.0) {
                        return Err("The DPI step in use cannot be switched off".into());
                    }
                    if !on && ffi::ratbag_resolution_is_default(r.0) {
                        return Err("The default step cannot be switched off".into());
                    }
                    check(ffi::ratbag_resolution_set_disabled(r.0, !on))?;
                }
                if p["active"] == true {
                    check(ffi::ratbag_resolution_set_active(r.0))?;
                    if has_default(pr) {
                        check(ffi::ratbag_resolution_set_default(r.0))?;
                    }
                }
            } else if let Some(i) = index(&p["button"]) {
                if i >= ffi::ratbag_device_get_num_buttons(dev) {
                    return Err(format!("no button {i}"));
                }
                let b = Part(
                    ffi::ratbag_profile_get_button(pr, i),
                    ffi::ratbag_button_unref,
                );
                if action(b.0) == "button:1" && p["action"] != "button:1" {
                    // only the buttons themselves count, not a second assignment behind them
                    let n = ffi::ratbag_device_get_num_buttons(dev).min(15);
                    let clicks = |j: &u32| {
                        let b = Part(
                            ffi::ratbag_profile_get_button(pr, *j),
                            ffi::ratbag_button_unref,
                        );
                        *j != i && action(b.0) == "button:1"
                    };
                    if i < n && !(0..n).any(|j| clicks(&j)) {
                        return Err("One button has to stay the left click".into());
                    }
                }
                set_action(b.0, &p["action"])?;
            } else if let Some(i) = index(&p["led"]) {
                if i >= ffi::ratbag_device_get_num_leds(dev) {
                    return Err(format!("no light {i}"));
                }
                let l = Part(ffi::ratbag_profile_get_led(pr, i), ffi::ratbag_led_unref);
                if let Some(m) = p["mode"]
                    .as_str()
                    .and_then(|m| LED_MODES.iter().position(|x| *x == m))
                {
                    check(ffi::ratbag_led_set_mode(l.0, m as c_int))?;
                }
                if let Some(c) = p["color"].as_str() {
                    let part = |i: usize| {
                        c.get(i..i + 2)
                            .and_then(|h| c_uint::from_str_radix(h, 16).ok())
                    };
                    let (Some(red), Some(green), Some(blue)) = (part(1), part(3), part(5)) else {
                        return Err(format!("not a colour: {c}"));
                    };
                    check(ffi::ratbag_led_set_color(
                        l.0,
                        ffi::ratbag_color { red, green, blue },
                    ))?;
                }
                if let Some(b) = index(&p["brightness"]) {
                    check(ffi::ratbag_led_set_brightness(l.0, b.min(255)))?;
                }
            } else if let Some(hz) = index(&p["rate"]) {
                // the library takes any number
                if !rates(pr).contains(&hz) {
                    return check(-1002);
                }
                check(ffi::ratbag_profile_set_report_rate(pr, hz))?;
            } else if p["active"] == true {
                check(ffi::ratbag_profile_set_active(pr))?;
            } else {
                return Err("nothing to change".into());
            }
            check(ffi::ratbag_device_commit(dev))
        }
    }
}

fn rates(p: *const ffi::ratbag_profile) -> Vec<c_uint> {
    let mut l = [0; 16];
    // SAFETY: as in dpi_list.
    let n = unsafe { ffi::ratbag_profile_get_report_rate_list(p, l.as_mut_ptr(), l.len()) };
    l[..n.min(16)].to_vec()
}

fn dpi_list(r: *const ffi::ratbag_resolution) -> Vec<c_uint> {
    let mut l = [0; 300];
    // SAFETY: room for what the library holds at most; it returns the number it has.
    let n = unsafe { ffi::ratbag_resolution_get_dpi_list(r, l.as_mut_ptr(), l.len()) };
    l[..n.min(300)].to_vec()
}

/// Mice take only certain values.
fn nearest(dpi: c_uint, list: &[c_uint]) -> c_uint {
    list.iter()
        .copied()
        .min_by_key(|d| d.abs_diff(dpi))
        .unwrap_or(dpi)
}

/// Whether the mouse has a step it starts with, apart from the one in use.
fn has_default(p: *mut ffi::ratbag_profile) -> bool {
    // SAFETY: valid profile, checked indices.
    unsafe {
        (0..ffi::ratbag_profile_get_num_resolutions(p)).any(|i| {
            let r = Part(
                ffi::ratbag_profile_get_resolution(p, i),
                ffi::ratbag_resolution_unref,
            );
            ffi::ratbag_resolution_is_default(r.0)
        })
    }
}

fn describe_profile(p: *mut ffi::ratbag_profile, buttons: u32, leds: u32) -> Value {
    // SAFETY: valid profile, indices below the counts, every part is given back.
    unsafe {
        let mut list = vec![];
        let steps: Vec<Value> = (0..ffi::ratbag_profile_get_num_resolutions(p))
            .map(|i| {
                let r = Part(ffi::ratbag_profile_get_resolution(p, i), ffi::ratbag_resolution_unref);
                list = dpi_list(r.0);
                json!({
                    "dpi": ffi::ratbag_resolution_get_dpi(r.0).max(0),
                    "active": ffi::ratbag_resolution_is_active(r.0),
                    "enabled": !ffi::ratbag_resolution_is_disabled(r.0),
                    "switchable": ffi::ratbag_resolution_has_capability(r.0, CAP_RESOLUTION_DISABLE),
                })
            })
            .collect();
        let keys: Vec<Value> = (0..buttons)
            .map(|i| {
                let b = Part(ffi::ratbag_profile_get_button(p, i), ffi::ratbag_button_unref);
                let can = |t| ffi::ratbag_button_has_action_type(b.0, t);
                let mut v = json!({"action": action(b.0), "can": {"none": can(NONE), "button": can(BUTTON),
                                   "special": can(SPECIAL), "key": can(KEY), "keys": can(MACRO)}});
                // the action leaves out the pauses; the backup has to have them
                let events = macro_events(b.0);
                if events.iter().any(|e| e.0 == WAIT) {
                    v["macro"] = macro_text(&events).into();
                }
                v
            })
            .collect();
        let lights: Vec<Value> = (0..leds)
            .map(|i| {
                let l = Part(ffi::ratbag_profile_get_led(p, i), ffi::ratbag_led_unref);
                let c = ffi::ratbag_led_get_color(l.0);
                let modes = LED_MODES.iter().enumerate().filter(|(m, _)| ffi::ratbag_led_has_mode(l.0, *m as c_int));
                json!({
                    "mode": usize::try_from(ffi::ratbag_led_get_mode(l.0)).ok().and_then(|m| LED_MODES.get(m)),
                    "modes": modes.map(|(_, m)| m).collect::<Vec<_>>(),
                    "color": format!("#{:02x}{:02x}{:02x}", c.red.min(255), c.green.min(255), c.blue.min(255)),
                    "brightness": ffi::ratbag_led_get_brightness(l.0),
                    "mono": ffi::ratbag_led_get_colordepth(l.0) == MONOCHROME,
                })
            })
            .collect();
        json!({
            "active": ffi::ratbag_profile_is_active(p), "enabled": ffi::ratbag_profile_is_enabled(p),
            "write_only": ffi::ratbag_profile_has_capability(p, CAP_WRITE_ONLY),
            "rate": ffi::ratbag_profile_get_report_rate(p).max(0), "rates": rates(p),
            "resolutions": steps, "dpi_min": list.first(), "dpi_max": list.last(), "buttons": keys, "leds": lights,
        })
    }
}

/// What a macro does, one step after the other: kind and key code or milliseconds.
fn macro_events(b: *mut ffi::ratbag_button) -> Vec<(c_int, c_uint)> {
    // SAFETY: valid button, which gives a copy of its macro or null; indices below the size.
    unsafe {
        let m = ffi::ratbag_button_get_macro(b);
        if m.is_null() {
            return vec![];
        }
        let m = Part(m, ffi::ratbag_button_macro_unref);
        let event = |i| match ffi::ratbag_button_macro_get_event_type(m.0, i) {
            t @ (PRESS | RELEASE) => Some((
                t,
                ffi::ratbag_button_macro_get_event_key(m.0, i).max(0) as c_uint,
            )),
            WAIT => Some((
                WAIT,
                ffi::ratbag_button_macro_get_event_timeout(m.0, i).max(0) as c_uint,
            )),
            _ => None,
        };
        (0..MACRO_EVENTS).map_while(event).collect()
    }
}

/// `macro:+29 +46 50 -46 -29`: press, release, wait in milliseconds.
fn macro_text(events: &[(c_int, c_uint)]) -> String {
    let step = |(t, n): &(c_int, c_uint)| match *t {
        PRESS => format!("+{n}"),
        RELEASE => format!("-{n}"),
        _ => n.to_string(),
    };
    format!(
        "macro:{}",
        events.iter().map(step).collect::<Vec<_>>().join(" ")
    )
}

/// Many drivers give every key as a macro: one key is `key:46`, modifiers with a key are
/// `keys:29+46`, and only what is more than that stays a macro.
fn macro_action(events: &[(c_int, c_uint)]) -> String {
    let steps: Vec<_> = events
        .iter()
        .copied()
        .filter(|(t, n)| *t != WAIT && *n != 0)
        .collect();
    let (down, up) = steps.split_at(steps.iter().take_while(|e| e.0 == PRESS).count());
    let held = |l: &[(c_int, c_uint)]| {
        let mut l: Vec<_> = l.iter().map(|e| e.1).collect();
        l.sort();
        l
    };
    let Some((_, before)) = down.split_last() else {
        return if steps.is_empty() {
            "unknown".into()
        } else {
            macro_text(events)
        };
    };
    let together = before.iter().all(|e| MODIFIERS.contains(&e.1))
        && up.iter().all(|e| e.0 == RELEASE)
        && held(down) == held(up);
    let keys: Vec<_> = down.iter().map(|e| e.1.to_string()).collect();
    match keys.len() {
        _ if !together => macro_text(events),
        1 => format!("key:{}", keys[0]),
        _ => format!("keys:{}", keys.join("+")),
    }
}

/// `none`, `unknown`, `button:1`, `special:dpi_up`, `key:113` (Linux key code), or what
/// [`macro_action`] makes of a macro.
fn action(b: *mut ffi::ratbag_button) -> String {
    // SAFETY: valid button.
    unsafe {
        match ffi::ratbag_button_get_action_type(b) {
            NONE => "none".into(),
            BUTTON => format!("button:{}", ffi::ratbag_button_get_button(b)),
            SPECIAL => {
                let i = ffi::ratbag_button_get_special(b).wrapping_sub(SPECIAL_BASE);
                let name = usize::try_from(i).ok().and_then(|i| SPECIALS.get(i));
                name.map_or("unknown".into(), |n| format!("special:{n}"))
            }
            KEY => format!("key:{}", ffi::ratbag_button_get_key(b)),
            MACRO => macro_action(&macro_events(b)),
            _ => "unknown".into(),
        }
    }
}

fn set_action(b: *mut ffi::ratbag_button, want: &Value) -> Result<(), String> {
    let want = want.as_str().unwrap_or("");
    let (kind, arg) = want.split_once(':').unwrap_or((want, ""));
    let number = || {
        arg.parse::<c_uint>()
            .map_err(|_| format!("unknown action {want}"))
    };
    // SAFETY: valid button; the library checks what the button can do.
    check(unsafe {
        match kind {
            "none" => ffi::ratbag_button_disable(b),
            "button" => ffi::ratbag_button_set_button(b, number()?),
            "key" if ffi::ratbag_button_has_action_type(b, KEY) => {
                ffi::ratbag_button_set_key(b, number()?)
            }
            "key" | "keys" => {
                let keys: Vec<c_uint> = arg.split('+').filter_map(|k| k.parse().ok()).collect();
                let Some((_, before)) = keys.split_last().filter(|(k, _)| **k != 0) else {
                    return Err(format!("unknown action {want}"));
                };
                if before.len() > 4 || !before.iter().all(|k| MODIFIERS.contains(k)) {
                    return Err(format!("unknown action {want}"));
                }
                let m = Part(
                    ffi::ratbag_button_macro_new(c"key".as_ptr()),
                    ffi::ratbag_button_macro_unref,
                );
                let steps = keys
                    .iter()
                    .map(|k| (PRESS, *k))
                    .chain(keys.iter().rev().map(|k| (RELEASE, *k)));
                for (i, (t, k)) in steps.enumerate() {
                    check(ffi::ratbag_button_macro_set_event(m.0, i as c_uint, t, k))?;
                }
                ffi::ratbag_button_set_macro(b, m.0)
            }
            "special" => {
                let i = SPECIALS
                    .iter()
                    .position(|s| *s == arg)
                    .ok_or_else(|| format!("unknown action {want}"))?;
                ffi::ratbag_button_set_special(b, SPECIAL_BASE + i as c_int)
            }
            _ => return Err(format!("unknown action {want}")),
        }
    })
}

/// udev rules that give the logged-in user access to all supported mice.
pub fn udev_rules(dir: &Path) -> std::io::Result<Vec<String>> {
    let mut rules = vec![];
    for f in std::fs::read_dir(dir)? {
        let text = std::fs::read_to_string(f?.path()).unwrap_or_default();
        for m in text
            .lines()
            .filter_map(|l| l.strip_prefix("DeviceMatch="))
            .flat_map(|l| l.split(';'))
        {
            let mut part = m.trim().split(':');
            let bus = match part.next() {
                Some("usb") => "0003",
                Some("bluetooth") => "0005",
                _ => continue,
            };
            let id = |s: Option<&str>| u16::from_str_radix(s?, 16).ok();
            if let (Some(v), Some(p)) = (id(part.next()), id(part.next())) {
                rules.push(format!(
                    "KERNEL==\"hidraw*\", KERNELS==\"{bus}:{v:04X}:{p:04X}.*\", TAG+=\"uaccess\""
                ));
            }
        }
    }
    // what `extras` talks to is not in the device files
    for bus in ["0003", "0005"] {
        rules.push(format!(
            "KERNEL==\"hidraw*\", KERNELS==\"{bus}:046D:*\", TAG+=\"uaccess\""
        ));
    }
    rules.sort();
    rules.dedup();
    Ok(rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_many_mice() {
        let rules = udev_rules(Path::new(env!("RATBAG_SOURCE_DATA"))).unwrap();
        assert!(rules.len() > 120, "{}", rules.len());
        // ours, and one of the Logitech mice
        for id in ["0003:1E7D:2CB6", "0003:046D:C08B"] {
            assert!(rules.iter().any(|r| r.contains(id)), "{id}");
        }
    }

    #[test]
    fn macros_say_what_they_do() {
        let m = |steps: &[(c_int, c_uint)]| macro_action(steps);
        assert_eq!(m(&[(PRESS, 30), (RELEASE, 30)]), "key:30");
        assert_eq!(
            m(&[(PRESS, 29), (PRESS, 46), (RELEASE, 46), (RELEASE, 29)]),
            "keys:29+46"
        );
        // recorded: with pauses, and let go in another order
        assert_eq!(
            m(&[
                (PRESS, 29),
                (WAIT, 50),
                (PRESS, 46),
                (RELEASE, 29),
                (WAIT, 1),
                (RELEASE, 46)
            ]),
            "keys:29+46"
        );
        assert_eq!(
            m(&[
                (PRESS, 35),
                (RELEASE, 35),
                (WAIT, 20),
                (PRESS, 23),
                (RELEASE, 23)
            ]),
            "macro:+35 -35 20 +23 -23"
        );
        // two keys that are no modifiers, and a key that stays down
        assert_eq!(
            m(&[(PRESS, 30), (PRESS, 31), (RELEASE, 31), (RELEASE, 30)]),
            "macro:+30 +31 -31 -30"
        );
        assert_eq!(m(&[(PRESS, 30)]), "macro:+30");
        // a key the library does not know, and nothing at all
        assert_eq!(
            (m(&[(PRESS, 0), (RELEASE, 0)]), m(&[])),
            ("unknown".into(), "unknown".into())
        );
    }

    #[test]
    fn dpi_goes_to_what_the_mouse_can() {
        assert_eq!(nearest(820, &[400, 800, 1200]), 800);
        assert_eq!(nearest(99999, &[400, 800, 1200]), 1200);
        assert_eq!(nearest(730, &[]), 730);
    }

    #[test]
    fn starts_and_finds_nothing_it_is_told_to_skip() {
        let s = Session::new().unwrap();
        assert!(s.scan(&|_| true).is_empty());
    }
}
