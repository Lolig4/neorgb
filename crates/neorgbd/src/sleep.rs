//! Lights off before standby.  Memory and some USB devices keep their power in standby and
//! would hold the last picture until the PC wakes up.  logind announces standby and waits
//! for those who asked for a moment; the rgb thread uses it to switch everything off.

use crate::Shared;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedFd;

/// logind waits 5 s at most, usually; the lights need well under one.
const PATIENCE: Duration = Duration::from_secs(3);

pub fn run(shared: &Shared) {
    if let Err(e) = follow(shared) {
        eprintln!("WARNING standby is not announced, lights may stay on in it: {e}");
    }
}

fn follow(shared: &Shared) -> zbus::Result<()> {
    let bus = Connection::system()?;
    let logind =
        Proxy::new(&bus, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager")?;
    let signals = logind.receive_signal("PrepareForSleep")?;
    // standby waits for as long as we hold this, up to logind's limit
    let hold = || -> Option<OwnedFd> {
        let r = logind.call("Inhibit", &("sleep", "NeoRGB", "Switch the lights off", "delay"));
        r.inspect_err(|e| eprintln!("WARNING standby will not wait for the lights: {e}")).ok()
    };
    let mut held = hold();
    for s in signals {
        if s.body().deserialize::<bool>()? {
            shared.dark.store(false, Ordering::Relaxed);
            shared.sleeping.store(true, Ordering::Relaxed);
            let begin = Instant::now();
            while !shared.dark.load(Ordering::Relaxed) && begin.elapsed() < PATIENCE && !shared.stopping() {
                std::thread::sleep(Duration::from_millis(5));
            }
            eprintln!("INFO standby: lights off after {} ms", begin.elapsed().as_millis());
            drop(held.take());
        } else {
            shared.sleeping.store(false, Ordering::Relaxed);
            held = hold();
        }
    }
    Ok(())
}
