//! What only OpenRazer's kernel module can do, when it drives a device: block keys and turn a
//! tilted wheel into scrolling.  It offers both as files in sysfs; they reach the module, not
//! the device, so nothing here talks to hardware and nothing lasts longer than the module.

use super::super::text;
use openrazer_sys::Model;
use serde_json::{Value, json};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const MODULES: [&str; 4] = ["razerkbd", "razermouse", "razerkraken", "razeraccessory"];

const KEYS: &str = text("Blocked keys");
const TILT: &str = text("Wheel tilt");

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// One raw byte: anything but a zero byte blocks, also the character "0".
    Byte,
    /// "0" or "1".
    Flag,
    /// Milliseconds in text: largest value, step, and what the module starts with.
    Millis(i64, i64, i64),
}

struct Row {
    attr: &'static str,
    name: &'static str,
    group: &'static str,
    shape: Shape,
}

/// The settings; their ids are the names of the files.
const ROWS: &[Row] = &[
    Row { attr: "key_super", name: text("Windows key"), group: KEYS, shape: Shape::Byte },
    Row { attr: "key_alt_tab", name: text("Alt+Tab"), group: KEYS, shape: Shape::Byte },
    Row { attr: "key_alt_f4", name: text("Alt+F4"), group: KEYS, shape: Shape::Byte },
    Row { attr: "tilt_hwheel", name: text("Scroll sideways"), group: TILT, shape: Shape::Flag },
    Row { attr: "tilt_repeat_delay", name: text("Repeat after"), group: TILT, shape: Shape::Millis(1000, 50, 250) },
    Row { attr: "tilt_repeat", name: text("Repeat every"), group: TILT, shape: Shape::Millis(200, 1, 33) },
];

const MISSING: &str = text("Needs the OpenRazer driver, see Settings.");
const NO_GROUP: &str = text(
    "No permission: add yourself to the group plugdev (sudo usermod -aG plugdev $USER), then restart the computer.",
);
const NO_ACCESS: &str = text("No permission: only the administrator may change what the OpenRazer driver does here.");
const KEPT: &str = text("Not stored in the device: NeoRGB sets it again whenever it starts.");

pub fn owns(attr: &str) -> bool {
    ROWS.iter().any(|r| r.attr == attr)
}

/// The module does nothing with the keys of Razer's laptops: it knows them by their driver.
pub fn laptop(m: &Model) -> bool {
    m.name.contains("Blade") || m.name.contains("Razer Book")
}

/// Which driver has the HID interfaces of a USB device.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Binding {
    /// The module drives all of them that have a driver: half a keyboard in driver mode would
    /// lose its special keys.
    pub complete: bool,
    /// New numbers whenever one is bound anew, which puts a device back into normal mode.
    stamp: Vec<u64>,
}

/// The HID devices below a USB device: `<usb>/1-2:1.0/0003:1532:0226.0005`.
fn hids(usb: &str) -> Vec<PathBuf> {
    let list = |dir: &Path| -> Vec<PathBuf> {
        let mut l: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        l.sort();
        l
    };
    let named = |p: &PathBuf, f: &dyn Fn(&str) -> bool| p.file_name().is_some_and(|n| f(&n.to_string_lossy()));
    let port = usb.rsplit('/').next().unwrap_or("").to_string() + ":";
    let interfaces = list(Path::new(usb)).into_iter().filter(|p| named(p, &|n| n.starts_with(&port)));
    interfaces.flat_map(|i| list(&i)).filter(|p| named(p, &|n| n.starts_with("0003:"))).collect()
}

pub fn binding(usb: &str) -> Binding {
    let (mut ours, mut others, mut stamp) = (0, 0, vec![]);
    for h in hids(usb) {
        let link = h.join("driver");
        let Ok(driver) = std::fs::read_link(&link) else { continue };
        if driver.file_name().is_some_and(|n| MODULES.iter().any(|m| n == *m)) {
            ours += 1;
            stamp.extend(std::fs::symlink_metadata(&link).map(|m| m.ino()));
        } else {
            others += 1;
        }
    }
    Binding { complete: ours > 0 && others == 0, stamp }
}

