//! Parsing and serialization against JSON fixtures that follow openapi.json (API 5.2.0).
use cooling_client::*;
use serde_json::Value;

const DEVICES: &str = include_str!("fixtures/devices.json");

fn devices() -> Vec<Device> {
    // Same wrapper the client unwraps ({"devices": [...]}).
    let v: Value = serde_json::from_str(DEVICES).unwrap();
    serde_json::from_value(v["devices"].clone()).unwrap()
}

#[test]
fn handshake_and_health() {
    let h: Handshake = serde_json::from_str(include_str!("fixtures/handshake.json")).unwrap();
    assert!(h.shake && !h.safe_mode);
    let h: Health = serde_json::from_str(include_str!("fixtures/health.json")).unwrap();
    assert_eq!(h.details.version, "5.2.0");
    assert_eq!(h.details.pid, 1234);
    assert_eq!(h.system.name, "testbox");
}

#[test]
fn devices_with_nvidia_hotspot_and_fans() {
    let d = devices();
    assert_eq!(d.len(), 3);
    let gpu = &d[0];
    assert_eq!(gpu.device_type, DeviceType::Gpu);
    assert_eq!(gpu.info.driver_info.drv_type, "NVML");
    let temps: Vec<_> = gpu.info.temps.keys().map(String::as_str).collect();
    assert_eq!(temps, ["GPU Temp", "GPU Temp Hotspot", "GPU Temp Memory"]);
    let fans: Vec<_> = gpu
        .controllable_channels()
        .map(|(n, c)| (n, c.speed_options.clone().unwrap()))
        .collect();
    assert_eq!(fans.len(), 1);
    assert_eq!(fans[0].0, "fan1");
    assert_eq!(fans[0].1.min_duty, 30);
    // GPU Load has no speed options, so it is not a fan.
    assert!(!gpu.info.channels["GPU Load"].is_controllable());
}

#[test]
fn monitoring_only_channel_and_unknown_device_type() {
    let d = devices();
    assert_eq!(d[1].controllable_channels().count(), 1); // fan2 has fixed_enabled=false
    assert_eq!(d[1].info.channels["fan2"].label, None);
    assert_eq!(d[2].device_type, DeviceType::Other);
}

#[test]
fn status_latest_temps_rpm_duty() {
    let v: Value = serde_json::from_str(include_str!("fixtures/status.json")).unwrap();
    let s: Vec<DeviceStatus> = serde_json::from_value(v["devices"].clone()).unwrap();
    let st = s[0].latest().unwrap();
    let hot = st
        .temps
        .iter()
        .find(|t| t.name == "GPU Temp Hotspot")
        .unwrap();
    assert_eq!(hot.temp, 58.3);
    let fan = st.channels.iter().find(|c| c.name == "fan1").unwrap();
    assert_eq!(
        (fan.duty, fan.rpm, fan.watts),
        (Some(35.0), Some(1120), None)
    );
    assert_eq!(st.channels[1].rpm, None);
}

#[test]
fn profiles_roundtrip_every_kind() {
    let v: Value = serde_json::from_str(include_str!("fixtures/profiles.json")).unwrap();
    let ps: Vec<Profile> = serde_json::from_value(v["profiles"].clone()).unwrap();
    assert_eq!(ps.len(), 5);
    assert_eq!(ps[0].kind, ProfileKind::Default);
    assert_eq!(
        ps[1].kind,
        ProfileKind::Fixed {
            speed_fixed: Some(50)
        }
    );
    match &ps[2].kind {
        ProfileKind::Graph {
            speed_profile,
            temp_source,
            ..
        } => {
            assert_eq!(speed_profile.as_ref().unwrap()[2], (80.5, 100));
            assert_eq!(temp_source.as_ref().unwrap().temp_name, "GPU Temp Hotspot");
        }
        k => panic!("{k:?}"),
    }
    assert!(matches!(
        &ps[3].kind,
        ProfileKind::Mix {
            mix_function_type: Some(MixFunction::Max),
            ..
        }
    ));
    assert!(
        matches!(&ps[4].kind, ProfileKind::Overlay { offset_profile: Some(o), .. } if o[1] == (50, -3))
    );
    // Serialization must stay on the wire shape: flat object with p_type discriminator.
    let out = serde_json::to_value(&ps[1]).unwrap();
    assert_eq!(
        out,
        serde_json::json!({"uid":"p-fixed","name":"Half","function_uid":"0","p_type":"Fixed","speed_fixed":50})
    );
    for p in &ps {
        let back: Profile = serde_json::from_value(serde_json::to_value(p).unwrap()).unwrap();
        assert_eq!(&back, p);
    }
}

#[test]
fn functions_parse_and_roundtrip() {
    let v: Value = serde_json::from_str(include_str!("fixtures/functions.json")).unwrap();
    let fs: Vec<Function> = serde_json::from_value(v["functions"].clone()).unwrap();
    assert_eq!(fs[0].kind, FunctionKind::Identity);
    assert_eq!(
        fs[1].kind,
        FunctionKind::Standard {
            deviance: Some(2.0),
            only_downward: Some(true),
            response_delay: Some(2)
        }
    );
    for f in &fs {
        let back: Function = serde_json::from_value(serde_json::to_value(f).unwrap()).unwrap();
        assert_eq!(&back, f);
    }
}

#[test]
fn settings_and_token() {
    let v: Value = serde_json::from_str(include_str!("fixtures/settings.json")).unwrap();
    let s: Vec<ChannelSetting> = serde_json::from_value(v["settings"].clone()).unwrap();
    assert_eq!(s[0].speed_fixed, Some(60));
    assert_eq!(s[1].profile_uid.as_deref(), Some("p-graph"));
    assert_eq!(s[2].reset_to_default, Some(true));
    let t: CreatedToken = serde_json::from_str(include_str!("fixtures/token.json")).unwrap();
    assert!(t.write_access && t.token.starts_with("cc_"));
}
