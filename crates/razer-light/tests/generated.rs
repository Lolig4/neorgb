// SPDX-License-Identifier: GPL-2.0-or-later
use openrazer_sys::model;
use razer_light::orgb::{self, Event, RlDevice};
use razer_light::*;
use std::collections::BTreeSet;

/// Ids that the upstream table lists twice or that map to two entries on purpose.  The Kraken
/// Kitty Black Edition and the Thunderbolt 4 dock share 0x0F21 in OpenRGB's header; only one of
/// them is a table entry with that id as its own.
const UPSTREAM_DUPLICATES: &[u16] = &[0x0F21];

/// Manual entries that are on purpose also in OpenRGB's table (they win over it).
const MANUAL_OVER_TABLE: &[u16] = &[];

fn generated() -> (Vec<Entry>, Vec<Left>, String) {
    let g = generate().unwrap();
    (g.entries, g.left, g.text)
}

fn or_reports(e: &Entry) -> Reports {
    record(model(e.vid, e.pid).unwrap()).unwrap()
}

#[test]
fn the_generated_file_is_what_the_generator_writes() {
    let (_, _, text) = generated();
    let file = std::fs::read_to_string(dir().join(GENERATED)).unwrap();
    assert!(
        file == text,
        "{GENERATED} is out of date: run cargo xtask razer-devices"
    );
    assert!(file.contains("DO NOT EDIT"));
    assert!(
        !file.contains(env!("CARGO_MANIFEST_DIR")),
        "no absolute path in the output"
    );
}

#[test]
fn generation_is_deterministic() {
    assert_eq!(generated().2, generated().2);
}

#[test]
fn no_usb_id_twice_over_the_three_lists() {
    let dir = dir();
    let table = openrgb_table(&dir).unwrap();
    let (entries, left, _) = generated();
    let manual = manual_ids(&dir.join(MANUAL)).unwrap();
    // OpenRGB's own list: only the upstream duplicates may repeat
    let mut seen = BTreeSet::new();
    for id in &table.listed {
        assert!(
            seen.insert(*id) || UPSTREAM_DUPLICATES.contains(&id.1),
            "{:04x} twice in RazerDevices.cpp",
            id.1
        );
    }
    let own = table.ids();
    let mut made = BTreeSet::new();
    for e in &entries {
        assert!(
            made.insert((e.vid, e.pid)),
            "{:04x} twice in the generated list",
            e.pid
        );
        assert!(
            !own.contains(&(e.vid, e.pid)),
            "{:04x} is in OpenRGB's table and generated",
            e.pid
        );
        assert!(
            !manual.entries.contains(&(e.vid, e.pid)),
            "{:04x} is manual and generated",
            e.pid
        );
    }
    for l in &left {
        assert!(
            !made.contains(&(l.vid, l.pid)),
            "{:04x} is generated and left out",
            l.pid
        );
    }
    for id in &manual.entries {
        assert!(
            !own.contains(id) || MANUAL_OVER_TABLE.contains(&id.1),
            "{:04x} is manual and in OpenRGB's table: remove it or list it in MANUAL_OVER_TABLE",
            id.1
        );
    }
    // what the C++ side makes of it: one entry per id
    let f = orgb::serial();
    let ids: Vec<u16> = f.devices().iter().map(|d| d.pid).collect();
    let mut once = BTreeSet::new();
    for p in &ids {
        assert!(
            once.insert(*p) || UPSTREAM_DUPLICATES.contains(p),
            "{p:04x} twice in device_list"
        );
    }
    assert!(made.iter().all(|(_, p)| ids.contains(p)));
}

#[test]
fn zones_cover_the_grid() {
    let (entries, _, _) = generated();
    let f = orgb::serial();
    let devices = f.devices();
    for e in &entries {
        let d: &RlDevice = devices.iter().find(|d| d.pid == e.pid).unwrap();
        assert_eq!((d.rows, d.cols), (e.rows, e.cols), "{}", e.name);
        assert_eq!(
            d.zone_leds,
            u32::from(e.rows) * u32::from(e.cols),
            "{}: LEDs of the zones",
            e.name
        );
        assert_eq!(d.name(), e.name);
    }
}

#[test]
fn entries_send_the_light_bytes_of_openrazer() {
    let (entries, _, _) = generated();
    assert!(!entries.is_empty());
    let f = orgb::serial();
    for e in &entries {
        let sent = sent(&f.picture(e.pid, e.rows, e.cols));
        compare(&or_reports(e), &sent, e.cols, e.no_brightness)
            .unwrap_or_else(|why| panic!("{}: {why}", e.name));
    }
}

