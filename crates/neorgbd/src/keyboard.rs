//! Where each LED of a keyboard sits.
//!
//! OpenRGB names keyboard LEDs after their key ("Key: Escape", "Key: Q", ...).  Those
//! names are looked up in a full-size ISO or ANSI layout to get the real position and
//! size of the key.  Keyboards without such names fall back to OpenRGB's matrix map (one
//! cell per key).  The setup page in the app stores corrections per LED on top.
//!
//! Positions are `[x, y, w, h]` in key units (1 = one normal key), from the top left.

use openrgb_sys::DeviceType;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;

pub type Key = [f64; 4];

/// The layouts to choose from; their names are in builtin.json, "kb_layouts".
pub const LAYOUTS: [&str; 3] = ["iso", "ansi", "matrix"];

/// OpenRGB's matrix map of a zone: the LED of each cell, row by row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    pub width: usize,
    pub cells: Vec<Option<u32>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keymap {
    pub layout: String,
    pub keys: Vec<Option<Key>>,
    /// Extent of the placed keys, in key units.
    pub size: [f64; 2],
}

// rows: function keys at the top, the main block from 1.5 down
const F: f64 = 0.0;
const R: [f64; 5] = [1.5, 2.5, 3.5, 4.5, 5.5];
/// First column of the block with Insert/Delete and the arrows.
const NAV: f64 = 15.25;
/// First column of the number pad.
const NUM: f64 = 18.5;

/// Keys that sit in the same place on ISO and ANSI.
static COMMON: LazyLock<HashMap<&'static str, Key>> = LazyLock::new(|| {
    let mut m: HashMap<&str, Key> = HashMap::new();
    let mut row = |y: f64, x: f64, keys: &'static str| {
        for (i, k) in keys.split(' ').enumerate() {
            m.insert(k, [x + i as f64, y, 1.0, 1.0]);
        }
    };
    row(R[0], 0.0, "` 1 2 3 4 5 6 7 8 9 0 - =");
    row(R[1], 1.5, "Q W E R T Y U I O P [ ]");
    row(R[2], 1.75, "A S D F G H J K L ; '");
    row(R[3], 2.25, "Z X C V B N M , . /");
    const F_KEYS: [&str; 12] = ["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"];
    for (i, k) in F_KEYS.into_iter().enumerate() {
        // groups of four with half a key between them
        m.insert(k, [2.0 + i as f64 + (i / 4) as f64 * 0.5, F, 1.0, 1.0]);
    }
    let one = |x: f64, y: f64| [x, y, 1.0, 1.0];
    m.extend([
        ("Escape", one(0.0, F)),
        ("Print Screen", one(NAV, F)),
        ("Scroll Lock", one(NAV + 1.0, F)),
        ("Pause/Break", one(NAV + 2.0, F)),
        ("Backspace", [13.0, R[0], 2.0, 1.0]),
        ("Insert", one(NAV, R[0])),
        ("Home", one(NAV + 1.0, R[0])),
        ("Page Up", one(NAV + 2.0, R[0])),
        ("Num Lock", one(NUM, R[0])),
        ("Number Pad /", one(NUM + 1.0, R[0])),
        ("Number Pad *", one(NUM + 2.0, R[0])),
        ("Number Pad -", one(NUM + 3.0, R[0])),
        ("Tab", [0.0, R[1], 1.5, 1.0]),
        ("Delete", one(NAV, R[1])),
        ("End", one(NAV + 1.0, R[1])),
        ("Page Down", one(NAV + 2.0, R[1])),
        ("Number Pad 7", one(NUM, R[1])),
        ("Number Pad 8", one(NUM + 1.0, R[1])),
        ("Number Pad 9", one(NUM + 2.0, R[1])),
        ("Number Pad +", [NUM + 3.0, R[1], 1.0, 2.0]),
        ("Caps Lock", [0.0, R[2], 1.75, 1.0]),
        ("Number Pad 4", one(NUM, R[2])),
        ("Number Pad 5", one(NUM + 1.0, R[2])),
        ("Number Pad 6", one(NUM + 2.0, R[2])),
        ("Right Shift", [12.25, R[3], 2.75, 1.0]),
        ("Up Arrow", one(NAV + 1.0, R[3])),
        ("Number Pad 1", one(NUM, R[3])),
        ("Number Pad 2", one(NUM + 1.0, R[3])),
        ("Number Pad 3", one(NUM + 2.0, R[3])),
        ("Number Pad Enter", [NUM + 3.0, R[3], 1.0, 2.0]),
        ("Left Control", [0.0, R[4], 1.25, 1.0]),
        ("Left Alt", [2.5, R[4], 1.25, 1.0]),
        ("Space", [3.75, R[4], 6.25, 1.0]),
        ("Right Alt", [10.0, R[4], 1.25, 1.0]),
        ("Right Control", [13.75, R[4], 1.25, 1.0]),
        ("Left Arrow", one(NAV, R[4])),
        ("Down Arrow", one(NAV + 1.0, R[4])),
        ("Right Arrow", one(NAV + 2.0, R[4])),
        ("Number Pad 0", [NUM, R[4], 2.0, 1.0]),
        ("Number Pad .", one(NUM + 2.0, R[4])),
    ]);
    m
});

