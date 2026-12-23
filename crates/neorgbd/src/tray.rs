//! The tray icon.  It belongs to the service, so it is there from the login on and as long as the
//! service runs, whether the app's window is open or not.  Without the service, an open window
//! shows a grey one instead.
//!
//! A desktop without a tray (GNOME) is no error: the icon waits until a tray appears.

use crate::sources::text;
use crate::texts::{german, say};
use crate::{Shared, api};
use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const UNIT: &str = "neorgbd.service";
/// How often the texts are looked at for news.
const EVERY: Duration = Duration::from_secs(2);
/// No session bus: try again after this.
const RETRY: Duration = Duration::from_secs(30);
const TICK: Duration = Duration::from_millis(100);

/// What the menu and the tooltip say.
#[derive(Clone, Default, PartialEq)]
struct Shown {
    de: bool,
    batteries: Vec<String>,
    /// All LEDs are switched off.
    dark: bool,
}

struct Icon {
    shared: Arc<Shared>,
    shown: Shown,
    /// We are the systemd service, which can restart itself.
    unit: bool,
}

impl ksni::Tray for Icon {
    fn id(&self) -> String {
        "neorgb".into()
    }

    fn title(&self) -> String {
        "NeoRGB".into()
    }

    fn icon_name(&self) -> String {
        "neorgb".into()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: "NeoRGB".into(), description: self.shown.batteries.join("\n"), ..Default::default() }
    }

    fn activate(&mut self, _: i32, _: i32) {
        window();
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let entry = |t: &str, f: fn(&mut Self)| -> MenuItem<Self> {
            StandardItem { label: label(&say(t, self.shown.de)), activate: Box::new(f), ..Default::default() }.into()
        };
        let mut out: Vec<MenuItem<Self>> = self
            .shown
            .batteries
            .iter()
            .map(|b| StandardItem { label: label(b), enabled: false, ..Default::default() }.into())
            .collect();
        if !out.is_empty() {
            out.push(MenuItem::Separator);
        }
        let dark = CheckmarkItem {
            label: say(text("All LEDs off"), self.shown.de),
            checked: self.shown.dark,
            activate: Box::new(|icon: &mut Self| {
                icon.shown.dark = !icon.shown.dark;
                if let Err(e) = api::call(&icon.shared, "set_dark", &json!({"on": icon.shown.dark})) {
                    eprintln!("WARNING {e}");
                }
            }),
            ..Default::default()
        };
        out.push(dark.into());
        if self.unit {
            out.push(entry(text("Restart service"), |_| {
                run(Command::new("systemctl").args(["--user", "--no-block", "restart", UNIT]));
            }));
        }
        out.push(MenuItem::Separator);
        out.push(entry(text("Quit NeoRGB"), |icon| {
            tell("quit");
            icon.shared.stop.store(true, Ordering::Relaxed);
        }));
        out
    }

    // no tray on this desktop, or not yet: wait for one
    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        true
    }
}

/// In a menu a single underscore marks the key for an entry.
fn label(t: &str) -> String {
    t.replace('_', "__")
}

/// One line per device with a battery, as the app lists them: devices NeoRGB controls first,
/// then the ones only the kernel knows (they bring a name).  "Name: 80 %", "Name: 80 % (charging)",
/// "Name: last 80 %" for a device that is silent.
fn battery_lines(state: &Value, de: bool) -> Vec<String> {
    let Some(bats) = state["batteries"].as_object() else { return vec![] };
    let mut seen = HashSet::new();
    let devices = state["devices"].as_array().into_iter().flatten();
    let listed = devices.filter_map(|d| Some((d["key"].as_str()?, d["name"].as_str()?)));
    let others = bats.iter().filter_map(|(k, b)| Some((k.as_str(), b["name"].as_str()?)));
    listed
        .chain(others)
        .filter_map(|(key, name)| {
            let b = bats.get(key).filter(|_| seen.insert(key.to_string()))?;
            let level = match b["percent"].as_u64() {
                Some(p) => format!("{p} %"),
                None => say(
                    match b["level"].as_str()? {
                        "Full" => text("full"),
                        "High" => text("high"),
                        "Normal" => text("normal"),
                        "Low" => text("low"),
                        "Critical" => text("very low"),
                        _ => return None,
                    },
                    de,
                ),
            };
            Some(if b["old"] == true {
                format!("{name}: {}", say(text("last %1"), de).replace("%1", &level))
            } else if b["charging"] == true {
                format!("{name}: {level} ({})", say(text("charging"), de))
            } else {
                format!("{name}: {level}")
            })
        })
        .collect()
}

