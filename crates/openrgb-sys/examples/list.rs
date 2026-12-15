// SPDX-License-Identifier: GPL-2.0-or-later
//! Prints the number of compiled-in detectors and the devices OpenRGB finds.
//!
//! WARNING: without `--no-detect` this runs real detection, which opens HID devices and probes
//! I2C/USB. Some RGB controllers hang on unexpected traffic, and a running OpenRGB server
//! already owns the devices. Run it in a container without device access unless you mean it.
//!
//! ```text
//! cargo run -p openrgb-sys --example list -- [--config DIR] [--no-detect] [--only NAME]... | --names
//! ```
//!
//! `--only NAME` disables every detector except the named ones (repeatable). `--names` prints
//! the compiled-in detector names, one per line, and exits (no session, no hardware access).

use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config: Option<PathBuf> = None;
    let mut detect = true;
    let mut only: Vec<String> = Vec::new();
    let mut names = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--config" => config = Some(args.next().ok_or("--config needs a directory")?.into()),
            "--no-detect" => detect = false,
            "--names" => names = true,
            "--only" => only.push(args.next().ok_or("--only needs a detector name")?),
            other => return Err(format!("unknown argument {other}").into()),
        }
    }
    if names {
        for d in openrgb_sys::compiled_detectors()? {
            println!("{}", d.name);
        }
        return Ok(());
    }
    // A throw-away directory by default: never OpenRGB's own configuration.
    let config = config.unwrap_or_else(|| {
        std::env::temp_dir().join(format!("openrgb-sys-list-{}", std::process::id()))
    });

    println!("compiled sources:       {}", openrgb_sys::COMPILED_SOURCES);
    println!("gpl2-only drivers:      {}", openrgb_sys::GPL2_ONLY_DRIVERS);
    println!(
        "left out for licence:   {} files",
        openrgb_sys::EXCLUDED_FOR_LICENCE.len()
    );
    println!(
        "patched detector files: {:?}",
        openrgb_sys::PATCHED_DETECTORS
    );
    println!("hid hotplug:            {}", openrgb_sys::HID_HOTPLUG);

    let detectors = openrgb_sys::compiled_detectors()?;
    println!("compiled-in detectors:  {}", detectors.len());

    let mut session = openrgb_sys::Session::open(&config)?;
    if !only.is_empty() {
        session.enable_only(&only)?;
    }
    if !detect {
        println!("devices: not detecting (--no-detect)");
        return Ok(());
    }
    session.detect()?;
    let devices = session.devices()?;
    println!("devices found:          {}", devices.len());
    for d in &devices {
        let i = d.info();
        println!(
            "- {} [{}] vendor={:?} serial={:?} location={:?} version={:?}",
            i.name, i.device_type_name, i.vendor, i.serial, i.location, i.version
        );
        for z in &i.zones {
            println!(
                "    zone {} {:?} {:?}: {} LEDs (min {}, max {})",
                z.index, z.name, z.zone_type, z.leds_count, z.leds_min, z.leds_max
            );
        }
        println!(
            "    {} LEDs, modes: {}",
            i.leds.len(),
            i.modes
                .iter()
                .map(|m| m.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    session.shutdown()?;
    Ok(())
}
