use super::*;
use openrazer_sys::{Behavior, Call, FakeTransport, models, set_delay_percent};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Answers a read with what the last write to the same command said: most commands read back
/// in the layout they were written.
#[derive(Clone)]
struct Mirror(FakeTransport);

impl Transport for Mirror {
    fn send_feature(&mut self, i: u16, r: &[u8]) -> io::Result<()> {
        // a question is no answer
        if r.len() == 91 && r[8] & 0x80 == 0 {
            self.0.answer(r[7], r[8] | 0x80, &r[9..89]);
        }
        self.0.send_feature(i, r)
    }
    fn get_feature(&mut self, i: u16, r: &mut [u8]) -> io::Result<usize> {
        self.0.get_feature(i, r)
    }
    fn send_output(&mut self, i: u16, r: &[u8]) -> io::Result<()> {
        self.0.send_output(i, r)
    }
    fn read_input(&mut self, i: u16, r: &mut [u8], t: Duration) -> io::Result<usize> {
        self.0.read_input(i, r, t)
    }
}

const PLACE: &str = "/sys/devices/pci0000:00/usb1/1-2/1-2:1.0/0003:1532:0001.0001";
const NOLOCK: Usb = &|_, f| f();

fn quiet() {
    set_delay_percent(0);
}

fn named(part: &str) -> &'static Model {
    models().iter().find(|m| m.name.contains(part)).unwrap_or_else(|| panic!("no model {part}"))
}

/// A device on a fake that reads back what it was given, read once.
fn device(m: &'static Model) -> (Known, FakeTransport) {
    quiet();
    let fake = FakeTransport::new();
    let s = OpenRazer::new(Box::new(|_, _| unreachable!()));
    let mut k = s.add(m, "hidraw1", PLACE, Box::new(Mirror(fake.clone()))).unwrap();
    round(&mut k, NOLOCK, Round::All);
    (k, fake)
}

fn reports(f: &FakeTransport) -> usize {
    f.calls().iter().filter(|c| !matches!(c, Call::GetFeature { .. })).count()
}

/// A value that differs from the current one and is allowed, for a setting.
fn other(s: &Value) -> Option<Value> {
    let cur = &s["value"];
    match s["type"].as_str()? {
        "switch" => Some(json!(!cur.as_bool().unwrap_or(false))),
        "choice" => s["options"].as_array()?.iter().map(|o| o["value"].clone()).find(|v| v != cur),
        "number" => {
            let (min, max) = (s["min"].as_i64()?, s["max"].as_i64()?);
            Some(json!(if cur.as_i64() == Some(min) { max } else { min }))
        }
        "color" => Some(json!("#12ab56")),
        "steps" => {
            let n = s["value"].as_array()?.len();
            Some(json!({"index": n - 1, "dpi": 1600}))
        }
        _ => None,
    }
}

#[test]
fn every_file_of_every_model_is_known() {
    let mut unknown = BTreeMap::new();
    for m in models() {
        for a in &m.attributes {
            if classify(&a.name).is_none() {
                unknown.entry(a.name.clone()).or_insert_with(Vec::new).push(m.name.clone());
            }
        }
    }
    assert!(unknown.is_empty(), "files neither in the table nor skipped nor a light: {unknown:?}");
}

#[test]
fn the_table_has_no_stale_entries() {
    let has = |a: &str| models().iter().any(|m| m.attribute(a).is_some());
    for r in ROWS {
        assert!(has(r.attr), "{} is in the table but no model has it", r.attr);
    }
    for (a, _) in SKIPPED {
        assert!(has(a), "{a} is skipped but no model has it");
    }
    // ids are unique per model
    for m in models() {
        let mut ids: Vec<_> = ROWS.iter().filter(|r| m.attribute(r.attr).is_some()).map(|r| r.id).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        let dpi = m.attribute("dpi").is_some() && m.attribute("dpi_stages").is_some();
        assert_eq!(ids.len(), n - usize::from(dpi), "{}", m.name);
    }
}

#[test]
fn the_light_that_is_offered_is_all_there_is_for_light_only_devices() {
    // a file of a light-only device that no light setting covers would be lost without notice
    for m in models().iter().filter(|m| light_only(m)) {
        for a in &m.attributes {
            match classify(&a.name) {
                Some(Class::Setting | Class::Skipped(_) | Class::Brightness { .. }) => {}
                Some(Class::Effect { effect, .. }) => assert!(EFFECTS[effect].offered, "{}: {}", m.name, a.name),
                None => panic!("{}", a.name),
            }
        }
        for skipped in ["logo_led_state", "charge_effect", "charge_colour", "matrix_effect_custom"] {
            // the Kraken may have a custom effect: that is a picture, not a setting
            if skipped != "matrix_effect_custom" {
                assert!(m.attribute(skipped).is_none(), "{} has {skipped}", m.name);
            }
        }
    }
}

