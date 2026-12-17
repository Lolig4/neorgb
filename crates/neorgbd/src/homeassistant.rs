//! Home Assistant: room lights flash when the screen spikes bright.
//!
//! Watches the same screen capture as the "screen" effect.  When the picture gets much
//! brighter than it just was (a strobe in a rave video), the configured entities go on;
//! they go off again when the spike is over.  Calls go through Home Assistant's REST API
//! with a long-lived access token, which never leaves this service.
//!
//! Switching is limited to `max_rate` flashes per second.  The lights get back the state
//! they had when flashing was switched on, also when the service stops.

use crate::Shared;
use crate::screen::Frame;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// A flash stays on at least this long, so that the lamp visibly lights up.
const MIN_ON: f64 = 0.04;
/// And at most this long, even if the picture stays bright.
const MAX_FLASH: f64 = 0.2;
/// Without screen frames this long the lights go off.
const NO_FRAME: Duration = Duration::from_secs(2);
/// Share of the brightest pixels the level is taken from.
const TOP: f64 = 0.25;

/// Brightness of the brightest quarter of the picture, 0..1.  Light beams and strobes
/// rarely fill the screen; a dark crowd below them must not average them away.
pub fn highlight(frame: &[u8]) -> f64 {
    let mut lum: Vec<u32> = frame
        .as_chunks::<3>()
        .0
        .iter()
        .map(|[r, g, b]| 54 * u32::from(*r) + 183 * u32::from(*g) + 19 * u32::from(*b))
        .collect();
    if lum.is_empty() {
        return 0.0;
    }
    lum.sort_unstable();
    let k = ((lum.len() as f64 * TOP) as usize).max(1);
    let top: u64 = lum[lum.len() - k..].iter().map(|v| u64::from(*v)).sum();
    top as f64 / (k as f64 * 255.0 * 256.0)
}

/// Decides from a stream of brightness values whether the light is on.
///
/// Only short peaks flash: the picture has to jump well above where it just was *and*
/// reach the threshold.  The light then stays on for the peak, at most [`MAX_FLASH`], and
/// the next flash needs the picture to come down first.  A long bright stretch gives at
/// most one flash at its start, not a lit room.
pub struct SpikeDetector {
    baseline: Option<f64>,
    on: bool,
    armed: bool,
    on_since: f64,
    last_switch: f64,
    last_t: Option<f64>,
    bright: f64,
    delta: f64,
    gap: f64,
}

impl SpikeDetector {
    pub fn new(threshold: f64, max_rate: f64) -> Self {
        let mut d = SpikeDetector {
            baseline: None,
            on: false,
            armed: true,
            on_since: 0.0,
            last_switch: f64::NEG_INFINITY,
            last_t: None,
            bright: 0.0,
            delta: 0.0,
            gap: 0.0,
        };
        d.configure(threshold, max_rate);
        d
    }

    /// `threshold` in percent of [`highlight`]; tuned on a rave video: a calm stage is
    /// about 38 %, beams all over about 60 %.
    pub fn configure(&mut self, threshold: f64, max_rate: f64) {
        self.bright = (threshold / 100.0).clamp(0.05, 1.0); // a peak must reach this
        self.delta = (0.28 * self.bright).max(0.06); // and jump this far above the recent picture
        self.gap = 1.0 / max_rate.clamp(0.5, 20.0) / 2.0; // on and off make one flash
    }

    pub fn step(&mut self, lum: f64, t: f64) -> bool {
        let dt = self.last_t.map_or(0.05, |last| (t - last).clamp(0.0, 0.5));
        self.last_t = Some(t);
        let base = *self.baseline.get_or_insert(lum);
        let rise = lum - base;
        if !self.armed && (lum < self.bright - 0.05 || rise < self.delta * 0.5) {
            self.armed = true; // the picture came down again: ready for the next peak
        }
        let want = if self.on {
            let held = t - self.on_since;
            held < MIN_ON || (held < MAX_FLASH && lum >= self.bright - 0.05 && rise >= self.delta * 0.5)
        } else {
            self.armed && lum >= self.bright && rise >= self.delta
        };
        if want != self.on && t - self.last_switch >= self.gap {
            self.on = want;
            self.last_switch = t;
            if want {
                self.on_since = t;
                self.armed = false;
            }
        }
        // dark follows fast, bright slower: a strobe barely lifts the baseline, and a fade
        // over a second or more never gets far enough ahead of it to flash
        let tau = if lum < base { 0.25 } else { 0.5 };
        self.baseline = Some(base + (lum - base) * (dt / tau).min(1.0));
        self.on
    }

