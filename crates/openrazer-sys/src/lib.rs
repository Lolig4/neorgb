//! OpenRazer's Linux drivers, run in user space.  The driver sources of the `openrazer`
//! submodule are compiled unchanged against a stand-in for the kernel (`shim/`); what they
//! would send to a USB device goes to a [`Transport`] instead, normally hidraw.  A driver
//! shows what a device can do through the files it creates when it binds (`dpi`,
//! `poll_rate`, `charge_level` ...): [`Model::attributes`] lists them, [`Device::read`] and
//! [`Device::write`] use them.  Facts that only the daemon knows (largest DPI, poll rates,
//! matrix size, name) come from its `hardware/*.py`, read when this crate is built.
//!
//! A [`Device`] is not thread safe in the sense that matters: the caller must hold its lock
//! for the USB device (the one every source shares) for a whole [`Device::read`] or
//! [`Device::write`], because one of them can be several control transfers.

mod blackshark;
pub use blackshark::DongleVersions;
mod ffi;
pub mod transport;

use std::collections::HashMap;
use std::ffi::{CStr, c_int, c_void};
use std::fmt;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};
use std::sync::{Mutex, Once, OnceLock, PoisonError};

pub use transport::{Behavior, Call, FakeTransport, HidrawTransport, Transport, UsbDevice};

/// What kind of device it is, as the daemon sorts them.  Keypads count as keyboards,
/// mouse mats and the Core as accessories.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Keyboard,
    Mouse,
    Accessory,
    Headset,
}

/// What the daemon's `hardware/*.py` says about a device.
pub(crate) struct PyDevice {
    pub class: &'static str,
    pub name: Option<&'static str>,
    pub vid: u16,
    pub pid: u16,
    pub kind: Kind,
    pub methods: &'static [&'static str],
    pub has_matrix: bool,
    pub matrix_dims: Option<(u8, u8)>,
    pub dpi_max: Option<u32>,
    pub poll_rates: &'static [u32],
    pub driver_mode: bool,
    pub dedicated_macro_keys: bool,
    pub wave_dirs: &'static [u32],
    pub available_dpi: &'static [u32],
    pub num_channels: Option<u32>,
    pub sidetone_max: Option<u32>,
}

include!(concat!(env!("OUT_DIR"), "/devices.rs"));

/// The USB interface a driver binds a file to: the kernel binds one driver instance per
/// interface, and a driver creates its files only on the one it expects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Interface {
    /// `bInterfaceProtocol`: 0 none, 1 keyboard, 2 mouse (usually the control interface)
    pub protocol: u8,
    /// `bInterfaceSubClass`
    pub subclass: u8,
}

/// One file a driver creates for a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub readable: bool,
    pub writable: bool,
    /// the sysfs permission bits the driver gave it
    pub mode: u16,
    /// the interface whose binding creates it
    pub interface: Interface,
}

/// A device OpenRazer's drivers support.
#[derive(Debug)]
pub struct Model {
    /// the driver's `device_type`, which is what the daemon shows (`Razer Viper Mini`); if it has
    /// none, the daemon's class docstring; a bare id if neither
    pub name: String,
    /// the daemon's class, `None` for a device only the driver knows
    pub class: Option<&'static str>,
    pub vid: u16,
    pub pid: u16,
    pub kind: Kind,
    /// the union over all interfaces, in the order the drivers create them
    pub attributes: Vec<Attribute>,
    /// largest DPI the daemon sets
    pub dpi_max: Option<u32>,
    pub poll_rates: &'static [u32],
    /// rows, columns of the key/LED matrix
    pub dims: Option<(u8, u8)>,
    /// whether the daemon switches the device to driver mode
    pub driver_mode: bool,
    pub has_matrix: bool,
    /// the daemon's method names
    pub methods: &'static [&'static str],
    pub dedicated_macro_keys: bool,
    pub wave_dirs: &'static [u32],
    pub available_dpi: &'static [u32],
    pub num_channels: Option<u32>,
    /// highest sidetone level the device takes (the BlackShark: 10)
    pub sidetone_max: Option<u32>,
    /// the driver file (`razermouse`) that takes this device
    pub driver: &'static str,
    unit: usize,
    /// every interface kind whose binding made at least one file
    interfaces: Vec<Interface>,
}

impl Model {
    pub fn attribute(&self, name: &str) -> Option<&Attribute> {
        self.attributes.iter().find(|a| a.name == name)
    }
}

