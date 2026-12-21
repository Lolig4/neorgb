use super::*;

const WIRELESS: u32 = (1 << cap::SIDETONE)
    | (1 << cap::BATTERY_STATUS)
    | (1 << cap::LIGHTS)
    | (1 << cap::CHATMIX_STATUS)
    | (1 << cap::PARAMETRIC_EQUALIZER)
    | (1 << cap::NOISE_FILTER)
    | (1 << cap::HEADSET_VOLUME);

fn parametric() -> ParametricInfo {
    ParametricInfo {
        bands: 5,
        gain_base: 0.0,
        gain_step: 0.5,
        gain_min: -12.0,
        gain_max: 12.0,
        q_min: 0.5,
        q_max: 10.0,
        freq_min: 20,
        freq_max: 20000,
        filter_types: 0b111,
    }
}

/// What the field report says of the Astro A50 Gen 5: only the headset volume can be read.
fn a50() -> Layout {
    Layout {
        caps: WIRELESS,
        readable: 1 << cap::HEADSET_VOLUME,
        sidetone: SidetoneMode::Levels,
        presets: vec![],
        eq: None,
        para: Some(parametric()),
    }
}

fn plain(caps: &[u32]) -> Layout {
    Layout {
        caps: caps.iter().fold(0, |m, c| m | (1 << c)),
        readable: 0,
        sidetone: SidetoneMode::Unknown,
        presets: vec![],
        eq: None,
        para: None,
    }
}

fn get<'a>(list: &'a [Value], id: &str) -> &'a Value {
    list.iter().find(|s| s["id"] == id).unwrap_or_else(|| panic!("no {id} in {list:?}"))
}

fn ids(list: &[Value]) -> Vec<&str> {
    list.iter().map(|s| s["id"].as_str().unwrap()).collect()
}

fn battery(percent: Option<u8>, charging: bool) -> Battery {
    Battery { percent, charging, available: true }
}

#[test]
fn only_what_the_headset_can_do_is_offered() {
    let list = settings(&a50(), &State::default());
    assert_eq!(ids(&list), ["sidetone", "volume", "eq_enabled", "parametric_eq", "noise_filter", "lights"]);
    assert!(settings(&plain(&[]), &State::default()).is_empty());
}

#[test]
fn what_cannot_be_read_is_kept_and_what_can_is_not() {
    let list = settings(&a50(), &State::default());
    for id in ["sidetone", "eq_enabled", "parametric_eq", "noise_filter", "lights"] {
        assert_eq!(get(&list, id)["keep"], true, "{id}");
    }
    assert!(get(&list, "volume")["keep"].is_null());
    // and when sidetone is readable, it is not kept
    let mut l = a50();
    l.readable |= 1 << cap::SIDETONE;
    assert!(get(&settings(&l, &State::default()), "sidetone")["keep"].is_null());
}

#[test]
fn battery_and_chat_mix_are_info_and_the_battery_has_the_ids_the_app_looks_for() {
    let mut s = State::default();
    // nothing read yet: no battery shown
    assert!(!ids(&settings(&a50(), &s)).contains(&"battery"));
    s.absorb(Update::Battery(battery(Some(62), true)));
    s.absorb(Update::ChatMix(ChatMix { level: 64, game_percent: 50, chat_percent: 50 }));
    let list = settings(&a50(), &s);
    assert_eq!(
        (get(&list, "battery")["type"].clone(), get(&list, "battery")["value"].clone()),
        (json!("info"), json!(62))
    );
    assert_eq!(get(&list, "charging")["value"], "Yes");
    assert_eq!(get(&list, "chatmix")["type"], "info");
    assert_eq!(get(&list, "chatmix")["value"], "50 / 50");
    // the daemon's battery list reads the number under "battery" and "Yes" under "charging"
    // a headset that does not say its charge, and one that is switched off
    s.absorb(Update::Battery(battery(None, true)));
    let list = settings(&a50(), &s);
    assert!(!ids(&list).contains(&"battery"));
    assert_eq!(get(&list, "charging")["value"], "Yes");
    s.absorb(Update::Battery(Battery { percent: None, charging: false, available: false }));
    assert!(!ids(&settings(&a50(), &s)).contains(&"charging"));
}

