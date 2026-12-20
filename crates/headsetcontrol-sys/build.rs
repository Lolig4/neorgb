//! Compiles HeadsetControl's library (the submodule in the root, unchanged) the way its
//! CMakeLists does for `headsetcontrol_lib`: the files of `lib/` it lists, C++20, hidapi.

use std::path::{Path, PathBuf};
use std::process::Command;

/// What `lib/CMakeLists.txt` lists as LIBRARY_SOURCES.
const SOURCES: &[&str] = &[
    "device.cpp",
    "device_registry.cpp",
    "globals.cpp",
    "headsetcontrol.cpp",
    "headsetcontrol_c.cpp",
    "hid_utility.cpp",
    "result_types.cpp",
    "utility.cpp",
    "devices/hid_device.cpp",
    "devices/serial_interface.cpp",
];

fn main() {
    println!("cargo:rerun-if-changed=shim");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest.join("../../headsetcontrol");
    assert!(
        root.join("lib/headsetcontrol_c.cpp").exists(),
        "headsetcontrol is empty - run `git submodule update --init headsetcontrol`"
    );
    let root = root.canonicalize().unwrap();
    let lib = root.join("lib");
    println!("cargo:rerun-if-changed={}", lib.display());

    // version.h from version.h.in, as CMake writes it; without git metadata the commit tells
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let version =
        git(&root, &["describe", "--tags", "--always"]).unwrap_or_else(|| "0.0.0-unknown".into());
    let template = std::fs::read_to_string(lib.join("version.h.in")).unwrap();
    std::fs::write(
        out.join("version.h"),
        template.replace("@GIT_VERSION@", &version),
    )
    .unwrap();

    let cflags = pkg_config("--cflags");
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++20")
        .warnings(false)
        .include(&out)
        .include(&lib)
        .include(lib.join("devices"));
    for flag in cflags.split_whitespace() {
        build.flag(flag);
    }
    for f in SOURCES {
        build.file(lib.join(f));
    }
    build.file(manifest.join("shim/ids.cpp"));
    build.compile("neorgb_headsetcontrol");

    for flag in pkg_config("--libs").split_whitespace() {
        match flag.strip_prefix("-l") {
            Some(l) => println!("cargo:rustc-link-lib={l}"),
            None => println!("cargo:rustc-link-arg={flag}"),
        }
    }
    println!("cargo:rustc-link-lib=m");
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !text.is_empty()).then_some(text)
}

fn pkg_config(what: &str) -> String {
    let out = Command::new("pkg-config")
        .arg(what)
        .arg("hidapi-hidraw")
        .output()
        .expect("pkg-config");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
