//! How the drivers' control transfers reach a device: through hidraw, or a recording fake.
//!
//! The kernel drivers send "HID SET_REPORT / GET_REPORT" on a USB interface.  hidraw does the
//! same for the interface whose node it is, so one transport call is one control transfer.

use std::collections::HashMap;
use std::ffi::c_ulong;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// One door to a device.  Reports follow hidraw's rule: the first byte is the report number,
/// 0 for a device without numbered reports (the Razer control reports), and the number is
/// not part of what goes on the wire then.  `interface` is the USB interface number
/// (`wIndex` of the control transfer) whose hidraw node is meant.
pub trait Transport: Send {
    /// SET_REPORT, type feature (`HIDIOCSFEATURE`)
    fn send_feature(&mut self, interface: u16, report: &[u8]) -> io::Result<()>;
    /// GET_REPORT, type feature (`HIDIOCGFEATURE`): `report[0]` holds the number to ask for;
    /// returns how many bytes were filled in, the number byte included
    fn get_feature(&mut self, interface: u16, report: &mut [u8]) -> io::Result<usize>;
    /// SET_REPORT, type output (some headsets take their commands this way)
    fn send_output(&mut self, interface: u16, report: &[u8]) -> io::Result<()>;
    /// The number of the interface of this protocol and subclass that has a hidraw node: the
    /// drivers are bound as interface 0, so the interrupt endpoints are found this way.  The
    /// first one if there are several.
    fn interface_of(&mut self, _protocol: u8, _subclass: u8) -> io::Result<u16> {
        Ok(0)
    }
    /// A report written to the interrupt OUT endpoint of `interface` (`write()` on hidraw), as
    /// hid_hw_output_report() sends it: the BlackShark takes its commands this way.
    fn write_interrupt(&mut self, _interface: u16, _report: &[u8]) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
    /// GET_REPORT, type input (`HIDIOCGINPUT`): `report[0]` holds the number to ask for;
    /// returns how many bytes were filled in, the number byte included.  The BlackShark's USB
    /// bridge answers its own commands (firmware versions) this way.
    fn get_input(&mut self, _interface: u16, _report: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
    /// An input report of `interface`, waiting at most `timeout`: the headsets that take output
    /// reports answer with one.  Returns how many bytes arrived (the report number first),
    /// 0 if nothing did.
    fn read_input(
        &mut self,
        _interface: u16,
        _report: &mut [u8],
        _timeout: Duration,
    ) -> io::Result<usize> {
        Ok(0)
    }
}

// ---- hidraw ----------------------------------------------------------------------------------

const IOC_READ_WRITE: c_ulong = 3 << 30;

const fn hidioc(nr: c_ulong, len: usize) -> c_ulong {
    IOC_READ_WRITE | ((len as c_ulong) << 16) | ((b'H' as c_ulong) << 8) | nr
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn ioctl(fd: i32, request: c_ulong, ...) -> i32;
    fn poll(fds: *mut PollFd, n: u64, timeout_ms: i32) -> i32;
}

/// A USB device found through sysfs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsbDevice {
    /// e.g. `/sys/devices/pci0000:00/0000:00:14.0/usb1/1-2`
    pub sysfs: PathBuf,
    pub vid: u16,
    pub pid: u16,
}

/// A hidraw node and where it sits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HidrawNode {
    /// `hidraw3`
    pub name: String,
    pub usb: UsbDevice,
    pub interface: u16,
    /// `bInterfaceProtocol` and `bInterfaceSubClass` of the interface
    pub protocol: u8,
    pub subclass: u8,
}

fn read_trim(p: &Path) -> Option<String> {
    Some(std::fs::read_to_string(p).ok()?.trim().to_string())
}

fn hex(p: &Path) -> Option<u16> {
    u16::from_str_radix(&read_trim(p)?, 16).ok()
}

