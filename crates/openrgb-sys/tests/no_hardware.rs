// SPDX-License-Identifier: GPL-2.0-or-later
//! Tests that need no hardware.
//!
//! OpenRGB can be started once per process, so everything that needs a session lives in the one
//! `session` test. Detection is restricted to the "Debug Controllers" detector, which makes
//! virtual devices from settings; OpenRGB still enumerates HID and scans I2C buses. That test
//! therefore only runs inside a container (`/run/.containerenv`) or with `OPENRGB_SYS_TEST_HOST=1`.

use openrgb_sys::{
    Color, ColorMode, DetectorKind, Error, ModeParams, Session, ZoneType, compiled_detectors,
};

#[test]
fn detector_names_are_present() {
    let det = compiled_detectors().unwrap();
    let has = |needle: &str| det.iter().any(|d| d.name.contains(needle));
    assert!(det.len() > 500, "only {} detectors", det.len());
    assert!(has("Corsair Vengeance"), "no Corsair Vengeance detector");
    assert!(has("ASUS Aura"), "no ASUS Aura detector");
    assert!(has("Roccat Vulcan"), "no Roccat Vulcan detector");
    assert!(has("Debug Controllers"));
    assert!(
        has("Roccat Kone XP Air Dock"),
        "the driver from our own branch is missing"
    );
    // Names are unique, sorted, and each kind is represented.
    assert!(det.windows(2).all(|w| w[0].name < w[1].name));
    for kind in [
        DetectorKind::Hid,
        DetectorKind::I2c,
        DetectorKind::I2cDram,
        DetectorKind::I2cPci,
        DetectorKind::Other,
    ] {
        assert!(det.iter().any(|d| d.kind == kind), "no {kind:?} detector");
    }
}

#[test]
fn usb_ids_come_from_the_udev_rules() {
    let ids = openrgb_sys::usb_ids().unwrap();
    assert!(ids.len() > 500, "only {} ids", ids.len());
    // the Roccat Kone XP Air of our own branch, and a Razer mouse OpenRGB has for a long time
    assert!(ids.contains(&(0x1e7d, Some(0x2cb6))));
    assert!(ids.iter().any(|(v, _)| *v == 0x1532));
}

#[test]
fn licence_split_matches_feature() {
    let det = compiled_detectors().unwrap();
    let has = |n: &str| det.iter().any(|d| d.name == n);
    if openrgb_sys::GPL2_ONLY_DRIVERS {
        assert!(openrgb_sys::EXCLUDED_FOR_LICENCE.is_empty());
        assert!(has("HID LampArray Device"));
        assert!(has("Mountain Everest 60"));
        assert!(has("Lian Li Uni Hub - SL"));
    } else {
        assert!(!openrgb_sys::EXCLUDED_FOR_LICENCE.is_empty());
        assert!(!has("HID LampArray Device"));
        assert!(!has("Mountain Everest 60"));
        assert!(!has("Lian Li Uni Hub - SL"));
        // The rest of those vendors is still there.
        assert!(has("Mountain Everest"));
        assert!(has("Lian Li Uni Hub - SL V2"));
        assert!(has("Lian Li Uni Hub - AL"));
    }
}

fn in_container() -> bool {
    std::path::Path::new("/run/.containerenv").exists()
        || std::env::var_os("OPENRGB_SYS_TEST_HOST").is_some()
}