#[test]
fn describe_works_for_all_models() {
    let (mut with, mut light, mut kinds) = (0, 0, BTreeMap::<&str, (usize, usize)>::new());
    for m in models() {
        let (k, _) = device(m);
        let s = k.settings();
        let mut ids: Vec<_> = s.iter().map(|s| s["id"].as_str().unwrap()).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(n, ids.len(), "{}: ids twice", m.name);
        for s in &s {
            assert_ne!(s["group"], "", "{}: {s}", m.name);
            for f in ["id", "name", "type", "value"] {
                assert!(!s[f].is_null() || f == "value", "{}: {s}", m.name);
            }
            let light_setting = s["id"].as_str().unwrap().starts_with("light.");
            assert!(!light_setting || light_only(m), "{}: light for a device OpenRGB drives", m.name);
            light += usize::from(light_setting);
        }
        let e = kinds.entry(kind_name(m)).or_default();
        e.0 += 1;
        e.1 += usize::from(!s.is_empty());
        with += usize::from(!s.is_empty());
    }
    println!("models with settings: {with} of {}; light settings {light}; by kind {kinds:?}", models().len());
    assert!(with > 100);
}

#[test]
fn every_writable_setting_sends_one_change_and_reads_back() {
    let (mut tried, mut refused) = (0, 0);
    let mut misses: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for m in models() {
        let (mut k, fake) = device(m);
        for s in k.settings() {
            // those of the kernel module go to its files, which are not here
            let Some(new) = other(&s).filter(|_| s["needs"].is_null()) else { continue };
            let id = s["id"].as_str().unwrap();
            let (before, writes) = (reports(&fake), k.writes);
            if let Err(e) = change(&mut k, id, &new) {
                // the driver lists the file, the model does not know the command
                assert!(e.contains("does not take"), "{} {id} {new}: {e}", m.name);
                refused += 1;
                continue;
            }
            // the direction and the speed only go to the device with an effect that has them
            let quiet = id.ends_with(".direction") || id.ends_with(".speed");
            if quiet {
                assert_eq!(k.writes, writes, "{} {id}", m.name);
            } else {
                assert_eq!(k.writes, writes + 1, "{} {id}: not one write", m.name);
                assert!(reports(&fake) > before, "{} {id}: nothing sent", m.name);
            }
            tried += 1;
            let now = k.settings();
            let got = match by_id(&now, id) {
                Some(s) => &s["value"],
                None => &Value::Null,
            };
            let kind = s["type"].as_str().unwrap();
            let ok = match kind {
                "steps" => got[new["index"].as_u64().unwrap() as usize]["dpi"] == new["dpi"],
                // the old mice take 0..255 for the DPI
                "number" if id == "dpi" => got.as_i64().is_some_and(|g| (g - new.as_i64().unwrap()).abs() <= 27),
                _ => got == &new,
            };
            if !ok {
                misses.entry(id.to_string()).or_default().push(format!("{}: set {new}, shows {got}", m.name));
            }
        }
    }
    println!("{tried} changes tried, {refused} refused by the model");
    for (id, list) in &misses {
        println!("MISS {id}: {} models, e.g. {:?}", list.len(), &list[..list.len().min(3)]);
    }
    assert!(tried > 500);
    assert!(misses.is_empty());
}

#[test]
fn bad_values_are_refused_before_anything_is_sent() {
    let bads = [
        json!(null),
        json!("x"),
        json!(1.5),
        json!(-1),
        json!(99999999),
        json!([1]),
        json!({}),
        json!({"index": 99, "dpi": 5}),
    ];
    for m in models() {
        let (mut k, fake) = device(m);
        for s in k.settings() {
            if other(&s).is_none() {
                continue;
            }
            let id = s["id"].as_str().unwrap();
            for bad in &bads {
                // 1.5 and -1 are no choice anywhere; a switch takes no number
                let before = fake.calls().len();
                let writes = k.writes;
                let r = change(&mut k, id, bad);
                if r.is_ok() {
                    // a colour value never fits these; only a harmless no-op may pass
                    assert_eq!(k.writes, writes, "{} {id} {bad}", m.name);
                } else {
                    assert_eq!(fake.calls().len(), before, "{} {id} {bad}: sent although refused", m.name);
                    assert_eq!(k.writes, writes);
                }
                assert!(
                    r.is_err() || s["id"].as_str().unwrap().starts_with("light."),
                    "{} {id} {bad} was accepted",
                    m.name
                );
            }
        }
    }
}

#[test]
fn the_dpi_steps_are_checked_strictly() {
    let m = named("Basilisk V3 Pro (Wired)");
    let (mut k, fake) = device(m);
    // the fake answers zero stages: give it five
    fake.answer(0x04, 0x86, &[1, 2, 5, 0, 0x01, 0x03, 0x20, 0x03, 0x20, 0, 0, 2, 0x07, 0x08, 0x07, 0x08, 0, 0]);
    k.stale = vec!["dpi_stages".into()];
    round(&mut k, NOLOCK, Round::Stale);
    let s = k.settings();
    println!("{:?}", by_id(&s, "dpi"));
    let steps = by_id(&s, "dpi").map(|s| s["type"].clone());
    // whatever the fake gave, malformed requests send nothing
    let before = fake.calls().len();
    for bad in [
        json!({"index": 0}),
        json!({"index": 0, "dpi": 0}),
        json!({"index": 0, "dpi": 99}),
        json!({"index": 0, "dpi": 100000}),
        json!({"index": 5, "dpi": 800}),
        json!({"index": -1, "dpi": 800}),
        json!({"index": 0, "dpi": "800"}),
        json!({"index": 0, "enabled": false}),
        json!({"index": 0, "active": false}),
    ] {
        assert!(change(&mut k, "dpi", &bad).is_err(), "{bad}");
    }
    assert_eq!(fake.calls().len(), before);
    let _ = steps;
}

