// SPDX-License-Identifier: GPL-2.0-or-later
//! Razer devices that OpenRGB lacks and OpenRazer's drivers can light picture by picture.
//!
//! Everything is derived by running OpenRazer's real driver against a fake device, one model
//! at a time (`openrazer-sys`): the frame report it records gives the matrix type and the
//! transaction id, the model's matrix size gives rows and columns, the brightness report gives
//! the LED id.  Nothing comes from a hand-written list of devices.  A device whose protocol the
//! derivation does not recognise is left out with the reason, never guessed.
//!
//! `cargo xtask razer-devices` writes the result to `RazerDevicesOpenRazer.cpp` in the OpenRGB
//! fork.  `RazerDevicesManual.cpp` next to it is for hand-written entries and is never touched.

pub mod orgb;
mod table;

pub use table::{OpenRgbTable, manual_ids, openrgb_table};

use openrazer_sys::{Device, FakeTransport, Kind, Model, models, set_delay_percent};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

pub const RAZER_VID: u16 = 0x1532;

/// Where the files are, relative to the repository.
pub const DIR: &str = "openrgb/Controllers/RazerController";
pub const GENERATED: &str = "RazerDevicesOpenRazer.cpp";
pub const MANUAL: &str = "RazerDevicesManual.cpp";

/// The repository root.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn dir() -> PathBuf {
    root().join(DIR)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// Frame `0F/03`, effects `0F/02`, brightness `0F/04`.
    Extended,
    /// Frame `03/0B`, effects `03/0A`, brightness `03/03`.
    Standard,
}

impl Protocol {
    pub fn matrix_type(self) -> &'static str {
        match self {
            Protocol::Extended => "RAZER_MATRIX_TYPE_EXTENDED",
            Protocol::Standard => "RAZER_MATRIX_TYPE_STANDARD",
        }
    }

    /// Class and id of the frame command.
    pub fn frame(self) -> (u8, u8) {
        match self {
            Protocol::Extended => (0x0F, 0x03),
            Protocol::Standard => (0x03, 0x0B),
        }
    }

    /// Class and id of the effect command that shows the frame.
    pub fn effect(self) -> (u8, u8) {
        match self {
            Protocol::Extended => (0x0F, 0x02),
            Protocol::Standard => (0x03, 0x0A),
        }
    }

    pub fn brightness(self) -> (u8, u8) {
        match self {
            Protocol::Extended => (0x0F, 0x04),
            Protocol::Standard => (0x03, 0x03),
        }
    }
}

/// One device the generator writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub vid: u16,
    pub pid: u16,
    pub name: String,
    pub kind: Kind,
    pub protocol: Protocol,
    pub tid: u8,
    pub led: u8,
    pub rows: u8,
    pub cols: u8,
    /// OpenRGB sends no brightness command to this device.
    pub no_brightness: bool,
}

/// A device without an entry, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub vid: u16,
    pub pid: u16,
    pub name: String,
    pub reason: String,
}

/// The 90-byte reports the driver sent for one picture.
#[derive(Default, Debug)]
pub struct Reports {
    pub frame: Vec<Vec<u8>>,
    /// The write that shows the frame.
    pub custom: Vec<Vec<u8>>,
    pub brightness: Vec<Vec<u8>>,
}

/// Colour of picture element `i`: all three channels differ and none is zero, so a swapped
/// or lost value shows.
pub fn pixel(i: usize) -> [u8; 3] {
    [
        (i % 250) as u8 + 1,
        ((i / 250) % 250) as u8 + 1,
        (i * 31 % 250) as u8 + 1,
    ]
}

/// What the driver's `matrix_custom_frame` file takes for a picture: per row `row, 0, cols-1`
/// and the colours.
pub fn picture(rows: u8, cols: u8) -> Vec<u8> {
    let mut out = vec![];
    for r in 0..rows as usize {
        out.extend([r as u8, 0, cols - 1]);
        for c in 0..cols as usize {
            out.extend(pixel(r * cols as usize + c));
        }
    }
    out
}

/// The brightness the pictures are sent with.
pub const BRIGHTNESS: u8 = 128;