#[test]
fn reads_follow_the_readable_capabilities() {
    assert_eq!(reads(&a50()), [Read::Battery, Read::ChatMix, Read::Volume]);
    let mut l = a50();
    l.caps |= 1 << cap::EQUALIZER_PRESET | 1 << cap::MICROPHONE_MUTE_STATUS;
    l.readable |= 1 << cap::EQUALIZER_PRESET | 1 << cap::SIDETONE;
    assert_eq!(reads(&l), [Read::Battery, Read::ChatMix, Read::MicMuted, Read::Sidetone, Read::Volume, Read::Preset]);
}

#[test]
fn the_parametric_equalizer_has_its_own_type() {
    let p = parametric();
    let list = settings(&a50(), &State::default());
    let eq = get(&list, "parametric_eq");
    assert_eq!(
        (eq["type"].clone(), eq["keep"].clone(), eq["bands"].clone()),
        (json!("parametric_eq"), json!(true), json!(5))
    );
    assert_eq!(eq["freq"], json!([20, 20000]));
    assert_eq!(eq["gain"], json!([-12.0, 12.0, 0.5]));
    assert_eq!(eq["q"], json!([0.5, 10.0]));
    assert_eq!(eq["filters"], json!(["low_shelf", "lowpass", "peaking"]));
    let value = eq["value"].as_array().unwrap();
    assert_eq!(value.len(), 5);
    let freqs: Vec<f64> = value.iter().map(|b| b["freq"].as_f64().unwrap()).collect();
    assert!(freqs.windows(2).all(|w| w[0] < w[1]) && freqs.iter().all(|f| (20.0..=20000.0).contains(f)));
    assert!(value.iter().all(|b| b["gain"] == 0.0 && b["q"] == 0.707 && b["filter"] == "peaking"));
    // the app's own check accepts what it sends, and nothing else
    assert!(crate::sources::validate(eq, &eq["value"]).is_ok());
    let with = |f: &dyn Fn(&mut Value)| {
        let mut v = eq["value"].clone();
        f(&mut v[1]);
        crate::sources::validate(eq, &v).is_ok()
    };
    assert!(with(&|b| b["gain"] = json!(12.0)));
    assert!(!with(&|b| b["gain"] = json!(13.0)));
    assert!(!with(&|b| b["freq"] = json!(10)));
    assert!(!with(&|b| b["q"] = json!(0.1)));
    assert!(!with(&|b| b["filter"] = json!("notch")));
    assert!(!with(&|b| b["filter"] = json!(1)));
    assert!(!with(&|b| *b = Value::Null));
    assert!(crate::sources::validate(eq, &json!([])).is_err());
    assert!(crate::sources::validate(eq, &json!([0.0, 0.0, 0.0, 0.0, 0.0])).is_err());
    // a headset without a peaking filter gets the first type it has; one that says nothing, peaking
    let mut q = p;
    q.filter_types = 1 << hsc::filter::HIGH_SHELF | 1 << hsc::filter::NOTCH;
    assert_eq!(default_bands(&q)[0]["filter"], "high_shelf");
    q.filter_types = 0;
    assert_eq!(filter_names(&q), ["peaking"]);
    // Q and gain are pulled into the range
    q.q_min = 1.0;
    q.gain_min = 1.0;
    assert_eq!((default_bands(&q)[0]["q"].clone(), default_bands(&q)[0]["gain"].clone()), (json!(1.0), json!(1.0)));
}

