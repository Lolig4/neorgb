//! Settings beyond what libratbag's own interface knows (scroll wheel, keyboard, headset ...):
//! `src/hidpp-settings` of our fork.  It needs no device files: the devices say what they have.

use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char, c_int};

const TYPES: [&str; 7] = [
    "switch",
    "choice",
    "number",
    "color",
    "action",
    "equalizer",
    "info",
];
const EQUALIZER: i32 = 5;
const COLOR: i32 = 3;
const INFO: i32 = 6;
const VALUES_MAX: usize = 32;
/// The number of a device that has a node of its own.
const SELF: c_int = 0xff;

#[repr(C)]
struct Choice {
    value: i32,
    name: *const c_char,
}

/// The first part of `struct hps_setting`.
#[repr(C)]
struct Raw {
    id: *const c_char,
    name: *const c_char,
    group: *const c_char,
    hint: *const c_char,
    unit: *const c_char,
    unless: *const c_char,
    text: *const c_char,
    options: *const Choice,
    labels: *const *const c_char,
    num_options: u32,
    num_values: u32,
    kind: i32,
    min: i32,
    max: i32,
    step: i32,
    values: [i32; VALUES_MAX],
    known: bool,
    keep: bool,
    light: bool,
}

#[repr(C)]
struct Handle {
    _p: [u8; 0],
}

unsafe extern "C" {
    fn hps_vendor(vendor: u16) -> bool;
    fn hps_open(path: *const c_char, number: c_int, vendor: u16, product: u16) -> *mut Handle;
    fn hps_receiver(
        path: *const c_char,
        vendor: u16,
        product: u16,
        numbers: *mut c_int,
        products: *mut u16,
    ) -> c_int;
    fn hps_close(dev: *mut Handle);
    fn hps_name(dev: *const Handle) -> *const c_char;
    fn hps_kind(dev: *const Handle) -> *const c_char;
    fn hps_first(dev: *mut Handle) -> *mut Raw;
    fn hps_next(setting: *const Raw) -> *mut Raw;
    fn hps_set(dev: *mut Handle, id: *const c_char, values: *const i32, n: usize) -> c_int;
    fn hps_poll(dev: *mut Handle) -> c_int;
    fn hps_recheck(dev: *mut Handle) -> c_int;
}

/// Why a device could not be opened.
#[derive(Debug, PartialEq)]
pub enum Closed {
    /// It is not one of ours and never will be.
    Not,
    /// It does not answer now: asleep, switched off, or no access.
    Now,
}

/// What a device says between the questions.
#[derive(Debug, PartialEq)]
pub enum News {
    Nothing,
    /// It was away and forgot the settings it does not store.
    Back,
    /// It is in use: a good time for [`Device::recheck`].
    Check,
    Gone,
}

/// Whether devices of this vendor can have such settings.
pub fn vendor(vendor: u16) -> bool {
    // SAFETY: a comparison.
    unsafe { hps_vendor(vendor) }
}

/// The devices behind a receiver that have no node of their own: number and product.
pub fn behind(node: &str, vendor: u16, product: u16) -> Vec<(u8, u16)> {
    let Ok(path) = CString::new(format!("/dev/{node}")) else {
        return vec![];
    };
    let (mut numbers, mut products) = ([0; 6], [0; 6]);
    // SAFETY: both arrays have the six places the function may fill.
    let n = unsafe {
        hps_receiver(
            path.as_ptr(),
            vendor,
            product,
            numbers.as_mut_ptr(),
            products.as_mut_ptr(),
        )
    };
    let n = usize::try_from(n).unwrap_or(0);
    numbers
        .iter()
        .zip(products)
        .take(n)
        .map(|(n, p)| (*n as u8, p))
        .collect()
}

/// An open device.  Not thread safe, which the raw pointer makes sure of.
pub struct Device(*mut Handle);

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: from hps_open, closed once.
        unsafe { hps_close(self.0) };
    }
}

fn string(s: *const c_char) -> Option<String> {
    // SAFETY: null or a string that lives as long as the device.
    (!s.is_null()).then(|| unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned())
}

