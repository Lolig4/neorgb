//! How loud the computer plays, for devices whose own effects follow the sound.
//!
//! Listens to what goes to the default output.  Only runs while somebody asks, and stops a few
//! seconds after the last question.  Nothing but the loudest sample of a moment is kept.

use pipewire as pw;
use pw::spa::pod::{Pod, serialize::PodSerializer};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Listening stops this long after the last question.
const IDLE: Duration = Duration::from_secs(3);
/// PipeWire is gone or refuses: try again after this.
const RETRY: Duration = Duration::from_secs(10);
/// What counts as loud at least, so that noise in silence does not.
const FLOOR: f32 = 0.05;

#[derive(Default)]
struct Inner {
    running: bool,
    asked: Option<Instant>,
    failed: Option<Instant>,
    /// Loudest sample since the last question.
    peak: f32,
    /// Loudest of late: at a low volume the effects are to move just as much.
    top: f32,
}

impl Inner {
    /// In percent of the loudest of late.
    fn take(&mut self) -> u32 {
        let peak = std::mem::take(&mut self.peak);
        self.top = (self.top * 0.98).max(peak).max(FLOOR);
        (100.0 * peak / self.top).round() as u32
    }
}

#[derive(Clone, Default)]
pub struct Loudness(Arc<Mutex<Inner>>);

impl Loudness {
    /// The loudest since the last call, 0 to 100.  The first call starts listening.
    pub fn level(&self) -> u32 {
        let mut g = self.0.lock().unwrap();
        g.asked = Some(Instant::now());
        if !g.running && g.failed.is_none_or(|t| t.elapsed() > RETRY) {
            let me = self.clone();
            let run = move || {
                let failed = me.listen().err();
                let mut g = me.0.lock().unwrap();
                *g = Inner { asked: g.asked, ..Default::default() };
                if let Some(e) = failed {
                    eprintln!("WARNING loudness: {e}");
                    g.failed = Some(Instant::now());
                }
            };
            g.running = std::thread::Builder::new().name("loudness".into()).spawn(run).is_ok();
        }
        g.take()
    }

    fn listen(&self) -> Result<(), pw::Error> {
        pw::init();
        let main_loop = pw::main_loop::MainLoopRc::new(None)?;
        let context = pw::context::ContextRc::new(&main_loop, None)?;
        let core = context.connect_rc(None)?;
        let stream = pw::stream::StreamRc::new(
            core,
            "Lighting",
            pw::properties::properties! {
                *pw::keys::MEDIA_TYPE => "Audio",
                *pw::keys::MEDIA_CATEGORY => "Capture",
                *pw::keys::APP_NAME => "NeoRGB",
                *pw::keys::APP_ICON_NAME => "neorgb",
                *pw::keys::NODE_NAME => "neorgb_loudness",
                *pw::keys::NODE_LATENCY => "2048/48000",
                // what is played, not a microphone, and no reason to keep the output awake
                *pw::keys::STREAM_CAPTURE_SINK => "true",
                "node.passive" => "true",
            },
        )?;
        let failed = Arc::new(Mutex::new(false));
        let inner = self.0.clone();
        let _listener = stream
            .add_local_listener_with_user_data(())
            .state_changed({
                let failed = failed.clone();
                move |_, _, _, new| {
                    if matches!(new, pw::stream::StreamState::Error(_) | pw::stream::StreamState::Unconnected) {
                        *failed.lock().unwrap() = true;
                    }
                }
            })
            .process(move |stream, _| {
                let Some(mut buffer) = stream.dequeue_buffer() else { return };
                for data in buffer.datas_mut() {
                    let (start, len) = (data.chunk().offset() as usize, data.chunk().size() as usize);
                    let Some(bytes) = data.data().and_then(|b| b.get(start..start + len)) else { continue };
                    let peak = loudest(bytes);
                    let mut g = inner.lock().unwrap();
                    g.peak = g.peak.max(peak);
                }
            })
            .register()?;
        let mut info = pw::spa::param::audio::AudioInfoRaw::new();
        info.set_format(pw::spa::param::audio::AudioFormat::F32LE);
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
        let flags = pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS;
        stream.connect(pw::spa::utils::Direction::Input, None, flags, &mut params)?;
        *failed.lock().unwrap() = false;
        while self.0.lock().unwrap().asked.is_some_and(|t| t.elapsed() < IDLE) {
            main_loop.loop_().iterate(Duration::from_millis(100));
            if *failed.lock().unwrap() {
                return Err(pw::Error::CreationFailed);
            }
        }
        Ok(())
    }
}

/// The loudest of some samples, 0 to 1.
fn loudest(bytes: &[u8]) -> f32 {
    let samples = bytes.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b).abs());
    samples.filter(|v| v.is_finite()).fold(0.0, f32::max).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_low_volume_moves_as_much() {
        let bytes: Vec<u8> = [0.1f32, -0.2, f32::NAN].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(loudest(&bytes), 0.2);
        let mut i = Inner { peak: 0.2, ..Default::default() };
        assert_eq!((i.take(), i.take()), (100, 0));
        i.peak = 0.1;
        assert!((50..60).contains(&i.take()));
        let mut quiet = Inner { peak: 0.001, ..Default::default() };
        assert_eq!(quiet.take(), 2, "noise is not loud");
    }
}