fn open(m: &'static Model) -> Result<(Device, FakeTransport), String> {
    set_delay_percent(0);
    let fake = FakeTransport::new();
    let d = Device::open(m, Box::new(fake.clone()))
        .map_err(|e| format!("the driver does not bind: {e}"))?;
    Ok((d, fake))
}

fn writable(m: &Model, name: &str) -> bool {
    m.attribute(name).is_some_and(|a| a.writable)
}

/// Runs a picture through the driver of `m`.
pub fn record(m: &'static Model) -> Result<Reports, String> {
    let (mut d, fake) = open(m)?;
    let mut r = Reports::default();
    if let Some((rows, cols)) = m.dims.filter(|_| writable(m, "matrix_custom_frame")) {
        let data = picture(rows, cols);
        // sysfs hands a driver one page: whole rows per write
        let row = 3 + 3 * cols as usize;
        for chunk in data.chunks((4096 / row) * row) {
            d.write("matrix_custom_frame", chunk)
                .map_err(|e| format!("frame: {e}"))?;
        }
        r.frame = fake.reports();
        fake.clear();
        if writable(m, "matrix_effect_custom") {
            d.write("matrix_effect_custom", b"1")
                .map_err(|e| format!("custom effect: {e}"))?;
        }
        r.custom = fake.reports();
        fake.clear();
        if writable(m, "matrix_brightness") {
            d.write("matrix_brightness", BRIGHTNESS.to_string().as_bytes())
                .map_err(|e| format!("brightness: {e}"))?;
        }
        r.brightness = fake.reports();
    }
    Ok(r)
}

/// The command of the report the driver sends for a static colour: what a device without a
/// frame offers.
fn effect_command(m: &'static Model) -> Option<(u8, u8)> {
    let name = m
        .attributes
        .iter()
        .find(|a| a.writable && a.name.ends_with("matrix_effect_static"))?
        .name
        .clone();
    let (mut d, fake) = open(m).ok()?;
    d.write(&name, &[0x11, 0x22, 0x33]).ok()?;
    fake.reports().first().map(|r| (r[6], r[7]))
}

/// Why a model without a frame has no entry.
fn without_frame(m: &'static Model) -> String {
    let has = |f: &dyn Fn(&str) -> bool| m.attributes.iter().any(|a| a.writable && f(&a.name));
    if m.driver.contains("kraken") {
        return "Kraken report, effects only: no per-LED frame".into();
    }
    if has(&|n| n.contains("matrix_effect")) {
        return match effect_command(m) {
            Some((c, i)) => format!("effects only ({c:02X}/{i:02X}), no custom frame"),
            None => "effects only, no custom frame".into(),
        };
    }
    if has(&|n| n.contains("_led_") || n.ends_with("_led_rgb") || n.ends_with("_led_effect")) {
        return "old LED commands only (per-LED on/off or colour), no matrix".into();
    }
    if has(&|n| n.contains("brightness") || n.contains("led")) {
        return "brightness or on/off only".into();
    }
    "no controllable light".into()
}

fn rows_of(frame: &[Vec<u8>], proto: Protocol) -> Vec<(u8, u8, u8)> {
    // (row, first column, last column) of each frame message
    frame
        .iter()
        .map(|r| match proto {
            Protocol::Extended => (r[8 + 2], r[8 + 3], r[8 + 4]),
            Protocol::Standard => (r[8 + 1], r[8 + 2], r[8 + 3]),
        })
        .collect()
}