/// Keys whose place depends on the layout.
fn layout_key(layout: &str, name: &str) -> Option<Key> {
    let iso = layout == "iso";
    Some(match name {
        // OpenRGB calls the Enter of many ISO keyboards plain "Enter"
        "Enter" | "Enter (ISO)" if iso => [13.75, R[1], 1.25, 2.0],
        "Enter" | "Enter (ISO)" => [12.75, R[2], 2.25, 1.0],
        "#" if iso => [12.75, R[2], 1.0, 1.0],
        "\\ (ISO)" if iso => [1.25, R[3], 1.0, 1.0],
        "\\" | "\\ (ANSI)" if !iso => [13.5, R[1], 1.5, 1.0],
        "Left Shift" => [0.0, R[3], if iso { 1.25 } else { 2.25 }, 1.0],
        _ => return None,
    })
}

/// Keys that share the space between two others, from left to right: the bottom row
/// differs from keyboard to keyboard (Windows, Fn, Menu).
const BETWEEN: [(f64, f64, &[&str]); 2] =
    [(1.25, 2.5, &["Left Windows", "Left Fn"]), (11.25, 13.75, &["Right Windows", "Right Fn", "Menu"])];

/// Extra keys above the number pad, or without one above the arrows, where nothing else sits.
const MEDIA: [&str; 8] = [
    "Media Previous",
    "Media Play/Pause",
    "Media Next",
    "Media Stop",
    "Media Mute",
    "Media Volume -",
    "Media Volume +",
    "Calculator",
];

pub fn key_name(led: &str) -> &str {
    led.strip_prefix("Key: ").unwrap_or(led)
}

/// Whether a grid of LEDs is a keyboard.  Pump heads, mouse mats and others are grids too;
/// the names count as well because laptops and the like have keys without being a keyboard.
pub fn is_keyboard(device: DeviceType, names: &[String]) -> bool {
    matches!(device, DeviceType::Keyboard | DeviceType::Keypad) || names.iter().any(|n| n.starts_with("Key: "))
}

