// SPDX-License-Identifier: GPL-2.0-or-later
//! Compiles OpenRGB's real Razer controller, device lists and lock guard, and a fake hidapi,
//! into the tests: no hardware, and nothing of OpenRGB beyond these files.

use std::path::Path;
use std::process::Command;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../openrgb");
    let rz = root.join("Controllers/RazerController");
    let files = [
        rz.join("RazerController/RazerController.cpp"),
        rz.join("RazerDevices.cpp"),
        rz.join("RazerDevicesExtra.cpp"),
        rz.join("RazerDevicesOpenRazer.cpp"),
        rz.join("RazerDevicesManual.cpp"),
        rz.join("RazerDeviceGuard.cpp"),
        root.join("interop/DeviceGuard.cpp"),
        root.join("interop/DeviceGuardLock.cpp"),
        root.join("interop/DeviceGuardManager.cpp"),
        root.join("interop/DeviceLockHooks.cpp"),
        root.join("RGBController/RGBControllerKeyNames.cpp"),
        Path::new(env!("CARGO_MANIFEST_DIR")).join("harness/harness.cpp"),
    ];
    let mut b = cc::Build::new();
    b.cpp(true)
        .std("c++17")
        .warnings(false)
        .flag_if_supported("-w");
    // the harness' own LogManager.h first: the real one needs the whole of OpenRGB
    b.include(Path::new(env!("CARGO_MANIFEST_DIR")).join("harness/stubs"));
    for dir in [
        "Controllers/RazerController",
        "Controllers/RazerController/RazerController",
        "RGBController",
        "KeyboardLayoutManager",
        "interop",
        "dependencies/json",
        ".",
    ] {
        b.include(root.join(dir));
    }
    if let Ok(o) = Command::new("pkg-config")
        .args(["--cflags-only-I", "hidapi-hidraw"])
        .output()
    {
        for f in String::from_utf8_lossy(&o.stdout).split_whitespace() {
            if let Some(p) = f.strip_prefix("-I") {
                b.include(p);
            }
        }
    }
    for f in &files {
        b.file(f);
        println!("cargo:rerun-if-changed={}", f.display());
    }
    println!("cargo:rerun-if-changed={}", rz.display());
    println!("cargo:rerun-if-changed={}", root.join("interop").display());
    b.compile("razer_light_harness");
    println!("cargo:rustc-link-lib=stdc++");
    println!("cargo:rerun-if-changed=build.rs");
}
