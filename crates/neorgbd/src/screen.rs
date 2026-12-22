//! Screen capture for the "screen" effect (like iCUE screen ambience).
//!
//! Wayland only lets a program see the screen through the desktop portal
//! (org.freedesktop.portal.ScreenCast).  The first start shows the desktop's "share
//! screen" dialog; the portal then hands out a restore token so later starts run
//! without asking.  The frames come from PipeWire and are boxed down to a
//! thumbnail of W x H pixels that the effect samples; nothing else is kept.
//!
//! The capture thread only runs while a zone reads frames and stops a few seconds
//! after the last read.  Failures end up as a German text in [`Status::error`].

use pipewire as pw;
use pw::spa::param::format::{FormatProperties, MediaSubtype, MediaType};
use pw::spa::param::video::{VideoFormat, VideoInfoRaw};
use pw::spa::pod::{Pod, serialize::PodSerializer};
use pw::spa::utils::{Direction, Fraction, Rectangle};
use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

/// Size of the thumbnail the effect samples.
pub const W: usize = 64;
pub const H: usize = 36;
/// Capture stops this long after the last read.
const IDLE_STOP: Duration = Duration::from_secs(1);
/// how long one `watch` keeps the picture coming with the frames
const WATCH: Duration = Duration::from_secs(3);
/// After a failure, wait this long before trying again.
const RETRY: Duration = Duration::from_secs(30);
/// Frames are used at most this often.
const MIN_GAP: Duration = Duration::from_millis(50);

/// W x H x 3 bytes, RGB.
pub type Frame = Arc<Vec<u8>>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub running: bool,
    pub live: bool,
    pub error: String,
}

#[derive(Default)]
struct Inner {
    frame: Option<Frame>,
    running: bool,
    error: String,
    failed: Option<Instant>,
    last_use: Option<Instant>,
    /// set by `choose_again`: the running capture stops, the next one asks anew
    again: bool,
    /// when the app last asked to watch the screen (placing devices on it)
    watched: Option<Instant>,
}

impl Inner {
    /// Neither an effect nor the app has asked for the picture of late.
    fn idle(&self) -> bool {
        let old = |t: Option<Instant>, max| t.is_none_or(|t| t.elapsed() > max);
        old(self.last_use, IDLE_STOP) && old(self.watched, WATCH)
    }
}

pub struct Capture {
    token_file: PathBuf,
    inner: Arc<Mutex<Inner>>,
}

impl Capture {
    pub fn new(config_dir: &std::path::Path) -> Arc<Self> {
        Arc::new(Capture { token_file: config_dir.join("screencast-token"), inner: Default::default() })
    }

    /// The latest thumbnail, if any.  Starts the capture on the first call.
    pub fn frame(self: &Arc<Self>) -> Option<Frame> {
        let mut g = self.inner.lock().unwrap();
        g.last_use = Some(Instant::now());
        let retry = g.failed.is_none_or(|t| t.elapsed() > RETRY);
        if !g.running && retry {
            g.running = true;
            g.error.clear();
            let me = self.clone();
            std::thread::Builder::new().name("screen".into()).spawn(move || me.run()).expect("screen thread");
        }
        g.frame.clone()
    }

    /// The app shows the screen live: hand out the picture with every frame for a few
    /// seconds.  Does not start the capture, that takes an effect; but one that runs goes on,
    /// also while the test light of a picked part holds the effects.
    pub fn watch(&self) {
        self.inner.lock().unwrap().watched = Some(Instant::now());
    }

    /// The latest thumbnail while the app watches, else nothing.
    pub fn watched(&self) -> Option<Frame> {
        let g = self.inner.lock().unwrap();
        g.watched.filter(|t| t.elapsed() < WATCH).and(g.frame.clone())
    }

