//! What the tray menu says and does, depending on the service state.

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::translate;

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
