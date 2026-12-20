mod common;
use common::{open_model, quiet};
use openrazer_sys::{Kind, driver_ids, model, models, probe_blocked, py_classes, udev_rules};
use std::collections::BTreeSet;

/// Devices the drivers list but the daemon has no class for, with the reason.  Empty today:
/// a new entry here must say why the daemon does not know the device.
const DRIVER_ONLY: &[(u16, u16, &str)] = &[];

/// Daemon classes without an entry in a driver table, with the reason.
const DAEMON_ONLY: &[(u16, u16, &str)] = &[];

/// Devices whose files may all be missing because the driver binds them on an interface kind
/// nothing here tries.  Empty: every device gets at least one file.
const WITHOUT_ATTRIBUTES: &[(u16, u16, &str)] = &[];

#[test]
fn every_driver_id_has_a_model_with_attributes() {
    let ids = driver_ids();
    assert!(ids.len() > 250, "{}", ids.len());
    for (vid, pid, driver) in ids {
        let m = model(vid, pid)
            .unwrap_or_else(|| panic!("{vid:04x}:{pid:04x} ({driver}) has no model"));
        assert_eq!(m.driver, driver);
        if !WITHOUT_ATTRIBUTES.iter().any(|e| (e.0, e.1) == (vid, pid)) {
            assert!(
                !m.attributes.is_empty(),
                "{} ({vid:04x}:{pid:04x}) has no attribute",
                m.name
            );
        }
        if m.class.is_none() {
            assert!(
                DRIVER_ONLY.iter().any(|e| (e.0, e.1) == (vid, pid)),
                "{} has no daemon class",
                m.name
            );
        }
    }
    assert_eq!(
        models().len(),
        driver_ids()
            .iter()
            .map(|i| (i.0, i.1))
            .collect::<BTreeSet<_>>()
            .len()
    );
}

#[test]
fn every_daemon_class_has_a_driver_id() {
    let ids: BTreeSet<(u16, u16)> = driver_ids().iter().map(|i| (i.0, i.1)).collect();
    let classes = py_classes();
    assert!(classes.len() > 250, "{}", classes.len());
    for (vid, pid, class) in classes {
        if !ids.contains(&(vid, pid)) {
            assert!(
                DAEMON_ONLY.iter().any(|e| (e.0, e.1) == (vid, pid)),
                "{class} ({vid:04x}:{pid:04x}) is in no driver table"
            );
        }
    }
}

#[test]
fn ids_and_names_are_sane() {
    let mut seen = BTreeSet::new();
    for m in models() {
        assert_eq!(m.vid, 0x1532, "{}", m.name);
        assert!(seen.insert((m.vid, m.pid)), "{} twice", m.name);
        assert!(!m.name.trim().is_empty(), "{:04x}", m.pid);
        // every attribute is readable or writable, and the names are file names
        for a in &m.attributes {
            assert!(a.readable || a.writable, "{} {}", m.name, a.name);
            assert!(
                a.name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "{}",
                a.name
            );
        }
        // the daemon's own rules for a matrix
        if let Some((r, c)) = m.dims {
            assert!(r > 0 && c > 0, "{}", m.name);
        }
        if m.methods.contains(&"set_poll_rate") {
            assert!(!m.poll_rates.is_empty(), "{}", m.name);
        }
    }
}

#[test]
fn the_kinds_add_up() {
    let n = |k: Kind| models().iter().filter(|m| m.kind == k).count();
    assert_eq!(
        n(Kind::Keyboard) + n(Kind::Mouse) + n(Kind::Accessory) + n(Kind::Headset),
        models().len()
    );
    assert!(
        n(Kind::Keyboard) > 100
            && n(Kind::Mouse) > 100
            && n(Kind::Accessory) > 20
            && n(Kind::Headset) > 5
    );
    // the daemon's facts arrive: a mouse knows its DPI limit
    let viper = model(0x1532, 0x008a).unwrap();
    assert_eq!(
        (viper.kind, viper.name.as_str(), viper.dpi_max, viper.dims),
        (Kind::Mouse, "Razer Viper Mini", Some(8500), Some((1, 1)))
    );
    assert!(viper.has_matrix && !viper.driver_mode && viper.poll_rates == [125, 500, 1000]);
    assert!(
        viper
            .attribute("dpi")
            .is_some_and(|a| a.readable && a.writable)
    );
    assert!(viper.methods.contains(&"set_logo_static"));
    // a keyboard: driver mode, and files on two kinds of interface
    let bw = models()
        .iter()
        .find(|m| m.kind == Kind::Keyboard && m.driver_mode)
        .unwrap();
    assert!(bw.attributes.iter().any(|a| a.interface.protocol == 2));
}

#[test]
fn udev_rules_have_the_format_of_ratbag_sys() {
    let rules = udev_rules();
    assert_eq!(rules.len(), models().len());
    assert!(rules.contains(
        &"KERNEL==\"hidraw*\", KERNELS==\"0003:1532:008A.*\", TAG+=\"uaccess\"".to_string()
    ));
    let mut sorted = rules.clone();
    sorted.sort();
    assert_eq!(rules, sorted);
}

#[test]
fn opening_a_device_sends_nothing() {
    // the drivers set the device mode when they bind (the kernel does so on plug-in); here that
    // goes against a shut door, and only what the user asks for reaches the transport
    let mut blocked = 0;
    for m in models() {
        let (d, fake) = open_model(m);
        assert!(
            fake.calls().is_empty(),
            "{} sent {:?}",
            m.name,
            fake.calls()
        );
        blocked += d.blocked_transfers();
        drop(d);
        assert!(
            fake.calls().is_empty(),
            "{} sent while closing: {:?}",
            m.name,
            fake.calls()
        );
    }
    assert!(
        blocked > 0,
        "no driver tried to talk while binding: is the test still testing something?"
    );
    // probing for the list of models sent nothing either (it has no transport at all)
    quiet();
    assert!(models().iter().map(probe_blocked).sum::<usize>() > 0);
}
