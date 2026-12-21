//! What OpenRazer's driver does not have for the BlackShark V2 Pro (2023): whether the headset
//! uses its own equalizer (Synapse turns it off while it runs and applies the curves on the
//! computer; the frames are the ones Synapse sends, the driver's header describes them), and the
//! firmware versions of the dongle, as Razer's firmware updater reads them.

use super::{Device, Error, INPUT, OUTPUT};
use std::time::Duration;

const REPORT: usize = 64;
const TRIES: usize = 4;
const GET: u8 = 0x1e;
const SET: u8 = 0x9e;
const NAME: &str = "own_equalizer";
const PRESET_GET: u8 = 0x13;
const PRESET_SET: u8 = 0x93;
const GROUP_SET: u8 = 0x9d;

fn no_reply() -> Error {
    Error::Device {
        attribute: NAME.into(),
        fault: super::Fault::NoReply,
    }
}

fn frame(total: u8, inner: u8, body: &[u8]) -> [u8; REPORT] {
    let mut f = [0; REPORT];
    f[..8].copy_from_slice(&[2, 0x80, total, 0, 0, b'P', b'A', inner]);
    f[9..9 + body.len()].copy_from_slice(body);
    f
}

/// The value in the answer to `cmd`.
fn answer(report: &[u8], cmd: u8) -> Option<u8> {
    let ours = report.len() > 15 && report[0] == 2 && report[2..4] == *b"PI" && report[12] == cmd;
    (ours && report[13] == 1).then(|| report[15])
}

/// The firmware of the dongle: its radio and its USB bridge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DongleVersions {
    /// the radio (Airoha), e.g. `2.4.1.0`
    pub radio: Option<String>,
    /// the USB bridge's firmware, e.g. `O1.0.8`
    pub usb_firmware: Option<String>,
    /// the USB bridge's version, e.g. `2.4.1.0`
    pub usb_version: Option<String>,
}

/// A command to the USB bridge itself (not passed on to the radio): `02 cmd 01 0 0 01`.
fn bridge(cmd: u8) -> [u8; REPORT] {
    let mut f = [0; REPORT];
    f[..6].copy_from_slice(&[2, cmd, 1, 0, 0, 1]);
    f
}

/// The text after `02 'O'` in the bridge's answer, up to the first 0.
fn bridge_text(report: &[u8]) -> Option<String> {
    if report.len() < 3 || report[..2] != [2, b'O'] {
        return None;
    }
    let text = &report[2..];
    let text = &text[..text.iter().position(|&b| b == 0).unwrap_or(text.len())];
    (!text.is_empty() && text.iter().all(|b| b.is_ascii_graphic()))
        .then(|| String::from_utf8_lossy(text).into())
}

/// The version in the radio's answer to GET_IMAGE_VERSION (sequence 0): `PI .. 06 80 <ok> v v v v`.
fn radio_version(report: &[u8]) -> Option<String> {
    let ours = report.len() > 18
        && report[0] == 2
        && report[2..4] == *b"PI"
        && report[12] == 6
        && report[13] == 0x80;
    let v = report.get(15..19)?;
    (ours && report[14] <= 1 && v != [0xff; 4])
        .then(|| v.iter().map(u8::to_string).collect::<Vec<_>>().join("."))
}

