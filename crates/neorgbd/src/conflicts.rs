//! Other programs that control the same devices: two of them write over each other, and an
//! answer may reach the wrong one.  NeoRGB ends those of the user and says so; for services of
//! the system it offers a button, which asks for the password.  Switched off, it only warns.
//!
//! Only SIGTERM or `systemctl stop`, nothing is disabled or removed.  A program that keeps
//! coming back is left alone after three restarts.  Other fan services are not here:
//! `Conflicts=` in neorgb-cooling.service keeps them apart, always.

use crate::sources::text;
use crate::{Shared, config};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, Proxy};

const EVERY: Duration = Duration::from_secs(5);
/// How long a program may take to end.
const PATIENCE: Duration = Duration::from_secs(10);
/// How often one is stopped: the first time and after the first two restarts.  The third
/// restart is its will.
const STOPS: u32 = 3;
/// After this long without it, a program starts with a clean record.
const FORGIVE: Duration = Duration::from_secs(10 * 60);

/// The text at a device that is left to another program.
pub const HELD: &str =
    text("Another program controls this device. NeoRGB leaves it alone until that program is closed.");

/// When a program gets in our way.
enum When {
    /// A USB device of this vendor is there.
    Vendor(&'static str),
    /// Always: it controls lights of all kinds.
    Light,
    /// The source with this rank has a device.
    Settings(usize),
}

struct Conflict {
    name: &'static str,
    program: &'static str,
    unit: &'static str,
    when: When,
    /// Leave the devices of this vendor alone as long as it runs.
    holds: Option<&'static str>,
}

const CONFLICTS: &[Conflict] = &[
    Conflict {
        name: "OpenRazer",
        program: "openrazer-daemon",
        unit: "openrazer-daemon.service",
        when: When::Vendor("1532"),
        holds: Some("1532"),
    },
    Conflict { name: "OpenRGB", program: "openrgb", unit: "openrgb.service", when: When::Light, holds: None },
    // the rank of libratbag in `sources::SOURCES`
    Conflict { name: "ratbagd", program: "ratbagd", unit: "ratbagd.service", when: When::Settings(0), holds: None },
    // sets its own values again whenever a device wakes up; the rank of `sources::extras`
    Conflict { name: "Solaar", program: "solaar", unit: "solaar.service", when: When::Settings(3), holds: None },
    Conflict {
        name: "ckb-next",
        program: "ckb-next-daemon",
        unit: "ckb-next-daemon.service",
        when: When::Vendor("1b1c"),
        holds: None,
    },
];

/// What one program runs as.
#[derive(Clone, Debug, PartialEq)]
enum Running {
    /// Processes of this user.
    User(Vec<i32>),
    /// A service of the system; the number is new each time it starts.
    System(u64),
}

impl Running {
    /// Whether this is what was seen before, or what is left of it.
    fn part_of(&self, before: &Running) -> bool {
        match (self, before) {
            (Running::User(now), Running::User(old)) => now.iter().all(|p| old.contains(p)),
            (a, b) => a == b,
        }
    }
}

/// Where to look; the tests have their own.
struct Places {
    proc: PathBuf,
    units: PathBuf,
    usb: PathBuf,
}

impl Default for Places {
    fn default() -> Self {
        Places { proc: "/proc".into(), units: "/sys/fs/cgroup/system.slice".into(), usb: "/sys/bus/usb/devices".into() }
    }
}

fn base(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or("");
    name.strip_suffix(" (deleted)").unwrap_or(name)
}

impl Places {
    /// Whether a process runs exactly this program: by the file it was started from, for a
    /// Python program by the script.  Never by a part of the command line.
    fn runs(&self, pid: i32, program: &str) -> bool {
        let dir = self.proc.join(pid.to_string());
        let Ok(exe) = std::fs::read_link(dir.join("exe")) else { return false };
        let exe = exe.to_string_lossy();
        if !base(&exe).starts_with("python") {
            return base(&exe) == program;
        }
        let line = std::fs::read(dir.join("cmdline")).unwrap_or_default();
        let line = String::from_utf8_lossy(&line);
        let mut args = line.split('\0');
        // a title the program gave itself, or python and its script
        let first = args.next().unwrap_or("");
        base(first) == program || args.find(|a| !a.starts_with('-')).is_some_and(|script| base(script) == program)
    }