/// An error from the driver or the device, with words for a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// the device has no file of that name
    UnknownAttribute(String),
    NotReadable(String),
    NotWritable(String),
    /// sysfs hands a file at most one page
    TooLong(usize),
    /// the driver refused to bind: negative errno
    Bind(i32),
    /// the driver returned this errno
    Driver {
        attribute: String,
        errno: i32,
    },
    /// the device (or the way to it) failed during the command
    Device {
        attribute: String,
        fault: Fault,
    },
}

/// What went wrong between driver and device during one command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// the transport failed; the errno
    Transport(i32),
    /// the device answered "busy" (1), "failure" (3), "timeout" (4), "not supported" (5)
    /// or something else
    Status(u8),
    /// the answer had this many bytes instead of 90
    ShortReply(usize),
    /// the answer is for a different command
    WrongReply,
    /// the transfer cannot be sent over hidraw
    Unsupported(&'static str),
    /// an output report was sent and no input report came back (the Kraken headsets answer so)
    NoReply,
}

fn errno_text(errno: i32) -> String {
    // "No such device (os error 19)" -> "No such device"
    let t = io::Error::from_raw_os_error(errno).to_string();
    t.split(" (os error").next().unwrap_or(&t).to_string()
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Transport(e) => write!(f, "the connection failed: {}", errno_text(*e)),
            Fault::Status(1) => f.write_str("the device is busy"),
            Fault::Status(3) => f.write_str("the device reported a failure"),
            Fault::Status(4) => f.write_str("the device did not answer in time"),
            Fault::Status(5) => f.write_str("the device does not support this"),
            Fault::Status(s) => write!(f, "the device answered with status {s:#04x}"),
            Fault::ShortReply(n) => write!(f, "the device's answer has {n} bytes instead of 90"),
            Fault::WrongReply => f.write_str("the device's answer is for another command"),
            Fault::Unsupported(w) => write!(f, "cannot be sent over hidraw: {w}"),
            Fault::NoReply => f.write_str("the device did not answer"),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnknownAttribute(a) => write!(f, "this device has no setting `{a}`"),
            Error::NotReadable(a) => write!(f, "`{a}` cannot be read"),
            Error::NotWritable(a) => write!(f, "`{a}` cannot be changed"),
            Error::TooLong(n) => write!(f, "{n} bytes are more than one page (4096)"),
            Error::Bind(e) => write!(
                f,
                "the driver does not take this device: {}",
                errno_text(*e)
            ),
            Error::Driver { attribute, errno } => {
                write!(f, "`{attribute}`: {}", errno_text(*errno))
            }
            Error::Device { attribute, fault } => write!(f, "`{attribute}`: {fault}"),
        }
    }
}

impl std::error::Error for Error {}

// ---- between the C side and a Transport -------------------------------------------------------

/// NEORGB_XFER_OUTPUT and NEORGB_XFER_INPUT of neorgb_razer.h
const OUTPUT: u8 = 0x61;
const INPUT: u8 = 0xE1;

enum Door {
    /// nothing reaches a device: probing, and the time between close and free
    Shut,
    Open(Box<dyn Transport>),
}

struct Ctx {
    door: Mutex<(Door, Option<Vec<u8>>)>,
    /// transfers that were refused because the door was shut
    blocked: AtomicUsize,
    /// the first thing that went wrong since it was last taken
    fault: Mutex<Option<(Vec<u8>, Fault)>>,
    /// the binding whose attribute is being read or written: input reports go to its driver
    current: AtomicPtr<ffi::Bound>,
    /// an output report went out and no input report came back since this was last cleared
    unanswered: AtomicBool,
    /// the device told of a change by itself since this was last taken
    told: AtomicBool,
}

/// Whether an input report is the BlackShark telling of a change (its preset or mute button, the
/// charging cable, switched on or off) and not an answer: 2 where an answer has its ACK of 1 (see
/// the driver's header).  A report can hold several messages; what follows its length is old.
fn is_news(report: &[u8]) -> bool {
    if report.len() < 16 || report[0] != 2 {
        return false;
    }
    let end = report.len().min(2 + usize::from(report[1]));
    let messages = report.get(2..end).unwrap_or_default();
    messages.windows(12).any(|m| m[..2] == *b"PI" && m[11] == 2)
}

impl Ctx {
    fn new() -> Box<Ctx> {
        Box::new(Ctx {
            door: Mutex::new((Door::Shut, None)),
            blocked: AtomicUsize::new(0),
            fault: Mutex::new(None),
            current: AtomicPtr::new(std::ptr::null_mut()),
            unanswered: AtomicBool::new(false),
            told: AtomicBool::new(false),
        })
    }