    /// Forget the screen chosen before: the portal asks again when the capture next starts,
    /// which is at once if it is in use.
    pub fn choose_again(&self) {
        if let Err(e) = std::fs::remove_file(&self.token_file).or_else(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Ok(()),
            _ => Err(e),
        }) {
            eprintln!("WARNING screen: restore token: {e}");
        }
        let mut g = self.inner.lock().unwrap();
        g.again = g.running;
        g.failed = None;
        g.error.clear();
    }

    /// The latest thumbnail, without keeping the capture running.
    pub fn latest(&self) -> Option<Frame> {
        self.inner.lock().unwrap().frame.clone()
    }

    pub fn status(&self) -> Status {
        let g = self.inner.lock().unwrap();
        Status { running: g.running, live: g.frame.is_some(), error: g.error.clone() }
    }

    fn idle(&self) -> bool {
        self.inner.lock().unwrap().idle()
    }

    fn run(&self) {
        let r = self.capture();
        let mut g = self.inner.lock().unwrap();
        g.running = false;
        g.frame = None;
        if std::mem::take(&mut g.again) {
            return; // stopped to ask again: the next frame() starts it
        }
        if let Err(e) = r {
            eprintln!("WARNING screen: {e}");
            g.error = e.to_string();
            g.failed = Some(Instant::now());
        }
    }

    fn capture(&self) -> Result<(), Error> {
        let (fd, node, _portal) = self.portal()?; // the portal ends the session when the connection goes
        pw::init();
        let main_loop = pw::main_loop::MainLoopRc::new(None).map_err(|_| Error::Pipewire)?;
        let context = pw::context::ContextRc::new(&main_loop, None).map_err(|_| Error::Pipewire)?;
        let core = context.connect_fd_rc(fd, None).map_err(|_| Error::Pipewire)?;
        let failure = Arc::new(Mutex::new(None));
        let _core = {
            let (l, f) = (main_loop.clone(), failure.clone());
            core.add_listener_local()
                .error(move |_, _, _, _| {
                    *f.lock().unwrap() = Some(Error::Ended);
                    l.quit();
                })
                .register()
        };
        let stream = pw::stream::StreamRc::new(core, "neorgb", pw::properties::properties! {*pw::keys::MEDIA_TYPE => "Video", *pw::keys::MEDIA_CATEGORY => "Capture", *pw::keys::MEDIA_ROLE => "Screen"})
            .map_err(|_| Error::Pipewire)?;
        let state = (VideoInfoRaw::default(), Instant::now() - MIN_GAP);
        let _listener = stream
            .add_local_listener_with_user_data(state)
            .param_changed(|_, (info, _), id, param| {
                if let Some(p) = param.filter(|_| id == pw::spa::param::ParamType::Format.as_raw()) {
                    let _ = info.parse(p);
                }
            })
            .process({
                let this = self.inner.clone();
                move |stream, (info, last)| {
                    let Some(mut buf) = stream.dequeue_buffer() else { return };
                    if last.elapsed() < MIN_GAP {
                        return;
                    }
                    let Some(data) = buf.datas_mut().first_mut() else { return };
                    let (stride, size) = (data.chunk().stride(), info.size());
                    let Some(bytes) = data.data() else { return };
                    if let Some(f) = thumbnail(bytes, info.format(), size.width as usize, size.height as usize, stride)
                    {
                        *last = Instant::now();
                        this.lock().unwrap().frame = Some(Arc::new(f));
                    }
                }
            })
            .register()
            .map_err(|_| Error::Pipewire)?;

        let size = |w, h| Rectangle { width: w, height: h };
        let obj = pw::spa::pod::object!(
            pw::spa::utils::SpaTypes::ObjectParamFormat,
            pw::spa::param::ParamType::EnumFormat,
            pw::spa::pod::property!(FormatProperties::MediaType, Id, MediaType::Video),
            pw::spa::pod::property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
            pw::spa::pod::property!(
                FormatProperties::VideoFormat,
                Choice,
                Enum,
                Id,
                VideoFormat::BGRx,
                VideoFormat::BGRx,
                VideoFormat::BGRA,
                VideoFormat::RGBx,
                VideoFormat::RGBA,
                VideoFormat::RGB,
                VideoFormat::BGR
            ),
            pw::spa::pod::property!(
                FormatProperties::VideoSize,
                Choice,
                Range,
                Rectangle,
                size(1920, 1080),
                size(1, 1),
                size(8192, 8192)
            ),
            pw::spa::pod::property!(
                FormatProperties::VideoFramerate,
                Choice,
                Range,
                Fraction,
                Fraction { num: 20, denom: 1 },
                Fraction { num: 0, denom: 1 },
                Fraction { num: 60, denom: 1 }
            ),
        );
        let bytes = PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &pw::spa::pod::Value::Object(obj))
            .map_err(|_| Error::Pipewire)?
            .0
            .into_inner();
        let mut params = [Pod::from_bytes(&bytes).ok_or(Error::Pipewire)?];
        stream
            .connect(
                Direction::Input,
                Some(node),
                pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
                &mut params,
            )
            .map_err(|_| Error::Pipewire)?;
        eprintln!("INFO screen capture running (PipeWire node {node})");

        let timer = main_loop.loop_().add_timer({
            let l = main_loop.clone();
            let this = self.inner.clone();
            move |_| {
                let g = this.lock().unwrap();
                if g.again || g.idle() {
                    l.quit();
                }
            }
        });
        timer.update_timer(Some(Duration::from_millis(500)), Some(Duration::from_millis(500))).into_result().ok();
        main_loop.run();
        let _ = stream.disconnect();
        let failed = failure.lock().unwrap().take();
        match failed {
            Some(e) => Err(e),
            None if self.idle() => Ok(()),
            None => Err(Error::Ended),
        }
    }
}

