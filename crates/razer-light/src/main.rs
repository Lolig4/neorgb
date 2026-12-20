// SPDX-License-Identifier: GPL-2.0-or-later
//! `razer-light generate [--check]`: what `cargo xtask razer-devices` runs.

use std::process::ExitCode;

fn main() -> ExitCode {
    let check = std::env::args().any(|a| a == "--check");
    let razer_light::Generated {
        text,
        entries,
        left,
        notes,
    } = match razer_light::generate() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let file = razer_light::dir().join(razer_light::GENERATED);
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    if check {
        if old != text {
            eprintln!(
                "error: {} is out of date: run cargo xtask razer-devices",
                file.display()
            );
            return ExitCode::FAILURE;
        }
    } else if old != text {
        if let Err(e) = std::fs::write(&file, &text) {
            eprintln!("error: {}: {e}", file.display());
            return ExitCode::FAILURE;
        }
        println!("wrote {}", file.display());
    } else {
        println!("{} is up to date", file.display());
    }
    println!("{} devices generated", entries.len());
    for e in &entries {
        println!(
            "  {:04x}:{:04x} {} ({:?} {:?}, tid {:#04x}, led {:#04x}, {}x{})",
            e.vid, e.pid, e.name, e.kind, e.protocol, e.tid, e.led, e.rows, e.cols
        );
    }
    println!(
        "{} devices left out (OpenRGB lacks them, no per-LED entry can be derived):",
        left.len()
    );
    let mut reasons: Vec<&str> = left.iter().map(|l| l.reason.as_str()).collect();
    reasons.sort();
    reasons.dedup();
    for r in reasons {
        let n = left.iter().filter(|l| l.reason == r).count();
        println!("  {r} ({n})");
        for l in left.iter().filter(|l| l.reason == r) {
            println!("    {:04x}:{:04x} {}", l.vid, l.pid, l.name);
        }
    }
    for n in notes {
        println!("note: {n}");
    }
    ExitCode::SUCCESS
}