/// Position of each LED from its name, or from the matrix map.
fn template(names: &[String], grid: Option<&Grid>, layout: &str) -> Vec<Option<Key>> {
    let n = names.len();
    let mut out = vec![None; n];
    if layout == "matrix" {
        if let Some(g) = grid.filter(|g| g.width > 0) {
            for (cell, led) in g.cells.iter().enumerate() {
                if let Some(led) = led.map(|l| l as usize).filter(|l| *l < n && out[*l].is_none()) {
                    out[led] = Some([(cell % g.width) as f64, (cell / g.width) as f64, 1.0, 1.0]);
                }
            }
        }
        return out;
    }
    let find = |key: &str| names.iter().position(|nm| key_name(nm) == key);
    for (i, nm) in names.iter().enumerate() {
        let k = key_name(nm);
        out[i] = layout_key(layout, k).or_else(|| COMMON.get(k).copied());
    }
    for (from, to, keys) in BETWEEN {
        let present: Vec<usize> = keys.iter().filter_map(|k| find(k)).collect();
        let w = (to - from) / present.len().max(1) as f64;
        for (j, i) in present.into_iter().enumerate() {
            out[i] = Some([from + j as f64 * w, R[4], w, 1.0]);
        }
    }
    let pad = names.iter().any(|nm| key_name(nm).starts_with("Number Pad"));
    let taken: Vec<f64> = out.iter().flatten().filter(|k| k[1] == F).map(|k| k[0]).collect();
    let start = if pad { NUM } else { NAV };
    let mut slots = (0..).map(|i| start + f64::from(i)).filter(|x| !taken.contains(x));
    for i in MEDIA.iter().filter_map(|k| find(k)) {
        out[i] = slots.next().map(|x| [x, F, 1.0, 1.0]);
    }
    out
}

/// ISO if the names describe a keyboard at all, else the matrix map.
fn default_layout(names: &[String]) -> &'static str {
    let known = names.iter().filter(|nm| COMMON.contains_key(key_name(nm))).count();
    if known >= 10 { "iso" } else { "matrix" }
}