#[test]
fn a_stage_list_is_exactly_as_long_as_it_says() {
    let m = named("Basilisk V3 Pro (Wired)");
    let (mut k, _) = device(m);
    k.raw.insert("dpi_stages", vec![2, 0x03, 0x20, 0x03, 0x20, 0x07, 0x08, 0x07, 0x08]);
    let b = stages_bytes(&k, &json!({"index": 0, "dpi": 1000, "active": true})).unwrap();
    assert_eq!(b, vec![1, 0x03, 0xe8, 0x03, 0xe8, 0x07, 0x08, 0x07, 0x08]);
    // a damaged list from the device is not written back
    for raw in [vec![], vec![1], vec![1, 0, 0, 0], vec![1; 4 * 6 + 1], vec![1; 22]] {
        k.raw.insert("dpi_stages", raw);
        assert!(stages_bytes(&k, &json!({"index": 0, "dpi": 1000})).is_err());
    }
}

#[test]
fn a_device_that_does_not_answer_stays_listed() {
    let m = named("Basilisk V3 Pro (Wired)");
    for (b, text_part) in [
        (Behavior::Timeout, "does not answer"),
        (Behavior::Busy, "does not answer"),
        (Behavior::Short(10), "does not answer"),
        (Behavior::Error(5), "does not answer"),
        (Behavior::Error(19), "not connected"),
        (Behavior::Error(13), "No permission"),
    ] {
        let (mut k, fake) = device(m);
        let good = k.settings();
        assert!(!good.is_empty());
        fake.set_behavior(b.clone());
        round(&mut k, NOLOCK, Round::All);
        let e = k.trouble.as_ref().map(|t| problem_text(&t.fail)).unwrap_or("");
        assert!(e.contains(text_part), "{b:?}: {e}");
        // the last values stay
        assert_eq!(k.settings(), good, "{b:?}");
        fake.set_behavior(Behavior::Sensible);
        round(&mut k, NOLOCK, Round::All);
        assert!(k.trouble.is_none());
    }
}

#[test]
fn a_new_device_that_does_not_answer_ends_the_round_at_the_first_command() {
    let m = named("Basilisk V3 Pro (Wired)");
    quiet();
    let fake = FakeTransport::new();
    fake.set_behavior(Behavior::Timeout);
    let s = OpenRazer::new(Box::new(|_, _| unreachable!()));
    let mut k = s.add(m, "hidraw1", PLACE, Box::new(fake.clone())).unwrap();
    round(&mut k, NOLOCK, Round::All);
    let gets = fake.calls().iter().filter(|c| matches!(c, Call::GetFeature { .. })).count();
    assert!(gets <= 10, "{gets} reads for a device that does not answer");
    assert!(k.trouble.is_some() && k.settings().iter().all(|s| !s["needs"].is_null()));
    // not asked again before its time
    let (next, now) = (k.trouble.as_ref().unwrap().next, Instant::now());
    assert!(next > now + Duration::from_secs(30));
}

#[test]
fn what_the_model_does_not_support_is_left_out() {
    let m = named("Basilisk V3 Pro (Wired)");
    let (mut k, fake) = device(m);
    k.dev.write("poll_rate", b"1000\n").unwrap();
    k.stale = vec!["poll_rate".into()];
    round(&mut k, NOLOCK, Round::Stale);
    assert!(by_id(&k.settings(), "rate").is_some());
    fake.set_behavior(Behavior::NotSupported);
    k.stale = vec!["poll_rate".into()];
    round(&mut k, NOLOCK, Round::Stale);
    assert!(k.unsupported.contains("poll_rate") && k.trouble.is_none());
    assert!(by_id(&k.settings(), "rate").is_none());
}

#[test]
fn light_is_only_for_devices_openrgb_does_not_drive() {
    let ids = [(RAZER, Some(0x0043u16))];
    let naga = named("Naga Hex (Red)");
    assert!(light_only_in(naga, &[]));
    assert!(
        !light_only_in(model(RAZER, 0x0043).unwrap(), &[])
            || model(RAZER, 0x0043).unwrap().attribute("matrix_custom_frame").is_none()
    );
    let m = model(RAZER, 0x0043).unwrap();
    assert!(!light_only_in(m, &ids));
    // a whole vendor, and a device with a picture per LED
    assert!(!light_only_in(naga, &[(RAZER, None)]));
    let framed = models().iter().find(|m| m.attribute("matrix_custom_frame").is_some()).unwrap();
    assert!(!light_only_in(framed, &[]));
    // the real list: the ones with the light as settings are as the plan says, about 44
    let n = models()
        .iter()
        .filter(|m| {
            light_only(m) && device(m).0.settings().iter().any(|s| s["id"].as_str().unwrap().starts_with("light."))
        })
        .count();
    println!("{n} models with light settings");
    assert!((30..=60).contains(&n), "{n}");
    // and a device OpenRGB drives has none
    let driven = models().iter().find(|m| !light_only(m) && m.attribute("matrix_effect_static").is_some()).unwrap();
    let (k, _) = device(driven);
    assert!(k.settings().iter().all(|s| !s["id"].as_str().unwrap().starts_with("light.")));
}

