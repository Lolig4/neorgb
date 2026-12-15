//! The daemon protocol: JSON lines over a Unix socket, one reply per request.
//! Nothing here touches a socket, the Qt side moves the bytes.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;

/// `$XDG_RUNTIME_DIR`, or `/run/user/<uid>` like the service falls back to.
pub fn runtime_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("XDG_RUNTIME_DIR") {
        return d.into();
    }
    use std::os::unix::fs::MetadataExt;
    let uid = std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0);
    PathBuf::from(format!("/run/user/{uid}"))
}

pub fn socket_path() -> PathBuf {
    runtime_dir().join("neorgb.sock")
}

/// A second launch shows the running window through this one.
pub fn gui_socket_path() -> PathBuf {
    runtime_dir().join("neorgb-gui.sock")
}

#[derive(Debug, PartialEq)]
pub enum Reply {
    State(Value),
    Frame(Value),
    History(String, Value),
    /// A change went through; the state is polled again shortly.
    Mutated,
    /// Something else the daemon answered (the quit request).
    Other,
    Error(String),
}

#[derive(Default)]
pub struct Client {
    next_id: u64,
    pending: HashMap<u64, String>,
    buf: Vec<u8>,
}

impl Client {
    /// The line to send.  `tag` says what the reply is for; it defaults to the method.
    pub fn request(&mut self, method: &str, params: Value, tag: &str) -> String {
        self.next_id += 1;
        self.pending.insert(self.next_id, if tag.is_empty() { method } else { tag }.to_string());
        let params = if params.is_null() { json!({}) } else { params };
        format!("{}\n", json!({"id": self.next_id, "method": method, "params": params}))
    }

    pub fn is_pending(&self, tag: &str) -> bool {
        self.pending.values().any(|t| t == tag)
    }

    /// The connection dropped: no reply to what was in flight will come.
    pub fn reset(&mut self) {
        self.pending.clear();
        self.buf.clear();
    }

    /// Bytes from the socket in, finished replies out.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Reply> {
        self.buf.extend_from_slice(bytes);
        let mut out = vec![];
        while let Some(end) = self.buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=end).collect();
            let Ok(res) = serde_json::from_slice::<Value>(&line) else { continue };
            let tag = res["id"].as_u64().and_then(|id| self.pending.remove(&id)).unwrap_or_default();
            if let Some(err) = res.get("error") {
                out.push(Reply::Error(err.as_str().map_or_else(|| err.to_string(), str::to_string)));
                continue;
            }
            let r = res["result"].clone();
            out.push(match tag.as_str() {
                "state" => Reply::State(r),
                "frame" => Reply::Frame(r),
                "mutate" => Reply::Mutated,
                t if t.starts_with("history:") => Reply::History(t["history:".len()..].to_string(), r),
                _ => Reply::Other,
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_lines_and_tags() {
        let mut c = Client::default();
        let l = c.request("state", Value::Null, "");
        assert_eq!(serde_json::from_str::<Value>(&l).unwrap(), json!({"id": 1, "method": "state", "params": {}}));
        assert!(l.ends_with('\n') && c.is_pending("state") && !c.is_pending("frame"));
        c.request("set_global", json!({"spec": {"speed": 3}}), "mutate");
        assert!(c.is_pending("mutate") && !c.is_pending("set_global"));
        c.reset();
        assert!(!c.is_pending("state"));
    }

    #[test]
    fn replies_split_across_reads_and_batched() {
        let mut c = Client::default();
        c.request("state", Value::Null, "");
        c.request("history", json!({}), "history:cpu");
        c.request("x", json!({}), "mutate");
        assert!(c.feed(br#"{"id":1,"result":{"uptim"#).is_empty());
        let r = c.feed(b"e\":2}}\n{\"id\":2,\"result\":[1,2]}\n{\"id\":3,\"result\":null}\n");
        assert_eq!(
            r,
            vec![Reply::State(json!({"uptime": 2})), Reply::History("cpu".into(), json!([1, 2])), Reply::Mutated]
        );
        assert!(!c.is_pending("state"));
    }

    #[test]
    fn errors_garbage_and_unknown_ids() {
        let mut c = Client::default();
        c.request("a", json!({}), "mutate");
        let r = c.feed(b"not json\n{\"id\":1,\"error\":\"Kanal 2 gibt es nicht\"}\n{\"id\":99,\"result\":1}\n");
        assert_eq!(r, vec![Reply::Error("Kanal 2 gibt es nicht".into()), Reply::Other]);
        assert!(!c.is_pending("mutate")); // an error still answers the request
    }

    #[test]
    fn reset_drops_a_half_line() {
        let mut c = Client::default();
        c.request("state", Value::Null, "");
        c.feed(b"{\"id\":1,");
        c.reset();
        c.request("state", Value::Null, "");
        assert_eq!(c.feed(b"{\"id\":2,\"result\":{}}\n"), vec![Reply::State(json!({}))]);
    }
}