/// An entry for `m`, or the reason there is none.
pub fn derive(m: &'static Model) -> Result<Entry, String> {
    if !writable(m, "matrix_custom_frame") {
        return Err(without_frame(m));
    }
    let (rows, cols) = m.dims.ok_or("the model has no matrix size")?;
    if rows == 0 || cols == 0 {
        return Err("the model's matrix size is empty".into());
    }
    let rec = record(m)?;
    let first = rec.frame.first().ok_or("the driver sent no frame report")?;
    let proto = [Protocol::Extended, Protocol::Standard]
        .into_iter()
        .find(|p| (first[6], first[7]) == p.frame())
        .ok_or_else(|| {
            format!(
                "frame command {:02X}/{:02X} is not known",
                first[6], first[7]
            )
        })?;
    let tid = first[1];
    if rec.frame.iter().any(|r| r[1] != tid) {
        return Err("the frame reports have different transaction ids".into());
    }
    let sent = rows_of(&rec.frame, proto);
    let want: Vec<_> = (0..rows).map(|r| (r, 0, cols - 1)).collect();
    if sent != want {
        return Err(format!(
            "the frame the driver sends ({} messages) does not match the matrix size {rows}x{cols}",
            sent.len()
        ));
    }
    let shown = rec
        .custom
        .first()
        .ok_or("the driver sends nothing to show the frame")?;
    if (shown[6], shown[7]) != proto.effect() {
        return Err(format!(
            "custom effect command {:02X}/{:02X} does not fit the frame",
            shown[6], shown[7]
        ));
    }
    // The brightness report names the LED id (extended: argument 1).  NeoRGB scales brightness
    // into the pixel colours, so a device whose driver sends no brightness report of the
    // protocol's kind gets the entry without a brightness command: OpenRGB then sends none.
    let fits = rec
        .brightness
        .first()
        .filter(|b| (b[6], b[7]) == proto.brightness());
    if fits.is_some() && rec.brightness.len() != 1 {
        return Err(format!(
            "{} brightness reports instead of one",
            rec.brightness.len()
        ));
    }
    let (led, no_brightness) = match fits {
        Some(b) => (b[8 + 1], false),
        // LED id from the custom effect command where it has one.  In Direct mode the
        // controller sends the frame and the custom effect, and neither carries the id taken
        // from the table; it only reaches the effect-support query in the constructor and
        // the other modes, which NeoRGB does not use.  The standard custom effect (03/0A) has
        // no LED id at all: 0 is then the "no LED" value, not a measured one.
        None => match proto {
            Protocol::Extended => (shown[8 + 1], true),
            Protocol::Standard => (0, true),
        },
    };
    if m.vid != RAZER_VID {
        return Err(format!("vendor id {:04x}", m.vid));
    }
    Ok(Entry {
        vid: m.vid,
        pid: m.pid,
        name: m.name.clone(),
        kind: m.kind,
        protocol: proto,
        tid,
        led,
        no_brightness,
        rows,
        cols,
    })
}

/// Every model the table does not know, as entry or reason, sorted by id.
pub fn derive_all(known: &BTreeSet<(u16, u16)>) -> (Vec<Entry>, Vec<Left>) {
    let mut all: Vec<&'static Model> = models()
        .iter()
        .filter(|m| !known.contains(&(m.vid, m.pid)))
        .collect();
    all.sort_by_key(|m| (m.vid, m.pid));
    let (mut entries, mut left) = (vec![], vec![]);
    for m in all {
        match derive(m) {
            Ok(e) => entries.push(e),
            Err(reason) => left.push(Left {
                vid: m.vid,
                pid: m.pid,
                name: m.name.clone(),
                reason,
            }),
        }
    }
    (entries, left)
}

fn escape(s: &str) -> String {
    s.chars()
        .flat_map(|c| {
            if c == '"' || c == '\\' {
                vec!['\\', c]
            } else {
                vec![c]
            }
        })
        .collect()
}

fn device_type(k: Kind) -> &'static str {
    match k {
        Kind::Keyboard => "DEVICE_TYPE_KEYBOARD",
        Kind::Mouse => "DEVICE_TYPE_MOUSE",
        Kind::Accessory => "DEVICE_TYPE_ACCESSORY",
        Kind::Headset => "DEVICE_TYPE_HEADSET",
    }
}

fn zone_name(k: Kind) -> &'static str {
    match k {
        Kind::Keyboard => "ZONE_EN_KEYBOARD",
        Kind::Mouse => "\"Mouse\"",
        Kind::Accessory | Kind::Headset => "\"Lighting\"",
    }
}

