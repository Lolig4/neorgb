//! neorgbd: lighting effects for everything the OpenRGB drivers know.

use neorgbd::{Shared, config, conflicts, cooling, dbus, homeassistant, ipc, rgb, sensors, sleep, sources, tray, wled};
use std::process::ExitCode;
use std::sync::atomic::Ordering;
use std::time::Duration;

const HELP: &str = "\
neorgbd [--only DETECTOR]...

  --udev-rules      print the udev rules for all supported devices and exit
  --only DETECTOR   look only for devices of this OpenRGB detector, may be repeated
                    (list them: cargo run -p openrgb-sys --example list -- --names --no-detect)

NEORGB_CONFIG_DIR     settings directory (default ~/.config/neorgb, debug builds: neorgb-dev)
NEORGB_DEBUG_DEVICES  JSON for OpenRGB's virtual devices, with --only 'Debug Controllers'";

fn main() -> ExitCode {
    let mut only = vec![];
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match (a.as_str(), args.next()) {
            ("--only", Some(name)) => only.push(name),
            ("--udev-rules", _) => {
                let dir = ratbag_sys::data_dir();
                let mice = match ratbag_sys::udev_rules(&dir) {
                    Ok(rules) => rules,
                    Err(e) => {
                        eprintln!("ERROR {}: {e}", dir.display());
                        return ExitCode::FAILURE;
                    }
                };
                // the same device may be in both lists
                let mut rules = mice;
                rules.extend(openrazer_sys::udev_rules());
                rules.extend(headsetcontrol_sys::udev_rules());
                rules.sort();
                rules.dedup();
                println!("{}", rules.join("\n"));
                return match openrgb_sys::print_udev_rules() {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(_) => ExitCode::FAILURE,
                };
            }
            ("-h" | "--help", _) => {
                println!("{HELP}");
                return ExitCode::SUCCESS;
            }
            _ => {
                eprintln!("{HELP}");
                return ExitCode::from(2);
            }
        }
    }

    let socket = ipc::socket_path();
    let listener = match ipc::listen(&socket) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("ERROR {}: {e}", socket.display());
            return ExitCode::FAILURE;
        }
    };
    let dir = config::default_dir();
    eprintln!("INFO settings in {}", dir.display());
    let shared = Shared::new(config::Config::load(&dir), sensors::Sensors::start());
    for sig in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT] {
        signal_hook::flag::register(sig, shared.stop.clone()).expect("signal handler");
    }
    if let Err(e) = sources::usb::lock_drivers(&shared) {
        eprintln!("WARNING the light drivers take no USB lock: {e}");
    }
    let s = shared.clone();
    std::thread::spawn(move || ipc::serve(s, listener));

    // before anything touches a device; a trial run with --only ends nobody's programs
    if only.is_empty() {
        let first = conflicts::first(&shared);
        let s = shared.clone();
        std::thread::spawn(move || conflicts::run(&s, first));
    }
    // a trial run beside the app shows none
    if only.is_empty() {
        tray::start(&shared);
    }
    let _dbus = dbus::start(&shared); // ends with the service; nothing to wait for
    let s = shared.clone();
    let setup =
        rgb::Setup { dir: dir.join("drivers"), only, debug_devices: std::env::var("NEORGB_DEBUG_DEVICES").ok() };
    let worker = std::thread::spawn(move || {
        let r = rgb::run(&s, &setup);
        s.stop.store(true, Ordering::Relaxed); // no drivers, no service: let systemd restart it
        r
    });
    let s = shared.clone();
    let cool = std::thread::spawn(move || cooling::run(&s));
    let s = shared.clone();
    std::thread::spawn(move || wled::run(&s));
    let s = shared.clone();
    std::thread::spawn(move || sleep::run(&s, sleep::Event::Sleep));
    let s = shared.clone();
    std::thread::spawn(move || sleep::run(&s, sleep::Event::Shutdown));
    let sources = sources::spawn(&shared, &sources::SOURCES); // waited for: they may be writing to a device
    let s = shared.clone();
    let ha = std::thread::spawn(move || homeassistant::run(&s)); // waited for: it gives the lights back
    while !worker.is_finished() {
        shared.save(false);
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = cool.join();
    for h in sources {
        let _ = h.join();
    }
    let _ = ha.join();
    shared.save(true);
    let _ = std::fs::remove_file(&socket);
    match worker.join() {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(e)) => {
            eprintln!("ERROR {e}");
            ExitCode::FAILURE
        }
        Err(_) => ExitCode::FAILURE,
    }
}