    /// Trouble with the command in `request` (empty: none in particular).  The first one is
    /// kept, unless the driver sends that command again: then only the new try counts.
    fn note(&self, request: &[u8], f: Fault) {
        self.fault
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(|| (request.to_vec(), f));
    }

    fn trying(&self, request: &[u8]) {
        let mut fault = self.fault.lock().unwrap_or_else(PoisonError::into_inner);
        if fault.as_ref().is_some_and(|(r, _)| r == request) {
            *fault = None;
        }
    }

    /// GET_REPORT (input) of the interface the driver bound as `index` (protocol | subclass << 8).
    fn get_input(&self, index: u16, data: &mut [u8]) -> Option<usize> {
        let mut g = self.door.lock().unwrap_or_else(PoisonError::into_inner);
        let Door::Open(t) = &mut g.0 else {
            self.blocked.fetch_add(1, Ordering::Relaxed);
            return None;
        };
        t.interface_of(index as u8, (index >> 8) as u8)
            .and_then(|i| t.get_input(i, data))
            .ok()
    }

    fn take_fault(&self) -> Option<Fault> {
        let mut fault = self.fault.lock().unwrap_or_else(PoisonError::into_inner);
        fault.take().map(|(_, f)| f)
    }

    fn set_door(&self, d: Door) {
        let mut g = self.door.lock().unwrap_or_else(PoisonError::into_inner);
        *g = (d, None);
    }

    /// The Kraken driver waits for the answer to its output report in `raw_event`, which the
    /// kernel would call from the interrupt; here it is called as soon as the report is in.
    fn deliver_answer(&self, t: &mut dyn Transport, index: u16) {
        let cur = self.current.load(Ordering::Relaxed);
        let mut got = false;
        for _ in 0..4 {
            let mut buf = [0u8; 64];
            match t.read_input(index, &mut buf, std::time::Duration::from_millis(250)) {
                Ok(n) if n > 0 => {
                    // the driver takes only a 33-byte report that starts with 5 as the answer
                    got |= n == 33 && buf[0] == 5;
                    if !cur.is_null() {
                        // SAFETY: cur is the live binding the current read or write runs on
                        unsafe { ffi::neorgb_razer_raw_event(cur, buf.as_ptr(), n) };
                    }
                    if n == 33 {
                        break; // the size the driver takes as the answer
                    }
                }
                _ => break,
            }
        }
        if !got {
            self.unanswered.store(true, Ordering::Relaxed);
        }
    }