#[test]
fn wrong_rows_columns_or_transaction_id_fail_the_comparison() {
    let (entries, _, _) = generated();
    let e = entries.iter().find(|e| e.rows > 1 && e.cols > 2).unwrap();
    let want = or_reports(e);
    let f = orgb::serial();
    for (what, rows, cols, tid) in [
        ("one row too many", i32::from(e.rows) + 1, -1, -1),
        ("one row too few", i32::from(e.rows) - 1, -1, -1),
        ("one column too many", -1, i32::from(e.cols) + 1, -1),
        ("one column too few", -1, i32::from(e.cols) - 1, -1),
        ("another transaction id", -1, -1, i32::from(e.tid ^ 0x20)),
    ] {
        f.mutate(e.pid, rows, cols, tid);
        let (r, c) = (
            if rows >= 0 { rows as u8 } else { e.rows },
            if cols >= 0 { cols as u8 } else { e.cols },
        );
        let sent = sent(&f.picture(e.pid, r, c));
        assert!(
            compare(&want, &sent, e.cols, e.no_brightness).is_err(),
            "{what} is not noticed"
        );
        // back to the right values
        f.mutate(
            e.pid,
            i32::from(e.rows),
            i32::from(e.cols),
            i32::from(e.tid),
        );
    }
    assert!(
        compare(
            &want,
            &sent(&f.picture(e.pid, e.rows, e.cols)),
            e.cols,
            e.no_brightness
        )
        .is_ok()
    );
}

#[test]
fn a_command_and_its_answer_happen_under_one_hold_of_the_guard() {
    let (entries, _, _) = generated();
    let f = orgb::serial();
    f.hooks(true);
    // also a device of OpenRGB's own table
    let mut pids: Vec<(u16, u8, u8)> = entries.iter().map(|e| (e.pid, e.rows, e.cols)).collect();
    pids.extend(
        f.devices()
            .iter()
            .filter(|d| f.own_has(d.pid) && d.rows > 0)
            .take(5)
            .map(|d| (d.pid, d.rows, d.cols)),
    );
    let mut asked = false;
    for (pid, rows, cols) in pids {
        let events = f.show(pid, rows, cols, true);
        asked |= events.contains(&Event::Get);
        let mut held = false;
        for e in &events {
            match e {
                Event::Acquire => {
                    assert!(!held, "{pid:04x}: acquired twice");
                    held = true;
                }
                Event::Release => {
                    assert!(held, "{pid:04x}: released without holding");
                    held = false;
                }
                Event::Set(_) | Event::Get => {
                    assert!(held, "{pid:04x}: talks to the device without the guard")
                }
                Event::Timeout => panic!("{pid:04x}: deadlock"),
            }
        }
        assert!(!held, "{pid:04x}: still held at the end");
    }
    assert!(asked, "no device asked anything while opening");
    f.hooks(false);
}

#[test]
fn queries_hold_the_guard_over_the_answer_and_threads_do_not_overlap() {
    let (entries, _, _) = generated();
    let e = &entries[0];
    let f = orgb::serial();
    f.hooks(true);
    let events = f.contention(e.pid, e.rows, e.cols);
    f.hooks(false);
    let mut holder: Option<u64> = None;
    let (mut gets, mut sets) = (0, 0);
    for (thread, ev) in &events {
        match ev {
            Event::Acquire => {
                assert!(holder.is_none(), "two threads hold the guard");
                holder = Some(*thread);
            }
            Event::Release => {
                assert_eq!(holder, Some(*thread));
                holder = None;
            }
            Event::Get => {
                gets += 1;
                assert_eq!(
                    holder,
                    Some(*thread),
                    "an answer is read outside the hold of its command"
                );
            }
            Event::Set(_) => {
                sets += 1;
                assert_eq!(holder, Some(*thread));
            }
            Event::Timeout => panic!("deadlock"),
        }
    }
    assert!(gets > 0 && sets > 0 && holder.is_none());
}

#[test]
fn without_hooks_the_bytes_are_the_same() {
    let (entries, _, _) = generated();
    let e = &entries[0];
    let f = orgb::serial();
    let plain = f.picture(e.pid, e.rows, e.cols);
    assert!(!plain.contains(&Event::Acquire) && !plain.contains(&Event::Release));
    f.hooks(true);
    let hooked = f.picture(e.pid, e.rows, e.cols);
    f.hooks(false);
    let only_sets = |v: &[Event]| sent(v);
    assert_eq!(only_sets(&plain), only_sets(&hooked));
}

#[test]
fn the_control_report_is_found_by_its_descriptor() {
    // feature report of 90 bytes, no report id
    let razer = [
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x75, 0x08, 0x95, 0x5A, 0xB1, 0x01, 0xC0,
    ];
    assert!(orgb::has_control_report(&razer));
    // with a report id it is another report
    let with_id = [
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x01, 0x75, 0x08, 0x95, 0x5A, 0xB1, 0x01,
        0xC0,
    ];
    assert!(!orgb::has_control_report(&with_id));
    // an input report of 90 bytes
    let input = [
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x75, 0x08, 0x95, 0x5A, 0x81, 0x02, 0xC0,
    ];
    assert!(!orgb::has_control_report(&input));
    // a headset's interface (descriptor of a real device that has no such report)
    let headset = [
        0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x01, 0x15, 0x00, 0x25, 0x01, 0x09, 0xcd, 0x75,
        0x01, 0x95, 0x04, 0x81, 0x02, 0xc0, 0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x02,
        0x15, 0x00, 0x26, 0xff, 0x00, 0x09, 0x02, 0x75, 0x08, 0x95, 0x3f, 0x81, 0x02, 0x15, 0x00,
        0x26, 0xff, 0x00, 0x09, 0x03, 0x75, 0x08, 0x95, 0x3f, 0x91, 0x02, 0xc0,
    ];
    assert!(!orgb::has_control_report(&headset));
    assert!(!orgb::has_control_report(&[]));
    assert!(!orgb::has_control_report(&razer[..11]), "cut off");
}