    fn find(&self, c: &Conflict) -> Option<Running> {
        // systemd has this directory for as long as the service runs
        if let Ok(m) = std::fs::metadata(self.units.join(c.unit)) {
            return Some(Running::System(m.ino()));
        }
        // SAFETY: cannot fail
        let me = unsafe { libc::geteuid() };
        let all = std::fs::read_dir(&self.proc).into_iter().flatten().flatten();
        let mut pids: Vec<i32> = all
            .filter(|e| e.metadata().is_ok_and(|m| m.uid() == me))
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .filter(|pid| self.runs(*pid, c.program))
            .collect();
        pids.sort();
        (!pids.is_empty()).then_some(Running::User(pids))
    }

    fn vendor(&self, id: &str) -> bool {
        let all = std::fs::read_dir(&self.usb).into_iter().flatten().flatten();
        all.filter_map(|e| std::fs::read_to_string(e.path().join("idVendor")).ok()).any(|v| v.trim() == id)
    }

    /// The user service a process belongs to, if it is `unit`.
    fn in_unit(&self, pid: i32, unit: &str) -> bool {
        let groups = std::fs::read_to_string(self.proc.join(pid.to_string()).join("cgroup")).unwrap_or_default();
        groups.lines().any(|l| l.contains("/user@") && l.ends_with(&format!("/{unit}")))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Stopping(Instant),
    /// It runs and nothing more is done about it.
    Left,
    /// The user was offered to stop it.
    Asked,
}

/// What is done about a program.
#[derive(Debug, PartialEq)]
pub enum Act {
    Nothing,
    Stop,
    Ask,
    Warn,
    /// It came back too often.
    Returns,
    /// It did not end.
    Stays,
}

/// What is known about one program.
#[derive(Default)]
struct Track {
    last: Option<Running>,
    state: Option<State>,
    /// How often it was stopped, or asked or warned about.
    count: u32,
    seen: Option<Instant>,
    on: bool,
}

impl Track {
    fn next(&mut self, now: Option<&Running>, on: bool, t: Instant) -> Act {
        let Some(now) = now else {
            self.last = None;
            self.state = None;
            if self.seen.is_some_and(|s| t.duration_since(s) >= FORGIVE) {
                self.count = 0;
            }
            return Act::Nothing;
        };
        self.seen = Some(t);
        if on != self.on {
            // the switch was turned: what was decided before no longer counts
            (self.on, self.count, self.last) = (on, 0, None);
        }
        if self.last.as_ref().is_some_and(|l| now.part_of(l)) {
            match self.state {
                Some(State::Stopping(since)) if t.duration_since(since) >= PATIENCE => {
                    self.state = Some(State::Left);
                    return Act::Stays;
                }
                _ => return Act::Nothing,
            }
        }
        self.last = Some(now.clone());
        self.count += 1;
        let again = self.count > STOPS;
        let (state, act) = match now {
            _ if !on => (State::Left, if again { Act::Nothing } else { Act::Warn }),
            Running::System(_) => (State::Asked, if again { Act::Nothing } else { Act::Ask }),
            Running::User(_) if self.count == STOPS + 1 => (State::Left, Act::Returns),
            Running::User(_) if again => (State::Left, Act::Nothing),
            Running::User(_) => (State::Stopping(t), Act::Stop),
        };
        self.state = Some(state);
        act
    }
}

#[derive(Default)]
pub struct Conflicts {
    tracks: Mutex<HashMap<&'static str, Track>>,
    /// Notifications with a button: their number and the program.
    asked: Mutex<HashMap<u32, &'static str>>,
    /// The password prompt is open.
    asking: Arc<AtomicBool>,
}

impl Conflicts {
    /// Whether a device (`1532:0226`) is left to another program.
    pub fn holds(&self, ids: &str) -> bool {
        let tracks = self.tracks.lock().unwrap();
        let left = |c: &Conflict| tracks.get(c.name).is_some_and(|t| t.state == Some(State::Left));
        CONFLICTS.iter().any(|c| c.holds.is_some_and(|v| ids.split(':').next() == Some(v)) && left(c))
    }

