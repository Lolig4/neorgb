//! The app's texts for what the service shows itself: notifications and the tray menu.  The app
//! may be closed then.

use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

/// The app's German texts.
static DE: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../../neorgb-gui/data/de.json")).expect("the German texts"));

/// The language chosen in the app, which keeps its settings next to ours, or the system's.
pub fn german(dir: &Path) -> bool {
    let app = std::fs::read_to_string(dir.join("NeoRGB.conf")).unwrap_or_default();
    let chosen = app.lines().find_map(|l| l.strip_prefix("language=")).map(str::trim);
    let system =
        || ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
    chosen.map(String::from).or_else(system).is_some_and(|l| l.starts_with("de"))
}

/// An English text in German if `de`.
pub fn say(t: &str, de: bool) -> String {
    if de { DE.get(t).cloned().unwrap_or_else(|| t.into()) } else { t.to_string() }
}