impl Device {
    /// The dongle's firmware versions.  Only reads: the bridge's own version commands, and the
    /// radio's image version (OTA command 0x34 for "MC") with remote mode off, so that the
    /// dongle answers and not the headset.
    pub fn dongle_versions(&mut self) -> Result<DongleVersions, Error> {
        if !self.has_own_equalizer_switch() {
            return Err(Error::UnknownAttribute("dongle_versions".into()));
        }
        let kind = self.kind().ok_or_else(no_reply)?;
        let mut out = DongleVersions::default();
        let ask_bridge = |cmd: u8| {
            let mut f = bridge(cmd);
            self.ctx.transfer(OUTPUT, 0, 0, kind, &mut f);
            std::thread::sleep(Duration::from_millis(50));
            let mut r = [0; REPORT];
            r[0] = 2;
            self.ctx
                .get_input(kind, &mut r)
                .and_then(|n| bridge_text(&r[..n]))
        };
        out.usb_firmware = ask_bridge(0x84);
        out.usb_version = ask_bridge(0x89);
        let send = |mut f: [u8; REPORT]| self.ctx.transfer(OUTPUT, 0, 0, kind, &mut f);
        'tries: for _ in 0..2 {
            send(frame(7, 0x0e, &[2, 0xe1, 0]));
            std::thread::sleep(Duration::from_millis(35));
            send(frame(10, 6, &[4, 0, 0x34, 1, b'M', b'C']));
            for _ in 0..8 {
                let mut report = [0; REPORT];
                if self.ctx.transfer(INPUT, 0, 100, kind, &mut report) <= 0 {
                    break;
                }
                out.radio = radio_version(&report);
                if out.radio.is_some() {
                    break 'tries;
                }
            }
        }
        self.ctx.take_fault();
        match out == DongleVersions::default() {
            true => Err(no_reply()),
            false => Ok(out),
        }
    }

    /// protocol | subclass << 8 of the bound interface, as the transfers want it
    fn kind(&self) -> Option<u16> {
        let interface = self.bindings.first()?.interface;
        Some(u16::from(interface.protocol) | u16::from(interface.subclass) << 8)
    }

    /// Whether [`Device::own_equalizer`] works on this model.
    pub fn has_own_equalizer_switch(&self) -> bool {
        (self.model.vid, self.model.pid) == (0x1532, 0x0555)
    }

    /// Whether the headset uses its own equalizer.
    pub fn own_equalizer_on(&mut self) -> Result<bool, Error> {
        self.check()?;
        match self.ask(&frame(8, 8, &[3, GET, 0]), GET) {
            Some(v) => Ok(v != 0),
            None => Err(no_reply()),
        }
    }

    /// Makes the headset use its own equalizer or not.  Reads first and writes only a change.
    pub fn own_equalizer(&mut self, on: bool) -> Result<(), Error> {
        if self.own_equalizer_on()? == on {
            return Ok(());
        }
        // the answer to the write holds no value: read it back
        self.ask(&frame(9, 8, &[4, SET, 0, 1, u8::from(on)]), SET);
        // The headset only follows the switch once a preset is chosen again: without this, "off"
        // changes nothing audible (by ear, 2026-12-21). So the active preset is chosen again, with
        // its group (2 for the five game presets, 1 otherwise), as Synapse sends them.
        if let Some(preset) = self.ask(&frame(8, 8, &[3, PRESET_GET, 0]), PRESET_GET) {
            let group = if (250..=254).contains(&preset) { 2 } else { 1 };
            self.ask(&frame(9, 8, &[4, PRESET_SET, 0, 1, preset]), PRESET_SET);
            self.ask(&frame(9, 8, &[4, GROUP_SET, 0, 1, group]), GROUP_SET);
        }
        match self.own_equalizer_on()? == on {
            true => Ok(()),
            false => Err(no_reply()),
        }
    }

    fn check(&self) -> Result<(), Error> {
        match self.has_own_equalizer_switch() {
            true => Ok(()),
            false => Err(Error::UnknownAttribute(NAME.into())),
        }
    }

    fn ask(&mut self, command: &[u8; REPORT], cmd: u8) -> Option<u8> {
        let kind = self.kind()?;
        let remote = |on: bool| frame(7, 0x0e, &[2, 0xe1, u8::from(on)]);
        let send = |mut f: [u8; REPORT]| self.ctx.transfer(OUTPUT, 0, 0, kind, &mut f);
        let mut found = None;
        // a first command only wakes the radio link, and remote mode is asserted before each
        'tries: for _ in 0..TRIES {
            for f in [remote(true), *command] {
                send(f);
                std::thread::sleep(Duration::from_millis(35));
            }
            for _ in 0..8 {
                let mut report = [0; REPORT];
                if self.ctx.transfer(INPUT, 0, 60, kind, &mut report) <= 0 {
                    break;
                }
                found = answer(&report, cmd);
                if found.is_some() {
                    break 'tries;
                }
            }
        }
        send(remote(false));
        self.ctx.take_fault();
        found
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Call, FakeTransport, model};
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn the_dongle_versions_are_read_as_recorded() {
        let fake = FakeTransport::new();
        // the radio's answer, recorded from a BlackShark V2 Pro 2.4 dongle with firmware 2.4.1
        let radio = "0211504901c01d58010007000680000204010002060b0002";
        fake.respond(move |f| match f[11] {
            0x34 => {
                let mut r = vec![0; REPORT];
                let rec: Vec<u8> = (0..radio.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&radio[i..i + 2], 16).unwrap())
                    .collect();
                r[..rec.len()].copy_from_slice(&rec);
                vec![r]
            }
            _ => vec![],
        });
        fake.input_report(|last| {
            let mut r = vec![0; REPORT];
            r[..2].copy_from_slice(&[2, b'O']);
            let t: &[u8] = match last[1] {
                0x84 => b"O1.0.8",
                0x89 => b"2.4.1.0",
                _ => b"",
            };
            r[2..2 + t.len()].copy_from_slice(t);
            r
        });
        let mut d = Device::open(model(0x1532, 0x0555).unwrap(), Box::new(fake.clone())).unwrap();
        let v = d.dongle_versions().unwrap();
        assert_eq!(v.radio.as_deref(), Some("2.4.1.0"));
        assert_eq!(v.usb_firmware.as_deref(), Some("O1.0.8"));
        assert_eq!(v.usb_version.as_deref(), Some("2.4.1.0"));
        // only reads: remote mode off, the version questions, nothing else
        let sent: Vec<(u8, u8)> = fake
            .calls()
            .iter()
            .filter_map(|c| match c {
                Call::WriteInterrupt { data, .. } if data[1] == 0x80 => {
                    Some((data[7], data[if data[7] == 6 { 11 } else { 10 }]))
                }
                Call::WriteInterrupt { data, .. } => Some((0, data[1])),
                _ => None,
            })
            .filter(|&(inner, _)| inner != 8)
            .collect();
        assert!(
            sent.iter()
                .all(|s| [(0, 0x84), (0, 0x89), (0x0e, 0xe1), (6, 0x34)].contains(s)),
            "{sent:?}"
        );
        assert!(
            !fake
                .calls()
                .iter()
                .any(|c| matches!(c, Call::SetFeature { .. } | Call::SetOutput { .. }))
        );
    }

    #[test]
    fn the_own_equalizer_is_only_written_when_it_differs() {
        let state = Arc::new(Mutex::new(1u8));
        let fake = FakeTransport::new();
        let s = state.clone();
        fake.respond(move |f| {
            let mut s = s.lock().unwrap();
            let value = match f[10] {
                GET => *s,
                SET => {
                    *s = f[13];
                    0
                }
                _ => return vec![],
            };
            let mut r = vec![0; REPORT];
            r[..4].copy_from_slice(&[2, 0x0e, b'P', b'I']);
            r[12..16].copy_from_slice(&[f[10], 1, 1, value]);
            vec![r]
        });
        let mut d = Device::open(model(0x1532, 0x0555).unwrap(), Box::new(fake.clone())).unwrap();
        let sets = |f: &FakeTransport| {
            let set = |c: &Call| matches!(c, Call::WriteInterrupt { data, .. } if data[10] == SET);
            f.calls().iter().filter(|c| set(c)).count()
        };
        assert!(d.own_equalizer_on().unwrap());
        d.own_equalizer(true).unwrap();
        assert_eq!(sets(&fake), 0);
        d.own_equalizer(false).unwrap();
        assert_eq!((sets(&fake), *state.lock().unwrap()), (1, 0));
        d.own_equalizer(false).unwrap();
        assert_eq!(sets(&fake), 1);
        assert!(
            !fake
                .calls()
                .iter()
                .any(|c| matches!(c, Call::SetFeature { .. }))
        );
        // nothing answers
        fake.respond(|_| vec![]);
        assert!(d.own_equalizer(true).is_err());
    }
}
