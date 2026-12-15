//! Which language the UI starts in and what choosing one does.

use crate::i18n::is_language;

#[derive(Debug, PartialEq)]
pub struct Language {
    pub id: String,
    /// False until the user picked one (the picker shows over the window until then).
    pub chosen: bool,
    /// Set through NEORGB_LANG (screenshots, tests): never saved.
    pub fixed: bool,
}

pub struct Set {
    pub save: bool,
    pub changed: bool,
}

impl Language {
    /// NEORGB_LANG > saved choice > what the picker shows behind itself until the user picks.
    pub fn initial(forced: &str, saved: &str, system_is_german: bool) -> Self {
        let fixed = is_language(forced);
        let id = if fixed { forced } else { saved };
        let chosen = is_language(id);
        let id = if chosen {
            id
        } else if system_is_german {
            "de"
        } else {
            "en"
        };
        Self { id: id.into(), chosen, fixed }
    }

    /// `None` for an unknown language.
    pub fn set(&mut self, id: &str) -> Option<Set> {
        if !is_language(id) {
            return None;
        }
        let changed = id != self.id || !self.chosen;
        self.id = id.into();
        self.chosen = true;
        Some(Set { save: !self.fixed, changed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forced_beats_saved_beats_system() {
        let l = Language::initial("de", "en", false);
        assert_eq!((l.id.as_str(), l.chosen, l.fixed), ("de", true, true));
        let l = Language::initial("", "en", true);
        assert_eq!((l.id.as_str(), l.chosen, l.fixed), ("en", true, false));
        let l = Language::initial("klingon", "", true);
        assert_eq!((l.id.as_str(), l.chosen, l.fixed), ("de", false, false));
        let l = Language::initial("", "fr", false);
        assert_eq!((l.id.as_str(), l.chosen), ("en", false));
    }

    #[test]
    fn choosing_saves_unless_forced() {
        let mut l = Language::initial("", "", false);
        assert!(l.set("xx").is_none());
        let s = l.set("en").unwrap();
        assert!(s.save && s.changed && l.chosen); // picking the language that was shown still counts
        let s = l.set("en").unwrap();
        assert!(s.save && !s.changed);
        let mut f = Language::initial("de", "", false);
        let s = f.set("en").unwrap();
        assert!(!s.save && s.changed);
    }
}