    pub fn baseline(&self) -> f64 {
        self.baseline.unwrap_or(0.0)
    }
}

/// What the app shows about the link.
#[derive(Default)]
pub struct Status {
    pub active: bool,
    pub on: bool,
    pub level: f64,
    pub baseline: f64,
    pub flashes: u64,
    pub error: String,
    /// The server answered the last time we asked.
    pub reachable: bool,
    /// Result of the last connection test.
    pub test: Value,
}

impl Status {
    pub fn describe(&self, screen_error: &str) -> Value {
        json!({"active": self.active, "on": self.on, "level": (self.level * 1000.0).round() / 1000.0,
               "baseline": (self.baseline * 1000.0).round() / 1000.0, "flashes": self.flashes, "error": self.error,
               "screen_error": if self.active { screen_error } else { "" }, "test": self.test})
    }
}

/// Entity ids from a list or from text separated by commas or spaces.
pub fn parse_entities(v: &Value) -> Vec<String> {
    let items: Vec<String> = match v {
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
        Value::String(s) => s.replace(',', " ").split_whitespace().map(String::from).collect(),
        _ => vec![],
    };
    let mut out: Vec<String> = vec![];
    for e in items.into_iter().map(|e| e.trim().to_lowercase()) {
        if e.contains('.') && !out.contains(&e) {
            out.push(e);
        }
    }
    out
}

/// Home Assistant's REST API; the agent keeps the connection open between calls.
pub struct Client {
    agent: ureq::Agent,
    base: String,
    token: String,
}

impl Client {
    /// `homeassistant.local`, `http://10.0.0.5:8123/` ...; without a port 8123.
    pub fn new(url: &str, token: &str) -> Result<Self, String> {
        let url = url.trim().trim_end_matches('/');
        if url.starts_with("https://") {
            return Err(
                "Nur http:// geht, bitte die Adresse im Heimnetz eintragen (z. B. http://homeassistant.local:8123)"
                    .into(),
            );
        }
        let rest = url.strip_prefix("http://").unwrap_or(url);
        if rest.is_empty() {
            return Err("Keine Adresse eingetragen".into());
        }
        let (host, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
        let port = if host.rsplit_once(':').is_some_and(|(_, p)| p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty())
            && !host.ends_with(']')
        {
            ""
        } else {
            ":8123"
        };
        let path = if path.is_empty() { String::new() } else { format!("/{path}") };
        let agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(3))).build().into();
        Ok(Client { agent, base: format!("http://{host}{port}{path}"), token: token.trim().to_string() })
    }

    fn request(&self, path: &str, body: Option<Value>) -> Result<Value, String> {
        let url = format!("{}{path}", self.base);
        let auth = format!("Bearer {}", self.token);
        let reply = match body {
            Some(b) => self
                .agent
                .post(&url)
                .header("Authorization", &auth)
                .header("Content-Type", "application/json")
                .send(b.to_string()),
            None => self.agent.get(&url).header("Authorization", &auth).call(),
        };
        let text = match reply.and_then(|mut r| r.body_mut().read_to_string()) {
            Ok(t) => t,
            Err(ureq::Error::StatusCode(401)) => return Err("Home Assistant lehnt den Token ab".into()),
            Err(ureq::Error::StatusCode(404)) => return Err(format!("{path} nicht gefunden")),
            Err(ureq::Error::StatusCode(c)) => return Err(format!("Home Assistant antwortet {c}")),
            Err(e) => return Err(format!("Home Assistant nicht erreichbar ({e})")),
        };
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    pub fn ping(&self) -> Result<(), String> {
        self.request("/api/", None).map(drop)
    }

    pub fn state(&self, entity: &str) -> Result<Value, String> {
        self.request(&format!("/api/states/{entity}"), None)
    }

    pub fn switch(&self, entities: &[String], on: bool) -> Result<(), String> {
        let mut by_domain: Vec<(&str, Vec<&String>)> = vec![];
        for e in entities {
            let d = e.split('.').next().unwrap_or("");
            let d = if ["switch", "light", "input_boolean", "fan"].contains(&d) { d } else { "homeassistant" };
            match by_domain.iter_mut().find(|(x, _)| *x == d) {
                Some((_, l)) => l.push(e),
                None => by_domain.push((d, vec![e])),
            }
        }
        let service = if on { "turn_on" } else { "turn_off" };
        for (domain, ids) in by_domain {
            self.request(&format!("/api/services/{domain}/{service}"), Some(json!({"entity_id": ids})))?;
        }
        Ok(())
    }
}