    /// One control transfer of a driver.  Returns bytes or a negative errno, like usb_control_msg.
    /// `OUTPUT` and `INPUT` are the interrupt endpoints instead (see neorgb_razer.h).
    fn transfer(
        &self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        data: &mut [u8],
    ) -> c_int {
        const ENODEV: c_int = 19;
        const EIO: c_int = 5;
        const EINVAL: c_int = 22;
        const EOPNOTSUPP: c_int = 95;
        let mut g = self.door.lock().unwrap_or_else(PoisonError::into_inner);
        let (door, last) = &mut *g;
        let Door::Open(t) = door else {
            // Newer drivers fail their probe if the device mode cannot be set, so while the door
            // is shut a command is "sent" and an answer echoes it with status 2; nothing leaves.
            self.blocked.fetch_add(1, Ordering::Relaxed);
            return match (request_type, request, (value >> 8) as u8) {
                (OUTPUT, ..) => data.len() as c_int,
                (INPUT, ..) => 0,
                (0x21, 0x09, kind @ (2 | 3)) => {
                    *last = (kind == 3).then(|| data.to_vec());
                    data.len() as c_int
                }
                (0xA1, 0x01, 3) => {
                    data.fill(0);
                    if let Some(l) = last
                        .as_deref()
                        .filter(|l| l.len() == 90 && data.len() == 90)
                    {
                        data.copy_from_slice(l);
                        data[0] = 2;
                        data[88] = data[2..88].iter().fold(0, |a, b| a ^ b);
                    }
                    data.len() as c_int
                }
                _ => -ENODEV,
            };
        };
        let (kind, id) = ((value >> 8) as u8, value as u8);
        let errno = |e: &io::Error| e.raw_os_error().unwrap_or(EIO);
        match (request_type, request, kind) {
            // hid_hw_output_report(): the report number is the first byte; `index` holds the
            // protocol and subclass of the bound interface
            (OUTPUT, ..) => {
                self.trying(data);
                let r = t
                    .interface_of(index as u8, (index >> 8) as u8)
                    .and_then(|i| t.write_interrupt(i, data));
                match r {
                    Ok(()) => data.len() as c_int,
                    Err(e) => {
                        self.note(data, Fault::Transport(errno(&e)));
                        -errno(&e)
                    }
                }
            }
            // the waiting for an answer: one input report, `value` ms at most
            (INPUT, ..) => match t
                .interface_of(index as u8, (index >> 8) as u8)
                .and_then(|i| {
                    t.read_input(i, data, std::time::Duration::from_millis(u64::from(value)))
                }) {
                Ok(n) => {
                    let n = n.min(data.len());
                    if is_news(&data[..n]) {
                        self.told.store(true, Ordering::Relaxed);
                    }
                    n as c_int
                }
                Err(e) => -errno(&e),
            },
            // SET_REPORT, class request to the interface: feature (3) or output (2)
            (0x21, 0x09, 2 | 3) => {
                self.trying(data);
                // hidraw wants the number first; with number 0 it is not part of the data, with
                // any other it is the first data byte (the driver must have put it there)
                let report = if id == 0 {
                    [&[0u8][..], data].concat()
                } else if data.first() == Some(&id) {
                    data.to_vec()
                } else {
                    self.note(
                        data,
                        Fault::Unsupported("report number differs from the first byte"),
                    );
                    return -EINVAL;
                };
                let r = if kind == 3 {
                    t.send_feature(index, &report)
                } else {
                    t.send_output(index, &report)
                };
                match r {
                    Ok(()) => {
                        *last = (kind == 3).then(|| data.to_vec());
                        if kind == 2 {
                            self.deliver_answer(t.as_mut(), index);
                        }
                        data.len() as c_int
                    }
                    Err(e) => {
                        self.note(data, Fault::Transport(errno(&e)));
                        -errno(&e)
                    }
                }
            }
            // GET_REPORT: feature
            (0xA1, 0x01, 3) => {
                let lead = usize::from(id == 0);
                let req = last.as_deref().unwrap_or_default();
                let mut buf = vec![0u8; data.len() + lead];
                buf[0] = id;
                let n = match t.get_feature(index, &mut buf) {
                    Ok(n) => n.min(buf.len()),
                    Err(e) => {
                        self.note(req, Fault::Transport(errno(&e)));
                        return -errno(&e);
                    }
                };
                let got = n.saturating_sub(lead);
                data[..got].copy_from_slice(&buf[lead..lead + got]);
                if data.len() == 90 {
                    if got != 90 {
                        self.note(req, Fault::ShortReply(got));
                    } else {
                        // like the driver, take "busy" (1) for a success: many devices say so
                        // while they carry the command out.  But it holds no answer to a question
                        // (command ids from 0x80).
                        let busy = data[0] == 1 && data[7] & 0x80 != 0;
                        if busy || matches!(data[0], 3..=5) {
                            self.note(req, Fault::Status(data[0]));
                        }
                        if req.len() == 90
                            && (data[2..4] != req[2..4] || data[6] != req[6] || data[7] != req[7])
                        {
                            self.note(req, Fault::WrongReply);
                        }
                    }
                }
                got as c_int
            }
            _ => {
                // e.g. the 3.5G era mice, which send "report type 0": no hidraw call can do that
                self.note(&[], Fault::Unsupported("control transfer of this kind"));
                -EOPNOTSUPP
            }
        }
    }
}

unsafe extern "C" fn xfer(
    ctx: *mut c_void,
    rt: u8,
    req: u8,
    value: u16,
    index: u16,
    data: *mut u8,
    size: u16,
) -> c_int {
    // SAFETY: ctx is the Box<Ctx> of the Device that bound this driver, alive until after unbind
    let ctx = unsafe { &*(ctx as *const Ctx) };
    let data: &mut [u8] = if data.is_null() || size == 0 {
        &mut []
    } else {
        // SAFETY: the driver passes a buffer of `size` bytes
        unsafe { std::slice::from_raw_parts_mut(data, size as usize) }
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ctx.transfer(rt, req, value, index, data)
    }))
    .unwrap_or(-5)
}

fn init() {
    static ONCE: Once = Once::new();
    // SAFETY: a function pointer with the type kernel.c expects
    ONCE.call_once(|| unsafe { ffi::neorgb_razer_set_xfer(xfer) });
}