    /// The programs that run now, for the app.
    pub fn describe(&self) -> Value {
        let tracks = self.tracks.lock().unwrap();
        let one = |c: &Conflict| {
            let t = tracks.get(c.name)?;
            let state = match t.state? {
                State::Stopping(_) => "stopping",
                State::Left => "left",
                State::Asked => "asked",
            };
            Some(json!({"name": c.name, "state": state, "system": matches!(t.last, Some(Running::System(_)))}))
        };
        CONFLICTS.iter().filter_map(one).collect()
    }
}

pub fn enabled(cfg: &config::Config) -> bool {
    cfg.data["conflicts"]["stop"] != json!(false)
}

/// Sends SIGTERM to exactly this process: its number may have gone to another one since it was
/// found, so it is checked again once the handle holds on to it.
fn terminate(pid: i32, still: impl Fn() -> bool) -> std::io::Result<()> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    // SAFETY: plain system calls; the descriptor is ours and closed by OwnedFd
    unsafe {
        let fd = libc::syscall(libc::SYS_pidfd_open, pid, 0);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let fd = OwnedFd::from_raw_fd(fd as i32);
        if !still() {
            return Ok(());
        }
        let none = std::ptr::null::<libc::siginfo_t>();
        if libc::syscall(libc::SYS_pidfd_send_signal, fd.as_raw_fd(), libc::SIGTERM, none, 0) < 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

fn stop(places: &Places, c: &Conflict, pids: &[i32]) {
    for pid in pids {
        // a service would be started again by systemd if only its process ended
        let unit = places.in_unit(*pid, c.unit);
        let done = if unit {
            let done =
                Command::new("systemctl").args(["--user", "--no-block", "stop", c.unit]).stdin(Stdio::null()).status();
            done.map(|_| ())
        } else {
            terminate(*pid, || places.runs(*pid, c.program))
        };
        if let Err(e) = done {
            eprintln!("WARNING {} could not be stopped: {e}", c.name);
        }
    }
}

/// Stop a service of the system, with the password of the administrator.
pub fn stop_system(s: &Shared, name: &str) -> Result<(), String> {
    let running = {
        let tracks = s.conflicts.tracks.lock().unwrap();
        tracks.get(name).is_some_and(|t| matches!(t.last, Some(Running::System(_))))
    };
    let Some(c) = CONFLICTS.iter().find(|c| c.name == name).filter(|_| running) else {
        return Err(text("This program is not running any more").into());
    };
    if s.conflicts.asking.swap(true, Ordering::Relaxed) {
        return Ok(()); // the prompt is already there
    }
    // on its own: the prompt may stay open for long, and the caller has more to do
    let asking = s.conflicts.asking.clone();
    std::thread::spawn(move || {
        let done = Command::new("pkexec").args(["systemctl", "stop", c.unit]).stdin(Stdio::null()).status();
        asking.store(false, Ordering::Relaxed);
        match done {
            Ok(st) if matches!(st.code(), Some(0 | 126)) => {} // 126: the prompt was cancelled
            Ok(st) => eprintln!("WARNING {} could not be stopped: {st}", c.name),
            Err(e) => eprintln!("WARNING {} could not be stopped: pkexec: {e}", c.name),
        }
    });
    Ok(())
}

// ---- notifications -----------------------------------------------------------------------------

/// The app's German texts; the service sends its notifications itself, the app may be closed.
static DE: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../../neorgb-gui/data/de.json")).expect("the German texts"));

/// The language chosen in the app, which keeps its settings next to ours, or the system's.
fn german(dir: &Path) -> bool {
    let app = std::fs::read_to_string(dir.join("NeoRGB.conf")).unwrap_or_default();
    let chosen = app.lines().find_map(|l| l.strip_prefix("language=")).map(str::trim);
    let system =
        || ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
    chosen.map(String::from).or_else(system).is_some_and(|l| l.starts_with("de"))
}

struct Message {
    title: &'static str,
    body: &'static str,
    /// The program, for the title and the button.
    name: &'static str,
    button: bool,
}

fn message(act: &Act, name: &'static str) -> Option<Message> {
    let (title, body) = match act {
        Act::Nothing => return None,
        Act::Stop => (
            text("%1 was closed"),
            text("It controls the same devices as NeoRGB. You can switch this off in NeoRGB's settings."),
        ),
        Act::Ask => (
            text("%1 controls the same devices as NeoRGB"),
            text("Settings may be overwritten. Stopping it needs the administrator password."),
        ),
        Act::Warn => (
            text("%1 controls the same devices as NeoRGB"),
            text("Lights and settings may be overwritten. Close the program, or let NeoRGB do it: see Settings."),
        ),
        Act::Returns => (
            text("%1 keeps starting again"),
            text("NeoRGB leaves it alone now. Close the program that starts it, or uninstall it."),
        ),
        Act::Stays => {
            (text("%1 does not close"), text("It controls the same devices as NeoRGB. Please close it yourself."))
        }
    };
    Some(Message { title, body, name, button: *act == Act::Ask })
}

const BUS: &str = "org.freedesktop.Notifications";

fn proxy(bus: &Connection) -> zbus::Result<Proxy<'static>> {
    Proxy::new(bus, BUS, "/org/freedesktop/Notifications", BUS)
}

fn notify(s: &Shared, bus: &Connection, m: &Message) -> zbus::Result<()> {
    let de = german(s.cfg.lock().unwrap().dir());
    let say = |t: &str| if de { DE.get(t).cloned().unwrap_or_else(|| t.into()) } else { t.to_string() };
    let button = say(text("Stop it"));
    let actions: Vec<&str> = if m.button { vec!["stop", &button] } else { vec![] };
    let hints = HashMap::from([("desktop-entry", zbus::zvariant::Value::from("neorgb"))]);
    let title = say(m.title).replace("%1", m.name);
    let id: u32 = proxy(bus)?.call("Notify", &("NeoRGB", 0u32, "neorgb", title, say(m.body), actions, hints, -1i32))?;
    if m.button {
        s.conflicts.asked.lock().unwrap().insert(id, m.name);
    }
    Ok(())
}

/// Waits for the button of a notification.
fn buttons(s: &Shared, bus: &Connection) -> zbus::Result<()> {
    for signal in proxy(bus)?.receive_signal("ActionInvoked")? {
        let (id, action): (u32, String) = signal.body().deserialize()?;
        let name = s.conflicts.asked.lock().unwrap().remove(&id);
        if let Some(name) = name.filter(|_| action == "stop")
            && let Err(e) = stop_system(s, name)
        {
            eprintln!("WARNING {name}: {e}");
        }
    }
    Ok(())
}

// ---- the watch ---------------------------------------------------------------------------------

/// One look at all programs.  Says what was done about which.
fn tick(s: &Shared, places: &Places) -> Vec<(Act, &'static str)> {
    let on = enabled(&s.cfg.lock().unwrap());
    let mut out = vec![];
    for c in CONFLICTS {
        let matters = match c.when {
            When::Vendor(v) => places.vendor(v),
            When::Light => true,
            When::Settings(rank) => s.settings.any(rank),
        };
        let now = if matters { places.find(c) } else { None };
        let (act, held) = {
            let mut tracks = s.conflicts.tracks.lock().unwrap();
            let t = tracks.entry(c.name).or_default();
            let before = t.state == Some(State::Left);
            let act = t.next(now.as_ref(), on, Instant::now());
            (act, c.holds.is_some() && before != (t.state == Some(State::Left)))
        };
        if act != Act::Nothing {
            eprintln!("INFO {} runs beside NeoRGB: {act:?}", c.name);
        }
        if let (Act::Stop, Some(Running::User(pids))) = (&act, &now) {
            stop(places, c, pids);
        }
        if held {
            s.reload.store(true, Ordering::Relaxed); // its devices are taken over, or left
            s.settings.rescan();
        }
        out.push((act, c.name));
    }
    out
}

/// Before the devices are looked for: end what would be in the way, and wait for it.
pub fn first(s: &Shared) -> Vec<(Act, &'static str)> {
    let places = Places::default();
    let acts = tick(s, &places);
    let begin = Instant::now();
    let stopped = |name: &str| acts.iter().any(|(a, n)| *a == Act::Stop && *n == name);
    let busy = || CONFLICTS.iter().filter(|c| stopped(c.name)).any(|c| places.find(c).is_some());
    while busy() && begin.elapsed() < Duration::from_secs(3) && !s.stopping() {
        std::thread::sleep(Duration::from_millis(50));
    }
    acts
}

/// Until the service stops.
pub fn run(s: &Arc<Shared>, first: Vec<(Act, &'static str)>) {
    let places = Places::default();
    let mut waiting: Vec<Message> = first.iter().filter_map(|(a, n)| message(a, n)).collect();
    let mut bus: Option<Connection> = None;
    let mut looked = Instant::now();
    while !s.stopping() {
        if looked.elapsed() >= EVERY {
            looked = Instant::now();
            waiting.extend(tick(s, &places).iter().filter_map(|(a, n)| message(a, n)));
            // without a desktop nobody reads them
            let extra = waiting.len().saturating_sub(8);
            waiting.drain(..extra);
        }
        if !waiting.is_empty() && bus.is_none() {
            bus = Connection::session().ok();
            if let Some(bus) = bus.clone() {
                let s = s.clone();
                std::thread::spawn(move || {
                    if let Err(e) = buttons(&s, &bus) {
                        eprintln!("WARNING the buttons of notifications do not work: {e}");
                    }
                });
            }
        }
        if let (Some(b), Some(m)) = (&bus, waiting.first()) {
            // at login the desktop may not be there yet: again with the next round
            if notify(s, b, m).is_ok() {
                waiting.remove(0);
                continue;
            }
        }
        let next = Instant::now() + Duration::from_secs(1);
        while Instant::now() < next && !s.stopping() {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests;