#[test]
fn a_light_is_written_once_per_change() {
    let m = models().iter().find(|m| light_only(m) && m.attribute("logo_matrix_effect_static").is_some()).unwrap();
    let (mut k, fake) = device(m);
    let before = reports(&fake);
    let s = k.settings();
    assert!(by_id(&s, "light.logo.effect").is_some_and(|s| s["value"].is_null()));
    change(&mut k, "light.logo.effect", &json!("static")).unwrap();
    assert_eq!(k.writes, 1);
    let sent = fake.reports();
    assert!(!sent.is_empty() && reports(&fake) > before);
    // a colour rewrites the effect with the new colour, once
    let n = k.writes;
    change(&mut k, "light.logo.color", &json!("#ff0080")).unwrap();
    assert_eq!(k.writes, n + 1);
    assert_eq!(by_id(&k.settings(), "light.logo.effect").unwrap()["value"], "static");
    assert_eq!(by_id(&k.settings(), "light.logo.color").unwrap()["value"], "#ff0080");
    // scanning and describing again send nothing
    let calls = fake.calls().len();
    k.settings();
    k.settings();
    assert_eq!(fake.calls().len(), calls);
}

#[test]
fn a_light_that_was_not_written_is_shown_as_before() {
    let m = models().iter().find(|m| light_only(m) && m.attribute("logo_matrix_effect_static").is_some()).unwrap();
    let (mut k, fake) = device(m);
    change(&mut k, "light.logo.color", &json!("#ff0080")).unwrap();
    let good = k.settings();
    fake.set_behavior(Behavior::Timeout);
    assert!(change(&mut k, "light.logo.color", &json!("#00ff00")).is_err());
    assert!(change(&mut k, "light.logo.effect", &json!("none")).is_err());
    assert_eq!(k.settings(), good);
}

#[test]
fn a_colour_without_an_effect_makes_it_steady() {
    let m = models().iter().find(|m| light_only(m) && m.attribute("logo_matrix_effect_static").is_some()).unwrap();
    let (mut k, _) = device(m);
    change(&mut k, "light.logo.color", &json!("#00ff00")).unwrap();
    assert_eq!(by_id(&k.settings(), "light.logo.effect").unwrap()["value"], "static");
    // wrong ones are refused
    assert!(change(&mut k, "light.logo.color", &json!("green")).is_err());
    assert!(change(&mut k, "light.logo.effect", &json!("wave")).is_err());
    assert!(change(&mut k, "light.nowhere.effect", &json!("static")).is_err());
}

fn nodes_of(m: &Model, node: &str) -> watch::Nodes {
    let place = format!("/sys/devices/pci0000:00/usb1/1-2/1-2:1.0/0003:{:04X}:{:04X}.0001", m.vid, m.pid);
    let id = format!("0003:0000{:04X}:0000{:04X}", m.vid, m.pid);
    BTreeMap::from([(node.to_string(), (place, id))])
}

#[test]
fn a_scan_while_nothing_changed_sends_nothing() {
    let m = named("Basilisk V3 Pro (Wired)");
    let fake = FakeTransport::new();
    let handed = fake.clone();
    let opened = std::rc::Rc::new(std::cell::Cell::new(0));
    let o = opened.clone();
    quiet();
    let mut s = OpenRazer::new(Box::new(move |_, _| {
        o.set(o.get() + 1);
        Box::new(Mirror(handed.clone()))
    }));
    let nodes = nodes_of(m, "hidraw1");
    s.scan(&nodes, &|_, _| false);
    assert_eq!(opened.get(), 1);
    assert_eq!(s.devices().len(), 1);
    let node = s.devices()[0].node.clone();
    assert!(!s.describe(&node).is_empty());
    assert!(!s.updated(&node));
    let calls = fake.calls().len();
    assert!(calls > 0);
    for _ in 0..3 {
        s.scan(&nodes, &|_, _| false);
    }
    assert_eq!(fake.calls().len(), calls, "a scan sent something");
    assert_eq!(opened.get(), 1);
    assert!(!s.updated(&node));
    // unplugged
    s.scan(&BTreeMap::new(), &|_, _| false);
    assert!(s.devices().is_empty());
}

#[test]
fn an_excluded_device_is_not_opened() {
    let m = named("Basilisk V3 Pro (Wired)");
    quiet();
    let mut s = OpenRazer::new(Box::new(|_, _| panic!("opened")));
    s.scan(&nodes_of(m, "hidraw1"), &|_, kind| kind == "mouse");
    assert!(s.devices().is_empty());
}

#[test]
fn the_battery_is_read_rarely_and_a_sleeping_mouse_keeps_its_last_value() {
    let m = named("Basilisk V3 Pro (Wired)");
    let (mut k, fake) = device(m);
    fake.answer(0x07, 0x80, &[0, 128]);
    round(&mut k, NOLOCK, Round::Battery);
    let calls = fake.calls().len();
    let level = by_id(&k.settings(), "battery").map(|s| s["value"].clone());
    // not due: a scan's tend() does nothing
    let s = OpenRazer::new(Box::new(|_, _| unreachable!()));
    let mut s = OpenRazer { devices: vec![k], ..s };
    s.tend(NOLOCK);
    assert_eq!(fake.calls().len(), calls);
    // due, and the mouse sleeps: the old value stays
    s.devices[0].battery_read = Some(Instant::now() - BATTERY_EVERY);
    fake.set_behavior(Behavior::Timeout);
    s.tend(NOLOCK);
    assert_eq!(by_id(&s.devices[0].settings(), "battery").map(|s| s["value"].clone()), level);
    assert!(s.error("hidraw1").is_some_and(|e| e.contains("does not answer")));
}