/// Connection test for the app: reachable, token accepted, and what the entities are.
pub fn test_connection(url: &str, token: &str, entities: &Value) -> Value {
    let found = || -> Result<Value, String> {
        let c = Client::new(url, token)?;
        c.ping()?;
        let mut out = serde_json::Map::new();
        for e in parse_entities(entities) {
            let v = match c.state(&e) {
                Ok(st) => {
                    json!({"name": st["attributes"]["friendly_name"].as_str().unwrap_or(&e), "state": st["state"]})
                }
                Err(err) if err.ends_with("nicht gefunden") => json!({"name": e, "state": "missing"}),
                Err(err) => return Err(err),
            };
            out.insert(e, v);
        }
        Ok(Value::Object(out))
    };
    match found() {
        Ok(entities) => json!({"ok": true, "entities": entities}),
        Err(e) => json!({"ok": false, "error": e}),
    }
}

/// What the sender is asked to do; the newest wish wins, the detector never waits for the network.
#[derive(Default)]
struct Wish {
    /// Some(on) to switch, None to give the lights their old state back.
    want: Option<bool>,
    /// The lights' state from before flashing, by entity; empty once given back.
    restore: HashMap<String, String>,
    sent: Option<bool>,
    client: Option<Arc<Client>>,
    entities: Vec<String>,
    quit: bool,
}

struct Link {
    wish: Mutex<Wish>,
    wake: Condvar,
}

impl Link {
    fn set(&self, f: impl FnOnce(&mut Wish)) {
        f(&mut self.wish.lock().unwrap());
        self.wake.notify_all();
    }
}

/// How often an added server that is not flashing is asked whether it is there.
const PING_EVERY: Duration = Duration::from_secs(30);

/// Run until the service stops.
pub fn run(shared: &Shared) {
    let link = Link { wish: Mutex::default(), wake: Condvar::new() };
    std::thread::scope(|scope| {
        scope.spawn(|| send(shared, &link));
        watch(shared, &link);
        link.set(|w| w.quit = true);
    });
}

fn config(shared: &Shared) -> Value {
    shared.cfg.lock().unwrap().data["homeassistant"].clone()
}