/// The text of `RazerDevicesOpenRazer.cpp`.  Same input, same bytes.
pub fn render(entries: &[Entry], left: &[Left]) -> String {
    let mut o = String::new();
    o.push_str(
        "/*---------------------------------------------------------*\\\n\
         | RazerDevicesOpenRazer.cpp                                 |\n\
         |                                                           |\n\
         |   Razer devices that OpenRazer's drivers light picture by |\n\
         |   picture and the device list lacks                       |\n\
         |                                                           |\n\
         |   GENERATED by `cargo xtask razer-devices`: DO NOT EDIT.  |\n\
         |   Hand-written entries belong in RazerDevicesManual.cpp.  |\n\
         |                                                           |\n\
         |   This file is part of the OpenRGB project                |\n\
         |   SPDX-License-Identifier: GPL-2.0-or-later               |\n\
         \\*---------------------------------------------------------*/\n\n\
         #include \"RazerDevicesExtra.h\"\n\n\
         /*-----------------------------------------------------------------*\\\n\
         | Derived by running OpenRazer's driver for each model against a    |\n\
         | fake device: matrix type and transaction ID from the frame report,|\n\
         | rows and columns from the model's matrix size, LED ID from the    |\n\
         | brightness report (else the custom effect).  A device whose driver|\n\
         | sends no brightness report of its protocol gets no brightness     |\n\
         | command (last field true).  One zone covers the grid; there are no key    |\n\
         | names.                                                            |\n\
         \\*-----------------------------------------------------------------*/\n\n",
    );
    for e in entries {
        let id = format!("openrazer_{:04x}", e.pid);
        let ztype = if e.rows == 1 {
            "ZONE_TYPE_LINEAR"
        } else {
            "ZONE_TYPE_MATRIX"
        };
        let _ = write!(
            o,
            "/*-----------------------------------------------------------------*\\\n\
             |  {name:<63} |\n\
             |  {kind:?}, {proto:?} matrix, transaction ID {tid:#04X}, LED ID {led:#04X}, {rows}x{cols}{nb}\n\
             \\*-----------------------------------------------------------------*/\n\
             static const razer_zone {id}_zone =\n{{\n    {zname},\n    {ztype},\n    {rows},\n    {cols}\n}};\n\n\
             static const razer_device {id}_device =\n{{\n    \"{name}\",\n    {pid:#06X},\n    {dtype},\n    {mtype},\n    {tid:#04X},\n    {led:#04X},\n    {rows},\n    {cols},\n    {{\n        &{id}_zone,\n        NULL,\n        NULL,\n        NULL,\n        NULL,\n        NULL\n    }},\n    NULL,\n    {nbv}\n}};\n\n",
            name = escape(&e.name),
            kind = e.kind,
            proto = e.protocol,
            tid = e.tid,
            led = e.led,
            nb = if e.no_brightness {
                ", no brightness command"
            } else {
                ""
            },
            nbv = e.no_brightness,
            rows = e.rows,
            cols = e.cols,
            zname = zone_name(e.kind),
            pid = e.pid,
            dtype = device_type(e.kind),
            mtype = e.protocol.matrix_type(),
        );
    }
    o.push_str("const razer_extra_entry razer_openrazer_entries[] =\n{\n");
    for e in entries {
        let _ = writeln!(
            o,
            "    {{ {:#06X}, \"{}\", &openrazer_{:04x}_device }},",
            e.pid,
            escape(&e.name),
            e.pid
        );
    }
    o.push_str("    { 0, NULL, NULL }\n};\n");
    if !left.is_empty() {
        o.push_str("\n/*-----------------------------------------------------------------*\\\n| OpenRazer devices without an entry here, and why:                 |\n\\*-----------------------------------------------------------------*/\n");
        let mut reasons: Vec<&str> = left.iter().map(|l| l.reason.as_str()).collect();
        reasons.sort();
        reasons.dedup();
        for r in reasons {
            let _ = writeln!(o, "//\n// {r}:");
            for l in left.iter().filter(|l| l.reason == r) {
                let _ = writeln!(o, "//   {:04x}:{:04x} {}", l.vid, l.pid, l.name);
            }
        }
    }
    o
}

/// What the generator would write now, and the devices it leaves out.
pub struct Generated {
    pub text: String,
    pub entries: Vec<Entry>,
    pub left: Vec<Left>,
    /// Things to tell the person who runs the generator.
    pub notes: Vec<String>,
}

