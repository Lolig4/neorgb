//! Build coolercontrold from vendor/coolercontrol without its web UI.

use crate::{Result, root, sh};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// The daemon embeds `resources/app` and refuses a release build without an
/// index.html in it.  That directory is git-ignored in the submodule, so a
/// placeholder there leaves the submodule clean; it is removed again on drop.
struct Placeholder(Option<PathBuf>);

impl Placeholder {
    fn new(file: PathBuf) -> Result<Self> {
        if file.exists() {
            return Ok(Self(None)); // a real UI build: keep it
        }
        fs::write(&file, "<!doctype html><title>NeoRGB cooling daemon</title>\n")
            .map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(Self(Some(file)))
    }
}

impl Drop for Placeholder {
    fn drop(&mut self) {
        if let Some(f) = &self.0 {
            let _ = fs::remove_file(f);
        }
    }
}

pub fn build() -> Result {
    let root = root();
    let src = root.join("vendor/coolercontrol/coolercontrold");
    if !src.join("Cargo.toml").is_file() {
        return Err("vendor/coolercontrol is missing: git submodule update --init".into());
    }
    let target = root.join("target/cooling-build");
    let _ui = Placeholder::new(src.join("resources/app/index.html"))?;
    sh(Command::new("cargo")
        .args(["build", "--locked", "--release", "-p", "coolercontrold"])
        .current_dir(&src)
        .env("CARGO_TARGET_DIR", &target))?;
    let out = root.join("target/cooling");
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let bin = out.join("coolercontrold");
    fs::copy(target.join("release/coolercontrold"), &bin).map_err(|e| e.to_string())?;
    println!("built {}", bin.display());
    Ok(())
}
