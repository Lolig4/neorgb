//! What the grey tray icon says.  The app only shows it while the service is off; otherwise the
//! icon is the service's own (`crates/neorgbd/src/tray.rs`).

/// `mode`: "" while nothing special happens, "restarting", or "off" (until the next login or boot).
pub fn status(mode: &str) -> &'static str {
    match mode {
        "restarting" => "Service starting …",
        "off" => "Switched off until restart",
        _ => "Service not running",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::translate;

    #[test]
    fn every_tray_text_has_german() {
        for t in [status(""), status("restarting"), status("off"), "Start service", "Quit NeoRGB"] {
            assert_ne!(translate(t, "de"), t, "{t}");
        }
    }
}
