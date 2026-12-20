//! How driver transfers become hidraw calls, and how nodes are found.  Nothing here opens a
//! real hidraw node: the sysfs and /dev trees are built by hand in the target directory.

mod common;
use common::{open, open_model};
use openrazer_sys::transport::{HidrawTransport, Transport, find_usb_devices, hidraw_nodes};
use openrazer_sys::{Call, Kind, models};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

#[test]
fn razer_reports_go_out_as_feature_report_zero_with_the_number_first() {
    let (mut d, fake) = open(0x1532, 0x008a);
    d.write("poll_rate", b"500").unwrap();
    let calls = fake.calls();
    let Call::SetFeature { data, .. } = &calls[0] else {
        panic!("{calls:?}")
    };
    assert_eq!(data.len(), 91);
    assert_eq!(data[0], 0, "report number");
    assert_eq!((data[7], data[8]), (0x00, 0x05), "class and command");
    // the answer was asked for with room for the number byte as well
    assert!(matches!(&calls[1], Call::GetFeature { len: 91, .. }));
}

#[test]
fn the_kraken_uses_output_report_4_with_the_number_in_the_data() {
    let m = models()
        .iter()
        .find(|m| m.kind == Kind::Headset && m.attribute("matrix_effect_static").is_some())
        .unwrap();
    let (mut d, fake) = open_model(m);
    d.write("matrix_effect_static", &[1, 2, 3]).unwrap();
    let calls = fake.calls();
    let sets: Vec<_> = calls
        .iter()
        .filter(|c| matches!(c, Call::SetOutput { .. }))
        .collect();
    assert!(!sets.is_empty(), "{calls:?}");
    for c in sets {
        let Call::SetOutput { interface, data } = c else {
            unreachable!()
        };
        // wValue 0x0204, wIndex 3, 37 bytes starting with the report number 4
        assert_eq!((*interface, data.len(), data[0]), (3, 37, 4));
    }
    assert!(
        calls
            .iter()
            .all(|c| !matches!(c, Call::GetFeature { .. } | Call::SetFeature { .. })),
        "{calls:?}"
    );
}

/// The DeathAdder 3.5G (and its black twin) are written to with "report type 0" (wValue 0x10),
/// which no hidraw call can send.  Everything else in the drivers is feature or output report.
const UNSENDABLE: &[(u16, &str)] = &[
    (0x0016, "DeathAdder 3.5G: wValue 0x10"),
    (0x0029, "DeathAdder 3.5G Black: wValue 0x10"),
];

#[test]
fn only_the_two_ancient_mice_need_a_transfer_hidraw_cannot_make() {
    let mut found = vec![];
    for m in models() {
        let (mut d, _) = open_model(m);
        let unsupported = |r: Result<(), openrazer_sys::Error>| {
            matches!(
                r,
                Err(openrazer_sys::Error::Device {
                    fault: openrazer_sys::Fault::Unsupported(_),
                    ..
                })
            )
        };
        let mut bad = false;
        for a in m.attributes.iter().filter(|a| a.writable) {
            for p in [&b"1"[..], &[1, 2], &[1, 2, 3, 4], b"500"] {
                bad |= unsupported(d.write(&a.name, p));
            }
        }
        if bad {
            found.push(m.pid);
        }
    }
    let expected: Vec<u16> = UNSENDABLE.iter().map(|e| e.0).collect();
    assert_eq!(found, expected, "reasons: {UNSENDABLE:?}");
}

// ---- hidraw: finding nodes in sysfs -----------------------------------------------------------

fn tree(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("class/hidraw")).unwrap();
    std::fs::create_dir_all(root.join("dev")).unwrap();
    root
}

