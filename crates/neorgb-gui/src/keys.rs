//! What the keys type with the keyboard layout of the system, so that they are called what is
//! printed on them.  Mice store key codes, which say where a key sits.

use serde_json::{Map, Value};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::process::Command;

/// Linux key codes of all keys that type a character, without the number pad.
fn codes() -> impl Iterator<Item = u32> {
    (2..=13).chain(16..=27).chain(30..=41).chain(43..=53).chain([86])
}

/// Layout and variant, as xkb calls them.
type Layout = (String, String);

fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).env("LC_ALL", "C").output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn first(list: &str) -> String {
    list.split(',').next().unwrap_or("").trim().into()
}

/// KDE's own setting, if it does not leave the layout to the system.
fn kde(config: &str) -> Option<Layout> {
    let section = config.split("\n[").find_map(|s| s.trim_start_matches('[').strip_prefix("Layout]"))?;
    let get = |k: &str| section.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('='));
    let layout = first(get("LayoutList")?);
    (get("Use") == Some("true") && !layout.is_empty()).then(|| (layout, first(get("VariantList").unwrap_or(""))))
}

/// GNOME's `[('xkb', 'de+nodeadkeys'), ('xkb', 'us')]`.
fn gnome(sources: &str) -> Option<Layout> {
    let name = sources.split("('xkb', '").nth(1)?.split('\'').next()?;
    let (layout, variant) = name.split_once('+').unwrap_or((name, ""));
    Some((layout.into(), variant.into()))
}

/// `X11 Layout: de` of localectl or `layout:     de` of setxkbmap.
fn listed(text: &str, prefix: &str) -> Option<Layout> {
    let get = |k: &str| text.lines().find_map(|l| l.trim().strip_prefix(prefix)?.strip_prefix(k)?.strip_prefix(':'));
    let of = |k: &str, upper: &str| get(k).or_else(|| get(upper)).map(first);
    let layout = of("layout", "Layout").filter(|l| !l.is_empty() && !l.starts_with('('))?;
    Some((layout, of("variant", "Variant").unwrap_or_default()))
}

fn layout() -> Layout {
    let var = |k: &str| std::env::var(k).unwrap_or_default();
    let forced = var("XKB_DEFAULT_LAYOUT");
    if !forced.is_empty() {
        return (first(&forced), first(&var("XKB_DEFAULT_VARIANT")));
    }
    let desktop = var("XDG_CURRENT_DESKTOP");
    let of_kde = || {
        let dir = Some(var("XDG_CONFIG_HOME")).filter(|d| !d.is_empty()).unwrap_or(var("HOME") + "/.config");
        kde(&std::fs::read_to_string(dir + "/kxkbrc").ok()?)
    };
    let of_gnome = || gnome(&output("gsettings", &["get", "org.gnome.desktop.input-sources", "sources"])?);
    let found = match () {
        _ if desktop.contains("KDE") => of_kde(),
        _ if desktop.contains("GNOME") => of_gnome(),
        _ if var("XDG_SESSION_TYPE") == "x11" => listed(&output("setxkbmap", &["-query"]).unwrap_or_default(), ""),
        _ => None,
    };
    let system = || listed(&output("localectl", &["status"])?, "X11 ");
    found.or_else(system).unwrap_or_else(|| ("us".into(), String::new()))
}

#[repr(C)]
struct RuleNames([*const c_char; 5]); // rules, model, layout, variant, options

