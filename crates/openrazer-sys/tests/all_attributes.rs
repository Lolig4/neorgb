//! Every file of every device, read and written with a fake that answers sensibly and then
//! with other behaviours and with nonsense: nothing may crash, hang or overrun a buffer.
//! Run it once with the sanitizers too (clang; every finding is printed once, the run goes on):
//!   OPENRAZER_SYS_SANITIZE=1 CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=clang \
//!   ASAN_OPTIONS=halt_on_error=0 CARGO_TARGET_DIR=target/openrazer-asan \
//!   cargo test -p openrazer-sys --tests -- --nocapture
//! With master d2ef627 this finds nothing; v3.12.5 had a read past the end in
//! razer_attr_write_dpi_stages and a leak in razer_send_argb_msg (both fixed since).

mod common;
use common::open_model;
use openrazer_sys::{Behavior, models};

fn payloads() -> Vec<Vec<u8>> {
    let mut p: Vec<Vec<u8>> = vec![
        vec![],
        b"1".to_vec(),
        b"1\n".to_vec(),
        b"0".to_vec(),
        b"800\n".to_vec(),
        b"255".to_vec(),
        b"-1".to_vec(),
        b"99999999999999999999".to_vec(),
        b"abc".to_vec(),
        b"1 2 3".to_vec(),
        b"on".to_vec(),
        vec![0],
        vec![1, 2, 3],
        vec![255; 3],
        vec![0x07, 0x08],
        vec![0x03, 0x20, 0x06, 0x40],
        (0..=255u8).collect(),
        vec![0xff; 4096],
        vec![0; 4096],
        vec![b'7'; 4096],
    ];
    // sizes around the limits of the frame and effect writers
    for n in [
        4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 31, 32, 33, 47, 48, 49, 63, 64, 65, 90,
        91, 100, 255, 256, 315, 316, 500, 1000,
    ] {
        p.push((0..n).map(|i| (i * 7 + 1) as u8).collect());
    }
    p
}

#[test]
fn every_writable_and_readable_attribute_survives_everything() {
    let payloads = payloads();
    let behaviors = [
        Behavior::Sensible,
        Behavior::Garbage,
        Behavior::Busy,
        Behavior::Short(33),
        Behavior::Error(5),
    ];
    let (mut reads, mut writes) = (0usize, 0usize);
    for m in models() {
        for b in &behaviors {
            let (mut d, fake) = open_model(m);
            fake.set_behavior(b.clone());
            for a in &m.attributes {
                if a.readable {
                    let r = d.read(&a.name);
                    reads += 1;
                    if let Ok(v) = r {
                        assert!(v.len() <= 4096);
                    }
                }
                if a.writable {
                    for p in &payloads {
                        let _ = d.write(&a.name, p);
                        writes += 1;
                    }
                }
                fake.clear();
            }
        }
    }
    println!("{reads} reads, {writes} writes");
    assert!(reads > 10_000 && writes > 500_000, "{reads} {writes}");
}