#[test]
fn backup_has_what_was_read_raw() {
    let m = named("Basilisk V3 Pro (Wired)");
    let (k, _) = device(m);
    let s = OpenRazer::new(Box::new(|_, _| unreachable!()));
    let s = OpenRazer { devices: vec![k], ..s };
    let b = s.backup("hidraw1");
    assert!(b["files"].as_object().unwrap().contains_key("poll_rate"));
    assert!(b["files"].as_object().unwrap().contains_key("dpi_stages"));
}

#[test]
fn the_kinds_of_dpi() {
    assert_eq!(dpi_kind(named("DeathAdder 3.5G")), DpiKind::Listed);
    assert_eq!(dpi_kind(named("Naga Hex (Red)")), DpiKind::Byte);
    assert_eq!(dpi_kind(named("Basilisk V3 Pro (Wired)")), DpiKind::Pair);
    assert_eq!(dpi_pair(b"800:1600\n"), Some((800, 1600)));
    assert_eq!(dpi_pair(b"3500\n"), Some((3500, 3500)));
    assert_eq!(dpi_pair(b"x:y"), None);
    assert_eq!(dpi_of_byte(u32::from(byte_dpi(6750))), 6750);
    assert_eq!(stages_of(&[1, 3, 0x20, 3, 0x20]), Some((1, vec![(800, 800)])));
    assert_eq!(stages_of(&[1, 3, 0x20, 3]), None);
}

#[test]
fn input_ids_and_places() {
    assert_eq!(hid_ids("0003:00001532:00000043"), Some((0x1532, 0x43)));
    assert_eq!(hid_ids("junk"), None);
    assert_eq!(interface_of("/sys/x/1-2/1-2:1.3/0003:1532:0043.0004"), 3);
    assert_eq!(rgb(&json!("#0a0b0c")), Some([10, 11, 12]));
    assert_eq!(rgb(&json!("0a0b0c")), None);
}

#[test]
fn the_udev_rules_are_there_once() {
    let rules = openrazer_sys::udev_rules();
    assert!(rules.len() > 200);
    let mut sorted = rules.clone();
    sorted.dedup();
    assert_eq!(sorted.len(), rules.len());
}

#[test]
fn nonsense_answers_are_no_values() {
    let m = named("Basilisk V3 Pro (Wired)");
    // a device we know keeps what it said
    let (mut k, fake) = device(m);
    let good = k.settings();
    fake.set_behavior(Behavior::Garbage);
    round(&mut k, NOLOCK, Round::All);
    assert_eq!(k.settings(), good);
    // one we never heard from has nothing, and says why
    quiet();
    let fake = FakeTransport::new();
    fake.set_behavior(Behavior::Garbage);
    let s = OpenRazer::new(Box::new(|_, _| unreachable!()));
    let mut k = s.add(m, "hidraw1", PLACE, Box::new(fake)).unwrap();
    round(&mut k, NOLOCK, Round::All);
    assert!(k.settings().iter().all(|s| !s["needs"].is_null()));
    assert!(problem_text(&k.trouble.as_ref().unwrap().fail).contains("makes no sense"));
}

/// Writes `tools/screenshot/states/razer.json`, and `razer-driver.json` with OpenRazer's kernel
/// module, from what `describe` says for four models.
/// `cargo test -p neorgbd write_screenshot_state -- --ignored`
#[test]
#[ignore]
fn write_screenshot_state() {
    let sys = Sys::new("shot");
    sys.bind(0, "razerkbd");
    for (file, value) in [
        ("key_super", &b"\x01"[..]),
        ("key_alt_tab", b"\x00"),
        ("key_alt_f4", b"\x00"),
        ("tilt_hwheel", b"1\n"),
        ("tilt_repeat", b"33\n"),
        ("tilt_repeat_delay", b"250\n"),
    ] {
        std::fs::write(sys.hid(0).join(file), value).unwrap();
    }
    write_state("razer.json", PLACE);
    write_state("razer-driver.json", &sys.place());
}