/// Makes the drivers' waits shorter (100 = as the drivers ask).  For tests with a fake only:
/// a real device needs the time.
pub fn set_delay_percent(percent: u32) {
    // SAFETY: stores a number
    unsafe { ffi::neorgb_razer_set_delay_percent(percent) };
}

// ---- binding a driver ---------------------------------------------------------------------

struct Binding {
    b: *mut ffi::Bound,
    interface: Interface,
}

fn unit_name(unit: usize) -> &'static str {
    // SAFETY: a static string of kernel.c
    unsafe { CStr::from_ptr(ffi::neorgb_razer_unit_name(unit as c_int)) }
        .to_str()
        .unwrap_or("?")
}

/// The kinds of interface a driver may bind to: what it checks is protocol and subclass.
fn interface_kinds() -> impl Iterator<Item = Interface> {
    (0..3u8).flat_map(|protocol| (0..2u8).map(move |subclass| Interface { protocol, subclass }))
}

fn bind(unit: usize, vid: u16, pid: u16, i: Interface, ctx: &Ctx) -> Result<Binding, i32> {
    init();
    let mut err = 0;
    // SAFETY: ctx outlives the binding (Device unbinds before it frees it)
    let b = unsafe {
        ffi::neorgb_razer_bind(
            unit as c_int,
            vid,
            pid,
            0,
            i.protocol as c_int,
            i.subclass as c_int,
            ctx as *const Ctx as *mut c_void,
            &mut err,
        )
    };
    if b.is_null() {
        Err(err)
    } else {
        Ok(Binding { b, interface: i })
    }
}

fn attributes_of(b: &Binding) -> Vec<Attribute> {
    // SAFETY: b.b is a live binding
    let n = unsafe { ffi::neorgb_razer_attr_count(b.b) };
    (0..n)
        .map(|i| unsafe {
            Attribute {
                name: CStr::from_ptr(ffi::neorgb_razer_attr_name(b.b, i))
                    .to_string_lossy()
                    .into_owned(),
                readable: ffi::neorgb_razer_attr_readable(b.b, i) != 0,
                writable: ffi::neorgb_razer_attr_writable(b.b, i) != 0,
                mode: ffi::neorgb_razer_attr_mode(b.b, i) as u16,
                interface: b.interface,
            }
        })
        .collect()
}

fn unbind(b: Binding) {
    // SAFETY: a live binding, released once
    unsafe { ffi::neorgb_razer_unbind(b.b) };
}

/// The driver's `device_type` file is a plain table of names; reading it sends nothing.
fn device_type(unit: usize, vid: u16, pid: u16, interfaces: &[Interface]) -> Option<String> {
    let ctx = Ctx::new();
    for &kind in interfaces {
        let Ok(b) = bind(unit, vid, pid, kind, &ctx) else {
            continue;
        };
        let attrs = attributes_of(&b);
        let text = attrs
            .iter()
            .position(|a| a.name == "device_type" && a.readable)
            .and_then(|i| {
                let mut out = vec![0u8; 4096];
                // SAFETY: a live binding; out holds 4096 bytes
                let n =
                    unsafe { ffi::neorgb_razer_show(b.b, i as c_int, out.as_mut_ptr(), out.len()) };
                (n > 0).then(|| {
                    String::from_utf8_lossy(&out[..(n as usize).min(4096)])
                        .trim()
                        .to_string()
                })
            });
        unbind(b);
        if text.is_some() {
            return text.filter(|t| !t.is_empty());
        }
    }
    None
}