unsafe extern "C" {
    fn dlopen(file: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
}

type New = unsafe extern "C" fn(c_int) -> *mut c_void;
type NewKeymap = unsafe extern "C" fn(*mut c_void, *const RuleNames, c_int) -> *mut c_void;
type Of = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type Free = unsafe extern "C" fn(*mut c_void);
type Symbol = unsafe extern "C" fn(*mut c_void, u32) -> u32;
type Char = unsafe extern "C" fn(u32) -> u32;

/// A character for a key symbol; accents that wait for the next key have none of their own.
fn label(symbol: u32, char: u32) -> Option<String> {
    const DEAD: &str = "`´^~¯˘˙¨˚˝ˇ¸˛"; // from dead_grave on
    let c = match symbol.checked_sub(0xfe50) {
        Some(i) if i < 13 => DEAD.chars().nth(i as usize)?,
        _ => char::from_u32(char).filter(|c| !c.is_control() && !c.is_whitespace())?,
    };
    let mut upper = c.to_uppercase();
    // "SS" is not what is printed on the key
    Some(if upper.len() == 1 { upper.next()? } else { c }.to_string())
}

/// Key code -> what it types.  libxkbcommon is there wherever Qt is; without it: nothing.
fn typed((layout, variant): &Layout) -> Option<Map<String, Value>> {
    let (layout, variant) = (CString::new(layout.as_str()).ok()?, CString::new(variant.as_str()).ok()?);
    // SAFETY: the functions have these types in every version of libxkbcommon.so.0; each
    // object is checked, used while it lives and given back once.
    unsafe {
        let lib = dlopen(c"libxkbcommon.so.0".as_ptr(), 2);
        if lib.is_null() {
            return None;
        }
        let get = |name: &CStr| Some(dlsym(lib, name.as_ptr())).filter(|f| !f.is_null());
        macro_rules! function {
            ($name:literal, $t:ty) => {
                std::mem::transmute::<*mut c_void, $t>(get($name)?)
            };
        }
        let new = function!(c"xkb_context_new", New);
        let new_keymap = function!(c"xkb_keymap_new_from_names", NewKeymap);
        let new_state = function!(c"xkb_state_new", Of);
        let symbol = function!(c"xkb_state_key_get_one_sym", Symbol);
        let char = function!(c"xkb_keysym_to_utf32", Char);
        let free_state = function!(c"xkb_state_unref", Free);
        let free_keymap = function!(c"xkb_keymap_unref", Free);
        let free = function!(c"xkb_context_unref", Free);

        let context = new(0);
        if context.is_null() {
            return None;
        }
        let none = std::ptr::null();
        let keymap = new_keymap(context, &RuleNames([none, none, layout.as_ptr(), variant.as_ptr(), none]), 0);
        let mut out = None;
        if !keymap.is_null() {
            let state = new_state(keymap);
            if !state.is_null() {
                let name = |code: u32| {
                    let s = symbol(state, code + 8);
                    Some((code.to_string(), label(s, char(s))?.into()))
                };
                out = Some(codes().filter_map(name).collect());
                free_state(state);
            }
            free_keymap(keymap);
        }
        free(context);
        out
    }
}

/// `{"39": "Ö", ...}` for the layout in use.
pub fn names() -> Value {
    typed(&layout()).unwrap_or_default().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(l: &str, v: &str) -> Option<Layout> {
        Some((l.into(), v.into()))
    }

    #[test]
    fn the_layout_is_found_where_each_desktop_keeps_it() {
        let rc =
            "[$Version]\nx=1\n\n[Layout]\nLayoutList=de,us\nUse=true\nVariantList=nodeadkeys,\n\n[Other]\nUse=false\n";
        assert_eq!(kde(rc), pair("de", "nodeadkeys"));
        assert_eq!(kde(&rc.replace("Use=true", "Use=false")), None);
        assert_eq!(kde("[Layout]\nOptions=x\n"), None);
        assert_eq!(gnome("[('xkb', 'fr+azerty'), ('xkb', 'us')]\n"), pair("fr", "azerty"));
        assert_eq!(gnome("@a(ss) []"), None);
        assert_eq!(listed("   VC Keymap: de\n  X11 Layout: de,us\n X11 Variant: neo\n", "X11 "), pair("de", "neo"));
        assert_eq!(listed("System Locale: LANG=C\n   X11 Layout: (unset)\n", "X11 "), None);
        assert_eq!(listed("rules:      evdev\nlayout:     ch\n", ""), pair("ch", ""));
    }

    #[test]
    fn keys_are_called_what_is_printed_on_them() {
        // nothing to check where the library or its layouts are not installed
        let Some(de) = typed(&("de".into(), String::new())) else { return };
        let name = |c: &str| de[c].as_str().unwrap().to_string();
        assert_eq!(
            ["39", "40", "26", "12", "21", "44", "13", "41", "3"].map(name),
            ["Ö", "Ä", "Ü", "ß", "Z", "Y", "´", "^", "2"]
        );
        let us = typed(&("us".into(), String::new())).unwrap();
        assert_eq!((&us["39"], &us["21"]), (&Value::from(";"), &Value::from("Y")));
    }
}