/// Read the screen, decide, and tell the sender.
fn watch(shared: &Shared, link: &Link) {
    let mut det = SpikeDetector::new(54.0, 10.0);
    let mut active = false;
    let mut last: Option<(Frame, Instant)> = None;
    let begin = Instant::now();
    let mut asked: Option<Instant> = None;
    while !shared.stopping() {
        let c = config(shared);
        let entities = parse_entities(&c["entities"]);
        let text = |k: &str| c[k].as_str().unwrap_or("").trim().to_string();
        let enabled =
            c["enabled"] == true && !text("url").is_empty() && !text("token").is_empty() && !entities.is_empty();
        if shared.ha_reload.swap(false, Ordering::Relaxed) {
            asked = None; // another server, or a new token: ask at once
            if active {
                stop(shared, link);
                active = false;
            }
        }
        if enabled && !active {
            match start(link, &text("url"), &text("token"), entities) {
                Ok(()) => {
                    active = true;
                    det = SpikeDetector::new(
                        c["threshold"].as_f64().unwrap_or(54.0),
                        c["max_rate"].as_f64().unwrap_or(10.0),
                    );
                    last = None;
                    let mut st = shared.ha.lock().unwrap();
                    (st.active, st.reachable, st.error) = (true, true, String::new());
                }
                Err(e) => {
                    eprintln!("WARNING Home Assistant: {e}");
                    shared.ha.lock().unwrap().error = e;
                    nap(shared, Duration::from_secs(5)); // try again in a while
                    continue;
                }
            }
        } else if !enabled && active {
            stop(shared, link);
            active = false;
        }
        if !active {
            // added but not flashing: still show whether the server is there, like WLED
            let added = !text("url").is_empty() && !text("token").is_empty();
            if added && asked.is_none_or(|t: Instant| t.elapsed() >= PING_EVERY) {
                asked = Some(Instant::now());
                let answer = Client::new(&text("url"), &text("token")).and_then(|c| c.ping());
                let mut st = shared.ha.lock().unwrap();
                st.reachable = answer.is_ok();
                st.error = answer.err().unwrap_or_default();
            } else if !added {
                asked = None;
            }
            nap(shared, Duration::from_millis(250));
            continue;
        }
        det.configure(c["threshold"].as_f64().unwrap_or(54.0), c["max_rate"].as_f64().unwrap_or(10.0));
        let now = Instant::now();
        let frame = shared.screen.frame();
        match frame {
            Some(f) if !last.as_ref().is_some_and(|(l, _)| Arc::ptr_eq(l, &f)) => {
                let level = highlight(&f);
                let on = det.step(level, now.duration_since(begin).as_secs_f64());
                last = Some((f, now));
                let mut st = shared.ha.lock().unwrap();
                (st.level, st.baseline) = (level, det.baseline());
                drop(st);
                link.set(|w| w.want = Some(on));
            }
            _ if last.as_ref().is_none_or(|(_, t)| now.duration_since(*t) > NO_FRAME) => {
                link.set(|w| w.want = Some(false));
            }
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if active {
        stop(shared, link);
    }
}

fn nap(shared: &Shared, d: Duration) {
    let until = Instant::now() + d;
    while !shared.stopping() && Instant::now() < until && !shared.ha_reload.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Remember how the lights are, then hand them to the sender.
fn start(link: &Link, url: &str, token: &str, entities: Vec<String>) -> Result<(), String> {
    let client = Arc::new(Client::new(url, token)?);
    let mut restore = HashMap::new();
    for e in &entities {
        restore.insert(e.clone(), client.state(e)?["state"].as_str().unwrap_or("off").to_string());
    }
    eprintln!("INFO Home Assistant: flashing {}", entities.join(", "));
    link.set(|w| {
        *w = Wish { want: Some(false), restore, sent: None, client: Some(client), entities, quit: false };
    });
    Ok(())
}

/// Give the lights their old state back and wait a moment for it.
fn stop(shared: &Shared, link: &Link) {
    link.set(|w| w.want = None);
    let until = Instant::now() + Duration::from_secs(3);
    let mut w = link.wish.lock().unwrap();
    while !w.restore.is_empty() && Instant::now() < until {
        w = link.wake.wait_timeout(w, Duration::from_millis(100)).unwrap().0;
    }
    w.client = None;
    drop(w);
    let mut st = shared.ha.lock().unwrap();
    (st.active, st.on) = (false, false);
    eprintln!("INFO Home Assistant: flashing off");
}

/// The sender: switches the lights to the newest wish.
fn send(shared: &Shared, link: &Link) {
    loop {
        let (want, client, entities, restore) = {
            let mut w = link.wish.lock().unwrap();
            loop {
                if w.client.is_some()
                    && ((w.want.is_none() && !w.restore.is_empty()) || (w.want.is_some() && w.want != w.sent))
                {
                    break;
                }
                if w.quit {
                    return;
                }
                w = link.wake.wait_timeout(w, Duration::from_millis(500)).unwrap().0;
            }
            (w.want, w.client.clone().unwrap(), w.entities.clone(), w.restore.clone())
        };
        let done = match want {
            None => {
                // back to how the lights were
                let (on, off): (Vec<String>, Vec<String>) = restore.keys().cloned().partition(|e| restore[e] == "on");
                let r = [(on, true), (off, false)]
                    .into_iter()
                    .filter(|(l, _)| !l.is_empty())
                    .try_for_each(|(l, s)| client.switch(&l, s));
                link.set(|w| {
                    w.restore.clear();
                    w.sent = None;
                });
                r
            }
            Some(on) => {
                let r = client.switch(&entities, on);
                link.set(|w| w.sent = Some(on));
                if r.is_ok() {
                    let mut st = shared.ha.lock().unwrap();
                    st.on = on;
                    st.flashes += u64::from(on);
                    st.error.clear();
                }
                r
            }
        };
        if let Err(e) = done {
            eprintln!("WARNING Home Assistant: {e}");
            shared.ha.lock().unwrap().error = e;
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::{H, W};

    fn run(d: &mut SpikeDetector, seq: &[f64]) -> String {
        seq.iter().enumerate().map(|(i, v)| if d.step(*v, i as f64 * 0.05) { '#' } else { '.' }).collect()
    }

    #[test]
    fn a_long_bright_stretch_does_not_keep_the_light_on() {
        let seq: Vec<f64> = [vec![0.38; 20], vec![0.6; 80], vec![0.38; 20]].concat(); // 4 s of beams all over the stage
        let out = run(&mut SpikeDetector::new(54.0, 10.0), &seq);
        assert!(out.matches('#').count() as f64 * 0.05 <= MAX_FLASH + 0.1, "{out}");
        assert!(out.matches(".#").count() <= 1, "{out}");
    }

    #[test]
    fn a_slow_fade_does_not_flash() {
        let seq: Vec<f64> = (0..60).map(|i| 0.2 + 0.5 * f64::from(i) / 60.0).chain([0.7; 40]).collect();
        assert!(!run(&mut SpikeDetector::new(54.0, 10.0), &seq).contains('#'));
    }

    #[test]
    fn peaks_flash_on_a_bright_stage_and_in_the_dark() {
        let seq: Vec<f64> = [vec![0.45; 15], vec![0.85; 2]].concat().repeat(4);
        assert_eq!(run(&mut SpikeDetector::new(54.0, 10.0), &seq).matches(".#").count(), 4);
        let seq: Vec<f64> = [vec![0.05; 20], vec![0.8; 2], vec![0.05; 4]].concat().repeat(3);
        let out = run(&mut SpikeDetector::new(54.0, 10.0), &seq);
        assert_eq!(out.matches(".#").count(), 3, "{out}");
        assert!(!out.contains("######"));
    }

    #[test]
    fn at_most_max_rate_flashes() {
        let seq: Vec<f64> = [0.05, 0.9].repeat(40); // flicker every frame, 4 s
        let out = run(&mut SpikeDetector::new(54.0, 2.0), &seq);
        let changes = out.as_bytes().windows(2).filter(|w| w[0] != w[1]).count();
        assert!(changes > 8 && changes <= 4 * 2 * 2 + 1, "{out}");
    }

    #[test]
    fn highlight_ignores_a_dark_crowd() {
        let n = W * H;
        let frame: Vec<u8> = [[200, 230, 250].repeat(n / 3), [5, 5, 8].repeat(n - n / 3)].concat();
        assert!(highlight(&frame) > 0.8);
        assert_eq!(highlight(&[]), 0.0);
    }

    #[test]
    fn entities_and_addresses() {
        assert_eq!(parse_entities(&json!("Switch.A, light.b light.b  nonsense")), ["switch.a", "light.b"]);
        assert_eq!(parse_entities(&json!(["fan.x"])), ["fan.x"]);
        let base = |u: &str| Client::new(u, "t").map(|c| c.base);
        assert_eq!(base("homeassistant.local").unwrap(), "http://homeassistant.local:8123");
        assert_eq!(base("http://10.0.0.5:80/ha/").unwrap(), "http://10.0.0.5:80/ha");
        assert!(base("https://x").is_err() && base(" ").is_err());
    }
}