fn write_state(file: &str, place: &str) {
    let mut settings = serde_json::Map::new();
    let mut devices = vec![];
    type Raws = &'static [(&'static str, &'static [u8])];
    let picks: [(&str, &str, Raws); 4] = [
        (
            "Basilisk V3 Pro (Wired)",
            "mouse",
            &[
                ("poll_rate", b"1000\n"),
                ("dpi_stages", &[2, 0x03, 0x20, 0x03, 0x20, 0x06, 0x40, 0x06, 0x40, 0x0c, 0x80, 0x0c, 0x80]),
                ("scroll_mode", b"0\n"),
                ("scroll_acceleration", b"1\n"),
                ("scroll_smart_reel", b"0\n"),
                ("charge_level", b"204\n"),
                ("charge_status", b"0\n"),
                ("charge_low_threshold", b"38\n"),
                ("device_idle_time", b"300\n"),
                ("firmware_version", b"v1.2\n"),
                ("device_serial", b"XX0000000000\n"),
            ],
        ),
        (
            "Huntsman V2 Tenkeyless",
            "keyboard",
            &[("poll_rate", b"1000\n"), ("keyswitch_optimization", b"1\n"), ("firmware_version", b"v1.0\n")],
        ),
        ("Naga", "mouse", &[("dpi", b"28:28\n")]),
        (
            "Cobra HyperSpeed",
            "mouse",
            &[("poll_rate", b"1000\n"), ("matrix_brightness", b"255\n"), ("logo_led_brightness", b"128\n")],
        ),
    ];
    for (n, (name, kind, raws)) in picks.iter().enumerate() {
        let m = named(name);
        let (mut k, _) = device(m);
        k.place = place.to_string();
        for (a, b) in raws.iter() {
            if let Some(a) = m.attributes.iter().find(|x| x.name == *a) {
                k.raw.insert(Box::leak(a.name.clone().into_boxed_str()), b.to_vec());
            }
        }
        if n == 2 {
            change(&mut k, "light.logo.effect", &json!("on")).unwrap();
        }
        if n == 3 {
            let s = k.settings();
            let zone = s.iter().find_map(|s| s["id"].as_str()?.strip_suffix(".color")).unwrap().to_string();
            change(&mut k, &format!("{zone}.color"), &json!("#22d3ee")).unwrap();
        }
        let key = format!("{kind}:{:04x}:{:04x}:1-{}", m.vid, m.pid, 10 + n);
        settings.insert(
            key.clone(),
            json!({"name": m.name, "ids": k.ids, "node": format!("hidraw{}", 10 + n), "kind": kind, "error": null,
                   "note": text("Sent to the device and kept there, as far as the device does that. NeoRGB makes a backup before the first change."),
                   "settings": k.settings()}),
        );
        devices.push(json!({"key": key, "kind": kind, "name": m.name, "label": "", "firmware": "", "status": "ok",
                            "error": "", "path": format!("/dev/hidraw{}", 10 + n), "zones": [], "fans": []}));
    }
    let base: Value = serde_json::from_str(include_str!("../../../../../tools/screenshot/states/mouse.json")).unwrap();
    let mut state = base.clone();
    state["devices"] = json!(devices);
    state["settings"] = Value::Object(settings);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/screenshot/states").join(file);
    std::fs::write(path, serde_json::to_string_pretty(&state).unwrap() + "\n").unwrap();
}

/// A USB device in a made-up sysfs: HID interfaces with the driver each has.
struct Sys(std::path::PathBuf);

impl Sys {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("neorgb-razer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("usb1/1-2")).unwrap();
        Sys(d)
    }
    fn hid(&self, i: u32) -> std::path::PathBuf {
        self.0.join(format!("usb1/1-2/1-2:1.{i}/0003:1532:0226.000{i}"))
    }
    fn bind(&self, i: u32, driver: &str) {
        std::fs::create_dir_all(self.hid(i)).unwrap();
        let _ = std::fs::remove_file(self.hid(i).join("driver"));
        std::os::unix::fs::symlink(format!("/sys/bus/hid/drivers/{driver}"), self.hid(i).join("driver")).unwrap();
    }
    fn place(&self) -> String {
        self.hid(0).to_string_lossy().into_owned()
    }
}

