//! What the tray menu says and does, depending on the service state.

/// `serviceMode`: "" while nothing special happens, "restarting", or "off" (until the next login or boot).
pub fn status(connected: bool, mode: &str) -> (&'static str, &'static str) {
    match (connected, mode) {
        (true, _) => ("Dienst läuft", "Ausschalten bis zum Neustart"),
        (_, "restarting") => ("Dienst startet …", "Ausschalten bis zum Neustart"),
        (_, "off") => ("Ausgeschaltet bis zum Neustart", "Dienst starten"),
        _ => ("Dienst läuft nicht", "Dienst starten"),
    }
}

/// The power entry switches the service off when it runs or is about to, otherwise starts it.
pub fn power_stops(connected: bool, mode: &str) -> bool {
    connected || mode == "restarting"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::translate;

    #[test]
    fn texts_per_state() {
        assert_eq!(status(true, "").0, "Dienst läuft");
        assert_eq!(status(false, "restarting").0, "Dienst startet …");
        assert_eq!(status(false, "off"), ("Ausgeschaltet bis zum Neustart", "Dienst starten"));
        assert_eq!(status(false, "").1, "Dienst starten");
    }

    #[test]
    fn power_entry() {
        assert!(power_stops(true, "") && power_stops(false, "restarting"));
        assert!(!power_stops(false, "") && !power_stops(false, "off"));
    }

    #[test]
    fn every_tray_text_has_english() {
        for (c, m) in [(true, ""), (false, "restarting"), (false, "off"), (false, "")] {
            let (s, p) = status(c, m);
            for t in [s, p, "Fenster öffnen", "Dienst neu starten", "Beenden (Dienst läuft weiter)"] {
                assert_ne!(translate(t, "en"), t, "{t}");
            }
        }
    }
}
