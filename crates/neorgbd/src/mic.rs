//! Keeps the microphone of a headset switched on.
//!
//! The BlackShark plays the wearer's own voice (sidetone) only while something on the computer
//! uses its microphone; otherwise PipeWire suspends the microphone and the headset is silent,
//! whatever its sidetone setting says.  What the microphone hears is dropped unread.

use pipewire as pw;
use pw::spa::pod::{Pod, serialize::PodSerializer};
use pw::types::ObjectType;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How often the thread looks whether something changed.
const TICK: Duration = Duration::from_millis(250);
/// PipeWire is gone or refuses: try again after this.
const RETRY: Duration = Duration::from_secs(5);

/// The microphone is on for as long as this lives.
pub struct Open(Arc<AtomicBool>);

impl Open {
    /// `usb` is the sysfs directory of the headset's USB device.
    pub fn new(usb: &str) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (seen, usb) = (stop.clone(), usb.to_string());
        let run = move || {
            while !seen.load(Ordering::Relaxed) {
                if hold(&usb, &seen).is_err() {
                    std::thread::sleep(RETRY);
                }
            }
        };
        if let Err(e) = std::thread::Builder::new().name("microphone".into()).spawn(run) {
            eprintln!("WARNING sidetone: {e}");
        }
        Open(stop)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// What PipeWire has: the sound card of the headset and all microphones.
#[derive(Default)]
struct Seen {
    card: Option<u32>,
    /// Node -> (sound card, name)
    sources: HashMap<u32, (u32, String)>,
}

impl Seen {
    fn microphone(&self) -> Option<(u32, String)> {
        let card = self.card?;
        self.sources.iter().find(|(_, (c, _))| *c == card).map(|(id, (_, name))| (*id, name.clone()))
    }
}

/// Whether a sound card, given as PipeWire does (without `/sys`), belongs to the USB device.
fn belongs(card: &str, usb: &str) -> bool {
    let usb = usb.strip_prefix("/sys").unwrap_or(usb);
    let card = card.strip_prefix("/sys").unwrap_or(card);
    !usb.is_empty() && card.strip_prefix(usb).is_some_and(|rest| rest.starts_with('/'))
}

/// Holds the microphone until `stop`; an error if PipeWire goes away.
fn hold(usb: &str, stop: &AtomicBool) -> Result<(), pw::Error> {
    pw::init();
    let main_loop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main_loop, None)?;
    let core = context.connect_rc(None)?;
    let lost = Rc::new(RefCell::new(false));
    let _core = {
        let (l, lost) = (main_loop.clone(), lost.clone());
        core.add_listener_local()
            .error(move |id, _, _, _| {
                // only the connection itself; an object that is gone already does not matter
                if id == pw::core::PW_ID_CORE {
                    *lost.borrow_mut() = true;
                    l.quit();
                }
            })
            .register()
    };
    let seen = Rc::new(RefCell::new(Seen::default()));
    let cards = Rc::new(RefCell::new(HashMap::new()));
    let registry = core.get_registry_rc()?;
    let _registry = {
        let (weak, usb) = (registry.downgrade(), usb.to_string());
        let (seen, gone) = (seen.clone(), seen.clone());
        let (cards, cards_gone) = (cards.clone(), cards.clone());
        registry
            .add_listener_local()
            .global(move |g| {
                let Some(props) = g.props else { return };
                if g.type_ == ObjectType::Node && props.get("media.class") == Some("Audio/Source") {
                    let card = props.get("device.id").and_then(|c| c.parse().ok());
                    if let (Some(card), Some(name)) = (card, props.get("node.name")) {
                        seen.borrow_mut().sources.insert(g.id, (card, name.to_string()));
                    }
                }
                if g.type_ == ObjectType::Device && props.get("media.class") == Some("Audio/Device") {
                    // where it is plugged in is only said to those who ask the device
                    let Some(dev) = weak.upgrade().and_then(|r| r.bind::<pw::device::Device, _>(g).ok()) else {
                        return;
                    };
                    let (id, seen, usb) = (g.id, seen.clone(), usb.clone());
                    let listener = dev
                        .add_listener_local()
                        .info(move |i| {
                            if i.props().and_then(|p| p.get("device.sysfs.path")).is_some_and(|p| belongs(p, &usb)) {
                                seen.borrow_mut().card = Some(id);
                            }
                        })
                        .register();
                    cards.borrow_mut().insert(id, (listener, dev));
                }
            })
            .global_remove(move |id| {
                let mut s = gone.borrow_mut();
                s.sources.remove(&id);
                if s.card == Some(id) {
                    s.card = None;
                }
                cards_gone.borrow_mut().remove(&id);
            })
            .register()
    };