/// What can go wrong; the texts are shown in the app (translated there).
#[derive(Debug)]
enum Error {
    NoPortal,
    Declined,
    Portal,
    NoScreen,
    Pipewire,
    Ended,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::NoPortal => "No desktop portal reachable",
            Error::Declined => "Screen sharing declined",
            Error::Portal => "Portal error",
            Error::NoScreen => "The portal returned no screen",
            Error::Pipewire => "PipeWire not reachable",
            Error::Ended => "Screen sharing ended",
        })
    }
}

type Options<'a> = HashMap<&'a str, Value<'a>>;
type Response = HashMap<String, OwnedValue>;

impl Capture {
    /// The ScreenCast portal handshake; returns the PipeWire connection and the node of the screen.
    fn portal(&self) -> Result<(OwnedFd, u32, Connection), Error> {
        const NAME: &str = "org.freedesktop.portal.Desktop";
        const PATH: &str = "/org/freedesktop/portal/desktop";
        const IFACE: &str = "org.freedesktop.portal.ScreenCast";
        // the portal closes the session as soon as this connection goes away: the caller keeps it
        let conn = Connection::session().map_err(|_| Error::NoPortal)?;
        let cast = Proxy::new(&conn, NAME, PATH, IFACE).map_err(|_| Error::NoPortal)?;
        let sender = conn.unique_name().map_or(String::new(), |n| n.trim_start_matches(':').replace('.', "_"));
        let pid = std::process::id();
        let mut n = 0;
        // Calls a method that answers through a Request object; waits for its Response signal.
        let mut request = |method: &str, head: Option<&ObjectPath>, tail: Option<&str>, mut opts: Options| {
            n += 1;
            let token = format!("neorgb{n}_{pid}");
            let path = format!("{PATH}/request/{sender}/{token}");
            // subscribe before the call: the portal may answer at once
            let req = Proxy::new(&conn, NAME, path, "org.freedesktop.portal.Request").map_err(|_| Error::Portal)?;
            let mut resp = req.receive_signal("Response").map_err(|_| Error::Portal)?;
            opts.insert("handle_token", Value::from(token));
            match (head, tail) {
                (None, _) => cast.call_method(method, &(opts,)),
                (Some(s), None) => cast.call_method(method, &(s, opts)),
                (Some(s), Some(t)) => cast.call_method(method, &(s, t, opts)),
            }
            .map_err(|e| match e {
                zbus::Error::MethodError(name, ..) if !name.as_str().ends_with("ServiceUnknown") => Error::Portal,
                _ => Error::NoPortal,
            })?;
            let msg = resp.next().ok_or(Error::Portal)?;
            let (code, res): (u32, Response) = msg.body().deserialize().map_err(|_| Error::Portal)?;
            match code {
                0 => Ok(res),
                1 => Err(Error::Declined),
                _ => Err(Error::Portal),
            }
        };
        let text = |v: Option<&OwnedValue>| v.and_then(|v| String::try_from(v.try_clone().ok()?).ok());

        let res = request("CreateSession", None, None, [("session_handle_token", Value::from("neorgb"))].into())?;
        let session =
            text(res.get("session_handle")).and_then(|s| ObjectPath::try_from(s).ok()).ok_or(Error::Portal)?;
        // types 1: monitors, cursor_mode 1: hidden, persist_mode 2: until revoked
        let mut opts: Options = [
            ("types", Value::from(1u32)),
            ("multiple", Value::from(false)),
            ("cursor_mode", Value::from(1u32)),
            ("persist_mode", Value::from(2u32)),
        ]
        .into();
        let token = std::fs::read_to_string(&self.token_file).unwrap_or_default();
        if !token.trim().is_empty() {
            opts.insert("restore_token", Value::from(token.trim().to_string()));
        }
        request("SelectSources", Some(&session), None, opts)?;
        let res = request("Start", Some(&session), Some(""), Options::new())?;
        if let Some(t) = text(res.get("restore_token")) {
            let saved = std::fs::create_dir_all(self.token_file.parent().unwrap())
                .and_then(|_| std::fs::write(&self.token_file, t));
            if let Err(e) = saved {
                eprintln!("WARNING screen: restore token: {e}");
            }
        }
        let streams: Vec<(u32, Response)> = res
            .get("streams")
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| Vec::<(u32, Response)>::try_from(v).ok())
            .unwrap_or_default();
        let node = streams.first().ok_or(Error::NoScreen)?.0;
        let reply = cast.call_method("OpenPipeWireRemote", &(&session, Options::new())).map_err(|_| Error::Portal)?;
        let fd: zbus::zvariant::OwnedFd = reply.body().deserialize().map_err(|_| Error::Portal)?;
        Ok((fd.into(), node, conn))
    }
}

