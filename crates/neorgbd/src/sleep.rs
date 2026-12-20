//! Lights off before standby and before shutting down.  Memory and some USB devices keep
//! their power in standby, and often after shutting down too, and would hold the last
//! picture.  logind announces both and waits for those who asked for a moment; the rgb
//! thread uses it to switch everything off.

use crate::Shared;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedFd;

/// logind waits 5 s at most, usually; the lights need well under one.
const PATIENCE: Duration = Duration::from_secs(3);

#[derive(Clone, Copy)]
pub enum Event {
    Sleep,
    Shutdown,
}

impl Event {
    fn signal(self) -> &'static str {
        match self {
            Event::Sleep => "PrepareForSleep",
            Event::Shutdown => "PrepareForShutdown",
        }
    }
    fn inhibit(self) -> &'static str {
        match self {
            Event::Sleep => "sleep",
            Event::Shutdown => "shutdown",
        }
    }
    fn name(self) -> &'static str {
        match self {
            Event::Sleep => "standby",
            Event::Shutdown => "shutdown",
        }
    }
}

/// Follow one kind of announcement until the service stops.
pub fn run(shared: &Shared, event: Event) {
    if let Err(e) = follow(shared, event) {
        eprintln!("WARNING {} is not announced, lights may stay on: {e}", event.name());
    }
}

fn follow(shared: &Shared, event: Event) -> zbus::Result<()> {
    let bus = Connection::system()?;
    let logind =
        Proxy::new(&bus, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager")?;
    let signals = logind.receive_signal(event.signal())?;
    // logind waits for as long as we hold this, up to its limit
    let hold = || -> Option<OwnedFd> {
        let r = logind.call("Inhibit", &(event.inhibit(), "NeoRGB", "Switch the lights off", "delay"));
        r.inspect_err(|e| eprintln!("WARNING {} will not wait for the lights: {e}", event.name())).ok()
    };
    let mut held = hold();
    for s in signals {
        if s.body().deserialize::<bool>()? {
            if let Event::Shutdown = event {
                shared.halting.store(true, Ordering::Relaxed);
            }
            shared.dark.store(false, Ordering::Relaxed);
            shared.sleeping.store(true, Ordering::Relaxed);
            let begin = Instant::now();
            while !shared.dark.load(Ordering::Relaxed) && begin.elapsed() < PATIENCE && !shared.stopping() {
                std::thread::sleep(Duration::from_millis(5));
            }
            eprintln!("INFO {}: lights off after {} ms", event.name(), begin.elapsed().as_millis());
            drop(held.take());
        } else {
            // woken up, or the shutdown was called off
            shared.halting.store(false, Ordering::Relaxed);
            shared.sleeping.store(false, Ordering::Relaxed);
            shared.settings.woke();
            held = hold();
        }
    }
    Ok(())
}