impl Drop for Sys {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The modes that were written to the device (class 0, command 4).
fn modes(f: &FakeTransport) -> Vec<u8> {
    f.reports().iter().filter(|r| r.len() > 8 && (r[6], r[7]) == (0x00, 0x04)).map(|r| r[8]).collect()
}

#[test]
fn the_mode_follows_the_kernel_module() {
    let sys = Sys::new("mode");
    (0..3).for_each(|i| sys.bind(i, "hid-generic"));
    let (mut k, fake) = device(named("BlackWidow V3"));
    assert!(k.model.driver_mode);
    k.place = sys.place();
    drive(&mut k, NOLOCK);
    assert_eq!((modes(&fake), k.driven), (vec![], false), "it is in normal mode already");
    let asked = fake.calls().len();
    drive(&mut k, NOLOCK);
    assert_eq!(fake.calls().len(), asked, "nothing changed, nothing sent");
    // only half of the interfaces
    sys.bind(0, "razerkbd");
    drive(&mut k, NOLOCK);
    assert_eq!(modes(&fake), Vec::<u8>::new());
    (1..3).for_each(|i| sys.bind(i, "razerkbd"));
    drive(&mut k, NOLOCK);
    assert_eq!((modes(&fake), k.driven), (vec![3], true));
    // the module took the device again, which put it into normal mode
    fake.answer(0x00, 0x84, &[0, 0]);
    std::thread::sleep(Duration::from_millis(5));
    let keep = sys.hid(1).join("other");
    std::fs::write(keep, "").unwrap(); // so that the new link gets a new number
    sys.bind(1, "razerkbd");
    k.mode_for = None;
    drive(&mut k, NOLOCK);
    assert_eq!(modes(&fake), vec![3, 3]);
    // the module is gone
    (0..3).for_each(|i| sys.bind(i, "hid-generic"));
    drive(&mut k, NOLOCK);
    assert_eq!((modes(&fake), k.driven), (vec![3, 3, 0], false));
}

#[test]
fn the_keys_are_given_back_at_the_end_and_set_again_after_standby() {
    let sys = Sys::new("stop");
    sys.bind(0, "razerkbd");
    let (mut k, fake) = device(named("BlackWidow V3"));
    k.place = sys.place();
    let mut s = OpenRazer::new(Box::new(|_, _| unreachable!()));
    s.devices.push(k);
    s.tend(NOLOCK);
    assert_eq!(modes(&fake), vec![3]);
    fake.answer(0x00, 0x84, &[0, 0]);
    s.tend(NOLOCK);
    assert_eq!(modes(&fake), vec![3]);
    s.woke();
    s.tend(NOLOCK);
    assert_eq!(modes(&fake), vec![3, 3]);
    s.stop(NOLOCK);
    assert_eq!(modes(&fake), vec![3, 3, 0]);
}

#[test]
fn only_models_openrazer_does_it_for_change_their_mode() {
    let sys = Sys::new("models");
    sys.bind(0, "razerkbd");
    let mut n = 0;
    for m in models() {
        let (mut k, fake) = device(m);
        k.place = sys.place();
        drive(&mut k, NOLOCK);
        let expected = m.driver_mode && !module::laptop(m);
        assert_eq!(modes(&fake), if expected { vec![3] } else { vec![] }, "{}", m.name);
        n += usize::from(expected);
    }
    assert!(n > 50);
}

#[test]
fn what_lives_in_the_module_goes_to_its_files() {
    let sys = Sys::new("files");
    (0..3).for_each(|i| sys.bind(i, "razerkbd"));
    let usb = sys.0.join("usb1/1-2").to_string_lossy().into_owned();
    let kbd = named("BlackWidow V3");
    let s = module::settings(kbd, &usb);
    assert_eq!(s.len(), 3);
    assert!(s.iter().all(|s| s["needs"].as_str().is_some_and(|n| n.contains("driver"))), "no files yet");
    assert!(module::change(&usb, "key_super", &json!(true)).is_err());
    // two interfaces send keys, the third takes the commands
    let files: Vec<_> = [0, 1].iter().map(|i| sys.hid(*i).join("key_super")).collect();
    files.iter().for_each(|f| std::fs::write(f, [0]).unwrap());
    let s = module::settings(kbd, &usb);
    assert_eq!((&s[0]["value"], &s[0]["needs"], &s[0]["keep"]), (&json!(false), &Value::Null, &json!(true)));
    module::change(&usb, "key_super", &json!(true)).unwrap();
    assert!(files.iter().all(|f| std::fs::read(f).unwrap() == [1]), "raw bytes, not text");
    assert_eq!(module::settings(kbd, &usb)[0]["value"], true);
    module::change(&usb, "key_super", &json!(false)).unwrap();
    assert!(files.iter().all(|f| std::fs::read(f).unwrap()[0] == 0));
    assert!(!sys.hid(2).join("key_super").exists());
    // the wheel: numbers in text
    let mouse = models().iter().find(|m| m.attribute("tilt_hwheel").is_some()).unwrap();
    std::fs::write(sys.hid(0).join("tilt_hwheel"), "1\n").unwrap();
    std::fs::write(sys.hid(0).join("tilt_repeat"), "33\n").unwrap();
    std::fs::write(sys.hid(0).join("tilt_repeat_delay"), "250\n").unwrap();
    let s = module::settings(mouse, &usb);
    let value = |id: &str| by_id(&s, id).unwrap()["value"].clone();
    assert_eq!(
        [value("tilt_hwheel"), value("tilt_repeat"), value("tilt_repeat_delay")],
        [json!(true), json!(33), json!(250)]
    );
    std::fs::write(sys.hid(0).join("tilt_repeat"), "").unwrap();
    module::change(&usb, "tilt_repeat", &json!(100)).unwrap();
    assert_eq!(std::fs::read(sys.hid(0).join("tilt_repeat")).unwrap(), b"100");
    assert!(module::change(&usb, "tilt_repeat", &json!(5000)).is_err());
    // the laptops' keys are not the module's
    assert!(module::settings(named("Blade 14"), &usb).is_empty());
}

#[test]
fn the_curve_is_only_there_for_presets_that_have_one() {
    let m = model(0x1532, 0x0555).unwrap();
    let (mut k, _) = device(m);
    k.raw.insert("equalizer", vec![1; 10]);
    for (preset, _) in EQ_PRESETS {
        k.raw.insert("equalizer_preset", format!("{preset}\n").into_bytes());
        let s = k.settings();
        assert_eq!(by_id(&s, "eq_preset").unwrap()["value"], json!(preset));
        assert_eq!(by_id(&s, "equalizer").is_some(), !(7..=9).contains(preset), "{preset}");
        // and at once when another one is chosen
        let after = k.after();
        assert!(by_id(after["eq_preset"]["8"].as_array().unwrap(), "equalizer").is_none());
        assert!(by_id(after["eq_preset"]["250"].as_array().unwrap(), "equalizer").is_some());
        assert_eq!(by_id(after["eq_preset"]["250"].as_array().unwrap(), "eq_preset").unwrap()["value"], 250);
    }
}

#[test]
fn the_microphone_stays_on_while_the_wearer_hears_it() {
    let (mut k, _) = device(model(0x1532, 0x0555).unwrap());
    settle(&mut k, None); // it answers
    k.raw.remove("sidetone");
    assert!(!k.wants_mic());
    k.raw.insert("sidetone", b"0\n".to_vec());
    assert!(!k.wants_mic());
    k.raw.insert("sidetone", b"7\n".to_vec());
    assert!(k.wants_mic());
    // switched off or out of reach
    settle(&mut k, Some(Fail::Silent));
    assert!(!k.wants_mic());
}

#[test]
fn the_curve_goes_with_the_headsets_own_equalizer() {
    let (mut k, _) = device(model(0x1532, 0x0555).unwrap());
    k.raw.insert("equalizer", vec![1; 10]);
    k.raw.insert("equalizer_preset", b"255\n".to_vec());
    let s = k.settings();
    assert!(by_id(&s, "own_equalizer").is_none(), "not read: not shown");
    k.own_eq = Some(false);
    let s = k.settings();
    assert_eq!(by_id(&s, "own_equalizer").unwrap()["value"], false);
    assert!(by_id(&s, "equalizer").is_none(), "it would do nothing");
    assert!(by_id(&s, "eq_preset").is_none(), "nor would the presets");
    let after = k.after();
    let on = after["own_equalizer"]["true"].as_array().unwrap();
    assert!(by_id(on, "equalizer").is_some());
    // the switch first, the preset to its right
    let at = |id: &str| on.iter().position(|s| s["id"] == id).unwrap();
    assert_eq!(at("eq_preset"), at("own_equalizer") + 1);
    // choosing a preset turns it on
    let custom = after["eq_preset"]["255"].as_array().unwrap();
    assert_eq!(by_id(custom, "own_equalizer").unwrap()["value"], true);
    assert!(by_id(custom, "equalizer").is_some());
}

/// A headset that answers every question and forgets "off" when its dongle has no power.
#[test]
fn the_headsets_equalizer_stays_off_after_standby() {
    quiet();
    let (own, preset) = (Arc::new(Mutex::new(0u8)), Arc::new(Mutex::new(255u8)));
    let on_air = Arc::new(Mutex::new(true));
    let fake = FakeTransport::new();
    let (o, p, air) = (own.clone(), preset.clone(), on_air.clone());
    fake.respond(move |f| {
        if !*air.lock().unwrap() {
            return vec![];
        }
        let value = match f[10] {
            0x1e => *o.lock().unwrap(),
            0x9e => std::mem::replace(&mut *o.lock().unwrap(), f[13]),
            0x13 => *p.lock().unwrap(),
            _ => 0,
        };
        let mut r = vec![0; 64];
        r[..4].copy_from_slice(&[2, 0x0e, b'P', b'I']);
        r[12..16].copy_from_slice(&[f[10], 1, 1, value]);
        vec![r]
    });
    let mut s = OpenRazer::new(Box::new(|_, _| unreachable!()));
    let m = model(0x1532, 0x0555).unwrap();
    let mut k = s.add(m, "hidraw1", PLACE, Box::new(fake.clone())).unwrap();
    // just plugged in it says nothing yet: nothing is shown as its values, and it is asked again
    *on_air.lock().unwrap() = false;
    round(&mut k, NOLOCK, Round::All);
    assert!(k.raw.is_empty() && k.trouble.is_some(), "{:?}", k.raw);
    *on_air.lock().unwrap() = true;
    round(&mut k, NOLOCK, Round::All);
    assert!(k.trouble.is_none() && k.lost, "what it forgot is set again");
    assert_eq!((k.own_eq, k.renew_eq), (Some(false), false), "{:?}", k.trouble.as_ref().map(|t| &t.fail));
    s.devices.push(k);
    let count = |cmd: u8| {
        let is = |c: &&Call| matches!(c, Call::WriteInterrupt { data, .. } if data[10] == cmd);
        fake.calls().iter().filter(is).count()
    };
    let before = (count(0x9e), count(0x93));
    round(&mut s.devices[0], NOLOCK, Round::Live);
    assert_eq!((count(0x9e), count(0x93)), before, "nothing is written while nothing happened");
    // standby; the headset is not back at once
    *own.lock().unwrap() = 1;
    s.woke();
    *on_air.lock().unwrap() = false;
    round(&mut s.devices[0], NOLOCK, Round::Live);
    assert!(s.devices[0].renew_eq);
    assert!(!s.silent("hidraw1"), "one answer may get lost");
    s.describe("hidraw1");
    round(&mut s.devices[0], NOLOCK, Round::Live);
    assert!(s.silent("hidraw1") && s.updated("hidraw1"));
    *on_air.lock().unwrap() = true;
    round(&mut s.devices[0], NOLOCK, Round::All);
    assert!(!s.silent("hidraw1"));
    assert_eq!((count(0x9e), *own.lock().unwrap()), (before.0 + 1, 0), "at once");
    round(&mut s.devices[0], NOLOCK, Round::Live);
    assert_eq!(count(0x9e), before.0 + 1, "once");
    assert_eq!((*own.lock().unwrap(), s.devices[0].own_eq), (0, Some(false)));
    assert!(count(0x93) > before.1, "the preset is chosen again, only then it is heard");
    assert!(s.chosen("hidraw1").is_empty());
    // just connected it names another preset for a moment: nobody chose that
    s.devices[0].back = Some(Instant::now());
    for p in [7, 255] {
        *preset.lock().unwrap() = p;
        round(&mut s.devices[0], NOLOCK, Round::Live);
        assert_eq!((*own.lock().unwrap(), s.devices[0].own_eq), (0, Some(false)));
    }
    assert!(s.chosen("hidraw1").is_empty());
    // another preset chosen on the headset turns it on, and that is remembered
    s.devices[0].back = Instant::now().checked_sub(PRESET_SETTLED);
    *preset.lock().unwrap() = 8;
    round(&mut s.devices[0], NOLOCK, Round::Live);
    assert_eq!((*own.lock().unwrap(), s.devices[0].own_eq), (1, Some(true)));
    assert_eq!(s.chosen("hidraw1"), [("own_equalizer", json!(true))]);
    assert!(s.chosen("hidraw1").is_empty());
}