// ---- the window --------------------------------------------------------------------------------

/// Tell an open window something: `toggle` or `quit`.  False if there is none.
fn tell(what: &str) -> bool {
    let path = crate::ipc::socket_path().with_file_name("neorgb-gui.sock");
    UnixStream::connect(path).and_then(|mut s| s.write_all(format!("{what}\n").as_bytes())).is_ok()
}

/// Bring the window to the front, close it if it is there already, or start the app.  Must not wait: the tray does.
fn window() {
    // with this, Wayland lets the window come to the front
    let token = ksni::current_xdg_activation_token().unwrap_or_default();
    std::thread::spawn(move || {
        if !tell(format!("toggle {token}").trim_end()) {
            launch(&token);
        }
    });
}

/// The app next to us, or the one in PATH.
fn app() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    // after an update the link says that the old file is gone
    let exe = PathBuf::from(exe.to_string_lossy().trim_end_matches(" (deleted)"));
    Some(exe.with_file_name("neorgb")).filter(|p| p.exists()).unwrap_or_else(|| "neorgb".into())
}

/// Through systemd: as our child it would end with the service, and we may have been started
/// before the desktop and not know its display.
fn launch(token: &str) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros());
    let started = run(Command::new("systemd-run")
        .args(["--user", "--collect", "--quiet", "--slice=app.slice"])
        .arg(format!("--unit=app-neorgb@{now:x}.service"))
        .arg(format!("--setenv=XDG_ACTIVATION_TOKEN={token}"))
        .arg("--")
        .arg(app()));
    if !started && !run(Command::new(app()).env("XDG_ACTIVATION_TOKEN", token)) {
        eprintln!("WARNING the window does not open");
    }
}