/// Every hidraw node below `class_dir` (`/sys/class/hidraw`) that belongs to a USB interface.
pub fn hidraw_nodes(class_dir: &Path) -> io::Result<Vec<HidrawNode>> {
    let mut out = vec![];
    for e in std::fs::read_dir(class_dir)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        // hidrawN -> device (the HID device) -> its parent: the USB interface -> its parent
        let Ok(hid) = std::fs::canonicalize(e.path().join("device")) else {
            continue;
        };
        let Some(intf) = hid.parent() else { continue };
        let Some(usb) = intf.parent() else { continue };
        let (Some(ifnum), Some(vid), Some(pid)) = (
            hex(&intf.join("bInterfaceNumber")),
            hex(&usb.join("idVendor")),
            hex(&usb.join("idProduct")),
        ) else {
            continue; // not USB (Bluetooth, uhid ...)
        };
        out.push(HidrawNode {
            name,
            usb: UsbDevice {
                sysfs: usb.to_path_buf(),
                vid,
                pid,
            },
            interface: ifnum,
            protocol: hex(&intf.join("bInterfaceProtocol")).unwrap_or(0) as u8,
            subclass: hex(&intf.join("bInterfaceSubClass")).unwrap_or(0) as u8,
        });
    }
    out.sort_by(|a, b| {
        (&a.usb.sysfs, a.interface, &a.name).cmp(&(&b.usb.sysfs, b.interface, &b.name))
    });
    Ok(out)
}

/// Hidraw nodes of the USB devices with this id, one entry per device.
pub fn find_usb_devices(class_dir: &Path, vid: u16, pid: u16) -> io::Result<Vec<UsbDevice>> {
    let mut out: Vec<UsbDevice> = vec![];
    for n in hidraw_nodes(class_dir)? {
        if n.usb.vid == vid && n.usb.pid == pid && !out.contains(&n.usb) {
            out.push(n.usb);
        }
    }
    Ok(out)
}

/// Talks to one USB device through the hidraw node of whichever interface a transfer names.
/// Nodes are looked up and opened on the first transfer to their interface, so creating one
/// sends nothing and touches no node.
pub struct HidrawTransport {
    usb: UsbDevice,
    class_dir: PathBuf,
    dev_dir: PathBuf,
    open: HashMap<u16, File>,
    /// what `interface_of` found: it is asked many times a second
    numbers: HashMap<(u8, u8), u16>,
}

impl HidrawTransport {
    /// For a device from [`find_usb_devices`]`(Path::new("/sys/class/hidraw"), ...)`.
    pub fn new(usb: UsbDevice) -> Self {
        Self::with_roots(usb, "/sys/class/hidraw".into(), "/dev".into())
    }

    /// Other places for sysfs and /dev (tests build both by hand).
    pub fn with_roots(usb: UsbDevice, class_dir: PathBuf, dev_dir: PathBuf) -> Self {
        Self {
            usb,
            class_dir,
            dev_dir,
            open: HashMap::new(),
            numbers: HashMap::new(),
        }
    }

    pub fn usb(&self) -> &UsbDevice {
        &self.usb
    }

    fn node(&mut self, interface: u16) -> io::Result<&File> {
        if !self.open.contains_key(&interface) {
            let node = hidraw_nodes(&self.class_dir)?
                .into_iter()
                .find(|n| n.usb == self.usb && n.interface == interface)
                .ok_or_else(|| io::Error::from_raw_os_error(19))?; // ENODEV: the interface has no hidraw
            let f = OpenOptions::new()
                .read(true)
                .write(true)
                .open(self.dev_dir.join(&node.name))?;
            self.open.insert(interface, f);
        }
        Ok(&self.open[&interface])
    }

    /// The last error.  ENODEV: another driver took the device over and the node was made anew,
    /// so the next call opens it again.
    fn failed(&mut self, interface: u16) -> io::Error {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(19) {
            self.open.remove(&interface);
        }
        e
    }
}

impl Transport for HidrawTransport {
    fn send_feature(&mut self, interface: u16, report: &[u8]) -> io::Result<()> {
        let fd = self.node(interface)?.as_raw_fd();
        // SAFETY: HIDIOCSFEATURE reads `report.len()` bytes from the pointer
        let n = unsafe { ioctl(fd, hidioc(0x06, report.len()), report.as_ptr()) };
        if n < 0 {
            Err(self.failed(interface))
        } else {
            Ok(())
        }
    }