#[test]
fn detectors_and_udev_rules_have_the_generated_ids() {
    let (entries, _, _) = generated();
    if std::env::var_os("RAZER_LIGHT_PRINT_UDEV").is_some() {
        openrgb_sys::print_udev_rules().unwrap();
        return;
    }
    let det = openrgb_sys::compiled_detectors().unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "detectors_and_udev_rules_have_the_generated_ids",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("RAZER_LIGHT_PRINT_UDEV", "1")
        .output()
        .unwrap();
    let rules = String::from_utf8_lossy(&out.stdout);
    for e in &entries {
        assert!(
            det.iter().any(|d| d.name == e.name),
            "no detector named {}",
            e.name
        );
        let rule = format!(
            "ATTRS{{idVendor}}==\"{:04x}\", ATTRS{{idProduct}}==\"{:04x}\"",
            e.vid, e.pid
        );
        assert!(rules.contains(&rule), "no udev rule for {}", e.name);
    }
}

/// Reads the device answers: class 00 and 0F getters have the top bit of the command set.
const QUERIES_BEYOND_OPENRAZER: &[(u8, u8)] = &[
    (0x00, 0x82), // serial: OpenRazer's driver does not read it on a Blade
    (0x00, 0x86), // keyboard layout: OpenRGB asks every device while it sets up its zones
    (0x0F, 0x80), // lighting regions of an extended device
    (0x0F, 0x81), // effects of a region
];

#[test]
fn entries_send_nothing_beyond_openrazer_except_known_queries() {
    let (entries, _, _) = generated();
    let f = orgb::serial();
    for e in &entries {
        let theirs = openrazer_commands(model(e.vid, e.pid).unwrap()).unwrap();
        let ours: BTreeSet<(u8, u8)> = sent(&f.show(e.pid, e.rows, e.cols, true))
            .iter()
            .map(|r| (r[6], r[7]))
            .collect();
        for c in ours.difference(&theirs) {
            assert!(
                QUERIES_BEYOND_OPENRAZER.contains(c) && c.1 & 0x80 != 0,
                "{}: OpenRGB sends {:02X}/{:02X}, OpenRazer does not",
                e.name,
                c.0,
                c.1
            );
        }
    }
}

/// The Hanbo Chroma needs a second hidapi handle; the fake has none and the controller crashes.
const HANBO: u16 = 0x0F35;

#[test]
fn only_entries_with_the_marker_send_no_brightness() {
    let (entries, _, _) = generated();
    assert!(entries.iter().any(|e| e.no_brightness) && entries.iter().any(|e| !e.no_brightness));
    let f = orgb::serial();
    let brightness = |reports: &[Vec<u8>]| {
        reports
            .iter()
            .filter(|r| (r[6], r[7]) == (0x0F, 0x04) || (r[6], r[7]) == (0x03, 0x03))
            .count()
            + reports
                .iter()
                .filter(|r| (r[6], r[7]) == (0x0E, 0x04))
                .count()
    };
    for e in &entries {
        let n = brightness(&sent(&f.picture(e.pid, e.rows, e.cols)));
        assert_eq!(
            n == 0,
            e.no_brightness,
            "{}: {n} brightness reports",
            e.name
        );
    }
    // OpenRGB's own table is unchanged: no device of it has the marker, and switching the marker
    // on removes exactly the brightness report and nothing else
    let mut checked = 0;
    for d in f.devices().iter().filter(|d| {
        f.own_has(d.pid)
            && d.rows > 0
            && d.cols > 0
            && (1..=3).contains(&d.matrix_type)
            && d.pid != HANBO
    }) {
        // the Blade keepalive thread asks for the device mode now and then
        let steady = |v: Vec<Vec<u8>>| -> Vec<Vec<u8>> {
            v.into_iter()
                .filter(|r| (r[6], r[7]) != (0x00, 0x84))
                .collect()
        };
        let with = steady(sent(&f.picture(d.pid, d.rows, d.cols)));
        if with.is_empty() {
            continue; // does not talk by feature reports (the fake only records those)
        }
        f.set_no_brightness(d.pid, true);
        let without = steady(sent(&f.picture(d.pid, d.rows, d.cols)));
        f.set_no_brightness(d.pid, false);
        assert_eq!(
            with.len(),
            without.len() + 1,
            "{}: the marker should drop one report",
            d.name()
        );
        assert!(
            with.starts_with(&without),
            "{}: the marker changed more than the brightness",
            d.name()
        );
        checked += 1;
    }
    assert!(
        checked > 20,
        "only {checked} devices of OpenRGB's table checked"
    );
    assert!(
        f.devices()
            .iter()
            .filter(|d| f.own_has(d.pid))
            .all(|d| d.no_brightness == 0)
    );
}