/// Byte offsets of R, G, B and the bytes per pixel.
fn layout(format: VideoFormat) -> Option<([usize; 3], usize)> {
    Some(match format {
        VideoFormat::BGRx | VideoFormat::BGRA => ([2, 1, 0], 4),
        VideoFormat::RGBx | VideoFormat::RGBA => ([0, 1, 2], 4),
        VideoFormat::RGB => ([0, 1, 2], 3),
        VideoFormat::BGR => ([2, 1, 0], 3),
        _ => return None,
    })
}

/// A W x H thumbnail of a w x h picture: each thumbnail pixel is the mean of a 3 x 3 grid of its source pixels.
fn thumbnail(data: &[u8], format: VideoFormat, w: usize, h: usize, stride: i32) -> Option<Vec<u8>> {
    let (rgb, bpp) = layout(format)?;
    let stride = if stride > 0 { stride as usize } else { w * bpp };
    if w == 0 || h == 0 || stride < w * bpp || data.len() < stride * (h - 1) + w * bpp {
        return None;
    }
    const N: usize = 3;
    let mut out = Vec::with_capacity(W * H * 3);
    for ty in 0..H {
        for tx in 0..W {
            let mut sum = [0u32; 3];
            for j in 0..N {
                let y = ((ty * N + j) * h / (H * N)).min(h - 1);
                for i in 0..N {
                    let x = ((tx * N + i) * w / (W * N)).min(w - 1);
                    let p = y * stride + x * bpp;
                    for (s, o) in sum.iter_mut().zip(rgb) {
                        *s += u32::from(data[p + o]);
                    }
                }
            }
            out.extend(sum.map(|s| ((s + (N * N) as u32 / 2) / (N * N) as u32) as u8));
        }
    }
    Some(out)
}