/// `usb` is the USB device directory, `ifnum` its interface, `hid` the HID device of it.
fn node(root: &Path, usb: &str, vid: &str, pid: &str, ifnum: u8, name: &str) {
    let usbdir = root.join("devices/pci0/usb1").join(usb);
    let intf = usbdir.join(format!("{usb}:1.{ifnum}"));
    let hid = intf.join(format!(
        "0003:{}:{}.000{ifnum}",
        vid.to_uppercase(),
        pid.to_uppercase()
    ));
    std::fs::create_dir_all(&hid).unwrap();
    std::fs::write(usbdir.join("idVendor"), format!("{vid}\n")).unwrap();
    std::fs::write(usbdir.join("idProduct"), format!("{pid}\n")).unwrap();
    std::fs::write(intf.join("bInterfaceNumber"), format!("{ifnum:02x}\n")).unwrap();
    let class = root.join("class/hidraw").join(name);
    std::fs::create_dir_all(&class).unwrap();
    symlink(&hid, class.join("device")).unwrap();
}

#[test]
fn nodes_are_found_by_usb_device_and_interface() {
    let root = tree("sysfs-find");
    node(&root, "1-2", "1532", "008a", 0, "hidraw3");
    node(&root, "1-2", "1532", "008a", 1, "hidraw4");
    node(&root, "1-4", "1532", "008a", 0, "hidraw5");
    node(&root, "1-5", "046d", "c08b", 0, "hidraw6");
    // a hid device that is not on USB (Bluetooth, uhid): ignored
    let bt = root.join("devices/virtual/0005:1532:008A.0009");
    std::fs::create_dir_all(&bt).unwrap();
    std::fs::create_dir_all(root.join("class/hidraw/hidraw9")).unwrap();
    symlink(&bt, root.join("class/hidraw/hidraw9/device")).unwrap();

    let class = root.join("class/hidraw");
    let nodes = hidraw_nodes(&class).unwrap();
    assert_eq!(nodes.len(), 4);
    let found = find_usb_devices(&class, 0x1532, 0x008a).unwrap();
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].sysfs.ends_with("usb1/1-2") && found[1].sysfs.ends_with("usb1/1-4"));
    assert!(find_usb_devices(&class, 0x1532, 0x0001).unwrap().is_empty());
}

#[test]
fn a_transport_opens_nothing_until_it_is_used_and_names_the_missing_interface() {
    let root = tree("sysfs-open");
    node(&root, "1-2", "1532", "008a", 0, "hidraw3");
    let class = root.join("class/hidraw");
    let usb = find_usb_devices(&class, 0x1532, 0x008a).unwrap().remove(0);
    // /dev/hidraw3 is a plain file here: the ioctl on it fails, which is all that can happen
    std::fs::write(root.join("dev/hidraw3"), b"").unwrap();
    let mut t = HidrawTransport::with_roots(usb, class, root.join("dev"));
    // interface 2 has no node
    let e = t.send_feature(2, &[0; 91]).unwrap_err();
    assert_eq!(e.raw_os_error(), Some(19));
    // interface 0 has: found and opened, and the file refuses the ioctl
    let e = t.send_feature(0, &[0; 91]).unwrap_err();
    assert_eq!(e.raw_os_error(), Some(25), "ENOTTY: {e}");
    assert!(t.get_feature(0, &mut [0; 91]).is_err());
}

#[test]
fn a_kraken_read_is_answered_through_the_input_report() {
    let m = models()
        .iter()
        .find(|m| m.name == "Razer Kraken 7.1")
        .unwrap();
    let (mut d, fake) = open_model(m);
    fake.input_answer(&[1, 0x0a, 0x0b]);
    // firmware: the driver prints bytes 1 and 2 of the answer as "v<a>.<b>"
    assert_eq!(d.read("firmware_version").unwrap(), b"v1.a\n");
    let calls = fake.calls();
    assert!(matches!(&calls[0], Call::SetOutput { data, .. } if data[0] == 4 && data.len() == 37));
    // nothing answers: an Err, not the driver's made-up v9.99
    let (mut d, fake) = open_model(m);
    fake.set_behavior(openrazer_sys::Behavior::Busy);
    assert!(d.read("firmware_version").is_err());
}
