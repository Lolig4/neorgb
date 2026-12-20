//! The C side: kernel.c's entry points (shim/neorgb_razer.h).

use std::ffi::{c_char, c_int, c_uint, c_void};
use std::marker::{PhantomData, PhantomPinned};

#[repr(C)]
pub struct Bound {
    _p: [u8; 0],
    _m: PhantomData<(*mut u8, PhantomPinned)>,
}

pub type XferFn = unsafe extern "C" fn(*mut c_void, u8, u8, u16, u16, *mut u8, u16) -> c_int;

unsafe extern "C" {
    pub fn neorgb_razer_set_xfer(f: XferFn);
    pub fn neorgb_razer_set_delay_percent(percent: c_uint);
    pub fn neorgb_razer_unit_count() -> c_int;
    pub fn neorgb_razer_unit_name(unit: c_int) -> *const c_char;
    pub fn neorgb_razer_unit_id(unit: c_int, index: c_int, vid: *mut u16, pid: *mut u16) -> c_int;
    pub fn neorgb_razer_bind(
        unit: c_int,
        vid: u16,
        pid: u16,
        ifnum: c_int,
        protocol: c_int,
        subclass: c_int,
        ctx: *mut c_void,
        err: *mut c_int,
    ) -> *mut Bound;
    pub fn neorgb_razer_unbind(b: *mut Bound);
    pub fn neorgb_razer_attr_count(b: *const Bound) -> c_int;
    pub fn neorgb_razer_attr_name(b: *const Bound, i: c_int) -> *const c_char;
    pub fn neorgb_razer_attr_readable(b: *const Bound, i: c_int) -> c_int;
    pub fn neorgb_razer_attr_writable(b: *const Bound, i: c_int) -> c_int;
    pub fn neorgb_razer_attr_mode(b: *const Bound, i: c_int) -> c_uint;
    pub fn neorgb_razer_raw_event(b: *mut Bound, data: *const u8, size: usize);
    pub fn neorgb_razer_show(b: *mut Bound, i: c_int, out: *mut u8, cap: usize) -> isize;
    pub fn neorgb_razer_store(b: *mut Bound, i: c_int, data: *const u8, len: usize) -> isize;
}
