//! List the mice libratbag can set up, or change one: `mice [NODE JSON]`
//! e.g. `mice hidraw5 '{"profile":0,"rate":500}'`
fn main() {
    let session = ratbag_sys::Session::new().expect("libratbag");
    let args: Vec<String> = std::env::args().skip(1).collect();
    for m in session.scan(&|node| args.first().is_some_and(|want| want != node)) {
        if let Some(change) = args.get(1) {
            let change = serde_json::from_str(change).expect("JSON");
            println!("{:?}", m.change(&change));
        }
        println!("{} {:x?} {:#}", m.node, m.ids(), m.describe());
    }
}
