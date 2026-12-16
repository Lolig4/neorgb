//! Everything the Qt objects need decided for them: what to send, what a reply
//! changes, which language is on.

use crate::lang::Language;
use crate::proto::{Client, Reply};
use crate::{i18n, store::Store};
use serde_json::Value;
use std::time::Instant;

pub enum Event {
    /// One store key changed (key, new value as JSON).
    Store(&'static str, String),
    State(String),
    Frame(String),
    History(String, String),
    Mutated,
    Toast(String),
}

pub struct Core {
    pub client: Client,
    pub lang: Language,
    store: Store,
    /// The service's uptime as last reported, and when that was.
    uptime: Option<(f64, Instant)>,
}

impl Core {
    pub fn new(lang: Language) -> Self {
        Self { client: Client::default(), lang, store: Store::default(), uptime: None }
    }

    pub fn uptime(&self) -> Option<f64> {
        self.uptime.map(|(u, at)| u + at.elapsed().as_secs_f64())
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Event> {
        let mut out = vec![];
        for reply in self.client.feed(bytes) {
            match reply {
                Reply::State(s) => {
                    self.uptime = s["uptime"].as_f64().map(|u| (u, Instant::now()));
                    out.extend(self.store.update(&s).into_iter().map(|(k, v)| Event::Store(k, v.to_string())));
                    out.push(Event::State(s.to_string()));
                }
                Reply::Frame(f) => out.push(Event::Frame(f.to_string())),
                Reply::History(id, h) => out.push(Event::History(id, h.to_string())),
                Reply::Mutated => out.push(Event::Mutated),
                Reply::Error(e) => out.push(Event::Toast(i18n::translate(&e, &self.lang.id))),
                Reply::Other => {}
            }
        }
        out
    }

    pub fn t(&self, text: &str) -> String {
        i18n::translate(text, &self.lang.id)
    }
}

/// Params from QML as JSON text; anything but an object means none.
pub fn params(json: &str) -> Value {
    serde_json::from_str(json).ok().filter(Value::is_object).unwrap_or_else(|| Value::Object(Default::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core() -> Core {
        Core::new(Language::initial("en", "", false))
    }

    #[test]
    fn state_reply_gives_store_events_then_state() {
        let mut c = core();
        c.client.request("state", Value::Null, "");
        let ev = c.feed(b"{\"id\":1,\"result\":{\"uptime\":42.5,\"fans\":[]}}\n");
        assert!(matches!(ev.last(), Some(Event::State(_))));
        assert_eq!(ev.iter().filter(|e| matches!(e, Event::Store(..))).count(), crate::store::KEYS.len());
        assert!(c.uptime().is_some_and(|u| (42.5..43.5).contains(&u)));
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(c.uptime().unwrap() > 42.515); // goes on between two states
        // the same state again: the state signal still goes, the store stays quiet
        c.client.request("state", Value::Null, "");
        let ev = c.feed(b"{\"id\":2,\"result\":{\"uptime\":42.5,\"fans\":[]}}\n");
        assert_eq!(ev.len(), 1);
    }

    #[test]
    fn errors_come_back_translated() {
        let mut c = core();
        c.client.request("x", Value::Null, "mutate");
        let ev = c.feed(b"{\"id\":1,\"error\":\"Kurve wird noch verwendet\"}\n");
        assert!(matches!(&ev[..], [Event::Toast(t)] if t == "The curve is still in use"));
    }

    #[test]
    fn params_must_be_an_object() {
        assert_eq!(params(r#"{"a":1}"#), serde_json::json!({"a": 1}));
        assert_eq!(params("null"), serde_json::json!({}));
        assert_eq!(params(""), serde_json::json!({}));
        assert_eq!(params("[1]"), serde_json::json!({}));
    }
}