pub fn generate() -> Result<Generated, String> {
    let dir = dir();
    let table = openrgb_table(&dir)?;
    let manual = manual_ids(&dir.join(MANUAL))?;
    let mut known = table.ids();
    let mut notes = vec![];
    for (vid, pid) in &manual.entries {
        if table.ids().contains(&(*vid, *pid)) {
            notes.push(format!("{vid:04x}:{pid:04x}: OpenRGB has this device now; the manual entry in {MANUAL} still wins, remove it if OpenRGB's is good enough"));
        }
        known.insert((*vid, *pid));
    }
    let (entries, left) = derive_all(&known);
    let text = render(&entries, &left);
    Ok(Generated {
        text,
        entries,
        left,
        notes,
    })
}

/// The (class, command) of every report OpenRazer's driver sends to the model: what it sends
/// when it binds, when each of its readable files is read, and for the picture.
pub fn openrazer_commands(m: &'static Model) -> Result<BTreeSet<(u8, u8)>, String> {
    let (mut d, fake) = open(m)?;
    for a in m.attributes.iter().filter(|a| a.readable) {
        // a file that cannot be read in this state is no command
        let _ = d.read(&a.name);
    }
    let mut all = fake.reports();
    let rec = record(m)?;
    all.extend(
        rec.frame
            .into_iter()
            .chain(rec.custom)
            .chain(rec.brightness),
    );
    Ok(all.iter().map(|r| (r[6], r[7])).collect())
}

/// The reports OpenRGB's code sent for the picture of `pixel`, from the events the fake saw.
pub fn sent(events: &[orgb::Event]) -> Vec<Vec<u8>> {
    events
        .iter()
        .filter_map(|e| {
            if let orgb::Event::Set(r) = e {
                Some(r.clone())
            } else {
                None
            }
        })
        .collect()
}

/// Byte positions of a 90-byte report.
const SIZE: usize = 5;
const STORE: usize = 8;
const CRC: usize = 88;

/// Whether OpenRGB's reports for the picture equal OpenRazer's, byte for byte, except for the
/// deviations that are known and harmless:
///
/// * the data size byte of a frame row: OpenRazer always sends `0x47`, OpenRGB the row length
///   plus 5 (what Synapse does); the device takes the row by its start and stop column.  The
///   standard frame likewise: OpenRazer's constant `0x46`, OpenRGB the row length plus 4;
/// * the store flag of the brightness: OpenRazer stores it in the device (1), OpenRGB does not
///   (0), because it sets the brightness each time the service starts;
/// * the checksum byte: it is derived from the others, and the driver's recording of some
///   messages carries 0 where OpenRGB computes it.
pub fn compare(
    or: &Reports,
    orgb: &[Vec<u8>],
    cols: u8,
    no_brightness: bool,
) -> Result<(), String> {
    let want: Vec<(&str, &Vec<u8>)> = or
        .frame
        .iter()
        .map(|r| ("frame", r))
        .chain(or.custom.iter().map(|r| ("custom effect", r)))
        // an entry without brightness command sends none, whatever the driver does
        .chain(
            or.brightness
                .iter()
                .filter(|_| !no_brightness)
                .map(|r| ("brightness", r)),
        )
        .collect();
    if want.len() != orgb.len() {
        return Err(format!(
            "OpenRazer sends {} reports, OpenRGB {}",
            want.len(),
            orgb.len()
        ));
    }
    for (i, ((what, a), b)) in want.iter().zip(orgb).enumerate() {
        for k in (0..90).filter(|k| a[*k] != b[*k]) {
            let known = match (*what, k) {
                (_, CRC) => true,
                ("frame", SIZE) => {
                    (a[SIZE] == 0x47 && b[SIZE] == 3 * cols + 5)
                        || (a[SIZE] == 0x46 && b[SIZE] == 3 * cols + 4 && a[6] == 0x03)
                }
                ("brightness", STORE) => a[STORE] == 1 && b[STORE] == 0,
                _ => false,
            };
            if !known {
                return Err(format!(
                    "report {i} ({what}): byte {k} is {:#04x} in OpenRazer, {:#04x} in OpenRGB",
                    a[k], b[k]
                ));
            }
        }
    }
    Ok(())
}