/// Mean colour of the thumbnail rectangle (fractions 0..1).
pub fn sample(frame: &[u8], x0: f64, y0: f64, x1: f64, y1: f64) -> [f64; 3] {
    let span = |a: f64, b: f64, size: usize| {
        let (a, b) = (a * size as f64, b * size as f64);
        let lo = a as i64;
        let hi = (lo + 1).max(b.round_ties_even() as i64);
        (lo.clamp(0, size as i64 - 1) as usize, hi.clamp(1, size as i64) as usize)
    };
    let ((ax, bx), (ay, by)) = (span(x0, x1, W), span(y0, y1, H));
    let (mut sum, mut count) = ([0u64; 3], 0u64);
    for y in ay..by {
        for x in ax..bx {
            let i = (y * W + x) * 3;
            for (s, v) in sum.iter_mut().zip(&frame[i..i + 3]) {
                *s += u64::from(*v);
            }
            count += 1;
        }
    }
    if count == 0 { [0.0; 3] } else { sum.map(|s| s as f64 / count as f64) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_watched_screen_goes_on_without_an_effect() {
        let ago = |s| Instant::now().checked_sub(Duration::from_secs(s));
        let idle = |last_use, watched| Inner { last_use, watched, ..Default::default() }.idle();
        assert!(!idle(ago(0), None), "an effect runs");
        assert!(!idle(ago(20), ago(2)), "the app watches");
        assert!(idle(ago(20), ago(5)) && idle(None, None));
    }

    #[test]
    fn sample_means_a_rectangle() {
        // left half red, right half blue
        let frame: Vec<u8> = (0..W * H).flat_map(|i| if i % W < W / 2 { [200, 0, 0] } else { [0, 0, 100] }).collect();
        assert_eq!(sample(&frame, 0.0, 0.0, 0.5, 1.0), [200.0, 0.0, 0.0]);
        assert_eq!(sample(&frame, 0.5, 0.0, 1.0, 1.0), [0.0, 0.0, 100.0]);
        assert_eq!(sample(&frame, 0.0, 0.0, 1.0, 1.0), [100.0, 0.0, 50.0]);
        // a rectangle thinner than a pixel still takes one, also at the border
        assert_eq!(sample(&frame, 1.0, 1.0, 1.0, 1.0), [0.0, 0.0, 100.0]);
    }

    #[test]
    fn thumbnail_reads_the_formats_and_the_stride() {
        // 128 x 72 BGRx with padding per row: top half green, bottom half red
        let (w, h, stride) = (128, 72, 128 * 4 + 16);
        let mut data = vec![0u8; stride * h];
        for y in 0..h {
            for x in 0..w {
                let p = y * stride + x * 4;
                data[p..p + 3].copy_from_slice(if y < h / 2 { &[0, 255, 0] } else { &[0, 0, 255] });
            }
        }
        let t = thumbnail(&data, VideoFormat::BGRx, w, h, stride as i32).unwrap();
        assert_eq!(t.len(), W * H * 3);
        assert_eq!(&t[..3], &[0, 255, 0]);
        assert_eq!(&t[t.len() - 3..], &[255, 0, 0]);
        assert!(thumbnail(&data[..100], VideoFormat::BGRx, w, h, stride as i32).is_none());
        assert!(thumbnail(&data, VideoFormat::NV12, w, h, 0).is_none());
    }
}
