#![cfg_attr(no_qt, allow(dead_code))]
//! NeoRGB desktop app: the QML pages in a Qt shell (cpp/), talking to neorgbd.
//! The shell owns the widgets and the event loop; what it asks and how it
//! reacts is decided here.

mod core;
mod ffi;
mod i18n;
mod keys;
mod lang;
mod proto;
mod store;
mod tray;
mod update;

#[cfg(not(no_qt))]
fn main() -> std::process::ExitCode {
    use std::ffi::CString;
    let args: Vec<CString> = std::env::args_os()
        .map(|a| CString::new(std::os::unix::ffi::OsStrExt::as_bytes(a.as_os_str())).unwrap_or_default())
        .collect();
    let mut argv: Vec<*mut std::ffi::c_char> = args.iter().map(|a| a.as_ptr().cast_mut()).collect();
    argv.push(std::ptr::null_mut());
    unsafe extern "C" {
        fn neorgb_run(argc: std::ffi::c_int, argv: *mut *mut std::ffi::c_char) -> std::ffi::c_int;
    }
    // SAFETY: argv is NUL-terminated and outlives the call
    let rc = unsafe { neorgb_run(args.len() as _, argv.as_mut_ptr()) };
    std::process::ExitCode::from(rc.clamp(0, 255) as u8)
}

#[cfg(no_qt)]
fn main() -> std::process::ExitCode {
    eprintln!("neorgb was built without the Qt 6 development files");
    std::process::ExitCode::FAILURE
}
