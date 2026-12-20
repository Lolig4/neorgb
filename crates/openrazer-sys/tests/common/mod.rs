#![allow(dead_code)]
use openrazer_sys::{Device, FakeTransport, Model, model, set_delay_percent};

/// The drivers wait for hardware; with a fake there is nothing to wait for.
pub fn quiet() {
    set_delay_percent(0);
}

pub fn open(vid: u16, pid: u16) -> (Device, FakeTransport) {
    quiet();
    let m: &'static Model =
        model(vid, pid).unwrap_or_else(|| panic!("no model {vid:04x}:{pid:04x}"));
    open_model(m)
}

pub fn open_model(m: &'static Model) -> (Device, FakeTransport) {
    quiet();
    let fake = FakeTransport::new();
    let d = Device::open(m, Box::new(fake.clone())).unwrap_or_else(|e| panic!("{}: {e}", m.name));
    (d, fake)
}

/// A 90-byte report as the driver sends it, checksum included.
pub fn report(transaction: u8, class: u8, id: u8, size: u8, args: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; 90];
    r[1] = transaction;
    r[5] = size;
    r[6] = class;
    r[7] = id;
    r[8..8 + args.len()].copy_from_slice(args);
    r[88] = r[2..88].iter().fold(0, |a, b| a ^ b);
    r
}
