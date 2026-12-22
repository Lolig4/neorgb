//! Compiles libratbag (the submodule in the root) into this crate: the library and its
//! drivers, without its daemon, tools and test driver.

use std::path::Path;
use std::process::Command;

fn main() {
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../libratbag");
    let src = root.join("src");
    assert!(
        src.join("libratbag.c").exists(),
        "libratbag is empty - run `git submodule update --init libratbag`"
    );
    let root = root.canonicalize().unwrap();
    let src = root.join("src");

    // what meson would write; the device files are looked up where we say
    let out = std::env::var("OUT_DIR").unwrap();
    let config = "#pragma once\n#define _GNU_SOURCE 1\n#define RATBAG_VERSION \"neorgb\"\n\
                  extern const char *neorgb_ratbag_data_dir;\n#define LIBRATBAG_DATA_DIR neorgb_ratbag_data_dir\n";
    std::fs::write(Path::new(&out).join("config.h"), config).unwrap();
    println!(
        "cargo:rustc-env=RATBAG_SOURCE_DATA={}",
        root.join("data/devices").display()
    );

    let mut build = cc::Build::new();
    build
        .std("gnu99")
        .warnings(false)
        .include(&out)
        .include(&src);
    let packages = ["libudev", "libevdev", "glib-2.0"];
    let cflags = pkg_config("--cflags", &packages);
    for flag in cflags.split_whitespace() {
        build.flag(flag);
    }
    let mut files = vec![];
    for dir in [
        src.clone(),
        src.join("driver-marsgaming"),
        src.join("hidpp-settings"),
    ] {
        println!("cargo:rerun-if-changed={}", dir.display());
        for f in std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()) {
            let name = f.file_name().unwrap().to_string_lossy().into_owned();
            let ours = !["driver-test.c", "libratbag-test.c", "liblur.c"].contains(&name.as_str());
            if name.ends_with(".c") && ours {
                files.push(f);
            }
        }
    }
    files.sort();
    build.files(files).compile("neorgb_ratbag");
    for flag in pkg_config("--libs", &packages).split_whitespace() {
        match flag.strip_prefix("-l") {
            Some(lib) => println!("cargo:rustc-link-lib={lib}"),
            None => println!("cargo:rustc-link-arg={flag}"),
        }
    }
    println!("cargo:rustc-link-lib=m");
}

fn pkg_config(what: &str, packages: &[&str]) -> String {
    let out = Command::new("pkg-config")
        .arg(what)
        .args(packages)
        .output()
        .expect("pkg-config");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