    fn get_feature(&mut self, interface: u16, report: &mut [u8]) -> io::Result<usize> {
        let fd = self.node(interface)?.as_raw_fd();
        // SAFETY: HIDIOCGFEATURE writes at most `report.len()` bytes to the pointer
        let n = unsafe { ioctl(fd, hidioc(0x07, report.len()), report.as_mut_ptr()) };
        if n < 0 {
            Err(self.failed(interface))
        } else {
            Ok(n as usize)
        }
    }

    fn get_input(&mut self, interface: u16, report: &mut [u8]) -> io::Result<usize> {
        let fd = self.node(interface)?.as_raw_fd();
        // SAFETY: HIDIOCGINPUT writes at most `report.len()` bytes to the pointer
        let n = unsafe { ioctl(fd, hidioc(0x0a, report.len()), report.as_mut_ptr()) };
        if n < 0 {
            Err(self.failed(interface))
        } else {
            Ok(n as usize)
        }
    }

    fn send_output(&mut self, interface: u16, report: &[u8]) -> io::Result<()> {
        let fd = self.node(interface)?.as_raw_fd();
        // HIDIOCSOUTPUT (Linux 5.11 and later) sends a control transfer, which is what the driver
        // does; older kernels only have write(), which uses the interrupt endpoint if there is one
        // SAFETY: the ioctl reads `report.len()` bytes from the pointer
        let n = unsafe { ioctl(fd, hidioc(0x0b, report.len()), report.as_ptr()) };
        if n >= 0 {
            return Ok(());
        }
        let e = self.failed(interface);
        if !matches!(e.raw_os_error(), Some(25 | 22)) {
            return Err(e); // not ENOTTY / EINVAL: a real failure
        }
        let mut f = self.node(interface)?;
        f.write_all(report)
    }

    fn interface_of(&mut self, protocol: u8, subclass: u8) -> io::Result<u16> {
        if let Some(n) = self.numbers.get(&(protocol, subclass)) {
            return Ok(*n);
        }
        let n = hidraw_nodes(&self.class_dir)?
            .into_iter()
            .find(|n| n.usb == self.usb && n.protocol == protocol && n.subclass == subclass)
            .map(|n| n.interface)
            .ok_or_else(|| io::Error::from_raw_os_error(19))?;
        self.numbers.insert((protocol, subclass), n);
        Ok(n)
    }

    fn write_interrupt(&mut self, interface: u16, report: &[u8]) -> io::Result<()> {
        let mut f = self.node(interface)?;
        f.write_all(report)
    }

    fn read_input(
        &mut self,
        interface: u16,
        report: &mut [u8],
        timeout: Duration,
    ) -> io::Result<usize> {
        let mut f = self.node(interface)?;
        let mut p = PollFd {
            fd: f.as_raw_fd(),
            events: 1,
            revents: 0,
        }; // POLLIN
        // SAFETY: one valid pollfd
        let n = unsafe { poll(&mut p, 1, timeout.as_millis().min(i32::MAX as u128) as i32) };
        match n {
            0 => Ok(0),
            n if n < 0 => Err(io::Error::last_os_error()),
            _ => f.read(report),
        }
    }
}

// ---- a fake for tests --------------------------------------------------------------------------

/// One call a driver made to a [`FakeTransport`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    SetFeature { interface: u16, data: Vec<u8> },
    GetFeature { interface: u16, len: usize },
    SetOutput { interface: u16, data: Vec<u8> },
    WriteInterrupt { interface: u16, data: Vec<u8> },
    GetInput { interface: u16, len: usize },
}

/// How a [`FakeTransport`] answers a GET_REPORT.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Behavior {
    /// the request echoed with status "successful" (and the canned answer for reads)
    Sensible,
    /// status 1
    Busy,
    /// status 5
    NotSupported,
    /// status 3
    Failure,
    /// status 4
    Timeout,
    /// 90 bytes that answer nothing
    Garbage,
    /// only this many bytes
    Short(usize),
    /// the operating system refuses (an errno, as for an unplugged device)
    Error(i32),
}

/// What a fake device answers a report on its interrupt endpoint with.
type Responder = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;
type InputReport = Box<dyn FnMut(&[u8]) -> Vec<u8> + Send>;

