//! A device that is busy, does not know the command, answers nonsense or is gone gives an
//! error that says so, and never hangs.

mod common;
use common::{open, open_model, quiet};
use openrazer_sys::{Behavior, Call, Error, Fault, models};
use std::time::{Duration, Instant};

const BAD: &[(Behavior, &str)] = &[
    (Behavior::Busy, "busy"),
    (Behavior::NotSupported, "does not support"),
    (Behavior::Failure, "failure"),
    (Behavior::Timeout, "in time"),
    (Behavior::Garbage, ""),
    (Behavior::Short(10), "9 bytes"),
    (Behavior::Error(19), "No such device"),
    (Behavior::Error(5), "Input/output error"),
    (Behavior::Error(110), "timed out"),
];

#[test]
fn reads_fail_cleanly_for_every_kind_of_trouble() {
    for (b, words) in BAD {
        let (mut d, fake) = open(0x1532, 0x008a); // Viper Mini
        fake.set_behavior(b.clone());
        let e = d.read("firmware_version").unwrap_err();
        let Error::Device { attribute, fault } = &e else {
            panic!("{b:?}: {e:?}")
        };
        assert_eq!(attribute, "firmware_version");
        assert!(e.to_string().contains(words), "{b:?}: {e}");
        assert!(!matches!(fault, Fault::Unsupported(_)), "{b:?}");
        // and it recovers: the next command with a good device works
        fake.set_behavior(Behavior::Sensible);
        d.read("firmware_version").unwrap();
    }
}

#[test]
fn writes_fail_cleanly_too() {
    for (b, words) in BAD.iter().filter(|(b, _)| *b != Behavior::Busy) {
        let (mut d, fake) = open(0x1532, 0x008a);
        fake.set_behavior(b.clone());
        let e = d.write("poll_rate", b"1000").unwrap_err();
        assert!(e.to_string().contains(words), "{b:?}: {e}");
    }
}

#[test]
fn busy_is_fine_for_a_change_but_holds_no_answer() {
    let (mut d, fake) = open(0x1532, 0x008a);
    fake.set_behavior(Behavior::Busy);
    d.write("poll_rate", b"1000").unwrap();
    let e = d.read("poll_rate").unwrap_err();
    assert!(e.to_string().contains("busy"), "{e}");
}

/// Whether the driver sent some command again (a retry) in these calls.
fn retried(calls: &[Call]) -> bool {
    let sent: Vec<&Vec<u8>> = calls
        .iter()
        .filter_map(|c| match c {
            Call::SetFeature { data, .. } => Some(data),
            _ => None,
        })
        .collect();
    sent.windows(2).any(|w| w[0] == w[1])
}

/// One bad answer, then good ones: the driver asks again and the second try decides.
#[test]
fn a_second_try_that_works_is_no_error() {
    quiet();
    for b in [Behavior::Failure, Behavior::Garbage, Behavior::Timeout] {
        for (name, is_read) in [("poll_rate", false), ("firmware_version", true)] {
            let (mut d, fake) = open(0x1532, 0x008a);
            fake.set_behavior_for(b.clone(), if is_read { 2 } else { 1 });
            let r = if is_read {
                d.read(name).map(|_| ())
            } else {
                d.write(name, b"1000")
            };
            // the drivers ask up to five times; one bad answer is no error
            assert!(
                retried(&fake.calls()),
                "{b:?} {name}: the driver did not ask again"
            );
            assert!(r.is_ok(), "{b:?} {name}: {r:?}");
            // and the device is usable afterwards either way
            fake.set_behavior(Behavior::Sensible);
            assert!(d.read("firmware_version").is_ok(), "{b:?} {name}");
        }
    }
}

#[test]
fn every_device_that_talks_reports_trouble_and_every_one_that_does_not_stays_quiet() {
    let mut asked = 0;
    for m in models() {
        for attr in ["firmware_version", "device_serial", "device_mode"] {
            if !m.attribute(attr).is_some_and(|a| a.readable) {
                continue;
            }
            for (b, _) in BAD {
                let (mut d, fake) = open_model(m);
                fake.set_behavior(b.clone());
                let r = d.read(attr);
                // the Kraken headsets send output reports and wait for an input report: with a
                // sensible reply that works, with no or garbage reply it is an Err as well
                let waits_for_an_answer = fake
                    .calls()
                    .iter()
                    .any(|c| matches!(c, Call::GetFeature { .. } | Call::SetOutput { .. }))
                    || (matches!(b, Behavior::Error(_)) && !fake.calls().is_empty());
                if !waits_for_an_answer {
                    // the driver knows the answer without asking (a fixed version, a laptop's DMI)
                    // or refuses (-EINVAL for a model it cannot do this on), but the device is not to blame
                    assert!(
                        !matches!(r, Err(Error::Device { .. })),
                        "{} {attr} {b:?}: {r:?}",
                        m.name
                    );
                } else {
                    asked += 1;
                    assert!(r.is_err(), "{} {attr} {b:?}: {:?}", m.name, r);
                }
            }
        }
    }
    assert!(asked > 1000, "{asked}");
}

#[test]
fn a_failing_device_does_not_hold_the_caller_up() {
    quiet();
    // with the drivers' real waits (a few milliseconds per command)
    openrazer_sys::set_delay_percent(100);
    let (mut d, fake) = open(0x1532, 0x008a);
    fake.set_behavior(Behavior::Error(110));
    let t = Instant::now();
    for _ in 0..5 {
        assert!(d.read("firmware_version").is_err());
    }
    openrazer_sys::set_delay_percent(0);
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
}

#[test]
fn unknown_and_wrong_way_attributes_are_refused_before_the_driver() {
    let (mut d, fake) = open(0x1532, 0x008a);
    assert_eq!(
        d.read("nope").unwrap_err(),
        Error::UnknownAttribute("nope".into())
    );
    assert_eq!(
        d.read("test").unwrap_err(),
        Error::NotReadable("test".into())
    );
    assert_eq!(
        d.write("firmware_version", b"1").unwrap_err(),
        Error::NotWritable("firmware_version".into())
    );
    assert_eq!(
        d.write("dpi", &vec![0; 5000]).unwrap_err(),
        Error::TooLong(5000)
    );
    assert!(fake.calls().is_empty());
}

#[test]
fn a_driver_error_comes_with_its_text() {
    let (mut d, _) = open(0x1532, 0x008a);
    // two bytes or four: anything else is the driver's -EINVAL
    let e = d.write("dpi", &[1, 2, 3]).unwrap_err();
    assert_eq!(
        e,
        Error::Driver {
            attribute: "dpi".into(),
            errno: 22
        }
    );
    assert_eq!(e.to_string(), "`dpi`: Invalid argument");
}
