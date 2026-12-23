use super::*;
use crate::{api, config::Config};
use std::sync::Mutex;

const USB: &str = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-10/1-10.1/1-10.1.2";
const KEY: &str = "mouse:aaaa:0001:fk0";

/// (source, setting, value) of every change that reached a fake source.
static LOG: Mutex<Vec<(&'static str, String, Value)>> = Mutex::new(Vec::new());

/// The tests that run sources share the log: one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn logged(source: &str) -> Vec<(String, Value)> {
    LOG.lock().unwrap().iter().filter(|l| l.0 == source).map(|l| (l.1.clone(), l.2.clone())).collect()
}

enum Mode {
    Works,
    Refuses,
    Panics,
}

struct Fake {
    name: &'static str,
    settings: Vec<Value>,
    mode: Mode,
}

impl Source for Fake {
    fn name(&self) -> &'static str {
        self.name
    }
    fn scan(&mut self, _: &watch::Nodes, _: &dyn Fn(&str, &str) -> bool) {
        if matches!(self.mode, Mode::Panics) {
            panic!("a source that fails");
        }
    }
    fn forget(&mut self, _: &str) {}
    fn devices(&self) -> Vec<Found> {
        vec![Found { node: "fk0".into(), ids: "aaaa:0001".into(), name: "Fake".into(), kind: "mouse" }]
    }
    fn describe(&self, _: &str) -> Vec<Value> {
        self.settings.clone()
    }
    fn note(&self) -> Option<&'static str> {
        Some(self.name)
    }
    fn change(&mut self, _: &str, id: &str, value: &Value) -> Result<(), String> {
        LOG.lock().unwrap().push((self.name, id.into(), value.clone()));
        if matches!(self.mode, Mode::Refuses) {
            return Err("The mouse does not take this value".into());
        }
        if let Some(s) = self.settings.iter_mut().find(|s| s["id"] == id) {
            expect(s, value);
        }
        Ok(())
    }
    fn backup(&self, _: &str) -> Value {
        json!({"all": self.name})
    }
}

fn switch(id: &str, on: bool) -> Value {
    json!({"id": id, "name": id, "type": "switch", "value": on})
}

fn fake_a() -> Option<Box<dyn Source>> {
    let dpi = json!({"id": "dpi", "name": "dpi", "type": "number", "min": 0, "max": 10, "step": 1, "value": 5});
    Some(Box::new(Fake { name: "fake-a", settings: vec![dpi, switch("both", true)], mode: Mode::Works }))
}

fn fake_b() -> Option<Box<dyn Source>> {
    let pick =
        json!({"id": "pick", "name": "pick", "type": "choice", "options": [{"value": "x", "name": "X"}], "value": "x"});
    Some(Box::new(Fake { name: "fake-b", settings: vec![switch("both", false), pick], mode: Mode::Works }))
}

fn fake_panics() -> Option<Box<dyn Source>> {
    Some(Box::new(Fake { name: "fake-panic", settings: vec![switch("never", true)], mode: Mode::Panics }))
}

fn fake_none() -> Option<Box<dyn Source>> {
    None
}

fn fake_refuses() -> Option<Box<dyn Source>> {
    Some(Box::new(Fake { name: "fake-refuses", settings: vec![switch("s", false)], mode: Mode::Refuses }))
}

/// One setting of every type.
fn every_type() -> Option<Box<dyn Source>> {
    let step = |dpi: u32, active: bool| json!({"dpi": dpi, "active": active, "enabled": true, "switchable": true});
    let can = json!({"none": true, "button": true, "special": false, "key": true});
    let s = |id: &str, ty: &str, value: Value, more: Value| {
        let mut s = json!({"id": id, "name": id, "type": ty, "value": value});
        s.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        s
    };
    let settings = vec![
        s("switch", "switch", json!(false), json!({})),
        s(
            "choice",
            "choice",
            json!(1),
            json!({"options": [{"value": 1, "name": "One"}, {"value": 2, "name": "Two"}], "unit": "Hz"}),
        ),
        s("number", "number", json!(5), json!({"min": 0, "max": 10, "step": 1})),
        s("color", "color", json!("#000000"), json!({})),
        s("steps", "steps", json!([step(400, true), step(800, false)]), json!({"min": 50, "max": 1000})),
        s("buttons", "buttons", json!([{"action": "none", "can": can}]), json!({"names": ["A"]})),
        s("action", "action", Value::Null, json!({})),
        s(
            "equalizer",
            "equalizer",
            json!([0, 0, 0]),
            json!({"bands": ["a", "b", "c"], "min": -10, "max": 10, "step": 1}),
        ),
        s("info", "info", json!("text"), json!({})),
    ];
    Some(Box::new(Fake { name: "fake-types", settings, mode: Mode::Works }))
}