/// The values of a setting as the app has them.
fn shown(s: &Raw) -> Value {
    if s.kind == INFO && !s.text.is_null() {
        return json!(string(s.text));
    }
    if !s.known {
        return Value::Null;
    }
    match s.kind {
        0 => json!(s.values[0] != 0),
        COLOR => json!(format!("#{:06x}", s.values[0])),
        EQUALIZER => json!(s.values[..(s.num_values as usize).min(VALUES_MAX)]),
        _ => json!(s.values[0]),
    }
}

/// The values the library takes for a JSON value.
fn values(value: &Value) -> Option<Vec<i32>> {
    let int = |v: &Value| v.as_f64().map(|v| v.round() as i32);
    match value {
        Value::Null => Some(vec![]),
        Value::Bool(b) => Some(vec![i32::from(*b)]),
        Value::String(c) => Some(vec![i32::from_str_radix(c.strip_prefix('#')?, 16).ok()?]),
        Value::Array(l) => l.iter().map(int).collect(),
        v => Some(vec![int(v)?]),
    }
}

impl Device {
    /// `number`: which one behind a receiver, from [`behind`]; None for a node of its own.
    /// Reads all settings, which takes a wireless device a second.
    pub fn open(node: &str, number: Option<u8>, vendor: u16, product: u16) -> Result<Self, Closed> {
        let path = CString::new(format!("/dev/{node}")).map_err(|_| Closed::Not)?;
        // SAFETY: a valid string.
        let dev = unsafe {
            hps_open(
                path.as_ptr(),
                number.map_or(SELF, c_int::from),
                vendor,
                product,
            )
        };
        if !dev.is_null() {
            return Ok(Device(dev));
        }
        const ENODEV: i32 = 19;
        match std::io::Error::last_os_error().raw_os_error() {
            Some(ENODEV) => Err(Closed::Not),
            _ => Err(Closed::Now),
        }
    }

    pub fn name(&self) -> String {
        // SAFETY: open device.
        string(unsafe { hps_name(self.0) }).unwrap_or_default()
    }

    /// `mouse`, `keyboard`, `headset`, ...
    pub fn kind(&self) -> &'static str {
        // SAFETY: open device; the library has only constants for this.
        unsafe { CStr::from_ptr(hps_kind(self.0)) }
            .to_str()
            .unwrap_or("mouse")
    }

    fn list(&self) -> Vec<&Raw> {
        let mut out = vec![];
        // SAFETY: the list lives as long as the device, and changes only through `&mut self`.
        unsafe {
            let mut s = hps_first(self.0);
            while let Some(raw) = s.as_ref() {
                out.push(raw);
                s = hps_next(s);
            }
        }
        out
    }

    /// The settings in the form the app draws.
    pub fn describe(&self) -> Vec<Value> {
        let list = self.list();
        let mut out: Vec<Value> = list.iter().map(|s| describe(s)).collect();
        // the keys of a keyboard share a list of thousands: it is sent once
        for i in 1..list.len() {
            let same = |s: &&Raw| {
                !s.options.is_null()
                    && s.options == list[i].options
                    && s.num_options == list[i].num_options
            };
            if let Some(first) = list[..i].iter().position(same) {
                out[i].as_object_mut().map(|o| o.remove("options"));
                out[i]["options_of"] = out[first]["id"].clone();
            }
        }
        out
    }

    pub fn set(&mut self, id: &str, value: &Value) -> Result<(), String> {
        let bad = || "The device does not take this value".to_string();
        let (v, id) = (
            values(value).ok_or_else(bad)?,
            CString::new(id).map_err(|_| bad())?,
        );
        // SAFETY: the pointer and length belong together.
        match unsafe { hps_set(self.0, id.as_ptr(), v.as_ptr(), v.len()) } {
            0 => Ok(()),
            -22 => Err(bad()),
            -19 | -110 => Err("The device does not answer".into()),
            rc => Err(format!("The device did not take the setting ({rc})")),
        }
    }

    /// Read again what the kernel changes on its own; whether something is different now.
    pub fn recheck(&mut self) -> bool {
        // SAFETY: open device.
        unsafe { hps_recheck(self.0) == 1 }
    }

    /// Never waits.
    pub fn news(&mut self) -> News {
        // SAFETY: open device.
        match unsafe { hps_poll(self.0) } {
            0 => News::Nothing,
            1 => News::Back,
            2 => News::Check,
            _ => News::Gone,
        }
    }
}