#[derive(Default)]
struct FakeState {
    behavior: Option<Behavior>,
    /// after this many answers it is sensible again
    for_the_next: Option<usize>,
    calls: Vec<Call>,
    last: HashMap<u16, Vec<u8>>,
    /// the last report written to the interrupt endpoint, per interface
    last_interrupt: HashMap<u16, Vec<u8>>,
    answers: HashMap<(u8, u8), Vec<u8>>,
    /// bytes after the leading 5 of the input report a Kraken answers an output report with
    input_answer: Vec<u8>,
    /// input reports waiting per interface
    input: HashMap<u16, Vec<Vec<u8>>>,
    /// what a device answers a report on the interrupt endpoint with (input reports)
    responder: Option<Responder>,
    /// what GET_REPORT (input) gives, from the last report written to the interrupt endpoint
    input_report: Option<InputReport>,
    seed: u64,
}

/// Records everything and answers like a Razer device.  Clones share their state, so a test
/// keeps one and hands the other to [`crate::Device::open`].
#[derive(Clone, Default)]
pub struct FakeTransport {
    state: Arc<Mutex<FakeState>>,
}

fn crc(report: &mut [u8]) {
    report[88] = report[2..88].iter().fold(0, |a, b| a ^ b);
}

impl FakeTransport {
    pub fn new() -> Self {
        Self::default()
    }

    fn st(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_behavior(&self, b: Behavior) {
        let mut s = self.st();
        (s.behavior, s.for_the_next) = (Some(b), None);
    }

    /// Like this for the next `n` answers, then sensible.
    pub fn set_behavior_for(&self, b: Behavior, n: usize) {
        let mut s = self.st();
        (s.behavior, s.for_the_next) = (Some(b), Some(n));
    }

    /// What a read of command `class`/`id` (the id byte as the driver sends it, e.g. 0x81 for the
    /// firmware version) returns in its arguments, from the first byte on.
    pub fn answer(&self, class: u8, id: u8, args: &[u8]) {
        self.st().answers.insert((class, id), args.to_vec());
    }

    /// What the Kraken headsets answer an output report with: the bytes after the leading 0x05
    /// of a 33-byte input report.
    pub fn input_answer(&self, bytes: &[u8]) {
        self.st().input_answer = bytes.to_vec();
    }

    /// How the device answers what is written to its interrupt endpoint.
    pub fn respond(&self, f: impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static) {
        self.st().responder = Some(Box::new(f));
    }

    /// Answers GET_REPORT (input) with what `f` makes of the last report on the interrupt endpoint.
    pub fn input_report(&self, f: impl FnMut(&[u8]) -> Vec<u8> + Send + 'static) {
        self.st().input_report = Some(Box::new(f));
    }

    pub fn calls(&self) -> Vec<Call> {
        self.st().calls.clone()
    }

    pub fn clear(&self) {
        self.st().calls.clear();
    }

    /// The 90-byte reports sent as SET_REPORT feature, without the report number.
    pub fn reports(&self) -> Vec<Vec<u8>> {
        self.st()
            .calls
            .iter()
            .filter_map(|c| match c {
                Call::SetFeature { data, .. } if data.len() == 91 && data[0] == 0 => {
                    Some(data[1..].to_vec())
                }
                _ => None,
            })
            .collect()
    }
}

impl Transport for FakeTransport {
    fn send_feature(&mut self, interface: u16, report: &[u8]) -> io::Result<()> {
        let mut s = self.st();
        s.calls.push(Call::SetFeature {
            interface,
            data: report.to_vec(),
        });
        if let Some(Behavior::Error(e)) = s.behavior {
            return Err(io::Error::from_raw_os_error(e));
        }
        s.last.insert(interface, report.to_vec());
        Ok(())
    }

