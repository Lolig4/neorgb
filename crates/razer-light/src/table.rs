// SPDX-License-Identifier: GPL-2.0-or-later
//! What the fork's own device table and the manual file contain, read from their sources.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The ids OpenRGB's own table (`RazerDevices.cpp`) and detectors (`RazerControllerDetect.cpp`) know.
pub struct OpenRgbTable {
    /// In the device list, in list order.
    pub listed: Vec<(u16, u16)>,
    /// With an active detector.
    pub detected: BTreeSet<(u16, u16)>,
}

impl OpenRgbTable {
    pub fn ids(&self) -> BTreeSet<(u16, u16)> {
        self.listed
            .iter()
            .copied()
            .chain(self.detected.iter().copied())
            .collect()
    }
}

/// The manual file: ids of whole entries, and of devices that only override values.
#[derive(Default)]
pub struct Manual {
    pub entries: BTreeSet<(u16, u16)>,
    pub overrides: BTreeSet<(u16, u16)>,
}

fn read(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
}

/// Source text without comments and string contents' comment markers confusing the scan.
pub fn strip_comments(s: &str) -> String {
    let b: Vec<char> = s.chars().collect();
    let (mut o, mut i, mut quote) = (String::new(), 0, false);
    while i < b.len() {
        if quote {
            o.push(b[i]);
            if b[i] == '\\' && i + 1 < b.len() {
                o.push(b[i + 1]);
                i += 1;
            } else if b[i] == '"' {
                quote = false;
            }
        } else if b[i] == '"' {
            quote = true;
            o.push('"');
        } else if b[i] == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
            continue;
        } else if b[i] == '/' && b.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            o.push(' ');
            continue;
        } else {
            o.push(b[i]);
        }
        i += 1;
    }
    o
}

fn number(t: &str, defs: &BTreeMap<String, u32>) -> Option<u32> {
    let t = t.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => defs.get(t).copied(),
    }
}

fn defines(header: &str) -> BTreeMap<String, u32> {
    let mut m = BTreeMap::new();
    for l in strip_comments(header).lines() {
        let mut w = l.split_whitespace();
        if w.next() == Some("#define")
            && let (Some(n), Some(v)) = (w.next(), w.next())
            && let Some(v) = v
                .strip_prefix("0x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
        {
            m.insert(n.into(), v);
        }
    }
    m
}

/// The pid of each `razer_device NAME = { "name", PID, ...` in `src`.
fn devices(src: &str, defs: &BTreeMap<String, u32>) -> BTreeMap<String, u16> {
    let mut m = BTreeMap::new();
    let mut rest = src;
    while let Some(at) = rest.find("razer_device ") {
        rest = &rest[at + 13..];
        let Some((name, init)) = rest.split_once('=') else {
            break;
        };
        let name = name.trim();
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let Some(open) = init.find('{') else { break };
        let body = &init[open + 1..];
        // the name string may contain commas
        let Some(q1) = body.find('"') else { break };
        let mut j = q1 + 1;
        let bytes = body.as_bytes();
        while j < bytes.len() && bytes[j] != b'"' {
            j += if bytes[j] == b'\\' { 2 } else { 1 };
        }
        let after = &body[(j + 1).min(body.len())..];
        let tok = after
            .trim_start()
            .strip_prefix(',')
            .and_then(|a| a.split(',').next());
        if let Some(pid) = tok.and_then(|t| number(t, defs)) {
            m.insert(name.to_string(), pid as u16);
        }
    }
    m
}

/// Reads the fork's own table.
pub fn openrgb_table(dir: &Path) -> Result<OpenRgbTable, String> {
    let defs = defines(&read(&dir.join("RazerDevices.h"))?);
    let src = strip_comments(&read(&dir.join("RazerDevices.cpp"))?);
    let by_name = devices(&src, &defs);
    let list = src
        .split_once("razer_device_list[]")
        .ok_or("RazerDevices.cpp: no razer_device_list")?
        .1;
    let list = list
        .split_once("};")
        .ok_or("RazerDevices.cpp: razer_device_list is not closed")?
        .0;
    let list = list
        .split_once('{')
        .ok_or("RazerDevices.cpp: razer_device_list has no body")?
        .1;
    let mut listed = vec![];
    for t in list.split(',') {
        let n = t.trim().trim_start_matches('&');
        if n.is_empty() {
            continue;
        }
        let pid = by_name
            .get(n)
            .ok_or_else(|| format!("RazerDevices.cpp: {n} is listed but not defined"))?;
        listed.push((super::RAZER_VID, *pid));
    }
    let mut detected = BTreeSet::new();
    for l in strip_comments(&read(&dir.join("RazerControllerDetect.cpp"))?).lines() {
        let Some(args) = l.trim().strip_prefix("REGISTER_HID_DETECTOR") else {
            continue;
        };
        let Some((_, args)) = args.split_once('(') else {
            continue;
        };
        // the name string is the first argument and holds no comma
        let f: Vec<&str> = args.split(',').collect();
        let (vid, pid) = (
            f.get(2).and_then(|t| number(t, &defs)),
            f.get(3).and_then(|t| number(t, &defs)),
        );
        if let (Some(vid), Some(pid)) = (vid, pid) {
            detected.insert((vid as u16, pid as u16));
        }
    }
    if listed.len() < 150 || detected.len() < 150 {
        return Err(format!(
            "the fork's table looks wrong: {} listed, {} detected",
            listed.len(),
            detected.len()
        ));
    }
    Ok(OpenRgbTable { listed, detected })
}

/// Reads the manual file; a missing file is an empty one.
pub fn manual_ids(file: &Path) -> Result<Manual, String> {
    let Ok(src) = std::fs::read_to_string(file) else {
        return Ok(Manual::default());
    };
    let defs = defines(&read(&file.with_file_name("RazerDevices.h"))?);
    let src = strip_comments(&src);
    let by_name = devices(&src, &defs);
    let mut m = Manual::default();
    let section = |key: &str| {
        let after = src.split_once(key)?.1;
        Some(after.split_once("};")?.0.to_string())
    };
    for l in section("razer_manual_entries[]")
        .unwrap_or_default()
        .split('{')
    {
        if let Some(pid) = l.split(',').next().and_then(|t| number(t, &defs)) {
            m.entries.insert((super::RAZER_VID, pid as u16));
        }
    }
    for l in section("razer_manual_overrides[]")
        .unwrap_or_default()
        .split('{')
    {
        let name = l
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .trim_start_matches('&');
        if let Some(pid) = by_name.get(name) {
            m.overrides.insert((super::RAZER_VID, *pid));
        }
    }
    Ok(m)
}
