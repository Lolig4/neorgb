//! Build coolercontrold from coolercontrol without its web UI.

use crate::{Result, cargo, root, sh, source_time};
use std::fs;
use std::path::PathBuf;

/// The daemon embeds `resources/app` and refuses a release build without an
/// index.html in it.  That directory is git-ignored in the submodule, so a
/// placeholder there leaves the submodule clean; it is removed again on drop.
struct Placeholder(Option<PathBuf>);

impl Placeholder {
    fn new(file: PathBuf) -> Result<Self> {
        if file.exists() {
            return Ok(Self(None)); // a real UI build: keep it
        }
        let err = |e: std::io::Error| format!("{}: {e}", file.display());
        fs::write(&file, "<!doctype html><title>NeoRGB cooling daemon</title>\n").map_err(err)?;
        // the daemon builds again when resources/app looks new: give the placeholder and its
        // directory the time of the sources, so an unchanged daemon is not compiled again
        let dir = file.parent().unwrap();
        let src = fs::metadata(dir.join("../../Cargo.toml")).and_then(|m| m.modified()).map_err(err)?;
        for f in [file.as_path(), dir] {
            fs::File::open(f).and_then(|h| h.set_modified(src)).map_err(err)?;
        }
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
    build_in(&root())
}

/// Build in the source tree at `root`.
pub fn build_in(root: &std::path::Path) -> Result {
    let src = root.join("coolercontrol/coolercontrold");
    if !src.join("Cargo.toml").is_file() {
        return Err("coolercontrol is missing: git submodule update --init".into());
    }
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| root.join("target"), std::path::PathBuf::from)
        .join("cooling-build");
    let _ui = Placeholder::new(src.join("resources/app/index.html"))?;
    sh(cargo()
        .args(["build", "--locked", "--release", "-p", "coolercontrold"])
        .current_dir(&src)
        .env("SOURCE_DATE_EPOCH", source_time(&src.join("Cargo.toml"))?)
        .env("CARGO_TARGET_DIR", &target))?;
    let out = root.join("target/cooling");
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let bin = out.join("coolercontrold");
    fs::copy(target.join("release/coolercontrold"), &bin).map_err(|e| e.to_string())?;
    println!("built {}", bin.display());
    Ok(())
}