/// The files of this name; a keyboard can have one per interface that sends keys.
fn files(usb: &str, attr: &str) -> Vec<PathBuf> {
    hids(usb).into_iter().map(|h| h.join(attr)).filter(|f| f.exists()).collect()
}

fn writable(file: &Path) -> bool {
    let Ok(path) = std::ffi::CString::new(file.as_os_str().as_encoded_bytes()) else { return false };
    // SAFETY: a valid C string; access() only looks at the permissions
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

/// Why a file may not be written: OpenRazer gives its files to the group plugdev.
fn denied(file: &Path) -> &'static str {
    let gid = std::fs::metadata(file).map_or(0, |m| m.gid());
    let groups = std::fs::read_to_string("/etc/group").unwrap_or_default();
    let plugdev = groups.lines().any(|l| {
        let mut f = l.split(':');
        f.next() == Some("plugdev") && f.nth(1).and_then(|g| g.parse().ok()) == Some(gid)
    });
    if plugdev { NO_GROUP } else { NO_ACCESS }
}

fn read(files: &[PathBuf], shape: Shape) -> Option<Value> {
    let raw: Vec<Vec<u8>> = files.iter().filter_map(|f| std::fs::read(f).ok()).collect();
    let first = raw.first()?;
    let number = || std::str::from_utf8(first).ok()?.trim().parse::<i64>().ok();
    match shape {
        // blocked on one interface only is not blocked
        Shape::Byte => Some(json!(raw.iter().all(|r| r.first().is_some_and(|b| *b != 0)))),
        Shape::Flag => number().map(|n| json!(n != 0)),
        Shape::Millis(..) => number().map(|n| json!(n)),
    }
}

/// The settings of this model that live in the module.
pub fn settings(m: &Model, usb: &str) -> Vec<Value> {
    if laptop(m) {
        return vec![];
    }
    let mut out = vec![];
    for r in ROWS.iter().filter(|r| m.attribute(r.attr).is_some()) {
        let files = files(usb, r.attr);
        let start = match r.shape {
            Shape::Byte => json!(false),
            Shape::Flag => json!(true),
            Shape::Millis(_, _, n) => json!(n),
        };
        let value = read(&files, r.shape);
        let mut s = json!({"id": r.attr, "name": r.name, "group": r.group, "type": "switch", "keep": true,
                           "value": value.clone().unwrap_or(start)});
        if let Shape::Millis(max, step, _) = r.shape {
            s["type"] = json!("number");
            (s["min"], s["max"], s["step"], s["unit"]) = (json!(0), json!(max), json!(step), json!("ms"));
        }
        match files.iter().find(|f| !writable(f)) {
            _ if value.is_none() => s["needs"] = json!(MISSING),
            Some(f) => s["needs"] = json!(denied(f)),
            None => s["hint"] = json!(KEPT),
        }
        out.push(s);
    }
    out
}

pub fn change(usb: &str, id: &str, value: &Value) -> Result<(), String> {
    let row = ROWS.iter().find(|r| r.attr == id).ok_or(text("There is no such setting"))?;
    let bytes = match (row.shape, value.as_bool(), super::whole(value)) {
        (Shape::Byte, Some(on), _) => vec![u8::from(on)],
        (Shape::Flag, Some(on), _) => vec![b'0' + u8::from(on)],
        (Shape::Millis(max, ..), _, Some(n)) if (0..=max).contains(&n) => n.to_string().into_bytes(),
        _ => return super::refuse(),
    };
    let files = files(usb, id);
    if files.is_empty() {
        return Err(MISSING.into());
    }
    for f in files {
        std::fs::OpenOptions::new()
            .write(true)
            .open(&f)
            .and_then(|mut o| std::io::Write::write_all(&mut o, &bytes))
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::PermissionDenied => denied(&f).to_string(),
                _ => e.to_string(),
            })?;
    }
    Ok(())
}
