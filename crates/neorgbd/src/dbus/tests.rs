use super::*;
use crate::config::Config;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

const KEY: &str = "headset:1:2:3";

fn eq_entry(gain: f64) -> Value {
    let band = |f: f64, g: f64| json!({"freq": f, "gain": g, "q": 1.0, "filter": "peaking"});
    json!({"name": "Headset", "node": "hidraw1", "kind": "headset", "error": null, "after": null, "settings": [
        {"id": "sidetone", "name": "Sidetone", "type": "number", "value": 1, "min": 0, "max": 10},
        {"id": "parametric_eq", "name": "Equalizer", "type": "parametric_eq", "keep": true, "bands": 2,
         "freq": [20, 20000], "gain": [-12.0, 12.0, 0.5], "q": [0.5, 10.0], "filters": ["peaking", "notch"],
         "value": [band(100.0, gain), band(1000.0, 0.0)]},
        {"id": "equalizer", "name": "Fixed", "type": "equalizer", "bands": ["a", "b"], "min": -6, "max": 6, "step": 1,
         "value": [0, 0]},
    ]})
}

fn shared() -> Arc<Shared> {
    let s = Shared::new(Config::load(std::path::Path::new("/nonexistent")), Default::default());
    s.settings.publish(0, KEY, eq_entry(0.0));
    s
}

fn view(s: &Shared) -> View {
    s.settings.view()
}

#[test]
fn devices_and_settings_are_listed() {
    let v = view(&shared());
    assert_eq!(list_devices(&v), [(KEY.into(), "Headset".into(), "headset".into())]);
    let all: Value = serde_json::from_str(&settings_json(&v, KEY).unwrap()).unwrap();
    assert_eq!(all.as_array().unwrap().len(), 3);
    assert!(matches!(settings_json(&v, "nope"), Err(Error::UnknownDevice(_))));
}

#[test]
fn equalizers_are_found_and_described() {
    let v = view(&shared());
    let list = list_equalizers(&v);
    let ids: Vec<_> = list.iter().map(|e| (e.1.as_str(), e.3.as_str())).collect();
    assert_eq!(ids, [("parametric_eq", "parametric_eq"), ("equalizer", "equalizer")]);
    let eq: Value = serde_json::from_str(&equalizer_json(&v, KEY, "parametric_eq").unwrap()).unwrap();
    assert_eq!(eq["gain"], json!([-12.0, 12.0, 0.5]));
    assert!(matches!(equalizer_json(&v, KEY, "sidetone"), Err(Error::UnknownSetting(_))));
    assert!(matches!(equalizer_json(&v, KEY, "zzz"), Err(Error::UnknownSetting(_))));
}

#[test]
fn requests_become_values() {
    assert_eq!(
        bands_value(&[(100.0, 1.5, 0.7, "peaking".into())]),
        json!([{"freq": 100.0, "gain": 1.5, "q": 0.7, "filter": "peaking"}])
    );
    assert_eq!(gains_value(&[1.0, -2.0]), json!([1.0, -2.0]));
    assert_eq!(set_params("k", "i", json!(3)), json!({"key": "k", "id": "i", "value": 3}));
}

#[test]
fn changes_go_through_the_settings_layer() {
    let s = shared();
    let band = |f: f64, g: f64, filter: &str| (f, g, 1.0, filter.to_string());
    set(
        &s,
        KEY,
        "parametric_eq",
        &["parametric_eq"],
        bands_value(&[band(100.0, 3.0, "peaking"), band(1000.0, 0.0, "notch")]),
    )
    .unwrap();
    assert_eq!(view(&s)[KEY]["settings"][1]["value"][0]["gain"], 3.0);
    // refused the way the app's own call is
    let bad = |v: Value| set(&s, KEY, "parametric_eq", &[], v).unwrap_err();
    assert!(matches!(bad(bands_value(&[band(100.0, 0.0, "peaking")])), Error::InvalidValue(_)));
    assert!(matches!(
        bad(bands_value(&[band(100.0, 99.0, "peaking"), band(1.0, 0.0, "peaking")])),
        Error::InvalidValue(_)
    ));
    assert!(matches!(set(&s, KEY, "equalizer", &["parametric_eq"], json!([0, 0])), Err(Error::UnknownSetting(_))));
    assert!(matches!(set(&s, "nope", "equalizer", &[], json!([0, 0])), Err(Error::UnknownDevice(_))));
    set(&s, KEY, "equalizer", &["equalizer"], gains_value(&[1.0, -1.0])).unwrap();
    assert_eq!(view(&s)[KEY]["settings"][2]["value"], json!([1.0, -1.0]));
    assert!(matches!(set(&s, KEY, "equalizer", &[], json!([9, 0])), Err(Error::InvalidValue(_))));
}

