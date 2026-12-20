//! neorgbctl: command line access to the service.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

const HELP: &str = "\
neorgbctl status                             devices, temperatures, fans, zones
neorgbctl effect NAME [--speed 0-100] [--colors '#ff0000,#0000ff'] [--zone ID]
neorgbctl brightness 0-100
neorgbctl fan ID|all curve CURVE | fixed PERCENT | hardware
neorgbctl identify ZONE                      let a zone blink
neorgbctl raw METHOD ['JSON PARAMS']";

type Result<T = ()> = std::result::Result<T, String>;

fn call(method: &str, params: Value) -> Result<Value> {
    let path = neorgbd::ipc::socket_path();
    let mut s = UnixStream::connect(path).map_err(|_| "neorgbd is not running (systemctl --user start neorgbd)")?;
    let mut line = String::new();
    s.write_all(format!("{}\n", json!({"id": 1, "method": method, "params": params})).as_bytes())
        .and_then(|()| BufReader::new(s).read_line(&mut line))
        .map_err(|e| e.to_string())?;
    let mut reply: Value = serde_json::from_str(&line).map_err(|_| "Lost the connection to the service")?;
    match reply["error"].as_str() {
        Some(e) => Err(e.to_string()),
        None => Ok(reply["result"].take()),
    }
}

fn list<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v[key].as_array().into_iter().flatten()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

fn status() -> Result {
    let s = call("state", json!({}))?;
    println!("Devices:");
    for d in list(&s, "devices") {
        let fw = Some(text(d, "firmware")).filter(|f| !f.is_empty()).map(|f| format!("  fw {f}")).unwrap_or_default();
        let err = Some(text(d, "error")).filter(|e| !e.is_empty()).map(|e| format!("  ! {e}")).unwrap_or_default();
        let b = &s["batteries"][text(d, "key")];
        let plug = if b["old"] == true {
            ", last known"
        } else if b["charging"] == true {
            ", loading"
        } else {
            ""
        };
        let bat = match (b["percent"].as_u64(), b["level"].as_str()) {
            (Some(p), _) => format!("  Battery {p} %{plug}"),
            (None, Some(l)) => format!("  Battery {}{plug}", l.to_lowercase()),
            _ => String::new(),
        };
        println!("  {}  [{}]{fw}{bat}{err}\n    key {}", text(d, "name"), text(d, "status"), text(d, "key"));
    }
    println!("Temperaturen:");
    for t in list(&s, "sensors").filter(|t| t["group"] == "combined" || text(t, "id").starts_with("gpu")) {
        let v = t["value"].as_f64().map_or("–".into(), |v| format!("{v:.1} °C"));
        println!("  {:<22} {v}", text(t, "label"));
    }
    println!("Fans / pump:");
    for f in list(&s, "fans") {
        let c = &f["cfg"];
        let how = match text(c, "mode") {
            "curve" => format!("curve {}", text(c, "curve")),
            "fixed" => format!("fest {} %", c["fixed"]),
            _ => text(f, "hw_name").to_string(),
        };
        let duty = f["duty"].as_f64().map_or("–".into(), |d| format!("{d:.0} %"));
        let fail = if f["failsafe"] == true { format!("  FAILSAFE ({})", text(f, "why")) } else { String::new() };
        println!("  {:<14} {:>5} rpm {duty:>6}  ({how}){fail}   id {}", text(f, "name"), f["rpm"], text(f, "id"));
    }
    println!("Zonen:");
    for z in list(&s, "zones") {
        println!("  {}  {} LEDs   id {}", text(z, "name"), z["leds"], text(z, "id"));
    }
    Ok(())
}

fn number(s: &str) -> Result<f64> {
    s.parse().map_err(|_| format!("{s:?} is not a number"))
}

fn effect(name: &str, options: &[&str]) -> Result {
    let mut spec = json!({"effect": name});
    let mut zone = None;
    for pair in options.chunks(2) {
        match *pair {
            ["--speed", v] => spec["speed"] = json!(number(v)?),
            ["--colors", v] => spec["colors"] = v.split(',').map(str::trim).collect(),
            ["--zone", v] => zone = Some(v),
            _ => return Err(HELP.into()),
        }
    }
    match zone {
        Some(z) => call("set_zone", json!({"zone": z, "follow": false, "spec": spec}))?,
        None => call("set_global", json!({"spec": spec}))?,
    };
    Ok(())
}

fn fan(id: &str, mut change: Value) -> Result {
    let ids: Vec<String> = if id == "all" {
        list(&call("state", json!({}))?, "fans").map(|f| text(f, "id").to_string()).collect()
    } else {
        vec![id.into()]
    };
    for id in ids {
        change["fan"] = json!(id);
        call("set_fan", change.clone())?;
    }
    Ok(())
}

fn run(args: &[&str]) -> Result {
    match *args {
        ["status"] => status(),
        ["effect", name, ref options @ ..] => effect(name, options),
        ["brightness", v] => call("set_brightness", json!({"value": number(v)?})).map(drop),
        ["fan", id, "curve", c] => fan(id, json!({"mode": "curve", "curve": c})),
        ["fan", id, "fixed", v] => fan(id, json!({"mode": "fixed", "fixed": number(v)?})),
        ["fan", id, "hardware"] => fan(id, json!({"mode": "hardware"})),
        ["identify", zone] => call("identify", json!({"zone": zone})).map(drop),
        ["raw", method, ref p @ ..] => {
            let params = serde_json::from_str(p.first().unwrap_or(&"{}")).map_err(|e| format!("params: {e}"))?;
            println!("{:#}", call(method, params)?);
            Ok(())
        }
        ["-h" | "--help"] => {
            println!("{HELP}");
            Ok(())
        }
        _ => Err(HELP.into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