fn build_models() -> Vec<Model> {
    init();
    // (vid, pid) -> units that list it
    let mut ids: Vec<(u16, u16, usize)> = vec![];
    // SAFETY: plain queries
    let units = unsafe { ffi::neorgb_razer_unit_count() } as usize;
    for unit in 0..units {
        let (mut vid, mut pid) = (0u16, 0u16);
        let mut i = 0;
        while unsafe { ffi::neorgb_razer_unit_id(unit as c_int, i, &mut vid, &mut pid) } != 0 {
            ids.push((vid, pid, unit));
            i += 1;
        }
    }
    ids.sort();
    ids.dedup();
    let py: HashMap<(u16, u16), &PyDevice> =
        PY_DEVICES.iter().map(|d| ((d.vid, d.pid), d)).collect();

    let mut models = vec![];
    for (vid, pid, unit) in ids {
        // the drivers are probed against a shut door: whatever probe sends goes nowhere
        let ctx = Ctx::new();
        let (mut attributes, mut interfaces) = (Vec::<Attribute>::new(), vec![]);
        for kind in interface_kinds() {
            let Ok(b) = bind(unit, vid, pid, kind, &ctx) else {
                continue;
            };
            let found = attributes_of(&b);
            if !found.is_empty() {
                interfaces.push(kind);
            }
            for a in found {
                if !attributes.iter().any(|x| x.name == a.name) {
                    attributes.push(a);
                }
            }
            unbind(b);
        }
        let p = py.get(&(vid, pid));
        let name = p
            .and_then(|p| p.name)
            .map(str::to_string)
            .or_else(|| device_type(unit, vid, pid, &interfaces));
        models.push(Model {
            name: name.unwrap_or_else(|| format!("Razer {vid:04x}:{pid:04x}")),
            class: p.map(|p| p.class),
            vid,
            pid,
            // a device the daemon does not know: the driver file says what it is
            kind: p.map_or_else(
                || match unit_name(unit) {
                    "razerkbd" => Kind::Keyboard,
                    "razermouse" => Kind::Mouse,
                    "razerkraken" | "razerblackshark" => Kind::Headset,
                    _ => Kind::Accessory,
                },
                |p| p.kind,
            ),
            attributes,
            dpi_max: p.and_then(|p| p.dpi_max),
            poll_rates: p.map_or(&[][..], |p| p.poll_rates),
            dims: p.and_then(|p| p.matrix_dims),
            driver_mode: p.is_some_and(|p| p.driver_mode),
            has_matrix: p.is_some_and(|p| p.has_matrix),
            methods: p.map_or(&[][..], |p| p.methods),
            dedicated_macro_keys: p.is_some_and(|p| p.dedicated_macro_keys),
            wave_dirs: p.map_or(&[][..], |p| p.wave_dirs),
            available_dpi: p.map_or(&[][..], |p| p.available_dpi),
            num_channels: p.and_then(|p| p.num_channels),
            sidetone_max: p.and_then(|p| p.sidetone_max),
            driver: unit_name(unit),
            unit,
            interfaces,
        });
    }
    models
}

/// Every device the drivers support, sorted by id.  The first call probes all drivers (a few
/// milliseconds); nothing is sent to any device.
pub fn models() -> &'static [Model] {
    static MODELS: OnceLock<Vec<Model>> = OnceLock::new();
    MODELS.get_or_init(build_models)
}

pub fn model(vid: u16, pid: u16) -> Option<&'static Model> {
    models().iter().find(|m| m.vid == vid && m.pid == pid)
}

/// udev rules that give the logged-in user the hidraw nodes of every supported device, in the
/// form `ratbag_sys::udev_rules` uses.
pub fn udev_rules() -> Vec<String> {
    let mut rules: Vec<String> = models()
        .iter()
        .map(|m| {
            format!(
                "KERNEL==\"hidraw*\", KERNELS==\"0003:{:04X}:{:04X}.*\", TAG+=\"uaccess\"",
                m.vid, m.pid
            )
        })
        .collect();
    rules.sort();
    rules.dedup();
    rules
}

/// Where hidraw nodes are listed; pass to [`transport::find_usb_devices`].
pub const HIDRAW_CLASS_DIR: &str = "/sys/class/hidraw";

/// The USB devices of this model that are plugged in.
pub fn find(model: &Model) -> io::Result<Vec<UsbDevice>> {
    transport::find_usb_devices(Path::new(HIDRAW_CLASS_DIR), model.vid, model.pid)
}

// ---- a device ------------------------------------------------------------------------------

/// A device with its drivers bound.  Opening sends nothing: the drivers bind while the door to
/// the device is shut, and only then does the real transport take its place.  Dropping shuts
/// it again first, because a driver's `remove` may talk to the device.
pub struct Device {
    model: &'static Model,
    ctx: Box<Ctx>,
    bindings: Vec<Binding>,
    /// attribute name -> (binding, index in it)
    index: HashMap<String, (usize, c_int)>,
}

// SAFETY: the raw pointers belong to this Device alone, and the C side keeps no thread state.
unsafe impl Send for Device {}

