// SPDX-License-Identifier: GPL-2.0-or-later
//! OpenRGB's real Razer controller against a fake hidapi (`harness/harness.cpp`).
//!
//! The C++ side has global state: use it from one test at a time (`serial()`).

use crate::{BRIGHTNESS, pixel};
use std::sync::{Mutex, MutexGuard, PoisonError};

#[repr(C)]
#[derive(Clone)]
pub struct RlDevice {
    pub pid: u16,
    pub kind: u8,
    pub matrix_type: u8,
    pub tid: u8,
    pub led: u8,
    pub rows: u8,
    pub cols: u8,
    pub no_brightness: u8,
    pub zone_leds: u32,
    name: [u8; 96],
}

impl RlDevice {
    pub fn name(&self) -> String {
        let n = self
            .name
            .iter()
            .position(|b| *b == 0)
            .unwrap_or(self.name.len());
        String::from_utf8_lossy(&self.name[..n]).into_owned()
    }
}

unsafe extern "C" {
    fn rl_merge();
    fn rl_device_count() -> u32;
    fn rl_device(i: u32, out: *mut RlDevice) -> i32;
    fn rl_own_has_pid(pid: u16) -> i32;
    fn rl_mutate(pid: u16, rows: i32, cols: i32, tid: i32, no_brightness: i32) -> i32;
    fn rl_hooks(on: i32);
    fn rl_picture(pid: u16, rgb: *const u32, n: usize, brightness: i32, with_open: i32);
    fn rl_contention(pid: u16, rgb: *const u32, n: usize);
    fn rl_log_size() -> usize;
    fn rl_log_read(out: *mut u8, cap: usize) -> usize;
    fn rl_log_clear();
    fn rl_has_control_report(d: *const u8, n: usize) -> i32;
}

static ONE: Mutex<()> = Mutex::new(());

/// What the fake saw, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A 90-byte report sent as a feature report.
    Set(Vec<u8>),
    Get,
    Acquire,
    Release,
    /// The lock was not free within 5 seconds: a deadlock.
    Timeout,
}

/// Exclusive use of the C++ side; merges the device lists and starts clean.
pub struct Fake<'a>(#[allow(dead_code)] MutexGuard<'a, ()>);

pub fn serial() -> Fake<'static> {
    let g = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: plain calls into the harness
    unsafe {
        rl_merge();
        rl_hooks(0);
        rl_log_clear();
    }
    Fake(g)
}

fn colors(n: usize) -> Vec<u32> {
    (0..n)
        .map(|i| {
            let [r, g, b] = pixel(i);
            u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16
        })
        .collect()
}

fn events() -> Vec<(u64, Event)> {
    // SAFETY: reads a copy of the harness' log into a buffer of the size it reports
    let raw = unsafe {
        let mut buf = vec![0u8; rl_log_size()];
        let n = rl_log_read(buf.as_mut_ptr(), buf.len());
        buf.truncate(n);
        buf
    };
    let (mut out, mut i) = (vec![], 0);
    while i + 11 <= raw.len() {
        let kind = raw[i];
        let thread = u64::from_le_bytes(raw[i + 1..i + 9].try_into().unwrap());
        let len = u16::from_le_bytes([raw[i + 9], raw[i + 10]]) as usize;
        let data = &raw[i + 11..i + 11 + len];
        i += 11 + len;
        let e = match kind {
            0 if data.len() == 91 && data[0] == 0 => Event::Set(data[1..].to_vec()),
            0 => continue,
            1 => Event::Get,
            2 => Event::Acquire,
            3 => Event::Release,
            _ => Event::Timeout,
        };
        out.push((thread, e));
    }
    out
}

impl Fake<'_> {
    /// All devices of the merged list: OpenRGB's table, then what the extra lists add.
    pub fn devices(&self) -> Vec<RlDevice> {
        // SAFETY: rl_device fills the struct it is given
        unsafe {
            (0..rl_device_count())
                .map(|i| {
                    let mut d = std::mem::MaybeUninit::<RlDevice>::zeroed();
                    rl_device(i, d.as_mut_ptr());
                    d.assume_init()
                })
                .collect()
        }
    }

    pub fn own_has(&self, pid: u16) -> bool {
        // SAFETY: a lookup
        unsafe { rl_own_has_pid(pid) != 0 }
    }

    /// Changes values of a device in the list, as a wrong generator would write them.  Negative: keep.
    pub fn mutate(&self, pid: u16, rows: i32, cols: i32, tid: i32) {
        // SAFETY: replaces a list entry by a changed copy
        assert_eq!(
            unsafe { rl_mutate(pid, rows, cols, tid, -1) },
            1,
            "no device {pid:04x}"
        );
    }

    /// Sets or clears the brightness marker of a device in the list.
    pub fn set_no_brightness(&self, pid: u16, on: bool) {
        // SAFETY: replaces a list entry by a changed copy
        assert_eq!(unsafe { rl_mutate(pid, -1, -1, -1, i32::from(on)) }, 1);
    }

    pub fn hooks(&self, on: bool) {
        // SAFETY: sets or clears the guard's hooks
        unsafe { rl_hooks(i32::from(on)) };
    }

    /// Opens the device and shows the picture of `pixel`, then sets the brightness; what was
    /// sent after opening.
    pub fn picture(&self, pid: u16, rows: u8, cols: u8) -> Vec<Event> {
        self.show(pid, rows, cols, false)
    }

    /// Like [`Fake::picture`]; with `with_open` also what opening the device sent.
    pub fn show(&self, pid: u16, rows: u8, cols: u8, with_open: bool) -> Vec<Event> {
        let c = colors(rows as usize * cols as usize);
        // SAFETY: c holds n colours
        unsafe {
            rl_picture(
                pid,
                c.as_ptr(),
                c.len(),
                i32::from(BRIGHTNESS),
                i32::from(with_open),
            )
        };
        events().into_iter().map(|e| e.1).collect()
    }

    /// Two threads on one device: pictures and queries.  With the thread of each event.
    pub fn contention(&self, pid: u16, rows: u8, cols: u8) -> Vec<(u64, Event)> {
        let c = colors(rows as usize * cols as usize);
        // SAFETY: as above
        unsafe { rl_contention(pid, c.as_ptr(), c.len()) };
        events()
    }
}

/// Whether the control-report finder accepts a report descriptor.
pub fn has_control_report(d: &[u8]) -> bool {
    // SAFETY: a pointer and its length
    unsafe { rl_has_control_report(d.as_ptr(), d.len()) != 0 }
}
