//! User interface languages.
//!
//! The source texts are English.  `data/de.json` maps each one to German; `PATTERNS`
//! covers texts the daemon builds with numbers or names in them ("Fan 3", "WLED at
//! 10.0.5.120 not reachable (...)").  The Qt translator calls `translate()`, so QML's
//! `qsTr()` and texts that come from the daemon go through the same table.
//!
//! Older versions spoke German at the source, and configs still hold some of it (names of
//! curves and effects saved back then): in English those are looked up the other way round.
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

static DE: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../data/de.json")).expect("data/de.json"));

/// German back to English, for German texts from older configs.
static EN: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| DE.iter().map(|(en, de)| (de.clone(), en.clone())).collect());

/// (English, German); each side can be matched, and fills the other one.
/// Captured parts are translated too, so "Liquid (AIO) missing" becomes "Wasser (AIO) fehlt".
const PAIRS: [(&str, &str); 29] = [
    (r"The device did not take the setting \((.*)\)", r"Das Gerät hat die Einstellung nicht angenommen \((.*)\)"),
    (r"Slot (\d+)", r"Platz (\d+)"),
    (r"(.+) \(factory\)", r"(.+) \(ab Werk\)"),
    (r"Fan (\d+)", r"Lüfter (\d+)"),
    (r"GPU fan (\d+)", r"GPU-Lüfter (\d+)"),
    (r"Case fan (\d+)", r"Gehäuselüfter (\d+)"),
    (r"RGB port (\d+)", r"RGB-Port (\d+)"),
    (r"Channel (\d+)", r"Kanal (\d+)"),
    (r"There is no channel (\d+)", r"Kanal (\d+) gibt es nicht"),
    (r"Temperature probe (\d+)", r"Temperaturfühler (\d+)"),
    (r"Mainboard fans · (.+)", r"Mainboard-Lüfter · (.+)"),
    (r"Profile (\d+)", r"Profil (\d+)"),
    (r"Light of the mouse (\d+)", r"Licht der Maus (\d+)"),
    (r"(\d+) LEDs", r"(\d+) LEDs"),
    (r"Liquid above (\d+) °C", r"Wasser über (\d+) °C"),
    (r"GStreamer/PyGObject missing: (.*)", r"GStreamer/PyGObject fehlt: (.*)"),
    (r"(.+) missing", r"(.+) fehlt"),
    (r"Easy-Shift \+ (.+)", r"Easy-Shift \+ (.+)"),
    (r"The mouse did not take the setting \((.*)\)", r"Die Maus hat die Einstellung nicht angenommen \((.*)\)"),
    (r"WLED at (.+) not reachable \((.*)\)", r"WLED unter (.+) nicht erreichbar \((.*)\)"),
    (r"(.+) is not a WLED device", r"(.+) ist kein WLED-Gerät"),
    (r"(.+) is already added", r"(.+) ist schon eingetragen"),
    (r"(\d+) LEDs do not fit, (\d+) are set", r"(\d+) LEDs passen nicht, eingestellt sind (\d+)"),
    (r"at most (\d+) LEDs", r"höchstens (\d+) LEDs"),
    (r"unknown shape (.+)", r"unbekannte Form (.+)"),
    (r"unknown part (.+)", r"unbekanntes Bauteil (.+)"),
    (r"Home Assistant not reachable \((.*)\)", r"Home Assistant nicht erreichbar \((.*)\)"),
    (r"(.+): not built into the new service yet", r"(.+): im neuen Dienst noch nicht eingebaut"),
    (r"(.+) not found", r"(.+) nicht gefunden"),
];

/// A pattern turned into what fills in the other side: groups become {0}, {1}, …
fn template(p: &str) -> String {
    let groups = Regex::new(r"\((?:\\d\+|\.\+|\.\*)\)").expect("groups");
    let mut n = 0;
    let out = groups.replace_all(p, |_: &regex::Captures| {
        n += 1;
        format!("{{{}}}", n - 1)
    });
    out.replace(r"\(", "(").replace(r"\)", ")").replace(r"\+", "+")
}

type Patterns = Vec<(Regex, String)>;

fn patterns(german_side: bool) -> Patterns {
    PAIRS
        .iter()
        .map(|(en, de)| {
            let (from, to) = if german_side { (de, en) } else { (en, de) };
            (Regex::new(&format!(r"\A(?:{from})\z")).expect("pattern"), template(to))
        })
        .collect()
}

/// English texts to German, and old German ones to English.
static TO_DE: LazyLock<Patterns> = LazyLock::new(|| patterns(false));
static TO_EN: LazyLock<Patterns> = LazyLock::new(|| patterns(true));

