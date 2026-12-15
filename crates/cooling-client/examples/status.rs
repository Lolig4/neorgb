//! Print devices, temps (including NVIDIA hotspot) and fans from a running daemon.
//!
//!   CC_URL=http://127.0.0.1:11987 CC_TOKEN=cc_... cargo run -p cooling-client --example status
//!   CC_PASSWORD=...  (instead of CC_TOKEN: logs in as the admin, read-only use)
//!
//! Without credentials it only does the handshake.
use cooling_client::{Client, DEFAULT_URL};
use std::collections::HashMap;

fn main() -> Result<(), cooling_client::Error> {
    let url = std::env::var("CC_URL").unwrap_or_else(|_| DEFAULT_URL.to_string());
    let mut client = Client::new(&url);
    let hs = client.handshake()?;
    println!(
        "daemon at {url}: handshake={} safe_mode={}",
        hs.shake, hs.safe_mode
    );
    if let Ok(t) = std::env::var("CC_TOKEN") {
        client = client.with_token(t);
    } else if let Ok(p) = std::env::var("CC_PASSWORD") {
        client = client.login(&p)?;
    } else {
        eprintln!("set CC_TOKEN or CC_PASSWORD to read devices");
        return Ok(());
    }
    let h = client.health()?;
    println!(
        "version {} up {} on {}",
        h.details.version, h.details.uptime, h.system.name
    );

    let status: HashMap<_, _> = client
        .status()?
        .into_iter()
        .map(|s| (s.uid.clone(), s))
        .collect();
    for dev in client.devices()? {
        println!(
            "\n{} [{:?}] uid={} driver={}",
            dev.name, dev.device_type, dev.uid, dev.info.driver_info.drv_type
        );
        let latest = status.get(&dev.uid).and_then(|s| s.latest());
        for (name, info) in &dev.info.temps {
            let t = latest.and_then(|s| s.temps.iter().find(|t| &t.name == name));
            match t {
                Some(t) => println!("  temp {:<20} {:>6.1} C", info.label, t.temp),
                None => println!("  temp {:<20}    n/a", info.label),
            }
        }
        for (name, ch) in &dev.info.channels {
            let Some(so) = &ch.speed_options else {
                continue;
            };
            let st = latest.and_then(|s| s.channels.iter().find(|c| &c.name == name));
            println!(
                "  fan  {:<20} duty {:>5} rpm {:>5}  range {}-{}% {}",
                name,
                st.and_then(|c| c.duty)
                    .map_or("n/a".into(), |d| format!("{d:.0}%")),
                st.and_then(|c| c.rpm)
                    .map_or("n/a".into(), |r| r.to_string()),
                so.min_duty,
                so.max_duty,
                if so.fixed_enabled {
                    "(controllable)"
                } else {
                    "(read-only)"
                },
            );
        }
    }
    Ok(())
}
