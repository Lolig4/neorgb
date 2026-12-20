//! The exact reports the driver sends for well-known commands, worked out from the driver
//! sources (openrazer/driver/): a report is 90 bytes - status, transaction id, packets (2),
//! protocol, data size, command class, command id, 80 argument bytes, an XOR checksum over
//! bytes 2..88, and a reserved byte.
//!
//! Device: Razer DeathAdder V2 Pro (Wired), 1532:007c.  razermouse_driver.c lists it in the
//! 0x3f transaction-id group of every function used here (firmware_version, poll_rate,
//! dpi, charge_level, logo_led_brightness).

mod common;
use common::{open, report};
use openrazer_sys::{Behavior, Call};

const DEVICE: (u16, u16) = (0x1532, 0x007c);

#[test]
fn firmware_version_asks_class_0_command_0x81() {
    let (mut d, fake) = open(DEVICE.0, DEVICE.1);
    // razer_chroma_standard_get_firmware_version(): get_razer_report(0x00, 0x81, 0x02)
    fake.answer(0x00, 0x81, &[1, 35]);
    let text = d.read("firmware_version").unwrap();
    assert_eq!(fake.reports(), vec![report(0x3f, 0x00, 0x81, 2, &[])]);
    assert_eq!(String::from_utf8(text).unwrap(), "v1.35\n");
}

#[test]
fn set_dpi_sends_class_4_command_5_with_both_axes() {
    let (mut d, fake) = open(DEVICE.0, DEVICE.1);
    // 1800 = 0x0708, big endian, twice; razer_chroma_misc_set_dpi_xy(): (0x04, 0x05, size 7),
    // arguments: VARSTORE (1), x hi, x lo, y hi, y lo, 0, 0.  The file takes raw bytes.
    d.write("dpi", &[0x07, 0x08]).unwrap();
    assert_eq!(
        fake.reports(),
        vec![report(
            0x3f,
            0x04,
            0x05,
            7,
            &[1, 0x07, 0x08, 0x07, 0x08, 0, 0]
        )]
    );
    fake.clear();
    // four bytes: x and y apart
    d.write("dpi", &[0x03, 0x20, 0x06, 0x40]).unwrap();
    assert_eq!(
        fake.reports(),
        vec![report(
            0x3f,
            0x04,
            0x05,
            7,
            &[1, 0x03, 0x20, 0x06, 0x40, 0, 0]
        )]
    );
}

#[test]
fn set_poll_rate_sends_class_0_command_5() {
    let (mut d, fake) = open(DEVICE.0, DEVICE.1);
    // razer_chroma_misc_set_polling_rate(): (0x00, 0x05, size 1); 1000 Hz = 1, 500 = 2, 125 = 8
    for (hz, code) in [("1000", 1), ("500", 2), ("125", 8)] {
        fake.clear();
        d.write("poll_rate", hz.as_bytes()).unwrap();
        assert_eq!(
            fake.reports(),
            vec![report(0x3f, 0x00, 0x05, 1, &[code])],
            "{hz}"
        );
    }
}

#[test]
fn battery_level_asks_class_7_command_0x80() {
    let (mut d, fake) = open(DEVICE.0, DEVICE.1);
    // razer_chroma_misc_get_battery_level(): get_razer_report(0x07, 0x80, 0x02)
    fake.answer(0x07, 0x80, &[0, 128]);
    let text = d.read("charge_level").unwrap();
    assert_eq!(fake.reports(), vec![report(0x3f, 0x07, 0x80, 2, &[])]);
    // the driver prints argument 1 as it is (0..255; the daemon scales it)
    assert_eq!(String::from_utf8(text).unwrap(), "128\n");
}

#[test]
fn set_brightness_sends_class_0x0f_command_4_for_the_logo_led() {
    let (mut d, fake) = open(DEVICE.0, DEVICE.1);
    // razer_chroma_extended_matrix_brightness(VARSTORE, LOGO_LED, b): (0x0f, 0x04, size 3)
    d.write("logo_led_brightness", b"200").unwrap();
    assert_eq!(
        fake.reports(),
        vec![report(0x3f, 0x0f, 0x04, 3, &[1, 0x04, 200])]
    );
}

#[test]
fn every_command_is_a_set_report_then_a_get_report_on_the_same_interface() {
    let (mut d, fake) = open(DEVICE.0, DEVICE.1);
    d.read("firmware_version").unwrap();
    let calls = fake.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    let (Call::SetFeature { interface: a, data }, Call::GetFeature { interface: b, len }) =
        (&calls[0], &calls[1])
    else {
        panic!("{calls:?}")
    };
    assert_eq!(a, b);
    // report number 0 first (hidraw's rule), then the 90 bytes; the answer has room for the same
    assert_eq!((data.len(), data[0], *len), (91, 0, 91));
}

#[test]
fn a_device_that_answers_busy_gives_an_error_not_a_value() {
    let (mut d, fake) = open(DEVICE.0, DEVICE.1);
    fake.set_behavior(Behavior::Busy);
    let e = d.read("firmware_version").unwrap_err();
    assert!(e.to_string().contains("busy"), "{e}");
}
