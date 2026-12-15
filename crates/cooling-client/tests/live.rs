//! Live checks against a real daemon. Ignored by default; run with
//!   CC_URL=http://127.0.0.1:11987 CC_PASSWORD=... cargo test -p cooling-client --test live -- --ignored
//! Only run it against a daemon in a sandbox/container. It creates and deletes a token,
//! a function and a profile. Fan duties are changed only when CC_LIVE_WRITE_FANS=1.
use cooling_client::*;

fn url() -> String {
    std::env::var("CC_URL").unwrap_or_else(|_| DEFAULT_URL.into())
}

#[test]
#[ignore]
fn token_profile_function_lifecycle() {
    let pw = std::env::var("CC_PASSWORD").expect("CC_PASSWORD");
    let admin = Client::new(&url()).login(&pw).expect("login");
    let tok = admin
        .create_token("cooling-client test", true, None)
        .expect("create token");
    assert!(tok.token.starts_with("cc_"));
    let c = Client::new(&url()).with_token(&tok.token);

    assert!(c.handshake().unwrap().shake);
    println!("health: {:?}", c.health().unwrap().details.version);
    let devs = c.devices().unwrap();
    println!("{} devices", devs.len());
    c.status().unwrap();

    let funcs = c.functions().unwrap();
    assert!(
        funcs.iter().any(|f| f.uid == "0"),
        "default function present"
    );

    let uid = "11111111-2222-3333-4444-555555555555";
    let p = Profile {
        uid: uid.into(),
        name: "cooling-client test".into(),
        function_uid: "0".into(),
        kind: ProfileKind::Fixed {
            speed_fixed: Some(40),
        },
    };
    c.create_profile(&p).unwrap();
    assert!(c.profiles().unwrap().iter().any(|x| x.uid == uid));
    let p2 = Profile {
        kind: ProfileKind::Fixed {
            speed_fixed: Some(45),
        },
        ..p.clone()
    };
    c.update_profile(&p2).unwrap();
    assert_eq!(
        c.profiles()
            .unwrap()
            .into_iter()
            .find(|x| x.uid == uid)
            .unwrap(),
        p2
    );

    if std::env::var("CC_LIVE_WRITE_FANS").as_deref() == Ok("1") {
        if let Some(d) = devs
            .iter()
            .find(|d| d.controllable_channels().next().is_some())
        {
            let (ch, info) = d.controllable_channels().next().unwrap();
            let so = info.speed_options.as_ref().unwrap();
            c.set_manual_duty(&d.uid, ch, so.max_duty.max(so.min_duty))
                .unwrap();
            c.set_channel_profile(&d.uid, ch, uid).unwrap();
            println!("settings: {:?}", c.device_settings(&d.uid).unwrap());
            c.reset_channel(&d.uid, ch).unwrap();
        }
    }
    c.delete_profile(uid).unwrap();
    assert!(!c.profiles().unwrap().iter().any(|x| x.uid == uid));

    // Read-only token: reads work, writes are refused with 403.
    let ro = admin
        .create_token("cooling-client ro", false, None)
        .unwrap();
    let rc = Client::new(&url()).with_token(&ro.token);
    rc.devices().unwrap();
    assert!(rc.create_profile(&p).unwrap_err().is_auth());
    // Unauthenticated: 401.
    assert!(Client::new(&url()).devices().unwrap_err().is_auth());
}