#[test]
fn news_is_found_by_comparing() {
    let (a, b) = (shared(), shared());
    b.settings.publish(0, KEY, eq_entry(2.0));
    let (old, new) = (view(&a), view(&b));
    assert_eq!(changes(&old, &old), (vec![], vec![]));
    assert_eq!(changes(&old, &new), (vec![KEY.to_string()], vec![(KEY.to_string(), "parametric_eq".to_string())]));
    // a device that comes or goes
    assert_eq!(changes(&View::new(), &old).0, [KEY]);
    assert_eq!(changes(&old, &View::new()).0, [KEY]);
    // a change outside the equalizers tells only the device
    let mut c = view(&a);
    c[KEY]["settings"][0]["value"] = json!(5);
    assert_eq!(changes(&old, &c), (vec![KEY.to_string()], vec![]));
}

/// A session bus of our own, if `dbus-daemon` is there.
fn private_bus() -> Option<(std::process::Child, String)> {
    let mut child = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut address = String::new();
    BufReader::new(child.stdout.take()?).read_line(&mut address).ok()?;
    let address = address.trim().to_string();
    if address.is_empty() {
        let _ = child.kill();
        return None;
    }
    Some((child, address))
}

#[test]
fn the_service_answers_on_a_bus() {
    let Some((mut daemon, address)) = private_bus() else {
        eprintln!("skipped: no dbus-daemon");
        return;
    };
    let s = shared();
    let server = {
        let (s, address) = (s.clone(), address.clone());
        std::thread::spawn(move || serve(&s, Builder::address(address.as_str())))
    };
    let client = zbus::blocking::connection::Builder::address(address.as_str()).unwrap().build().unwrap();
    let call = |iface: &str, method: &str, _: &()| client.call_method(Some(NAME), PATH, Some(iface), method, &());
    // wait for the name
    let start = std::time::Instant::now();
    while call(DEVICES, "ListDevices", &()).is_err() {
        assert!(start.elapsed() < Duration::from_secs(10), "the service did not come up");
        std::thread::sleep(Duration::from_millis(50));
    }
    let listed: Vec<(String, String, String)> =
        call(DEVICES, "ListDevices", &()).unwrap().body().deserialize().unwrap();
    assert_eq!(listed[0].0, KEY);
    let eqs: Vec<(String, String, String, String)> =
        call(EQUALIZERS, "List", &()).unwrap().body().deserialize().unwrap();
    assert_eq!(eqs.len(), 2);
    let bands = vec![(100.0f64, 4.0f64, 1.0f64, "peaking".to_string()), (1000.0, 0.0, 1.0, "notch".to_string())];
    client.call_method(Some(NAME), PATH, Some(EQUALIZERS), "SetBands", &(KEY, "parametric_eq", &bands)).unwrap();
    assert_eq!(view(&s)[KEY]["settings"][1]["value"][0]["gain"], 4.0);
    let err = client.call_method(Some(NAME), PATH, Some(DEVICES), "SetSetting", &(KEY, "sidetone", "99")).unwrap_err();
    assert!(err.to_string().contains("org.neorgb.NeoRGB1.Error.InvalidValue"), "{err}");
    let version = client
        .call_method(
            Some("org.freedesktop.DBus.Properties".to_string().as_str()).map(|_| NAME),
            PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(DEVICES, "ApiVersion"),
        )
        .unwrap();
    let v: zbus::zvariant::OwnedValue = version.body().deserialize().unwrap();
    assert_eq!(u32::try_from(v).unwrap(), 1);
    s.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    server.join().unwrap();
    let _ = daemon.kill();
    let _ = daemon.wait();
}

#[test]
fn a_missing_bus_only_costs_the_api() {
    let s = shared();
    // returns at once instead of failing the service
    serve(&s, Builder::address("unix:path=/nonexistent/bus"));
}