#[test]
fn changes_become_the_matching_call() {
    let l = a50();
    let s = State::default();
    let p = |id: &str, v: Value| plan(&l, &s, id, &v);
    assert_eq!(p("sidetone", json!(40)), Ok(Action::Sidetone(40)));
    assert_eq!(p("volume", json!(97)), Ok(Action::HeadsetVolume(97)));
    assert_eq!(p("noise_filter", json!(2)), Ok(Action::NoiseFilter(2)));
    assert_eq!(p("lights", json!(true)), Ok(Action::Lights(true)));
    let band = |f: f64, g: f64| json!({"freq": f, "gain": g, "q": 1.0, "filter": "low_shelf"});
    let v = json!([band(100.0, 1.0), band(200.0, 2.0), band(400.0, 3.0), band(800.0, 4.0), band(16000.0, -5.0)]);
    let Ok(Action::Parametric(b)) = p("parametric_eq", v) else { panic!() };
    assert_eq!(b.iter().map(|b| b.gain).collect::<Vec<_>>(), [1.0, 2.0, 3.0, 4.0, -5.0]);
    assert_eq!(b.iter().map(|b| b.frequency).collect::<Vec<_>>(), [100.0, 200.0, 400.0, 800.0, 16000.0]);
    assert!(b.iter().all(|b| b.kind == hsc::filter::LOW_SHELF && b.q_factor == 1.0));
    // gains snap to the step
    let v = json!([band(100.0, 1.2), band(1.0 + 199.0, 0.0), band(400.0, 0.0), band(800.0, 0.0), band(900.0, 0.0)]);
    let Ok(Action::Parametric(b)) = p("parametric_eq", v) else { panic!() };
    assert_eq!(b[0].gain, 1.0);
}