fn until(what: &str, f: impl Fn() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(10), "waited for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("neorgb-sources-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A service with these sources running, for `test`; they are stopped and waited for after it.
fn with_sources(name: &str, sources: &[Make], test: impl FnOnce(&Arc<Shared>, &Path)) {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    LOG.lock().unwrap().clear();
    let dir = dir(name);
    let shared = Shared::new(Config::load(&dir), Default::default());
    shared.settings.rescan();
    let threads = spawn(&shared, sources);
    test(&shared, &dir);
    shared.stop.store(true, Ordering::Relaxed);
    threads.into_iter().for_each(|t| drop(t.join()));
    std::fs::remove_dir_all(dir).unwrap();
}

fn settings_of(s: &Shared) -> Value {
    api::call(s, "state", &json!({})).unwrap()["settings"].clone()
}

fn ids(entry: &Value) -> Vec<&str> {
    entry["settings"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect()
}

fn set(s: &Shared, id: &str, value: Value) -> Result<Value, String> {
    api::call(s, "set_setting", &json!({"key": KEY, "id": id, "value": value}))
}

#[test]
fn two_sources_make_one_entry() {
    with_sources("merge", &[fake_a, fake_b], |s, _| {
        until("both sources", || settings_of(s)[KEY]["settings"].as_array().is_some_and(|l| l.len() == 3));
        let all = settings_of(s);
        assert_eq!(all.as_object().unwrap().len(), 1);
        // the first source's settings come first and win a setting both have
        assert_eq!(ids(&all[KEY]), ["dpi", "both", "pick"]);
        assert_eq!(all[KEY]["settings"][1]["value"], true);
        assert_eq!(all[KEY]["note"], "fake-a\nfake-b");
        let state = api::call(s, "state", &json!({})).unwrap();
        assert_eq!(state["devices"].as_array().unwrap().iter().filter(|d| d["key"] == KEY).count(), 1);
        // an order goes to the source that owns the setting, and shows at once
        set(s, "both", json!(false)).unwrap();
        set(s, "pick", json!("x")).unwrap();
        assert_eq!(settings_of(s)[KEY]["settings"][1]["value"], false);
        until("the orders", || !logged("fake-a").is_empty() && !logged("fake-b").is_empty());
        assert_eq!(logged("fake-a"), [("both".to_string(), json!(false))]);
        assert_eq!(logged("fake-b"), [("pick".to_string(), json!("x"))]);
        assert!(set(s, "gone", json!(1)).is_err());
    });
}

#[test]
fn the_ranking_decides_and_orders_reach_the_owner() {
    let hub = Hub::default();
    let entry = |settings: Vec<Value>| json!({"name": "D", "ids": "aaaa:0001", "node": "n", "kind": "mouse", "error": null, "settings": settings});
    hub.publish(1, "k", entry(vec![switch("both", false), switch("low", false)]));
    hub.publish(0, "k", entry(vec![switch("both", true)]));
    let view = hub.view();
    assert_eq!(view["k"]["settings"], json!([switch("both", true), switch("low", false)]));
    hub.set("k", "both", &json!(false)).unwrap();
    hub.set("k", "low", &json!(true)).unwrap();
    assert_eq!(hub.take(0).len(), 1);
    assert_eq!(hub.take(1)[0].change, Some(("low".into(), json!(true))));
    assert!(hub.take(1).is_empty());
    // reading again reaches every source that has the device
    hub.reload("k").unwrap();
    assert_eq!((hub.take(0).len(), hub.take(1).len()), (1, 1));
    assert!(hub.reload("other").is_err());
}

#[test]
fn a_failing_source_leaves_the_others_working() {
    with_sources("failing", &[fake_panics, fake_none, fake_a], |s, _| {
        until("the working source", || settings_of(s)[KEY].is_object());
        assert_eq!(ids(&settings_of(s)[KEY]), ["dpi", "both"]);
        set(s, "dpi", json!(7)).unwrap();
        until("the order", || !logged("fake-a").is_empty());
        assert_eq!(logged("fake-a")[0], ("dpi".to_string(), json!(7)));
        until("the new value", || settings_of(s)[KEY]["settings"][0]["value"] == 7);
    });
}

#[test]
fn a_refused_change_brings_the_real_value_back() {
    with_sources("refused", &[fake_refuses], |s, dir| {
        until("the source", || settings_of(s)[KEY].is_object());
        set(s, "s", json!(true)).unwrap();
        assert_eq!(settings_of(s)[KEY]["settings"][0]["value"], true);
        until("the error", || settings_of(s)[KEY]["error"].is_string());
        let all = settings_of(s);
        assert_eq!(
            (&all[KEY]["settings"][0]["value"], &all[KEY]["error"]),
            (&json!(false), &json!("The mouse does not take this value"))
        );
        // the backup was made before the change
        assert!(dir.join("backup/mouse-aaaa-0001-fk0.json").exists());
        // the next change clears the error again
        set(s, "s", json!(false)).unwrap();
        assert_eq!(settings_of(s)[KEY]["error"], Value::Null);
    });
}

#[test]
fn every_type_passes_through_state_and_set_setting() {
    with_sources("types", &[every_type], |s, dir| {
        until("the source", || settings_of(s)[KEY].is_object());
        let types: Vec<_> =
            settings_of(s)[KEY]["settings"].as_array().unwrap().iter().map(|s| s["type"].clone()).collect();
        let want = ["switch", "choice", "number", "color", "steps", "buttons", "action", "equalizer", "info"];
        assert_eq!(types, want);
        // a backup of an earlier run stays as it is
        std::fs::create_dir_all(dir.join("backup")).unwrap();
        std::fs::write(dir.join("backup/mouse-aaaa-0001-fk0.json"), "old").unwrap();
        let good = [
            ("switch", json!(true)),
            ("choice", json!(2)),
            ("number", json!(7)),
            ("color", json!("#102030")),
            ("steps", json!({"index": 1, "dpi": 900, "active": true})),
            ("buttons", json!({"index": 0, "action": "key:113"})),
            ("action", Value::Null),
            ("equalizer", json!([1, 2, 3])),
        ];
        for (id, value) in &good {
            set(s, id, value.clone()).unwrap();
        }
        let now = settings_of(s)[KEY]["settings"].clone();
        let value = |id: &str| now.as_array().unwrap().iter().find(|s| s["id"] == id).unwrap()["value"].clone();
        assert_eq!(value("switch"), true);
        assert_eq!(value("steps")[1], json!({"dpi": 900, "active": true, "enabled": true, "switchable": true}));
        assert_eq!(value("steps")[0]["active"], false);
        assert_eq!(value("buttons")[0]["action"], "key:113");
        assert_eq!(value("equalizer"), json!([1, 2, 3]));
        until("every order", || logged("fake-types").len() == good.len());
        // the device confirms: still the new values after the read-back
        until("the read-back", || settings_of(s)[KEY]["settings"][2]["value"] == 7);
        assert_eq!(settings_of(s)[KEY]["settings"][4]["value"][1]["dpi"], 900);
        assert_eq!(std::fs::read_to_string(dir.join("backup/mouse-aaaa-0001-fk0.json")).unwrap(), "old");
        assert!(set(s, "info", json!("x")).is_err());
    });
}

#[test]
fn the_backup_is_written_before_the_first_change() {
    with_sources("backup", &[fake_a], |s, dir| {
        until("the source", || settings_of(s)[KEY].is_object());
        assert!(!dir.join("backup").exists());
        set(s, "dpi", json!(1)).unwrap();
        until("the order", || !logged("fake-a").is_empty());
        let text = std::fs::read_to_string(dir.join("backup/mouse-aaaa-0001-fk0.json")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), json!({"all": "fake-a"}));
    });
}

#[test]
fn another_profile_shows_its_own_values_at_once() {
    let hub = Hub::default();
    let of = |profile: u32, on: bool| {
        let options = json!([{"value": 0, "name": "1"}, {"value": 1, "name": "2"}]);
        json!([{"id": "profile", "type": "choice", "value": profile, "options": options}, switch("s", on)])
    };
    hub.publish(0, "k", json!({"settings": of(0, false), "after": {"profile": {"0": of(0, false), "1": of(1, true)}}}));
    hub.set("k", "profile", &json!(1)).unwrap();
    let view = hub.view();
    assert_eq!(view["k"]["settings"], of(1, true));
    assert!(view["k"]["after"].is_null(), "not for the app");
    hub.set("k", "profile", &json!(0)).unwrap();
    assert_eq!(hub.view()["k"]["settings"], of(0, false));
}

#[test]
fn what_follows_a_failed_change_is_dropped() {
    with_sources("dropped", &[fake_refuses], |s, _| {
        until("the source", || settings_of(s)[KEY].is_object());
        let change = |id: &str, on: bool| Order { rank: 0, key: KEY.into(), change: Some((id.into(), json!(on))) };
        s.settings.orders.lock().unwrap().extend([change("s", true), change("t", false)]);
        until("the error", || settings_of(s)[KEY]["error"].is_string());
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(logged("fake-refuses"), [("s".to_string(), json!(true))]);
    });
}

fn fake_follows() -> Option<Box<dyn Source>> {
    let preset =
        json!({"id": "preset", "name": "p", "type": "choice", "options": [{"value": 1}, {"value": 2}], "value": 1});
    let curve = json!({"id": "curve", "name": "c", "type": "equalizer", "bands": ["a"], "min": -5, "max": 5, "value": [3],
                       "follows": "preset"});
    Some(Box::new(Fake { name: "fake-follows", settings: vec![preset, curve], mode: Mode::Works }))
}

#[test]
fn a_curve_is_learned_and_shown_at_once_with_its_preset() {
    with_sources("follows", &[fake_follows], |s, _| {
        until("the source", || settings_of(s)[KEY].is_object());
        assert_eq!(s.cfg.lock().unwrap().device(KEY)["learned"], json!({"curve": {"1": [3]}}));
        assert!(settings_of(s)[KEY]["learned"].is_null(), "not for the app");
    });
    let hub = Hub::default();
    let mut settings = fake_follows().unwrap().describe("");
    let learned = json!({"curve": {"1": [3], "2": [-4]}});
    hub.publish(0, "k", json!({"settings": settings, "learned": learned}));
    hub.set("k", "preset", &json!(2)).unwrap();
    settings[0]["value"] = json!(2);
    settings[1]["value"] = json!([-4]);
    assert_eq!(hub.view()["k"]["settings"], json!(settings));
}

#[test]
fn only_the_newest_whole_value_of_a_setting_goes_out() {
    let hub = Hub::default();
    let o = |id: &str, v: Value| Order { rank: 0, key: KEY.into(), change: Some((id.into(), v)) };
    hub.orders.lock().unwrap().extend([
        o("eq", json!([1])),
        o("dpi", json!({"index": 0, "dpi": 400})),
        o("eq", json!([2])),
        o("dpi", json!({"index": 1, "dpi": 800})),
        o("eq", json!([3])),
    ]);
    let left: Vec<_> = hub.take(0).into_iter().map(|o| o.change.unwrap()).collect();
    assert_eq!(
        left,
        [
            ("dpi".into(), json!({"index": 0, "dpi": 400})),
            ("dpi".into(), json!({"index": 1, "dpi": 800})),
            ("eq".into(), json!([3])),
        ]
    );
}

#[test]
fn values_are_checked_before_a_source_sees_them() {
    let hub = Hub::default();
    let t = |ty: &str, value: Value, more: Value| {
        let mut s = json!({"id": ty, "name": ty, "type": ty, "value": value});
        s.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        s
    };
    let step = json!({"dpi": 400, "active": true, "enabled": true, "switchable": true});
    let list = vec![
        t("switch", json!(false), json!({})),
        t("choice", json!(1), json!({"options": [{"value": 1, "name": "a"}]})),
        t("number", json!(1), json!({"min": 0, "max": 10})),
        t("color", json!("#000000"), json!({})),
        t("steps", json!([step]), json!({"min": 50, "max": 1000})),
        t("buttons", json!([{"action": "none", "can": {}}]), json!({"names": []})),
        t("action", Value::Null, json!({})),
        t("equalizer", json!([0, 0]), json!({"bands": ["a", "b"], "min": 0, "max": 5})),
        t("info", json!(1), json!({})),
        t(
            "parametric_eq",
            json!([{"freq": 100, "gain": 0, "q": 1, "filter": "peaking"}, {"freq": 1000, "gain": 0, "q": 1, "filter": "notch"}]),
            json!({"bands": 2, "freq": [20, 20000], "gain": [-12, 12, 0.5], "q": [0.5, 10], "filters": ["peaking", "notch"]}),
        ),
        json!({"id": "future", "name": "f", "type": "hologram", "value": 1}),
        {
            let mut s = t("switch", json!(false), json!({"needs": "Switch the mouse on first"}));
            s["id"] = json!("blocked");
            s
        },
    ];
    hub.publish(0, "k", json!({"name": "D", "node": "n", "kind": "mouse", "error": null, "settings": list}));
    let band = |f: i32, g: i32, filter: &str| json!({"freq": f, "gain": g, "q": 1, "filter": filter});
    let bad: [(&str, Value); 24] = [
        ("switch", json!("on")),
        ("choice", json!(2)),
        ("number", json!(11)),
        ("number", json!("5")),
        ("color", json!("red")),
        ("color", json!("#12345")),
        ("steps", json!({"index": 1, "dpi": 500})),
        ("steps", json!({"index": 0})),
        ("steps", json!({"index": 0, "dpi": 5000})),
        ("buttons", json!({"index": 0, "action": ""})),
        ("buttons", json!({"index": 2, "action": "none"})),
        ("action", json!(1)),
        ("equalizer", json!([1])),
        ("equalizer", json!([1, 9])),
        ("parametric_eq", json!([band(100, 0, "peaking")])),
        ("parametric_eq", json!([band(100, 0, "peaking"), band(10, 0, "peaking")])),
        ("parametric_eq", json!([band(100, 0, "peaking"), band(100, 13, "peaking")])),
        ("parametric_eq", json!([band(100, 0, "peaking"), band(100, 0, "lowpass")])),
        ("parametric_eq", json!([band(100, 0, "peaking"), json!(3)])),
        ("parametric_eq", json!([1, 2])),
        ("parametric_eq", json!({})),
        ("info", json!(2)),
        ("future", json!(1)),
        ("blocked", json!(true)),
    ];
    for (id, value) in bad {
        assert!(hub.set("k", id, &value).is_err(), "{id} {value}");
    }
    let eq = &hub.view()["k"]["settings"][9];
    assert_eq!(eq["id"], "parametric_eq");
    assert!(validate(eq, &json!([band(20, -12, "peaking"), band(20000, 12, "notch")])).is_ok());
    assert_eq!(hub.set("k", "blocked", &json!(true)), Err("Switch the mouse on first".into()));
    assert_eq!(hub.set("k", "nope", &json!(1)), Err("There is no such setting".into()));
    assert_eq!(hub.set("zz", "switch", &json!(true)), Err("The settings of this device have not been read yet".into()));
    assert!(hub.take(0).is_empty(), "nothing refused reaches a source");
    assert_eq!(hub.view()["k"]["settings"][0]["value"], false);
    hub.set("k", "switch", &json!(true)).unwrap();
    assert_eq!(hub.take(0).len(), 1);
}

#[test]
fn interfaces_of_one_receiver_belong_together() {
    assert_eq!(usb_device(&format!("{USB}/1-10.1.2:1.2/0003:1E7D:2CB6.0016")), USB);
    assert_eq!(usb_device(&format!("{USB}/1-10.1.2:1.0/0003:1E7D:2CB6.0014")), USB);
    let bluetooth = "/sys/devices/virtual/misc/uhid/0005:046D:B023.0007";
    assert_eq!(usb_device(bluetooth), bluetooth);
}

#[test]
fn shares_the_key_with_the_light() {
    let node = |i: u32| (format!("{USB}/1-10.1.2:1.{i}/0003:1E7D:2CB6.001{i}"), "0003:00001E7D:00002CB6".into());
    let nodes: watch::Nodes = [("hidraw13".to_string(), node(0)), ("hidraw17".to_string(), node(2))].into();
    let orgb = [json!({"key": "orgb:Kone", "path": "HID: /dev/hidraw17"})];
    assert_eq!(key("hidraw13", "mouse", "1e7d:2cb6", &nodes, &orgb), "orgb:Kone");
    assert_eq!(key("hidraw13", "mouse", "1e7d:2cb6", &nodes, &[]), "mouse:1e7d:2cb6:1-10.1.2");
    assert_eq!(key("hidraw99", "mouse", "0001:0002", &nodes, &orgb), "mouse:0001:0002:hidraw99");
    assert_eq!(hid_ids(&nodes, "hidraw13"), "1e7d:2cb6");
    // one of several devices behind the same node
    assert_eq!(hid_ids(&nodes, "hidraw13:2:b034"), "1e7d:b034");
    assert_eq!(key("hidraw13:2:b034", "mouse", "1e7d:b034", &nodes, &[]), "mouse:1e7d:b034:1-10.1.2");
}

#[test]
fn changes_show_at_once() {
    let step = |dpi: u32, active: bool| json!({"dpi": dpi, "active": active, "enabled": true});
    let mut dpi = json!({"type": "steps", "value": [step(400, true), step(800, false)]});
    expect(&mut dpi, &json!({"index": 1, "dpi": 1200, "active": true}));
    assert_eq!(dpi["value"], json!([step(400, false), step(1200, true)]));
    expect(&mut dpi, &json!({"index": 0, "enabled": false}));
    assert_eq!(dpi["value"][0]["enabled"], false);
    let mut buttons = json!({"type": "buttons", "value": [{"action": "button:1"}]});
    expect(&mut buttons, &json!({"index": 0, "action": "key:113"}));
    assert_eq!(buttons["value"][0]["action"], "key:113");
    expect(&mut buttons, &json!({"index": 9, "action": "none"})); // nothing there: nothing happens
    let mut rate = json!({"type": "choice", "value": 1000});
    expect(&mut rate, &json!(500));
    assert_eq!(rate["value"], 500);
}

#[test]
fn only_devices_without_a_light_are_added() {
    let hub = Hub::default();
    let entry = |name: &str| json!({"name": name, "node": "hidraw1", "kind": "mouse", "settings": []});
    hub.publish(0, "a", entry("A"));
    hub.publish(0, "b", entry("B"));
    let more = hub.devices(&[json!({"key": "a"})]);
    assert_eq!((more.len(), &more[0]["name"], &more[0]["kind"]), (1, &json!("B"), &json!("mouse")));
}

#[test]
fn a_ended_source_takes_back_what_it_published() {
    let shared = Shared::new(Config::load(Path::new("/nonexistent")), Default::default());
    shared.settings.publish(3, "k", json!({"settings": []}));
    drop(Retract(&shared, 3));
    assert!(shared.settings.view().is_empty());
}

fn fake_keeps() -> Option<Box<dyn Source>> {
    let mut kept = switch("kept", false);
    kept["keep"] = json!(true);
    Some(Box::new(Fake { name: "fake-keeps", settings: vec![kept, switch("stored", false)], mode: Mode::Works }))
}

#[test]
fn what_the_device_does_not_store_is_set_again() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    LOG.lock().unwrap().clear();
    let dir = dir("keeps");
    let shared = Shared::new(Config::load(&dir), Default::default());
    let source = || {
        shared.stop.store(false, Ordering::Relaxed);
        let threads = spawn(&shared, &[fake_keeps]);
        shared.settings.rescan();
        until("the device", || settings_of(&shared)[KEY].is_object());
        threads
    };
    let end = |threads: Vec<std::thread::JoinHandle<()>>| {
        shared.stop.store(true, Ordering::Relaxed);
        threads.into_iter().for_each(|t| drop(t.join()));
    };
    let t = source();
    assert!(logged("fake-keeps").is_empty(), "nothing was chosen yet");
    set(&shared, "kept", json!(true)).unwrap();
    set(&shared, "stored", json!(true)).unwrap();
    until("the changes", || logged("fake-keeps").len() == 2);
    until("the note", || shared.cfg.lock().unwrap().device(KEY)["settings"] == json!({"kept": true}));
    end(t);
    // the service starts again, the device has forgotten it
    LOG.lock().unwrap().clear();
    let t = source();
    until("it is set again", || logged("fake-keeps") == [("kept".to_string(), json!(true))]);
    until("the app sees it", || settings_of(&shared)[KEY]["settings"][0]["value"] == true);
    shared.settings.rescan();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(logged("fake-keeps").len(), 1, "once is enough");
    end(t);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_setting_another_source_has_under_another_name_is_left_out() {
    let hub = Hub::default();
    let mut dpi = switch("dpi-old", true);
    dpi["unless"] = json!("dpi");
    hub.publish(1, "k", json!({"settings": [dpi, switch("wheel", true)]}));
    assert_eq!(ids(&hub.view()["k"]), ["dpi-old", "wheel"]);
    hub.publish(0, "k", json!({"settings": [switch("dpi", true)]}));
    assert_eq!(ids(&hub.view()["k"]), ["dpi", "wheel"]);
}

/// Forgets what was set each time `AWAY` is true, without a change in what it says.
struct Forgetful(Fake);

static AWAY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Source for Forgetful {
    fn name(&self) -> &'static str {
        self.0.name
    }
    fn scan(&mut self, _: &watch::Nodes, _: &dyn Fn(&str, &str) -> bool) {}
    fn follow(&mut self, _: Usb) -> bool {
        AWAY.load(Ordering::Relaxed)
    }
    fn lost(&mut self, _: &str) -> Lost {
        if AWAY.swap(false, Ordering::Relaxed) { Lost::All } else { Lost::Nothing }
    }
    fn forget(&mut self, _: &str) {}
    fn devices(&self) -> Vec<Found> {
        self.0.devices()
    }
    fn describe(&self, node: &str) -> Vec<Value> {
        self.0.describe(node)
    }
    fn change(&mut self, node: &str, id: &str, value: &Value) -> Result<(), String> {
        self.0.change(node, id, value)
    }
    fn backup(&self, node: &str) -> Value {
        self.0.backup(node)
    }
}