    let mut held: Option<(u32, Stream)> = None;
    let mut next = Instant::now();
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let now = seen.borrow().microphone();
        // another profile of the sound card brings another microphone
        if held.as_ref().is_some_and(|(id, s)| s.failed() || now.as_ref().map(|n| n.0) != Some(*id)) {
            held = None;
            next = Instant::now() + RETRY;
        }
        if let (None, Some((id, name)), true) = (&held, now, Instant::now() >= next) {
            held = Some((id, Stream::new(&core, &name)?));
            eprintln!("INFO sidetone: the microphone {name} stays on");
        }
        main_loop.loop_().iterate(TICK);
        if *lost.borrow() {
            return Err(pw::Error::CreationFailed);
        }
    }
}

struct Stream {
    // before the stream: it listens to it
    _listener: pw::stream::StreamListener<()>,
    _stream: pw::stream::StreamRc,
    failed: Rc<RefCell<bool>>,
}

impl Stream {
    fn new(core: &pw::core::CoreRc, microphone: &str) -> Result<Self, pw::Error> {
        let stream = pw::stream::StreamRc::new(
            core.clone(),
            "Sidetone",
            pw::properties::properties! {
                *pw::keys::MEDIA_TYPE => "Audio",
                *pw::keys::MEDIA_CATEGORY => "Capture",
                *pw::keys::APP_NAME => "NeoRGB",
                *pw::keys::APP_ICON_NAME => "neorgb",
                *pw::keys::NODE_NAME => "neorgb_sidetone",
                *pw::keys::NODE_LATENCY => "8192/48000",
                "target.object" => microphone,
                // never listen to another microphone
                "node.dont-fallback" => "true",
                "node.dont-reconnect" => "true",
            },
        )?;
        let failed = Rc::new(RefCell::new(false));
        let listener = stream
            .add_local_listener_with_user_data(())
            .state_changed({
                let failed = failed.clone();
                move |_, _, _, new| {
                    if matches!(new, pw::stream::StreamState::Error(_) | pw::stream::StreamState::Unconnected) {
                        *failed.borrow_mut() = true;
                    }
                }
            })
            .process(|stream, _| {
                // taken and given back: nobody looks inside
                drop(stream.dequeue_buffer());
            })
            .register()?;
        let mut info = pw::spa::param::audio::AudioInfoRaw::new();
        info.set_format(pw::spa::param::audio::AudioFormat::S16LE);
        let format = pw::spa::pod::Value::Object(pw::spa::pod::Object {
            type_: pw::spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
            id: pw::spa::param::ParamType::EnumFormat.as_raw(),
            properties: info.into(),
        });
        let bytes = PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &format)
            .map_err(|_| pw::Error::CreationFailed)?
            .0
            .into_inner();
        let mut params = [Pod::from_bytes(&bytes).ok_or(pw::Error::CreationFailed)?];
        stream.connect(pw::spa::utils::Direction::Input, None, pw::stream::StreamFlags::AUTOCONNECT, &mut params)?;
        *failed.borrow_mut() = false;
        Ok(Stream { _listener: listener, _stream: stream, failed })
    }

    fn failed(&self) -> bool {
        *self.failed.borrow()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_sound_card_of_the_same_usb_device_counts() {
        let usb = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-7";
        let card = |port: &str| format!("/devices/pci0000:00/0000:00:14.0/usb1/{port}:1.0/sound/card1");
        assert!(belongs(&card("1-7/1-7"), usb));
        assert!(!belongs(&card("1-70/1-70"), usb));
        assert!(!belongs(&card("1-8/1-8"), usb));
        assert!(!belongs(&card("1-7/1-7"), ""));

        let mut s = Seen::default();
        s.sources.insert(5, (2, "other".into()));
        assert_eq!(s.microphone(), None);
        s.card = Some(1);
        assert_eq!(s.microphone(), None);
        s.sources.insert(6, (1, "headset".into()));
        assert_eq!(s.microphone(), Some((6, "headset".into())));
    }
}