/// Where the keys sit, with the user's corrections from `cfg` (`lighting.keymaps[zone]`):
/// `{"layout": "iso", "keys": {"<led>": [x, y, w, h] or null}}`.
pub fn resolve(names: &[String], grid: Option<&Grid>, cfg: &Value) -> Keymap {
    let chosen = cfg["layout"].as_str().filter(|l| LAYOUTS.contains(l));
    let layout = chosen.unwrap_or_else(|| default_layout(names)).to_string();
    let mut keys = template(names, grid, &layout);
    for (idx, pos) in cfg["keys"].as_object().into_iter().flatten() {
        let Some(k) = idx.parse::<usize>().ok().and_then(|i| keys.get_mut(i)) else { continue };
        *k = match pos.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect::<Vec<_>>()) {
            Some(v) if v.len() == 4 && v[2] > 0.0 && v[3] > 0.0 => Some([v[0], v[1], v[2], v[3]]),
            _ => None,
        };
    }
    let placed = keys.iter().flatten();
    let size = placed.fold([0.0f64; 2], |s, k| [s[0].max(k[0] + k[2]), s[1].max(k[1] + k[3])]);
    let size = if size[0] > 0.0 { size } else { [1.0, 1.0] };
    Keymap { layout, keys, size }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|n| if n.is_empty() { String::new() } else { format!("Key: {n}") }).collect()
    }

    #[test]
    fn every_layout_has_a_name() {
        let names = &crate::config::BUILTIN["kb_layouts"];
        assert_eq!(names.as_object().unwrap().keys().collect::<Vec<_>>(), LAYOUTS);
    }

    #[test]
    fn only_keyboards_are_keyboards() {
        let pump = ["Pump, LED 1".to_string(), "Pump, LED 2".into()];
        assert!(!is_keyboard(DeviceType::Cooler, &pump));
        assert!(is_keyboard(DeviceType::Laptop, &names(&["Escape"])));
        assert!(is_keyboard(DeviceType::Keyboard, &[]), "a keyboard whose LEDs have no names");
    }

    #[test]
    fn keys_from_names() {
        let n = names(&["Escape", "Q", "Enter", "#", "\\ (ANSI)", "", "Space"]);
        let iso = resolve(&n, None, &json!({"layout": "iso"}));
        assert_eq!(iso.keys[0], Some([0.0, 0.0, 1.0, 1.0]));
        assert_eq!(iso.keys[2].unwrap()[3], 2.0, "ISO Enter is two rows high");
        assert!(iso.keys[3].is_some() && iso.keys[4].is_none() && iso.keys[5].is_none());
        let ansi = resolve(&n, None, &json!({"layout": "ansi"}));
        assert_eq!((ansi.keys[3], ansi.keys[2].unwrap()[2]), (None, 2.25));
        let fixed =
            resolve(&n, None, &json!({"layout": "iso", "keys": {"5": [3, 0, 1, 1], "6": null, "99": [1, 1, 1, 1]}}));
        assert_eq!((fixed.keys[5], fixed.keys[6]), (Some([3.0, 0.0, 1.0, 1.0]), None));
        assert_eq!(resolve(&n, None, &json!({"layout": "dvorak"})).layout, "matrix", "too few known keys");
    }

    #[test]
    fn keys_from_the_matrix_map() {
        let grid = Grid { width: 3, cells: vec![Some(2), None, Some(0)] };
        let m = resolve(&names(&["", "", ""]), Some(&grid), &Value::Null);
        assert_eq!(m.layout, "matrix");
        assert_eq!(m.keys, [Some([2.0, 0.0, 1.0, 1.0]), None, Some([0.0, 0.0, 1.0, 1.0])]);
        assert_eq!(m.size, [3.0, 1.0]);
        assert_eq!(resolve(&[], None, &Value::Null).size, [1.0, 1.0]);
    }

    #[test]
    fn a_tenkeyless_keyboard() {
        // the Roccat Vulcan TKL Pro: no number pad, a mute key above Insert, Fn and Menu right of the space bar
        let list = [
            "Escape",
            "F1",
            "F12",
            "`",
            "1",
            "Tab",
            "Q",
            "Caps Lock",
            "A",
            "Left Shift",
            "\\ (ISO)",
            "Z",
            "Left Control",
            "Left Windows",
            "Left Alt",
            "Space",
            "Right Alt",
            "Right Fn",
            "Menu",
            "Right Control",
            "Enter (ISO)",
            "#",
            "Media Mute",
            "Insert",
            "Right Arrow",
        ];
        let n = names(&list);
        let m = resolve(&n, None, &Value::Null);
        let at = |k: &str| m.keys[list.iter().position(|x| *x == k).unwrap()].unwrap();
        assert_eq!(m.layout, "iso");
        assert_eq!(at("Media Mute"), [NAV, F, 1.0, 1.0]);
        assert_eq!(at("Right Fn"), [11.25, R[4], 1.25, 1.0]);
        assert_eq!(at("Menu"), [12.5, R[4], 1.25, 1.0]);
        assert_eq!(at("Left Windows")[2], 1.25);
        assert_eq!(m.size, [NAV + 3.0, R[4] + 1.0], "ends with the arrows");
        // with a number pad the extra keys go above it
        let n = names(&["Escape", "Q", "W", "E", "R", "T", "Y", "U", "I", "O", "Number Pad 1", "Media Mute"]);
        assert_eq!(resolve(&n, None, &Value::Null).keys[11], Some([NUM, F, 1.0, 1.0]));
    }

    #[test]
    fn no_two_keys_share_a_spot() {
        for layout in ["iso", "ansi"] {
            let mut all: Vec<&str> = COMMON.keys().copied().chain(MEDIA).collect();
            all.extend(["Enter", "#", "\\ (ISO)", "\\ (ANSI)", "Left Shift", "Left Windows", "Right Windows", "Menu"]);
            let n = names(&all);
            let m = resolve(&n, None, &json!({"layout": layout}));
            let placed: Vec<(&str, Key)> = all.iter().zip(&m.keys).filter_map(|(a, k)| Some((*a, (*k)?))).collect();
            for (i, (a, ka)) in placed.iter().enumerate() {
                for (b, kb) in &placed[i + 1..] {
                    let apart = ka[0] + ka[2] <= kb[0] + 1e-9
                        || kb[0] + kb[2] <= ka[0] + 1e-9
                        || ka[1] + ka[3] <= kb[1] + 1e-9
                        || kb[1] + kb[3] <= ka[1] + 1e-9;
                    assert!(apart, "{layout}: {a} and {b} overlap");
                }
            }
        }
    }
}