impl Device {
    /// Binds the drivers of `model` and then connects `transport`.
    pub fn open(model: &'static Model, transport: Box<dyn Transport>) -> Result<Device, Error> {
        let ctx = Ctx::new();
        let mut d = Device {
            model,
            ctx,
            bindings: vec![],
            index: HashMap::new(),
        };
        let mut last_err = 0;
        for &kind in &model.interfaces {
            match bind(model.unit, model.vid, model.pid, kind, &d.ctx) {
                Ok(b) => d.bindings.push(b),
                Err(e) => last_err = e,
            }
        }
        if d.bindings.is_empty() {
            return Err(Error::Bind(last_err));
        }
        for (bi, b) in d.bindings.iter().enumerate() {
            for (ai, a) in attributes_of(b).into_iter().enumerate() {
                d.index.entry(a.name).or_insert((bi, ai as c_int));
            }
        }
        d.ctx.set_door(Door::Open(transport));
        Ok(d)
    }

    pub fn model(&self) -> &'static Model {
        self.model
    }

    /// Transfers refused so far because the door was shut (a driver talking in `probe` or
    /// `remove`): zero when a driver binds without sending.
    pub fn blocked_transfers(&self) -> usize {
        self.ctx.blocked.load(Ordering::Relaxed)
    }

    fn lookup(&self, name: &str) -> Result<(*mut ffi::Bound, c_int), Error> {
        let &(bi, ai) = self
            .index
            .get(name)
            .ok_or_else(|| Error::UnknownAttribute(name.into()))?;
        Ok((self.bindings[bi].b, ai))
    }

    /// Returns the length the driver returned, or the error.
    fn finish(&self, name: &str, n: isize) -> Result<usize, Error> {
        // a transport or device problem wins over what the driver made of it: most drivers
        // format whatever the (empty) answer held and return success
        if let Some(fault) = self.ctx.take_fault() {
            return Err(Error::Device {
                attribute: name.into(),
                fault,
            });
        }
        if n < 0 {
            return Err(Error::Driver {
                attribute: name.into(),
                errno: (-n) as i32,
            });
        }
        Ok(n as usize)
    }

    /// Whether the device told of a change by itself since the last call, a button pressed on it
    /// say.  Sends nothing and does not wait.  Always false for devices that do not do that.
    pub fn told(&mut self) -> bool {
        if self.model.driver == "razerblackshark" {
            for b in &self.bindings {
                let kind = u16::from(b.interface.protocol) | u16::from(b.interface.subclass) << 8;
                let mut report = [0u8; 64];
                // what waits is at most what hidraw keeps, 64 reports
                for _ in 0..64 {
                    if self.ctx.transfer(INPUT, 0, 0, kind, &mut report) <= 0 {
                        break;
                    }
                }
            }
        }
        self.ctx.told.swap(false, Ordering::Relaxed)
    }

    /// Reads a file of the device: the driver's text, e.g. `1800:1800\n`.
    pub fn read(&mut self, attribute: &str) -> Result<Vec<u8>, Error> {
        let (b, ai) = self.lookup(attribute)?;
        if !self.model.attribute(attribute).is_some_and(|a| a.readable) {
            return Err(Error::NotReadable(attribute.into()));
        }
        self.ctx.take_fault();
        self.ctx.unanswered.store(false, Ordering::Relaxed);
        self.ctx.current.store(b, Ordering::Relaxed);
        let mut out = vec![0u8; 4096];
        // SAFETY: b is a live binding; out holds 4096 bytes
        let n = unsafe { ffi::neorgb_razer_show(b, ai, out.as_mut_ptr(), out.len()) };
        self.ctx
            .current
            .store(std::ptr::null_mut(), Ordering::Relaxed);
        if self.ctx.unanswered.swap(false, Ordering::Relaxed) {
            self.ctx.note(&[], Fault::NoReply);
        }
        let n = self.finish(attribute, n)?;
        out.truncate(n.min(4096));
        Ok(out)
    }

    /// Writes a file of the device.  Text for most (`"800\n"`), raw bytes for the ones that
    /// take colours or frames.  At most one page, as in sysfs.
    pub fn write(&mut self, attribute: &str, data: &[u8]) -> Result<(), Error> {
        let (b, ai) = self.lookup(attribute)?;
        if !self.model.attribute(attribute).is_some_and(|a| a.writable) {
            return Err(Error::NotWritable(attribute.into()));
        }
        if data.len() > 4096 {
            return Err(Error::TooLong(data.len()));
        }
        self.ctx.take_fault();
        self.ctx.current.store(b, Ordering::Relaxed);
        // SAFETY: b is a live binding; data is valid for its length
        let n = unsafe { ffi::neorgb_razer_store(b, ai, data.as_ptr(), data.len()) };
        self.ctx
            .current
            .store(std::ptr::null_mut(), Ordering::Relaxed);
        // a write needs no answer: the driver may ask for one to read back and does without
        self.ctx.unanswered.store(false, Ordering::Relaxed);
        self.finish(attribute, n).map(|_| ())
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.ctx.set_door(Door::Shut);
        for b in self.bindings.drain(..) {
            unbind(b);
        }
    }
}