/// `text` in `lang`; unknown texts (names the user typed, hardware labels) come back unchanged.
pub fn translate(text: &str, lang: &str) -> String {
    let (table, pats) = match lang {
        "de" => (&*DE, &*TO_DE),
        "en" => (&*EN, &*TO_EN),
        _ => return text.to_string(),
    };
    if text.is_empty() {
        return String::new();
    }
    if let Some(hit) = table.get(text) {
        return hit.clone();
    }
    for (rx, tmpl) in pats.iter() {
        if let Some(m) = rx.captures(text) {
            let mut out = tmpl.clone();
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
        let dir: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("qml");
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

    /// What QML makes of a literal: \\ and \" stand for one character.
    fn unescape(lit: &str) -> String {
        let (mut out, mut esc) = (String::new(), false);
        for c in lit.chars() {
            if esc || c != '\\' {
                out.push(c);
                esc = false;
            } else {
                esc = true;
            }
        }
        out
    }

    #[test]
    fn every_qml_text_has_german() {
        let mut missing = vec![];
        for (name, src) in qml_files() {
            for line in src.lines() {
                for (start, lit) in literals(line) {
                    if line[..start - 1].ends_with("qsTr(") && !DE.contains_key(&unescape(lit)) {
                        missing.push(format!("{name}: {lit}"));
                    }
                }
            }
        }
        assert_eq!(missing, Vec::<String>::new());
    }

    /// The source texts are English: German in qsTr() belongs in de.json.
    #[test]
    fn qml_texts_are_english() {
        let mut found = vec![];
        for (name, src) in qml_files() {
            for line in src.lines() {
                for (start, lit) in literals(line) {
                    if line[..start - 1].ends_with("qsTr(") && lit.chars().any(|c| "äöüÄÖÜß".contains(c)) {
                        found.push(format!("{name}: {lit}"));
                    }
                }
            }
        }
        assert_eq!(found, Vec::<String>::new());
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

    /// Texts the sources of device settings send: `text("...")` in their code.
    #[test]
    fn source_texts_have_german() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../neorgbd/src/sources");
        let (mut missing, mut seen) = (vec![], 0);
        let list = |d: PathBuf| std::fs::read_dir(d).unwrap().flatten().map(|f| f.path());
        let files = list(dir.clone())
            .chain(list(dir.join("openrazer")))
            .chain([dir.join("../conflicts.rs"), dir.join("../tray.rs")]);
        for file in files.filter(|f| f.extension().is_some_and(|e| e == "rs") && !f.ends_with("tests.rs")) {
            let src = std::fs::read_to_string(&file).unwrap();
            // the tests of a source use made-up texts
            let src = src.split("#[cfg(test)]").next().unwrap_or("");
            for line in src.lines() {
                for (start, lit) in literals(line) {
                    if line[..start - 1].ends_with("text(") {
                        seen += 1;
                        if !DE.contains_key(&unescape(lit)) {
                            missing.push(format!("{}: {lit}", file.display()));
                        }
                    }
                }
            }
        }
        assert!(seen > 10);
        assert_eq!(missing, Vec::<String>::new());
        assert_eq!(translate("Light of the mouse 2", "de"), "Licht der Maus 2");
    }

    /// The same for the settings that come from C: `T_("...")`, maybe split over lines.
    #[test]
    fn library_texts_have_german() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../libratbag/src/hidpp-settings");
        let call = Regex::new(r#"T_\(((?:\s*"(?:[^"\\]|\\.)*")+)\s*\)"#).unwrap();
        let part = Regex::new(r#""((?:[^"\\]|\\.)*)""#).unwrap();
        let (mut missing, mut seen) = (vec![], 0);
        for file in std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path()) {
            let src = std::fs::read_to_string(&file).unwrap();
            for m in call.captures_iter(&src) {
                let text: String = part.captures_iter(&m[1]).map(|p| unescape(&p[1])).collect();
                seen += 1;
                if !DE.contains_key(&text) {
                    missing.push(text);
                }
            }
        }
        assert!(seen > 100);
        assert_eq!(missing, Vec::<String>::new());
    }

    /// Names the daemon sends: effects, profile presets and curves.
    #[test]
    fn daemon_names_have_german() {
        let b: serde_json::Value = serde_json::from_str(include_str!("../../neorgbd/src/builtin.json")).unwrap();
        let mut names = vec![];
        for part in [&b["effects"], &b["config"]["cooling"]["curves"]] {
            names.extend(part.as_object().unwrap().values().map(|v| v["name"].as_str().unwrap().to_string()));
        }
        names.extend(b["presets"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_string()));
        names.extend(b["kb_layouts"].as_object().unwrap().values().map(|v| v.as_str().unwrap().to_string()));
        names.extend(b["components"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap().to_string()));
        assert!(names.len() > 10);
        let missing: Vec<_> = names.iter().filter(|n| !DE.contains_key(n.as_str())).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn patterns() {
        assert_eq!(translate("Fan 3", "de"), "Lüfter 3");
        assert_eq!(translate("Liquid (AIO) missing", "de"), "Wasser (AIO) fehlt");
        assert_eq!(
            translate("WLED at 10.0.0.9 not reachable (timed out)", "de"),
            "WLED unter 10.0.0.9 nicht erreichbar (timed out)"
        );
        assert_eq!(translate("There is no channel 2", "de"), "Kanal 2 gibt es nicht");
        assert_eq!(translate("64 LEDs do not fit, 60 are set", "de"), "64 LEDs passen nicht, eingestellt sind 60");
        assert_eq!(translate("My fan", "de"), "My fan"); // names the user typed stay
        assert_eq!(translate("Fan 3", "en"), "Fan 3");
    }

    /// Configs from before still hold German names; in English they read English.
    #[test]
    fn older_german_texts() {
        assert_eq!(translate("Leise", "en"), "Quiet");
        assert_eq!(translate("Lüfter 3", "en"), "Fan 3");
        assert_eq!(translate("Wasser (AIO) fehlt", "en"), "Liquid (AIO) missing");
        assert_eq!(translate("Leise", "de"), "Leise");
    }

    #[test]
    fn table_and_qt_placeholders() {
        assert_eq!(translate("Cooling", "de"), "Kühlung");
        assert_eq!(translate("%1 LEDs", "de"), "%1 LEDs");
        assert_eq!(translate("", "de"), "");
        assert!(DE.len() > 250);
    }
}