fn run(c: &mut Command) -> bool {
    c.stdin(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// Whether systemd started this process as the service.
fn is_unit() -> bool {
    let show = Command::new("systemctl").args(["--user", "show", "-P", "MainPID", UNIT]).output();
    show.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == std::process::id().to_string())
}

// ---- the service -------------------------------------------------------------------------------

fn wait(shared: &Shared, time: Duration) {
    let end = Instant::now() + time;
    while !shared.stopping() && Instant::now() < end {
        std::thread::sleep(TICK);
    }
}

/// Show the icon until the service stops.
fn serve(shared: &Arc<Shared>) {
    let unit = is_unit();
    let mut handle: Option<Handle<Icon>> = None;
    let mut warned = false;
    while !shared.stopping() {
        let de = german(shared.cfg.lock().unwrap().dir());
        let state = api::call(shared, "state", &json!({})).unwrap_or_default();
        let dark = state["config"]["lighting"]["dark"] == true;
        let now = Shown { de, batteries: battery_lines(&state, de), dark };
        match &handle {
            Some(h) if h.is_closed() => handle = None,
            // sends only what is different
            Some(h) => drop(h.update(|icon| icon.shown = now)),
            None => {
                let icon = Icon { shared: shared.clone(), shown: now, unit };
                match icon.assume_sni_available(true).spawn() {
                    Ok(h) => handle = Some(h),
                    Err(e) => {
                        if !std::mem::replace(&mut warned, true) {
                            eprintln!("WARNING no tray icon: {e}");
                        }
                        wait(shared, RETRY);
                    }
                }
            }
        }
        wait(shared, EVERY);
    }
    if let Some(h) = handle {
        h.shutdown().wait();
    }
}

/// Start it in a thread of its own.
pub fn start(shared: &Arc<Shared>) {
    let shared = shared.clone();
    std::thread::spawn(move || serve(&shared));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use ksni::Tray;

    #[test]
    fn battery_texts() {
        let st = json!({"devices": [{"key": "headset", "name": "ASTRO A50"}, {"key": "nobat", "name": "Fan"}],
            "batteries": {"headset": {"percent": 80, "charging": true, "old": false},
            "orgb:m": {"level": "Low", "charging": false, "name": "Mouse"},
            "x": {"percent": 5, "name": "Silent", "old": true}}});
        assert_eq!(battery_lines(&st, false), ["ASTRO A50: 80 % (charging)", "Mouse: low", "Silent: last 5 %"]);
        assert_eq!(battery_lines(&st, true), ["ASTRO A50: 80 % (lädt)", "Mouse: niedrig", "Silent: zuletzt 5 %"]);
        assert!(battery_lines(&json!({}), false).is_empty());
    }

    #[test]
    fn the_menu() {
        let shared = Shared::new(Config::load(std::path::Path::new("/nonexistent")), Default::default());
        let icon = |batteries: &[&str], unit| Icon {
            shared: shared.clone(),
            shown: Shown { de: true, batteries: batteries.iter().map(|b| b.to_string()).collect(), dark: true },
            unit,
        };
        let labels = |i: &Icon| -> Vec<String> {
            let label = |m| match m {
                MenuItem::Standard(s) => s.label,
                MenuItem::Checkmark(c) => format!("{} {}", c.label, c.checked),
                _ => "-".into(),
            };
            i.menu().into_iter().map(label).collect()
        };
        assert_eq!(
            labels(&icon(&["Maus_1: 80 %"], true)),
            ["Maus__1: 80 %", "-", "Alle LEDs aus true", "Dienst neu starten", "-", "NeoRGB beenden"]
        );
        assert_eq!(labels(&icon(&[], false)), ["Alle LEDs aus true", "-", "NeoRGB beenden"]);
    }

    /// A desktop's tray, which writes down who registers.
    struct Watcher(Arc<std::sync::Mutex<Vec<String>>>);

    #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
    impl Watcher {
        fn register_status_notifier_item(&self, name: &str) {
            self.0.lock().unwrap().push(name.into());
        }
    }

    /// No tray as in GNOME, one that comes later, and one that starts anew.
    #[test]
    #[ignore = "needs a bus of its own: dbus-run-session -- cargo test -p neorgbd tray -- --ignored"]
    fn it_waits_for_a_tray() {
        let shared = Shared::new(Config::load(std::path::Path::new("/nonexistent")), Default::default());
        let s = shared.clone();
        let icon = std::thread::spawn(move || serve(&s));
        std::thread::sleep(Duration::from_secs(1));
        assert!(!icon.is_finished(), "no tray is no reason to end");
        let seen = Arc::new(std::sync::Mutex::new(vec![]));
        for round in 1..=2 {
            let tray = zbus::blocking::connection::Builder::session()
                .and_then(|b| b.serve_at("/StatusNotifierWatcher", Watcher(seen.clone())))
                .and_then(|b| b.name("org.kde.StatusNotifierWatcher"))
                .and_then(|b| b.build())
                .unwrap();
            let end = Instant::now() + Duration::from_secs(5);
            while seen.lock().unwrap().len() < round && Instant::now() < end {
                std::thread::sleep(TICK);
            }
            assert_eq!(seen.lock().unwrap().len(), round);
            tray.close().unwrap();
            std::thread::sleep(Duration::from_millis(300));
        }
        shared.stop.store(true, Ordering::Relaxed);
        let end = Instant::now();
        icon.join().unwrap();
        assert!(end.elapsed() < Duration::from_secs(1), "gone at once");
    }
}
