//! What the tray menu says and does, depending on the service state.

use crate::i18n::translate;

/// `serviceMode`: "" while nothing special happens, "restarting", or "off" (until the next login or boot).
pub fn status(connected: bool, mode: &str) -> (&'static str, &'static str) {
    match (connected, mode) {
        (true, _) => ("Service running", "Switch off until restart"),
        (_, "restarting") => ("Service starting …", "Switch off until restart"),
        (_, "off") => ("Switched off until restart", "Start service"),
        _ => ("Service not running", "Start service"),
    }
}

/// The power entry switches the service off when it runs or is about to, otherwise starts it.
pub fn power_stops(connected: bool, mode: &str) -> bool {
    connected || mode == "restarting"
}

/// One line per device with a battery, as the app lists them: devices NeoRGB controls first,
/// then the ones only the kernel knows (they bring a name).  "Name: 80 %", "Name: 80 % (charging)",
/// "Name: last 80 %" for a device that is silent.  Words come out in `lang`.
pub fn battery_lines(state: &str, lang: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(state) else { return Vec::new() };
    let Some(bats) = v.get("batteries").and_then(|b| b.as_object()) else { return Vec::new() };
    let mut named: Vec<(&str, &serde_json::Value)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for d in v.get("devices").and_then(|d| d.as_array()).into_iter().flatten() {
        let (Some(key), Some(name)) = (d["key"].as_str(), d["name"].as_str()) else { continue };
        if let Some(b) = bats.get(key)
            && seen.insert(key)
        {
            named.push((name, b));
        }
    }
    for (key, b) in bats {
        if let Some(name) = b["name"].as_str()
            && seen.insert(key.as_str())
        {
            named.push((name, b));
        }
    }
    let tr = |t: &str| translate(t, lang);
    named
        .into_iter()
        .filter_map(|(name, b)| {
            let level = match b["percent"].as_u64() {
                Some(p) => format!("{p} %"),
                None => tr(match b["level"].as_str()? {
                    "Full" => "full",
                    "High" => "high",
                    "Normal" => "normal",
                    "Low" => "low",
                    "Critical" => "very low",
                    _ => return None,
                }),
            };
            Some(if b["old"].as_bool() == Some(true) {
                format!("{name}: {}", tr("last %1").replace("%1", &level))
            } else if b["charging"].as_bool() == Some(true) {
                format!("{name}: {level} ({})", tr("charging"))
            } else {
                format!("{name}: {level}")
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_texts() {
        let st = r#"{"devices":[{"key":"headset","name":"ASTRO A50"},{"key":"nobat","name":"Fan"}],
            "batteries":{"headset":{"percent":80,"charging":true,"old":false},
            "orgb:m":{"level":"Low","charging":false,"name":"Mouse"},
            "x":{"percent":5,"name":"Silent","old":true}}}"#;
        assert_eq!(battery_lines(st, "en"), ["ASTRO A50: 80 % (charging)", "Mouse: low", "Silent: last 5 %"]);
        assert_eq!(battery_lines(st, "de")[0], "ASTRO A50: 80 % (lädt)");
        assert_eq!(battery_lines(st, "de")[1], "Mouse: niedrig");
        assert_eq!(battery_lines(st, "de")[2], "Silent: zuletzt 5 %");
        assert!(battery_lines("{}", "en").is_empty());
        assert!(battery_lines("nonsense", "en").is_empty());
    }

    #[test]
    fn texts_per_state() {
        assert_eq!(status(true, "").0, "Service running");
        assert_eq!(status(false, "restarting").0, "Service starting …");
        assert_eq!(status(false, "off"), ("Switched off until restart", "Start service"));
        assert_eq!(status(false, "").1, "Start service");
    }

    #[test]
    fn power_entry() {
        assert!(power_stops(true, "") && power_stops(false, "restarting"));
        assert!(!power_stops(false, "") && !power_stops(false, "off"));
    }

    #[test]
    fn every_tray_text_has_german() {
        for (c, m) in [(true, ""), (false, "restarting"), (false, "off"), (false, "")] {
            let (s, p) = status(c, m);
            for t in [s, p, "Open window", "Restart service", "Quit (service keeps running)"] {
                assert_ne!(translate(t, "de"), t, "{t}");
            }
        }
    }
}