    fn get_feature(&mut self, interface: u16, report: &mut [u8]) -> io::Result<usize> {
        let mut s = self.st();
        s.calls.push(Call::GetFeature {
            interface,
            len: report.len(),
        });
        let b = match s.for_the_next.as_mut() {
            Some(0) => Behavior::Sensible,
            left => {
                if let Some(n) = left {
                    *n -= 1;
                }
                s.behavior.clone().unwrap_or(Behavior::Sensible)
            }
        };
        if let Behavior::Error(e) = b {
            return Err(io::Error::from_raw_os_error(e));
        }
        let Some(req) = s.last.get(&interface).cloned() else {
            return Err(io::Error::from_raw_os_error(32)); // EPIPE: nothing was asked
        };
        // answer from the request: number byte, then the 90 bytes
        let mut r = req;
        r.resize(91, 0);
        match b {
            Behavior::Garbage => {
                for x in r.iter_mut().skip(1) {
                    s.seed = s
                        .seed
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    *x = (s.seed >> 33) as u8;
                }
            }
            Behavior::Sensible
            | Behavior::Busy
            | Behavior::NotSupported
            | Behavior::Failure
            | Behavior::Timeout
            | Behavior::Short(_) => {
                let (class, id) = (r[7], r[8]);
                if id & 0x80 != 0 {
                    // a read: arguments are the canned answer, or zeros
                    r[9..89].fill(0);
                    if let Some(a) = s.answers.get(&(class, id)) {
                        let n = a.len().min(80);
                        r[9..9 + n].copy_from_slice(&a[..n]);
                    }
                }
                r[1] = match b {
                    Behavior::Busy => 1,
                    Behavior::Failure => 3,
                    Behavior::Timeout => 4,
                    Behavior::NotSupported => 5,
                    _ => 2,
                };
                crc(&mut r[1..]);
            }
            Behavior::Error(_) => unreachable!(),
        }
        let n = match b {
            Behavior::Short(n) => n.min(r.len()),
            _ => r.len(),
        }
        .min(report.len());
        report[..n].copy_from_slice(&r[..n]);
        Ok(n)
    }

    fn send_output(&mut self, interface: u16, report: &[u8]) -> io::Result<()> {
        let mut s = self.st();
        s.calls.push(Call::SetOutput {
            interface,
            data: report.to_vec(),
        });
        let b = s.behavior.clone().unwrap_or(Behavior::Sensible);
        if let Behavior::Error(e) = b {
            return Err(io::Error::from_raw_os_error(e));
        }
        // the headset answers with an input report: 5, then what was asked for
        let mut r = vec![0u8; 33];
        match b {
            Behavior::Sensible => {
                r[0] = 5;
                let n = s.input_answer.len().min(32);
                r[1..1 + n].copy_from_slice(&s.input_answer[..n]);
            }
            Behavior::Garbage => {
                for x in r.iter_mut() {
                    s.seed = s
                        .seed
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    *x = (s.seed >> 33) as u8;
                }
            }
            _ => return Ok(()), // busy, timeout ...: it says nothing
        }
        s.input.entry(interface).or_default().push(r);
        Ok(())
    }

    fn write_interrupt(&mut self, interface: u16, report: &[u8]) -> io::Result<()> {
        let mut s = self.st();
        s.calls.push(Call::WriteInterrupt {
            interface,
            data: report.to_vec(),
        });
        s.last_interrupt.insert(interface, report.to_vec());
        if let Some(Behavior::Error(e)) = s.behavior {
            return Err(io::Error::from_raw_os_error(e));
        }
        let answers = s.responder.as_mut().map(|f| f(report)).unwrap_or_default();
        s.input.entry(interface).or_default().extend(answers);
        Ok(())
    }

    fn get_input(&mut self, interface: u16, report: &mut [u8]) -> io::Result<usize> {
        let mut s = self.st();
        s.calls.push(Call::GetInput {
            interface,
            len: report.len(),
        });
        let last = s
            .last_interrupt
            .get(&interface)
            .cloned()
            .unwrap_or_default();
        let Some(f) = s.input_report.as_mut() else {
            return Err(io::Error::from_raw_os_error(32)); // a device without it stalls
        };
        let r = f(&last);
        let n = r.len().min(report.len());
        report[..n].copy_from_slice(&r[..n]);
        Ok(n)
    }

    fn read_input(
        &mut self,
        interface: u16,
        report: &mut [u8],
        _timeout: Duration,
    ) -> io::Result<usize> {
        let mut s = self.st();
        let q = s.input.entry(interface).or_default();
        if q.is_empty() {
            return Ok(0);
        }
        let r = q.remove(0);
        let n = r.len().min(report.len());
        report[..n].copy_from_slice(&r[..n]);
        Ok(n)
    }
}