/// How many transfers a driver tries while it binds to this model (for tests: must be 0).
#[doc(hidden)]
pub fn probe_blocked(model: &Model) -> usize {
    let ctx = Ctx::new();
    for &kind in &model.interfaces {
        if let Ok(b) = bind(model.unit, model.vid, model.pid, kind, &ctx) {
            unbind(b);
        }
    }
    ctx.blocked.load(Ordering::Relaxed)
}

/// The ids in the drivers' tables, straight from C: (vid, pid, driver file).
#[doc(hidden)]
pub fn driver_ids() -> Vec<(u16, u16, &'static str)> {
    init();
    let mut out = vec![];
    // SAFETY: plain queries, as in build_models
    let units = unsafe { ffi::neorgb_razer_unit_count() } as usize;
    for unit in 0..units {
        let (mut vid, mut pid) = (0u16, 0u16);
        let mut i = 0;
        while unsafe { ffi::neorgb_razer_unit_id(unit as c_int, i, &mut vid, &mut pid) } != 0 {
            out.push((vid, pid, unit_name(unit)));
            i += 1;
        }
    }
    out
}

/// The daemon's device classes, as the build read them: (vid, pid, class).
#[doc(hidden)]
pub fn py_classes() -> Vec<(u16, u16, &'static str)> {
    PY_DEVICES.iter().map(|d| (d.vid, d.pid, d.class)).collect()
}

#[cfg(test)]
mod pyclasses_tests;

#[cfg(test)]
mod news_tests {
    use super::*;

    #[test]
    fn a_change_on_the_headset_is_told_apart_from_an_answer() {
        // recorded from a BlackShark V2 Pro 2.4: preset button, answer to a question, its echo
        let hex = |t: &str| -> Vec<u8> {
            (0..t.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&t[i..i + 2], 16).unwrap())
                .chain([0; 40])
                .collect()
        };
        assert!(is_news(&hex("020e504908c066c51a00040013020109")));
        assert!(!is_news(&hex("020e504908f9de6d1a00040013010107")));
        assert!(!is_news(&hex("020d504901c0f2a68f0003000e800007")));
        // switched on: the third message in the report; then a report with an old end; switched off
        assert!(is_news(&hex(
            "022850490ec5000000000200e301504911c681aa1e03040004010032504908c781aa1e0304002002010132"
        )));
        assert!(!is_news(&hex(
            "021b504901c0afd61e03030011e51c504911c8b0d61e030400040102324908c781aa1e030400200201"
        )));
        assert!(is_news(&hex("021c504908c35e8f1e030400200201005049")));

        let fake = FakeTransport::new();
        fake.respond(move |_| vec![hex("020e504908c066c51a00040013020109")]);
        let mut d = Device::open(model(0x1532, 0x0555).unwrap(), Box::new(fake.clone())).unwrap();
        assert!(!d.told(), "nothing came yet");
        fake.clone().write_interrupt(0, &[2]).unwrap();
        let sent = fake.calls().len();
        assert!(d.told());
        assert!(!d.told(), "told once");
        assert_eq!(fake.calls().len(), sent, "listening sends nothing");
    }

    /// The driver has a default for what the headset did not say; it must not pass for its value.
    #[test]
    fn a_default_of_the_driver_is_no_answer() {
        let fake = FakeTransport::new();
        fake.respond(|_| vec![]);
        let mut d = Device::open(model(0x1532, 0x0555).unwrap(), Box::new(fake.clone())).unwrap();
        for a in [
            "firmware_version",
            "sidetone",
            "equalizer_preset",
            "charge_level",
        ] {
            let r = d.read(a);
            assert!(
                matches!(r, Err(Error::Driver { errno: 110, .. })),
                "{a}: {r:?}"
            );
        }
        fake.respond(|f| {
            let mut r = vec![0; 64];
            r[..4].copy_from_slice(&[2, 0x0e, b'P', b'I']);
            r[12..17].copy_from_slice(&[f[10], 1, 2, 2, 6]);
            vec![r]
        });
        assert_eq!(d.read("firmware_version").unwrap(), b"v2.6\n");
    }
}
