//! Reads attributes of a plugged-in device and prints them, nothing else:
//! `cargo run -p openrazer-sys --example read -- 1532:0555 charge_level charge_status`.
//! Reading sends what the driver sends to read (the BlackShark: remote mode on, the query, off).

use openrazer_sys::{Device, transport::HidrawTransport};

fn main() {
    let mut args = std::env::args().skip(1);
    let id = args.next().expect("vid:pid");
    let (vid, pid) = id.split_once(':').expect("vid:pid");
    let (vid, pid) = (
        u16::from_str_radix(vid, 16).unwrap(),
        u16::from_str_radix(pid, 16).unwrap(),
    );
    let model = openrazer_sys::models()
        .iter()
        .find(|m| m.vid == vid && m.pid == pid)
        .expect("no such model");
    let usb = openrazer_sys::find(model)
        .expect("find")
        .into_iter()
        .next()
        .expect("not plugged in");
    let mut d = Device::open(model, Box::new(HidrawTransport::new(usb))).expect("open");
    for a in args {
        let t = std::time::Instant::now();
        match d.read(&a) {
            Ok(v) => println!(
                "{a}: {:?} ({} ms)",
                String::from_utf8_lossy(&v).trim(),
                t.elapsed().as_millis()
            ),
            Err(e) => println!("{a}: error {e:?} ({} ms)", t.elapsed().as_millis()),
        }
    }
}
