//! Lists the models and what their drivers offer: `cargo run -p openrazer-sys --example models`.
//! Sends nothing to anything.

fn main() {
    for m in openrazer_sys::models() {
        let names: Vec<&str> = m.attributes.iter().map(|a| a.name.as_str()).collect();
        println!(
            "{:04x}:{:04x} {:?} {} [{}] {} attrs: {}",
            m.vid,
            m.pid,
            m.kind,
            m.name,
            m.driver,
            names.len(),
            names.join(" ")
        );
    }
}
