//! The C interface the Qt side calls.  Strings go over as UTF-8; whatever
//! comes back as `*mut c_char` is freed with `neorgb_free`.

use crate::core::{Core, Event, params};
use crate::lang::Language;
use crate::update::Updater;
use crate::{i18n, proto, tray, update};
use std::ffi::{CStr, CString, c_char, c_int, c_void};

type EventFn = extern "C" fn(ctx: *mut c_void, kind: c_int, a: *const c_char, b: *const c_char);

fn s<'a>(p: *const c_char) -> &'a str {
    if p.is_null() {
        return "";
    }
    // SAFETY: the Qt side passes NUL-terminated strings that outlive the call
    unsafe { CStr::from_ptr(p) }.to_str().unwrap_or("")
}

fn out(text: impl Into<Vec<u8>>) -> *mut c_char {
    CString::new(text).unwrap_or_default().into_raw()
}

/// SAFETY of the pointer arguments below: they come from the matching `*_new` and are used from one thread.
fn core<'a>(p: *mut Core) -> &'a mut Core {
    unsafe { &mut *p }
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_free(p: *mut c_char) {
    if !p.is_null() {
        drop(unsafe { CString::from_raw(p) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_core_new(forced: *const c_char, saved: *const c_char, system_german: c_int) -> *mut Core {
    Box::into_raw(Box::new(Core::new(Language::initial(s(forced), s(saved), system_german != 0))))
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_core_free(c: *mut Core) {
    if !c.is_null() {
        drop(unsafe { Box::from_raw(c) });
    }
}

/// The line to write to the socket; the tag says what the reply is for ("" = the method).
#[unsafe(no_mangle)]
pub extern "C" fn neorgb_request(
    c: *mut Core,
    method: *const c_char,
    params_json: *const c_char,
    tag: *const c_char,
) -> *mut c_char {
    out(core(c).client.request(s(method), params(s(params_json)), s(tag)))
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_pending(c: *mut Core, tag: *const c_char) -> c_int {
    core(c).client.is_pending(s(tag)) as c_int
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_reset(c: *mut Core) {
    core(c).client.reset();
}

pub const EV_STORE: c_int = 0;
pub const EV_STATE: c_int = 1;
pub const EV_FRAME: c_int = 2;
pub const EV_HISTORY: c_int = 3;
pub const EV_MUTATED: c_int = 4;
pub const EV_TOAST: c_int = 5;

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_feed(c: *mut Core, data: *const c_char, len: usize, cb: EventFn, ctx: *mut c_void) {
    let bytes = if data.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len) } };
    for ev in core(c).feed(bytes) {
        let (kind, a, b) = match ev {
            Event::Store(k, v) => (EV_STORE, k.to_string(), v),
            Event::State(v) => (EV_STATE, v, String::new()),
            Event::Frame(v) => (EV_FRAME, v, String::new()),
            Event::History(id, v) => (EV_HISTORY, id, v),
            Event::Mutated => (EV_MUTATED, String::new(), String::new()),
            Event::Toast(t) => (EV_TOAST, t, String::new()),
        };
        let (a, b) = (CString::new(a).unwrap_or_default(), CString::new(b).unwrap_or_default());
        cb(ctx, kind, a.as_ptr(), b.as_ptr());
    }
}

/// The service's uptime from the last state, or -1.
#[unsafe(no_mangle)]
pub extern "C" fn neorgb_uptime(c: *mut Core) -> f64 {
    core(c).uptime().unwrap_or(-1.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_translate(c: *mut Core, text: *const c_char) -> *mut c_char {
    out(core(c).t(s(text)))
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_language(c: *mut Core) -> *mut c_char {
    out(core(c).lang.id.clone())
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_language_chosen(c: *mut Core) -> c_int {
    core(c).lang.chosen as c_int
}

/// Bit 0: valid language, bit 1: save it, bit 2: it changed what is shown.
#[unsafe(no_mangle)]
pub extern "C" fn neorgb_set_language(c: *mut Core, id: *const c_char) -> c_int {
    match core(c).lang.set(s(id)) {
        Some(r) => 1 | (r.save as c_int) << 1 | (r.changed as c_int) << 2,
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_languages_json() -> *mut c_char {
    let list: Vec<_> = i18n::LANGUAGES.iter().map(|(id, name)| serde_json::json!({"id": id, "name": name})).collect();
    out(serde_json::Value::from(list).to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_key_names_json() -> *mut c_char {
    out(crate::keys::names().to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_version() -> *mut c_char {
    out(env!("CARGO_PKG_VERSION"))
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_socket_path() -> *mut c_char {
    out(proto::socket_path().into_os_string().into_encoded_bytes())
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_gui_socket_path() -> *mut c_char {
    out(proto::gui_socket_path().into_os_string().into_encoded_bytes())
}

/// Texts for the tray menu, in German source form (the caller translates).
#[unsafe(no_mangle)]
pub extern "C" fn neorgb_tray_status(connected: c_int, mode: *const c_char) -> *mut c_char {
    out(tray::status(connected != 0, s(mode)).0)
}

/// The battery lines of the state (JSON), in `lang`, separated by newlines.
#[unsafe(no_mangle)]
pub extern "C" fn neorgb_tray_batteries(state: *const c_char, lang: *const c_char) -> *mut c_char {
    out(tray::battery_lines(s(state), s(lang)).join("\n"))
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_tray_power(connected: c_int, mode: *const c_char) -> *mut c_char {
    out(tray::status(connected != 0, s(mode)).1)
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_tray_power_stops(connected: c_int, mode: *const c_char) -> c_int {
    tray::power_stops(connected != 0, s(mode)) as c_int
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_updater_new() -> *mut Updater {
    Box::into_raw(Box::new(Updater::new()))
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_updater_free(u: *mut Updater) {
    if !u.is_null() {
        drop(unsafe { Box::from_raw(u) });
    }
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Whether the installed service is older than its files.
#[unsafe(no_mangle)]
pub extern "C" fn neorgb_service_outdated(c: *mut Core) -> c_int {
    update::installed_service_outdated(now(), core(c).uptime()) as c_int
}

/// 0: nothing new.  1: our files were replaced.  3: also the service is older than them.
#[unsafe(no_mangle)]
pub extern "C" fn neorgb_updater_check(u: *mut Updater, c: *mut Core, connected: c_int) -> c_int {
    let v = unsafe { &*u }.check(now(), core(c).uptime(), connected != 0);
    v.restart as c_int | (v.restart_service as c_int) << 1
}

#[unsafe(no_mangle)]
pub extern "C" fn neorgb_updater_accept(u: *mut Updater) {
    unsafe { &mut *u }.accept();
}

/// Replace this process with the installed executable.  Returns only when that failed.
#[unsafe(no_mangle)]
pub extern "C" fn neorgb_exec_self() {
    let _ = update::exec_self();
}

/// The `neorgbd` next to this executable, or "" (then the caller looks in PATH).
#[unsafe(no_mangle)]
pub extern "C" fn neorgb_daemon_path() -> *mut c_char {
    let near = update::own_exe().map(|e| e.with_file_name("neorgbd")).filter(|p| p.exists());
    out(near.map(|p| p.into_os_string().into_encoded_bytes()).unwrap_or_default())
}