fn describe(s: &Raw) -> Value {
    let kind = TYPES.get(s.kind as usize).copied().unwrap_or("info");
    let mut out =
        json!({"id": string(s.id), "name": string(s.name), "type": kind, "value": shown(s)});
    for (key, text) in [
        ("group", s.group),
        ("hint", s.hint),
        ("unit", s.unit),
        ("unless", s.unless),
    ] {
        if let Some(t) = string(text) {
            out[key] = json!(t);
        }
    }
    for (key, on) in [("keep", s.keep), ("light", s.light)] {
        if on {
            out[key] = json!(true);
        }
    }
    if matches!(kind, "number" | "equalizer") {
        (out["min"], out["max"], out["step"]) = (json!(s.min), json!(s.max), json!(s.step));
    }
    // SAFETY: the library gives the lengths of its arrays.
    unsafe {
        if kind == "choice" && !s.options.is_null() {
            let options = std::slice::from_raw_parts(s.options, s.num_options as usize);
            out["options"] = options
                .iter()
                .map(|o| json!({"value": o.value, "name": string(o.name)}))
                .collect();
        }
        if kind == "equalizer" && !s.labels.is_null() {
            let labels = std::slice::from_raw_parts(s.labels, s.num_values as usize);
            out["bands"] = labels.iter().map(|l| json!(string(*l))).collect();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(kind: i32) -> Raw {
        // SAFETY: null pointers, zeros and false are all valid here.
        let mut r: Raw = unsafe { std::mem::zeroed() };
        (r.id, r.name, r.kind, r.known, r.num_values) =
            (c"x".as_ptr(), c"X".as_ptr(), kind, true, 1);
        r
    }

    #[test]
    fn a_setting_becomes_json() {
        let mut r = raw(0);
        (r.values[0], r.keep, r.unless) = (1, true, c"dpi".as_ptr());
        assert_eq!(
            describe(&r),
            json!({"id": "x", "name": "X", "type": "switch", "value": true, "keep": true, "unless": "dpi"})
        );
        r.known = false;
        assert_eq!(describe(&r)["value"], Value::Null);
        let options = [Choice {
            value: 5,
            name: c"Five".as_ptr(),
        }];
        let mut r = raw(1);
        (r.options, r.num_options, r.values[0]) = (options.as_ptr(), 1, 5);
        assert_eq!(
            describe(&r)["options"],
            json!([{"value": 5, "name": "Five"}])
        );
        let mut r = raw(COLOR);
        r.values[0] = 0x00ff08;
        assert_eq!(describe(&r)["value"], "#00ff08");
        let labels = [c"60 Hz".as_ptr(), c"1 kHz".as_ptr()];
        let mut r = raw(EQUALIZER);
        (r.labels, r.num_values, r.values[1], r.min, r.max, r.step) =
            (labels.as_ptr(), 2, -3, -6, 6, 1);
        let d = describe(&r);
        assert_eq!(
            (&d["value"], &d["bands"], &d["min"]),
            (&json!([0, -3]), &json!(["60 Hz", "1 kHz"]), &json!(-6))
        );
    }

    #[test]
    fn values_go_back_as_numbers() {
        assert_eq!(values(&json!(true)), Some(vec![1]));
        assert_eq!(values(&json!(12.0)), Some(vec![12]));
        assert_eq!(values(&json!("#0000ff")), Some(vec![255]));
        assert_eq!(values(&json!([1, -2])), Some(vec![1, -2]));
        assert_eq!(values(&Value::Null), Some(vec![]));
        assert_eq!(values(&json!("red")), None);
    }

    #[test]
    fn what_is_no_device_stays_closed() {
        assert!(vendor(0x046d) && !vendor(0x1e7d));
        assert_eq!(
            Device::open("null", None, 0x1e7d, 1).err(),
            Some(Closed::Not)
        );
        assert_eq!(
            Device::open("hidraw-none", None, 0x046d, 1).err(),
            Some(Closed::Now)
        );
        assert!(behind("hidraw-none", 0x046d, 0xc548).is_empty());
    }
}