#[test]
fn session() {
    if !in_container() {
        eprintln!("skipping: not in a container (set OPENRGB_SYS_TEST_HOST=1 to run here)");
        return;
    }
    let dir = std::env::temp_dir().join(format!("openrgb-sys-test-{}", std::process::id()));
    let mut s = Session::open(&dir).expect("open");

    // A second start in the same process is refused.
    assert_eq!(
        Session::open(dir.join("again")).unwrap_err(),
        Error::AlreadyInitialised
    );

    // Unknown detector names are rejected.
    assert!(matches!(
        s.set_detector_enabled("No Such Detector", true),
        Err(Error::OutOfRange(_))
    ));
    s.enable_only(&["Debug Controllers"]).unwrap();
    let enabled: Vec<_> = s
        .detectors()
        .unwrap()
        .into_iter()
        .filter(|d| d.enabled)
        .map(|d| d.name)
        .collect();
    assert_eq!(enabled, ["Debug Controllers"]);

    s.set_settings(
        "DebugDevices",
        r#"{"devices":[
            {"type":"argb","single":false,"linear":true,"resizable":true,"name":"Test ARGB"},
            {"type":"keyboard","single":true,"linear":false}
        ]}"#,
    )
    .unwrap();
    let t0 = std::time::Instant::now();
    s.detect().unwrap();
    eprintln!("detect: {:?}", t0.elapsed());

    {
        let devices = s.devices().unwrap();
        assert_eq!(
            devices.len(),
            2,
            "{:?}",
            devices.iter().map(|d| d.name()).collect::<Vec<_>>()
        );
        let argb = devices
            .iter()
            .find(|d| d.name() == "Test ARGB")
            .expect("argb device");
        let info = argb.info().clone();
        assert_eq!(info.device_type_name, "LED Strip");
        assert_eq!(info.zones.len(), 2);
        assert_eq!(info.zones[0].name, "Linear Zone");
        assert_eq!(info.zones[0].zone_type, ZoneType::Linear);
        assert_eq!(info.zones[0].leds_count, 10);
        let rz = &info.zones[1];
        assert_eq!(rz.name, "Resizable Zone");
        assert!(rz.resizable());
        assert_eq!((rz.leds_count, rz.leds_min, rz.leds_max), (0, 0, 100));
        assert_eq!(info.leds.len(), 10);

        // Direct mode and colours.
        assert_eq!(info.direct_mode(), Some(0));
        argb.set_direct_mode().unwrap();
        argb.set_zone_color(0, Color::new(10, 20, 30)).unwrap();
        argb.set_led_color(3, Color::new(255, 0, 0)).unwrap();
        argb.update_leds().unwrap();
        argb.wait_for_update().unwrap();
        let mut dev2 = devices
            .into_iter()
            .find(|d| d.name() == "Test ARGB")
            .unwrap();
        let after = dev2.refresh().unwrap().clone();
        assert_eq!(after.leds[0].color, Color::new(10, 20, 30));
        assert_eq!(after.leds[3].color, Color::new(255, 0, 0));
        assert_eq!(after.leds[9].color, Color::new(10, 20, 30));
        assert_eq!(after.active_mode, 0);

        // Bulk colours; too many are refused.
        let ramp: Vec<Color> = (0..10)
            .map(|i| Color::new(i * 20, 255 - i * 20, 7))
            .collect();
        dev2.set_colors(&ramp).unwrap();
        dev2.set_zone_colors(0, &ramp[..2]).unwrap();
        assert!(matches!(
            dev2.set_colors(&[Color::BLACK; 11]),
            Err(Error::OutOfRange(_))
        ));
        assert!(matches!(
            dev2.set_zone_colors(0, &[Color::BLACK; 11]),
            Err(Error::OutOfRange(_))
        ));
        assert!(matches!(
            dev2.set_led_color(99, Color::BLACK),
            Err(Error::OutOfRange(_))
        ));
        assert!(matches!(
            dev2.set_zone_color(9, Color::BLACK),
            Err(Error::OutOfRange(_))
        ));
        assert!(matches!(dev2.set_active_mode(9), Err(Error::OutOfRange(_))));
        let after = dev2.refresh().unwrap();
        assert_eq!(after.leds[1].color, ramp[1]);

        // Mode parameters: the debug device has one Direct mode without speed/brightness.
        assert!(matches!(
            dev2.set_mode_params(
                0,
                &ModeParams {
                    speed: Some(5),
                    ..Default::default()
                }
            ),
            Err(Error::OutOfRange(_))
        ));
        dev2.set_mode_params(
            0,
            &ModeParams {
                color_mode: Some(ColorMode::PerLed),
                ..Default::default()
            },
        )
        .unwrap();
        dev2.set_active_mode(0).unwrap();
        dev2.update_mode().unwrap();

        // Resize the resizable zone; fixed zones and out-of-range sizes are refused.
        assert!(matches!(dev2.resize_zone(0, 5), Err(Error::Unsupported(_))));
        assert!(matches!(
            dev2.resize_zone(1, 101),
            Err(Error::OutOfRange(_))
        ));
        dev2.resize_zone(1, 24).unwrap();
        let info = dev2.refresh().unwrap().clone();
        assert_eq!(info.zones[1].leds_count, 24);
        assert_eq!(info.leds.len(), 34);
        assert_eq!(info.zones[1].start_index, 10);
        // Colours work on the new LEDs.
        dev2.set_zone_color(1, Color::new(1, 2, 3)).unwrap();
        assert_eq!(dev2.refresh().unwrap().leds[33].color, Color::new(1, 2, 3));
        dev2.resize_zone(1, 3).unwrap();
        assert_eq!(dev2.refresh().unwrap().leds.len(), 13);

        // The keyboard device is independent.
        let kb = dev2.session().devices().unwrap();
        let kb = kb
            .iter()
            .find(|d| d.info().device_type_name == "Keyboard")
            .expect("keyboard");
        assert_eq!(kb.info().zones.len(), 1);
        kb.set_all_colors(Color::WHITE).unwrap();
        kb.update_leds().unwrap();
        kb.wait_for_update().unwrap();
    }

    // Updates from several threads on the same session are fine.
    let t1 = std::time::Instant::now();
    {
        let devices = s.devices().unwrap();
        std::thread::scope(|sc| {
            for d in &devices {
                for n in 0..4u8 {
                    sc.spawn(move || {
                        for i in 0..50u8 {
                            d.set_all_colors(Color::new(n, i, 0)).unwrap();
                            d.update_leds().unwrap();
                        }
                        d.wait_for_update().unwrap();
                    });
                }
            }
        });
    }

    eprintln!("threads: {:?}", t1.elapsed());
    // A handle that names no live device is reported as stale (the borrow checker forbids
    // holding a Device across detect(), so use a raw handle).
    let stale = openrgb_sys::ffi::orgb_dev {
        index: 0,
        serial: 1 << 40,
    };
    // SAFETY: orgb_set_all_colors validates the handle and must report it as stale.
    let code = unsafe { openrgb_sys::ffi::orgb_set_all_colors(stale, 0) };
    assert_eq!(code, openrgb_sys::ffi::ORGB_ERR_STALE);

    s.detect().unwrap();
    assert_eq!(s.devices().unwrap().len(), 2);

    // The user's own OpenRGB configuration was not touched: settings went to `dir`.
    assert!(dir.join("OpenRGB.json").exists());
    s.shutdown().unwrap();

    // OpenRGB cannot be restarted in this process.
    assert!(matches!(Session::open(&dir), Err(Error::NotInitialised(_))));
    let _ = std::fs::remove_dir_all(&dir);
}
