//! User interface languages.
//!
//! The source texts are German.  `data/en.json` maps each one to English;
//! `PATTERNS` covers texts the daemon builds with numbers or names in them
//! ("Lüfter 3", "WLED unter 10.0.5.120 nicht erreichbar (...)").  The Qt
//! translator calls `translate()`, so QML's `qsTr()` and texts that come from
//! the daemon go through the same table.
//!
//! Placeholders are Qt style (%1, %2) and stay in place; QML fills them with
//! `.arg()` after translating.

use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

pub const LANGUAGES: [(&str, &str); 2] = [("de", "Deutsch"), ("en", "English")];

pub fn is_language(id: &str) -> bool {
    LANGUAGES.iter().any(|(k, _)| *k == id)
}

static EN: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../data/en.json")).expect("data/en.json"));

/// Captured parts are translated too, so "Wasser (AIO) fehlt" becomes "Liquid (AIO) missing".
static PATTERNS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"Lüfter (\d+)", "Fan {0}"),
        (r"GPU-Lüfter (\d+)", "GPU fan {0}"),
        (r"RGB-Port (\d+)", "RGB port {0}"),
        (r"Kanal (\d+)", "Channel {0}"),
        (r"Kanal (\d+) gibt es nicht", "There is no channel {0}"),
        (r"Temperaturfühler (\d+)", "Temperature probe {0}"),
        (r"Mainboard-Lüfter · (.+)", "Mainboard fans · {0}"),
        (r"Profil (\d+)", "Profile {0}"),
        (r"(\d+) LEDs", "{0} LEDs"),
        (r"Wasser über (\d+) °C", "Liquid above {0} °C"),
        (r"GStreamer/PyGObject fehlt: (.*)", "GStreamer/PyGObject missing: {0}"),
        (r"(.+) fehlt", "{0} missing"),
        (r"WLED unter (.+) nicht erreichbar \((.*)\)", "WLED at {0} not reachable ({1})"),
        (r"(.+) ist kein WLED-Gerät", "{0} is not a WLED device"),
        (r"(.+) ist schon eingetragen", "{0} is already added"),
    ]
    .into_iter()
    .map(|(p, t)| (Regex::new(&format!(r"\A(?:{p})\z")).expect("pattern"), t))
    .collect()
});

/// `text` in `lang`; unknown texts (names the user typed, hardware labels) come back unchanged.
pub fn translate(text: &str, lang: &str) -> String {
    if lang != "en" || text.is_empty() {
        return text.to_string();
    }
    if let Some(hit) = EN.get(text) {
        return hit.clone();
    }
    for (rx, tmpl) in PATTERNS.iter() {
        if let Some(m) = rx.captures(text) {
            let mut out = tmpl.to_string();
            for i in 1..m.len() {
                out = out.replace(&format!("{{{}}}", i - 1), &translate(&m[i], lang));
            }
            return out;
        }
    }
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn qml_files() -> Vec<(String, String)> {
        let dir: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../neorgb/gui/qml");
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "qml"))
            .collect();
        files.sort();
        files
            .into_iter()
            .map(|p| (p.file_name().unwrap().to_string_lossy().into(), std::fs::read_to_string(&p).unwrap()))
            .collect()
    }

    /// String literals in one line: (start offset of the content, content).
    fn literals(line: &str) -> Vec<(usize, &str)> {
        let (mut out, mut open, mut esc) = (vec![], None, false);
        for (i, c) in line.char_indices() {
            match (open, c) {
                (Some(_), _) if esc => esc = false,
                (Some(_), '\\') => esc = true,
                (Some(s), '"') => {
                    out.push((s, &line[s..i]));
                    open = None;
                }
                (None, '"') => open = Some(i + 1),
                _ => {}
            }
        }
        out
    }

    #[test]
    fn every_qml_text_has_english() {
        let mut missing = vec![];
        for (name, src) in qml_files() {
            for line in src.lines() {
                for (start, lit) in literals(line) {
                    if line[..start - 1].ends_with("qsTr(") && !EN.contains_key(lit) {
                        missing.push(format!("{name}: {lit}"));
                    }
                }
            }
        }
        assert_eq!(missing, Vec::<String>::new());
    }

    #[test]
    fn no_german_text_outside_qstr() {
        let bilingual = [
            "Sprache wählen · Choose language",
            "Lässt sich jederzeit unter Einstellungen ändern. · You can change this any time under Settings.",
        ];
        let mut found = vec![];
        for (name, src) in qml_files() {
            for line in src.lines().filter(|l| !l.trim_start().starts_with("//")) {
                for (start, lit) in literals(line) {
                    let umlaut = lit.chars().any(|c| "äöüÄÖÜß".contains(c));
                    if umlaut && !line[..start - 1].ends_with("qsTr(") && !bilingual.contains(&lit) {
                        found.push(format!("{name}: {lit}"));
                    }
                }
            }
        }
        assert_eq!(found, Vec::<String>::new());
    }

    /// Names the daemon sends: effects, profile presets and curves.
    #[test]
    fn daemon_names_have_english() {
        let b: serde_json::Value = serde_json::from_str(include_str!("../../neorgbd/src/builtin.json")).unwrap();
        let mut names = vec![];
        for part in [&b["effects"], &b["config"]["cooling"]["curves"]] {
            names.extend(part.as_object().unwrap().values().map(|v| v["name"].as_str().unwrap().to_string()));
        }
        names.extend(b["presets"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_string()));
        assert!(names.len() > 10);
        let missing: Vec<_> = names.iter().filter(|n| !EN.contains_key(n.as_str())).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    /// While neorgb/i18n.py still exists, its patterns must match ours (the table is synced by script).
    #[test]
    fn patterns_match_the_python_table() {
        let py = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../neorgb/i18n.py");
        let Ok(src) = std::fs::read_to_string(py) else { return };
        let rx = Regex::new(r#"(?m)^    \(r"(.+)", "(.+)"\),$"#).unwrap();
        let theirs: Vec<_> = rx.captures_iter(&src).map(|c| (c[1].to_string(), c[2].to_string())).collect();
        let ours: Vec<_> = PATTERNS.iter().map(|(r, t)| (r.as_str().to_string(), t.to_string())).collect();
        let ours: Vec<_> = ours.into_iter().map(|(r, t)| (r[5..r.len() - 3].to_string(), t)).collect();
        assert_eq!(ours, theirs);
    }

    #[test]
    fn patterns() {
        assert_eq!(translate("Lüfter 3", "en"), "Fan 3");
        assert_eq!(translate("Wasser (AIO) fehlt", "en"), "Liquid (AIO) missing");
        assert_eq!(
            translate("WLED unter 10.0.0.9 nicht erreichbar (timed out)", "en"),
            "WLED at 10.0.0.9 not reachable (timed out)"
        );
        assert_eq!(translate("Kanal 2 gibt es nicht", "en"), "There is no channel 2");
        assert_eq!(translate("Mein Lüfter", "en"), "Mein Lüfter"); // names the user typed stay
        assert_eq!(translate("Lüfter 3", "de"), "Lüfter 3");
    }

    #[test]
    fn table_and_qt_placeholders() {
        assert_eq!(translate("Kühlung", "en"), "Cooling");
        assert_eq!(translate("%1 LEDs", "en"), "%1 LEDs");
        assert_eq!(translate("", "en"), "");
        assert!(EN.len() > 250);
    }
}