#[test]
fn the_equalizer_switched_off_sends_no_gain_and_keeps_the_curve() {
    let l = a50();
    let band = |f: f64, g: f64| json!({"freq": f, "gain": g, "q": 2.0, "filter": "peaking"});
    let curve = json!([band(100.0, 6.0), band(200.0, -3.0), band(400.0, 1.0), band(800.0, 0.0), band(1600.0, 2.0)]);
    let gains = |a: Result<Action, String>| match a {
        Ok(Action::Parametric(b)) => b.iter().map(|b| (b.frequency, b.gain, b.q_factor)).collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    let mut s = State::default();
    s.values.insert("parametric_eq".into(), curve.clone());
    // off: the same bands, no gain
    let off = gains(plan(&l, &s, "eq_enabled", &json!(false)));
    assert_eq!(off, [(100.0, 0.0, 2.0), (200.0, 0.0, 2.0), (400.0, 0.0, 2.0), (800.0, 0.0, 2.0), (1600.0, 0.0, 2.0)]);
    remember(&l, &mut s, "eq_enabled", &json!(false));
    // a curve set while off is kept but not heard
    assert!(gains(plan(&l, &s, "parametric_eq", &curve)).iter().all(|b| b.1 == 0.0));
    let list = settings(&l, &s);
    assert_eq!(
        (get(&list, "eq_enabled")["value"].clone(), get(&list, "parametric_eq")["on"].clone()),
        (json!(false), json!(false))
    );
    assert_eq!(get(&list, "parametric_eq")["value"], curve);
    // on again: the curve comes back
    let on = gains(plan(&l, &s, "eq_enabled", &json!(true)));
    assert_eq!(on.iter().map(|b| b.1).collect::<Vec<_>>(), [6.0, -3.0, 1.0, 0.0, 2.0]);
    // the switch belongs to the curve, which knows its way back to the start
    let eq = get(&list, "parametric_eq");
    assert_eq!(
        (get(&list, "eq_enabled")["part_of"].clone(), eq["toggle"].clone()),
        (json!("parametric_eq"), json!("eq_enabled"))
    );
    assert_eq!(eq["default"], json!(default_bands(&parametric())));
}

#[test]
fn what_the_headset_does_not_have_or_does_not_take_is_refused() {
    let l = a50();
    let s = State::default();
    let no = |id: &str, v: Value| plan(&l, &s, id, &v).unwrap_err();
    assert_eq!(no("voice_prompts", json!(true)), "There is no such setting");
    assert_eq!(no("nonsense", json!(1)), "There is no such setting");
    assert_eq!(no("sidetone", json!(129)), "The value does not fit this setting");
    assert_eq!(no("sidetone", json!(-1)), "The value does not fit this setting");
    assert_eq!(no("noise_filter", json!(3)), "The value does not fit this setting");
    assert_eq!(no("lights", json!(1)), "The value does not fit this setting");
    let band = |f: f64, g: f64, filter: &str| json!({"freq": f, "gain": g, "q": 1.0, "filter": filter});
    let five = |b: Value| {
        json!([
            b,
            band(100.0, 0.0, "peaking"),
            band(100.0, 0.0, "peaking"),
            band(100.0, 0.0, "peaking"),
            band(100.0, 0.0, "peaking")
        ])
    };
    let fits = "The value does not fit this setting";
    assert_eq!(no("parametric_eq", json!([band(100.0, 0.0, "peaking")])), fits);
    assert_eq!(no("parametric_eq", json!([0.0, 0.0, 0.0, 0.0, 0.0])), fits);
    assert_eq!(no("parametric_eq", five(band(100.0, 13.0, "peaking"))), fits);
    assert_eq!(no("parametric_eq", five(band(10.0, 0.0, "peaking"))), fits);
    assert_eq!(no("parametric_eq", five(band(100.0, 0.0, "highpass"))), fits);
    assert_eq!(no("parametric_eq", five(band(100.0, 0.0, "bogus"))), fits);
}

#[test]
fn sidetone_that_only_switches_is_a_switch() {
    let mut l = plain(&[cap::SIDETONE]);
    l.sidetone = SidetoneMode::OnOff;
    let list = settings(&l, &State::default());
    assert_eq!(get(&list, "sidetone")["type"], "switch");
    assert_eq!(plan(&l, &State::default(), "sidetone", &json!(true)), Ok(Action::Sidetone(128)));
    assert_eq!(plan(&l, &State::default(), "sidetone", &json!(false)), Ok(Action::Sidetone(0)));
    // with levels it is a number
    l.sidetone = SidetoneMode::Levels;
    assert_eq!(get(&settings(&l, &State::default()), "sidetone")["type"], "number");
}

#[test]
fn light_colour_is_a_colour_and_switches_the_lights_on() {
    let l = plain(&[cap::LIGHTS, cap::LIGHT_COLOR]);
    let mut s = State::default();
    assert_eq!(plan(&l, &s, "light_color", &json!("#102030")), Ok(Action::LightColor(0x10, 0x20, 0x30)));
    assert!(plan(&l, &s, "light_color", &json!("102030")).is_err());
    remember(&l, &mut s, "light_color", &json!("#102030"));
    assert_eq!(s.values["lights"], true);
    assert_eq!(get(&settings(&l, &s), "light_color")["value"], "#102030");
    assert_eq!(get(&settings(&l, &s), "lights")["value"], true);
}

#[test]
fn presets_are_a_choice_by_number() {
    let mut l = plain(&[cap::EQUALIZER_PRESET]);
    l.presets = vec!["Flat".into(), "Bass".into(), String::new()];
    l.readable = 1 << cap::EQUALIZER_PRESET;
    let list = settings(&l, &State::default());
    let p = get(&list, "eq_preset");
    assert_eq!(
        p["options"],
        json!([{"value": 0, "name": "Flat"}, {"value": 1, "name": "Bass"}, {"value": 2, "name": "3"}])
    );
    assert!(p["keep"].is_null());
    assert_eq!(plan(&l, &State::default(), "eq_preset", &json!(1)), Ok(Action::Preset(1)));
    assert!(plan(&l, &State::default(), "eq_preset", &json!(3)).is_err());
}

#[test]
fn the_custom_equalizer_needs_a_known_layout() {
    let mut l = plain(&[cap::EQUALIZER]);
    // the headset has not told its bands yet
    assert!(settings(&l, &State::default()).is_empty());
    l.eq = Some(EqualizerInfo { bands: 3, baseline: 0, step: 0.5, min: -10, max: 10 });
    let list = settings(&l, &State::default());
    let eq = get(&list, "equalizer");
    assert_eq!((eq["value"].clone(), eq["keep"].clone()), (json!([0, 0, 0]), json!(true)));
    assert_eq!(
        plan(&l, &State::default(), "equalizer", &json!([1.0, -2.0, 3.5])),
        Ok(Action::Equalizer(vec![1.0, -2.0, 3.5]))
    );
    assert!(plan(&l, &State::default(), "equalizer", &json!([11.0, 0.0, 0.0])).is_err());
}

#[test]
fn the_anc_buttons_keep_one_mode_on() {
    let l = plain(&[cap::ANC_BUTTON_MODES]);
    let mut s = State::default();
    let modes = |off, anc, ambient| Action::AncButtons(hsc::AncButtonModes { off, anc, ambient });
    assert_eq!(plan(&l, &s, "anc_button_off", &json!(false)), Ok(modes(false, true, true)));
    for (id, v) in [("anc_button_off", false), ("anc_button_anc", false)] {
        s.values.insert(id.into(), json!(v));
    }
    assert_eq!(plan(&l, &s, "anc_button_ambient", &json!(false)).unwrap_err(), "One mode must stay on");
    assert_eq!(plan(&l, &s, "anc_button_anc", &json!(true)), Ok(modes(false, true, true)));
}

#[test]
fn notification_sounds_are_actions() {
    let l = plain(&[cap::NOTIFICATION_SOUND]);
    let list = settings(&l, &State::default());
    assert_eq!(ids(&list), ["notify0", "notify1"]);
    assert_eq!(get(&list, "notify0")["type"], "action");
    assert_eq!(plan(&l, &State::default(), "notify1", &Value::Null), Ok(Action::Notify(1)));
    let mut s = State::default();
    remember(&l, &mut s, "notify1", &Value::Null);
    assert!(s.values.is_empty());
}

#[test]
fn every_setting_passes_the_apps_own_check() {
    // everything a headset with every capability offers
    let caps: Vec<u32> = (0..=cap::LIGHT_COLOR).collect();
    let mut l = plain(&caps);
    l.presets = vec!["A".into(), "B".into()];
    l.eq = Some(EqualizerInfo { bands: 4, baseline: 0, step: 1.0, min: -6, max: 6 });
    l.para = Some(parametric());
    let list = settings(&l, &State::default());
    for s in &list {
        let ty = s["type"].as_str().unwrap();
        assert!(["switch", "choice", "number", "color", "equalizer", "parametric_eq", "info", "action"].contains(&ty));
        let sample = match ty {
            "switch" => json!(true),
            "choice" => s["options"][0]["value"].clone(),
            "number" => s["min"].clone(),
            "color" => json!("#000000"),
            "equalizer" | "parametric_eq" => s["value"].clone(),
            "action" => Value::Null,
            _ => continue,
        };
        assert!(crate::sources::validate(s, &sample).is_ok(), "{}", s["id"]);
        // and the plan takes what the check lets through
        assert!(plan(&l, &State::default(), s["id"].as_str().unwrap(), &sample).is_ok(), "{}", s["id"]);
    }
}

#[test]
fn the_rounds_of_a_silent_headset_get_longer() {
    let mut d = Dev {
        node: "hidraw0".into(),
        place: String::new(),
        ids: "046d:0b1c".into(),
        name: "Headset".into(),
        vid: 0x046d,
        pid: 0x0b1c,
        layout: a50(),
        state: State::default(),
        read: None,
        trouble: None,
    };
    let wait = |d: &Dev| d.trouble.as_ref().unwrap().next.duration_since(Instant::now()).as_secs();
    settle(&mut d, Some(Fail::Silent));
    assert!(wait(&d) <= 60);
    settle(&mut d, Some(Fail::Silent));
    assert!(wait(&d) > 60 && wait(&d) <= 120);
    for _ in 0..10 {
        settle(&mut d, Some(Fail::Silent));
    }
    assert!(wait(&d) <= 600);
    settle(&mut d, None);
    assert!(d.trouble.is_none());
}

#[test]
fn a_receiver_with_several_nodes_is_one_headset() {
    // the kernel's ids of the Astro A50 Gen 5, on two interfaces of one USB device
    let usb = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-3";
    let mut nodes = watch::Nodes::new();
    for (node, intf) in [("hidraw1", 3), ("hidraw0", 2)] {
        let place = format!("{usb}/1-3:1.{intf}/0003:046D:0B1C.000{intf}");
        nodes.insert(node.into(), (place, "0003:0000046D:00000B1C".into()));
    }
    nodes.insert("hidraw5".into(), ("/sys/x/1-4/1-4:1.0/0003:1532:0043.0009".into(), "0003:00001532:00000043".into()));
    assert_eq!(hid_ids("0003:0000046D:00000B1C"), Some((0x046d, 0x0b1c)));
    assert_eq!(interface_of(&nodes["hidraw1"].0), 3);
    assert!(supported().contains(&(0x046d, 0x0b1c)));
    assert!(!supported().contains(&(0x1532, 0x0043)));
}