fn fake_forgets() -> Option<Box<dyn Source>> {
    let kept = |id: &str| {
        let mut s = switch(id, false);
        s["keep"] = json!(true);
        s
    };
    let settings = vec![kept("wheel"), kept("untouched"), switch("stored", false)];
    Some(Box::new(Forgetful(Fake { name: "fake-forgets", settings, mode: Mode::Works })))
}

#[test]
fn a_device_that_was_away_gets_what_the_user_chose_again() {
    with_sources("forgets", &[fake_forgets], |s, _| {
        until("the device", || settings_of(s)[KEY].is_object());
        set(s, "wheel", json!(true)).unwrap();
        set(s, "stored", json!(true)).unwrap();
        until("the changes", || logged("fake-forgets").len() == 2);
        until("the note", || s.cfg.lock().unwrap().device(KEY)["settings"] == json!({"wheel": true}));
        AWAY.store(true, Ordering::Relaxed);
        until("it is set again", || logged("fake-forgets").len() == 3);
        assert_eq!(logged("fake-forgets")[2], ("wheel".to_string(), json!(true)));
    });
}

#[test]
fn a_plugged_in_device_is_noticed_once_it_is_complete() {
    let mut p = Plugs::new(vec![1]);
    assert!(!p.changed(vec![1]));
    assert!(!p.changed(vec![1, 2]), "more may follow");
    assert!(!p.changed(vec![1, 2, 3]));
    assert!(p.changed(vec![1, 2, 3]));
    assert!(!p.changed(vec![1, 2, 3]), "once");
    // out and in again between two looks is nothing to miss: the numbers differ
    assert!(!p.changed(vec![1, 4]));
    assert!(p.changed(vec![1, 4]));
}
