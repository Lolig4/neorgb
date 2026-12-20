// SPDX-License-Identifier: GPL-2.0-or-later
//! Builds the OpenRGB device drivers (openrgb) without Qt and links them statically.
//!
//! The source list mirrors the Linux part of `OpenRGB.pro`:
//!
//! * every `Controllers/**/*.cpp` whose file name has no `_Windows`, `_FreeBSD` or `_MacOS`
//!   marker (files with a `_Linux` marker are Linux-only and are included);
//! * the core (`DetectionManager`, `ResourceManager`, `RGBController/`, `SettingsManager`, ...);
//! * the Linux platform files (I2C, SPD, SCSI, serial, super-io, NVFC);
//! * the bundled `hueplusplus` and `libe131` sources.
//!
//! Left out on purpose because they need Qt or are only the GUI/app shell: `qt/`, `startup/`,
//! `PluginManager.cpp`, `OpenRGBPluginAPI.cpp`, `SuspendResume/`, `dependencies/ColorWheel`.
//!
//! Objects are built by this script (not by the `cc` crate) so that rebuilds are incremental:
//! each object has a compiler-generated dependency file, and is rebuilt only when the source,
//! one of its headers or the compiler flags changed. Everything goes into one archive that is
//! linked with `+whole-archive`, because the detectors register themselves from static
//! initialisers that a normal archive link would silently drop.
//!
//! Licensing: unless the `gpl2-only-drivers` feature is on, every file carrying
//! `SPDX-License-Identifier: GPL-2.0-only`, and every compiled file that includes such a file
//! (directly or through other headers), is left out. Two detector files that mix such a driver
//! with others (LianLi, Mountain) are compiled from a patched copy in `OUT_DIR` with only the
//! offending driver removed; the vendored tree itself is never modified.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::SystemTime;

const OS_MARKERS_OTHER: [&str; 3] = ["_Windows", "_FreeBSD", "_MacOS"];

/// Core and platform sources, relative to openrgb (Linux part of OpenRGB.pro).
const CORE_SOURCES: &[&str] = &[
    "AutoStart/AutoStart-Linux.cpp",
    "AutoStart/AutoStart.cpp",
    "DetectionManager.cpp",
    "JsonUtils.cpp",
    "KeyboardLayoutManager/KeyboardLayoutManager.cpp",
    "LogManager.cpp",
    "MathUtils.cpp",
    "NetworkClient.cpp",
    "NetworkProtocol.cpp",
    "NetworkServer.cpp",
    "ProfileManager.cpp",
    "RGBController/RGBController.cpp",
    "RGBController/RGBController_Dummy.cpp",
    "RGBController/RGBController_Network.cpp",
    "RGBController/RGBController_Virtual.cpp",
    "RGBController/RGBControllerKeyNames.cpp",
    "ResourceManager.cpp",
    "SPDAccessor/DDR4DirectAccessor.cpp",
    "SPDAccessor/DDR5DirectAccessor.cpp",
    "SPDAccessor/EE1004Accessor_Linux.cpp",
    "SPDAccessor/SPD5118Accessor_Linux.cpp",
    "SPDAccessor/SPDAccessor.cpp",
    "SPDAccessor/SPDDetector.cpp",
    "SPDAccessor/SPDWrapper.cpp",
    "SettingsManager.cpp",
    "StringUtils.cpp",
    "cli.cpp",
    "dependencies/NVFC/nvapi.cpp",
    "dependencies/libe131/src/e131.c",
    "dmiinfo/dmiinfo.cpp",
    "i2c_smbus/Linux/i2c_smbus_linux.cpp",
    "i2c_smbus/i2c_smbus.cpp",
    "i2c_tools/i2c_tools.cpp",
    "interop/DeviceGuard.cpp",
    "interop/DeviceGuardLock.cpp",
    "interop/DeviceGuardManager.cpp",
    "interop/DeviceLockHooks.cpp",
    "net_port/net_port.cpp",
    "qt/hsv.cpp",
    "scsiapi/scsiapi_linux.c",
    "serial_port/find_usb_serial_port_linux.cpp",
    "serial_port/serial_port.cpp",
    "super_io/super_io.cpp",
];

/// hueplusplus sources that OpenRGB.pro does not list or that are Windows only.
const HUE_SKIP: &[&str] = &["Rule.cpp", "WinHttpHandler.cpp"];

/// Include directories of OpenRGB.pro (besides every directory under Controllers/ that has a header).
const INCLUDE_DIRS: &[&str] = &[
    ".",
    "dependencies/CRCpp",
    "dependencies/NVFC",
    "dependencies/hueplusplus-1.2.0/include",
    "dependencies/hueplusplus-1.2.0/include/hueplusplus",
    "dependencies/httplib",
    "dependencies/json",
    "dependencies/libe131/src",
    "dependencies/mdns",
    "dependencies/stb",
    "dmiinfo",
    "hidapi_wrapper",
    "i2c_smbus",
    "i2c_smbus/Linux",
    "i2c_tools",
    "interop",
    "net_port",
    "pci_ids",
    "scsiapi",
    "serial_port",
    "super_io",
    "AutoStart",
    "KeyboardLayoutManager",
    "RGBController",
    "SPDAccessor",
    "SuspendResume",
    "startup",
];

/// Detector files that register GPL-2.0-only drivers next to other drivers. For each one the
/// listed detection functions (and the registrations that use them) are removed when the
/// `gpl2-only-drivers` feature is off.
const DETECT_PATCHES: &[(&str, &[&str])] = &[
    (
        "Controllers/LianLiController/LianLiControllerDetect.cpp",
        &["DetectLianLiUniHubSL"],
    ),
    (
        "Controllers/MountainKeyboardController/MountainKeyboardControllerDetect.cpp",
        &["DetectMountain60KeyboardControllers"],
    ),
];

struct Unit {
    /// File that is handed to the compiler.
    source: PathBuf,
    /// Name used for the object file (unique, flat).
    object: String,
    is_c: bool,
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=shim");
    for var in [
        "CXX",
        "CC",
        "AR",
        "PKG_CONFIG",
        "NUM_JOBS",
        "OPT_LEVEL",
        "SOURCE_DATE_EPOCH",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
    }
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_GPL2_ONLY_DRIVERS");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        panic!("openrgb-sys only supports Linux targets");
    }

    let manifest = PathBuf::from(env("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env("OUT_DIR"));
    let root = manifest.join("../../openrgb");
    let root = root.canonicalize().unwrap_or_else(|_| {
        panic!(
            "openrgb not found at {} - run `git submodule update --init openrgb`",
            root.display()
        )
    });
    if !root.join("OpenRGB.pro").exists() {
        panic!(
            "{} is empty - run `git submodule update --init openrgb`",
            root.display()
        );
    }
    // New drivers in the submodule change the source list.
    println!(
        "cargo:rerun-if-changed={}",
        root.join("Controllers").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        root.join("OpenRGB.pro").display()
    );

    let gpl2_only = std::env::var_os("CARGO_FEATURE_GPL2_ONLY_DRIVERS").is_some();

    // --- Source discovery ---------------------------------------------------------------

    let mut controller_sources = Vec::new();
    let mut controller_headers = Vec::new();
    walk(
        &root.join("Controllers"),
        &mut |p| match p.extension().and_then(|e| e.to_str()) {
            Some("cpp") => controller_sources.push(p.to_path_buf()),
            Some("h") | Some("hpp") => controller_headers.push(p.to_path_buf()),
            _ => {}
        },
    );
    controller_sources.sort();

    let mut sources: Vec<PathBuf> = Vec::new();
    for p in &controller_sources {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let other_os = OS_MARKERS_OTHER.iter().any(|m| name.contains(m));
        let linux = name.contains("_Linux");
        if linux || !other_os {
            sources.push(p.clone());
        }
    }
    for rel in CORE_SOURCES {
        sources.push(root.join(rel));
    }
    let hue = root.join("dependencies/hueplusplus-1.2.0/src");
    let mut hue_files: Vec<PathBuf> = fs::read_dir(&hue)
        .expect("hueplusplus sources")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "cpp"))
        .filter(|p| !HUE_SKIP.contains(&p.file_name().unwrap().to_str().unwrap()))
        .collect();
    hue_files.sort();
    sources.extend(hue_files);

    // --- Licence filtering --------------------------------------------------------------

    let mut excluded: Vec<String> = Vec::new();
    let mut patched_files: Vec<String> = Vec::new();
    let mut units: Vec<Unit> = Vec::new();
    let patch_dir = out_dir.join("patched");

    let tainted_headers = if gpl2_only {
        BTreeSet::new()
    } else {
        gpl2_only_headers(&root)
    };
    let mut include_cache: HashMap<PathBuf, Vec<String>> = HashMap::new();

    for src in &sources {
        let rel = rel_str(&root, src);
        let is_c = src.extension().is_some_and(|e| e == "c");
        if !gpl2_only {
            let own = spdx(src);
            if own.as_deref() == Some("GPL-2.0-only") {
                excluded.push(rel);
                continue;
            }
            let hits = tainted_includes(src, &tainted_headers, &mut include_cache);
            if !hits.is_empty() {
                if let Some((_, funcs)) = DETECT_PATCHES.iter().find(|(f, _)| *f == rel) {
                    let text = fs::read_to_string(src).expect("read detector");
                    let patched = patch_detector(&rel, &text, funcs, &hits);
                    let dest = patch_dir.join(&rel);
                    write_if_changed(&dest, &patched);
                    patched_files.push(rel.clone());
                    units.push(Unit {
                        source: dest,
                        object: object_name(&rel),
                        is_c,
                    });
                    continue;
                }
                excluded.push(rel);
                continue;
            }
        }
        units.push(Unit {
            source: src.clone(),
            object: object_name(&rel),
            is_c,
        });
    }
    // The shim is ours (GPL-2.0-or-later like the rest of the crate).
    let shim_dir = manifest.join("shim");
    units.push(Unit {
        source: shim_dir.join("orgb.cpp"),
        object: "shim__orgb.cpp.o".into(),
        is_c: false,
    });

    // --- Flags --------------------------------------------------------------------------

    let hidapi = pick_pkg(&[
        "hidapi-hotplug-hidraw",
        "hidapi-hidraw",
        "hidapi-libusb",
        "hidapi",
    ]);
    let hid_hotplug = hidapi == "hidapi-hotplug-hidraw";
    let mut pkgs: Vec<&str> = vec![
        hidapi.as_str(),
        "libusb-1.0",
        "mbedtls",
        "mbedx509",
        "mbedcrypto",
    ];
    pkgs.dedup();
    let mbed_version = pkg_output(&["--modversion", "mbedtls"]);
    if !mbed_version.trim().starts_with("3.") {
        panic!("OpenRGB needs mbedtls 3.x, found {}", mbed_version.trim());
    }
    let pkg_cflags: Vec<String> = pkg_output_with(&pkgs, "--cflags")
        .split_whitespace()
        .map(String::from)
        .collect();
    let pkg_libs = pkg_output_with(&pkgs, "--libs");

    let mut common: Vec<String> = vec![
        "-fPIC".into(),
        "-pthread".into(),
        "-w".into(),
        "-fno-strict-aliasing".into(),
    ];
    let opt = std::env::var("OPT_LEVEL").unwrap_or_else(|_| "0".into());
    common.push(format!("-O{opt}"));
    let (version, date, commit, branch) = git_info(&root);
    for (k, v) in [
        ("VERSION_STRING", version.as_str()),
        ("BUILDDATE_STRING", date.as_str()),
        ("GIT_COMMIT_ID", commit.as_str()),
        ("GIT_COMMIT_DATE", date.as_str()),
        ("GIT_BRANCH", branch.as_str()),
    ] {
        common.push(format!("-D{k}=\"{v}\""));
    }
    common.push("-DOPENRGB_SYSTEM_PLUGIN_DIRECTORY=\"\"".into());
    common.push(format!("-DHID_HOTPLUG_ENABLED={}", hid_hotplug as u8));
    if gpl2_only {
        common.push("-DORGB_GPL2_ONLY_DRIVERS=1".into());
    }
    let mut includes: BTreeSet<PathBuf> = BTreeSet::new();
    for d in INCLUDE_DIRS {
        includes.insert(root.join(d));
    }
    for h in &controller_headers {
        includes.insert(h.parent().unwrap().to_path_buf());
    }
    includes.insert(shim_dir.clone());
    for inc in &includes {
        common.push(format!("-I{}", inc.display()));
    }
    // qt/hsv.h (MIT, plain C) is the only header outside Controllers/ that drivers need from
    // the GUI directory; search it last so no Qt-only header can shadow a real one.
    common.push("-idirafter".into());
    common.push(root.join("qt").display().to_string());
    common.extend(pkg_cflags);

    let cxx = tool("CXX", "c++");
    let cc = tool("CC", "cc");
    let ar = tool("AR", "ar");
    // sccache works for C++ too; the cc crate uses it from this variable the same way
    let wrapper = std::env::var("RUSTC_WRAPPER")
        .ok()
        .filter(|w| w.ends_with("sccache"));

    let mut cxx_flags = vec!["-std=gnu++17".to_string()];
    cxx_flags.extend(common.iter().cloned());
    let mut c_flags = vec!["-std=gnu11".to_string()];
    c_flags.extend(common.iter().cloned());

    // --- Compile (parallel, incremental) -----------------------------------------------

    let obj_dir = out_dir.join("obj");
    fs::create_dir_all(&obj_dir).unwrap();
    let flags_stamp = format!("{cxx}\n{cxx_flags:?}\n{cc}\n{c_flags:?}\n");
    let stamp_path = out_dir.join("flags.stamp");
    let flags_changed = fs::read_to_string(&stamp_path)
        .map(|s| s != flags_stamp)
        .unwrap_or(true);
    if flags_changed {
        let _ = fs::remove_dir_all(&obj_dir);
        fs::create_dir_all(&obj_dir).unwrap();
        fs::write(&stamp_path, &flags_stamp).unwrap();
    }

    let jobs: usize = std::env::var("NUM_JOBS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
        })
        .max(1);

    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let rebuilt = AtomicUsize::new(0);
    let errors: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let deps_all: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= units.len() || failed.load(Ordering::Relaxed) {
                        break;
                    }
                    let u = &units[i];
                    let obj = obj_dir.join(&u.object);
                    let dep = obj_dir.join(format!("{}.d", u.object));
                    let deps = if up_to_date(&u.source, &obj, &dep) {
                        read_depfile(&dep)
                    } else {
                        let compiler = if u.is_c { &cc } else { &cxx };
                        let mut cmd = match &wrapper {
                            Some(w) => {
                                let mut c = Command::new(w);
                                c.arg(compiler);
                                c
                            }
                            None => Command::new(compiler),
                        };
                        cmd.args(if u.is_c { &c_flags } else { &cxx_flags });
                        cmd.arg("-MMD").arg("-MF").arg(&dep).arg("-MT").arg(&obj);
                        cmd.arg("-c").arg(&u.source).arg("-o").arg(&obj);
                        match cmd.output() {
                            Ok(o) if o.status.success() => {
                                rebuilt.fetch_add(1, Ordering::Relaxed);
                                read_depfile(&dep)
                            }
                            Ok(o) => {
                                failed.store(true, Ordering::Relaxed);
                                let mut e = format!("failed to compile {}\n", u.source.display());
                                e.push_str(&String::from_utf8_lossy(&o.stderr));
                                errors.lock().unwrap().push(e);
                                Vec::new()
                            }
                            Err(e) => {
                                failed.store(true, Ordering::Relaxed);
                                errors
                                    .lock()
                                    .unwrap()
                                    .push(format!("cannot run {:?}: {e}", cmd.get_program()));
                                Vec::new()
                            }
                        }
                    };
                    let mut all = deps_all.lock().unwrap();
                    all.insert(u.source.clone());
                    all.extend(deps);
                }
            });
        }
    });
    let errors = errors.into_inner().unwrap();
    if !errors.is_empty() {
        for e in &errors {
            eprintln!("{e}");
        }
        panic!("{} compile error(s) building openrgb", errors.len());
    }

    // Re-run when any source or header the compiler read changes.
    for d in deps_all.into_inner().unwrap() {
        if !d.starts_with(&out_dir) && d.exists() {
            println!("cargo:rerun-if-changed={}", d.display());
        }
    }

    // --- Archive ------------------------------------------------------------------------

    let lib = out_dir.join("libopenrgb_all.a");
    let newest_obj = units
        .iter()
        .filter_map(|u| mtime(&obj_dir.join(&u.object)))
        .max()
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let units_stamp: String = units
        .iter()
        .map(|u| u.object.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let units_path = out_dir.join("units.stamp");
    let units_changed = fs::read_to_string(&units_path)
        .map(|s| s != units_stamp)
        .unwrap_or(true);
    if units_changed || mtime(&lib).is_none_or(|t| t < newest_obj) {
        let _ = fs::remove_file(&lib);
        let list = out_dir.join("objects.rsp");
        let mut text = String::new();
        for u in &units {
            let _ = writeln!(text, "{}", obj_dir.join(&u.object).display());
        }
        fs::write(&list, text).unwrap();
        let st = Command::new(&ar)
            .arg("crs")
            .arg(&lib)
            .arg(format!("@{}", list.display()))
            .status()
            .unwrap_or_else(|e| panic!("cannot run {ar}: {e}"));
        assert!(st.success(), "ar failed");
        fs::write(&units_path, &units_stamp).unwrap();
    }

    // --- Linking ------------------------------------------------------------------------

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    // Whole-archive: the detectors are registered by static initialisers in objects nothing
    // else references.
    // -bundle: linked from OUT_DIR at the final link, not packed into the rlib. sccache caches
    // the rlib without looking at this archive, and handed out one with stale drivers.
    println!("cargo:rustc-link-lib=static:+whole-archive,-bundle=openrgb_all");
    for tok in pkg_libs.split_whitespace() {
        if let Some(p) = tok.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={p}");
        } else if let Some(l) = tok.strip_prefix("-l") {
            println!("cargo:rustc-link-lib={l}");
        }
    }
    println!("cargo:rustc-link-lib=stdc++");
    println!("cargo:rustc-link-lib=dl");

    // --- Build info for the Rust side ----------------------------------------------------

    let mut info = String::new();
    let _ = writeln!(
        info,
        "/// Whether the GPL-2.0-only drivers were compiled in."
    );
    let _ = writeln!(info, "pub const GPL2_ONLY_DRIVERS: bool = {gpl2_only};");
    let _ = writeln!(
        info,
        "/// Number of translation units compiled (drivers + core + shim)."
    );
    let _ = writeln!(info, "pub const COMPILED_SOURCES: usize = {};", units.len());
    let _ = writeln!(
        info,
        "/// Vendored files left out because of their licence (empty with the feature on)."
    );
    let _ = writeln!(
        info,
        "pub const EXCLUDED_FOR_LICENCE: &[&str] = &{:?};",
        excluded
    );
    let _ = writeln!(
        info,
        "/// Detector files compiled from a patched copy (one driver removed)."
    );
    let _ = writeln!(
        info,
        "pub const PATCHED_DETECTORS: &[&str] = &{:?};",
        patched_files
    );
    let _ = writeln!(info, "/// HID hotplug support of the hidapi in use.");
    let _ = writeln!(info, "pub const HID_HOTPLUG: bool = {hid_hotplug};");
    fs::write(out_dir.join("build_info.rs"), info).unwrap();

    eprintln!(
        "openrgb-sys: {} sources ({} rebuilt), {} excluded for licence, {} patched, {} jobs",
        units.len(),
        rebuilt.load(Ordering::Relaxed),
        excluded.len(),
        patched_files.len(),
        jobs
    );
}

// ------------------------------------------------------------------------------------------

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| panic!("{k} not set"))
}

fn tool(var: &str, default: &str) -> String {
    std::env::var(var)
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn walk(dir: &Path, f: &mut dyn FnMut(&Path)) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, f);
        } else {
            f(&p);
        }
    }
}

fn rel_str(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

fn object_name(rel: &str) -> String {
    format!("{}.o", rel.replace('/', "__"))
}

fn mtime(p: &Path) -> Option<SystemTime> {
    fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn write_if_changed(dest: &Path, text: &str) {
    if fs::read_to_string(dest).map(|s| s == text).unwrap_or(false) {
        return;
    }
    fs::create_dir_all(dest.parent().unwrap()).unwrap();
    fs::write(dest, text).unwrap();
}

fn up_to_date(src: &Path, obj: &Path, dep: &Path) -> bool {
    let Some(ot) = mtime(obj) else { return false };
    if mtime(dep).is_none() || mtime(src).is_none_or(|t| t > ot) {
        return false;
    }
    read_depfile(dep)
        .iter()
        .all(|d| mtime(d).is_some_and(|t| t <= ot))
}

/// Parses a make-style dependency file written by `-MMD -MF`.
fn read_depfile(dep: &Path) -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(dep) else {
        return Vec::new();
    };
    let text = text.replace("\\\n", " ");
    let Some((_, deps)) = text.split_once(": ") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = deps.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&' ') => {
                cur.push(' ');
                chars.next();
            }
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(PathBuf::from(std::mem::take(&mut cur)));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(PathBuf::from(cur));
    }
    out
}

// --- pkg-config -----------------------------------------------------------------------------

/// Arch keeps mbedtls 3 next to version 4, where pkg-config does not look by itself.
const MBEDTLS3_ARCH: &str = "/usr/lib/mbedtls3/pkgconfig";

fn pkg_config() -> Command {
    let mut c = Command::new(tool("PKG_CONFIG", "pkg-config"));
    if Path::new(MBEDTLS3_ARCH).is_dir() {
        let own = std::env::var("PKG_CONFIG_PATH").unwrap_or_default();
        c.env("PKG_CONFIG_PATH", format!("{MBEDTLS3_ARCH}:{own}"));
    }
    c
}

fn pkg_output(args: &[&str]) -> String {
    let out = pkg_config()
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("cannot run pkg-config: {e} (install pkgconf-pkg-config)"));
    if !out.status.success() {
        panic!(
            "pkg-config {:?} failed: {} - install hidapi-devel libusb1-devel mbedtls-devel",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn pkg_output_with(pkgs: &[&str], mode: &str) -> String {
    let mut args = vec![mode];
    args.extend_from_slice(pkgs);
    pkg_output(&args)
}

fn pick_pkg(candidates: &[&str]) -> String {
    for c in candidates {
        let ok = pkg_config()
            .args(["--exists", c])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return (*c).to_string();
        }
    }
    panic!("none of {candidates:?} found by pkg-config - install hidapi-devel");
}

// --- git info (best effort, only used for version strings) ---------------------------------

fn git_info(root: &Path) -> (String, String, String, String) {
    let run = |args: &[&str]| -> Option<String> {
        let o = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .ok()?;
        o.status
            .success()
            .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let commit = run(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let date = run(&["log", "-1", "--pretty=format:%ci"]).unwrap_or_else(|| "unknown".into());
    let short: String = commit.chars().take(7).collect();
    (
        format!("1.1+ (neorgb {short})"),
        date,
        commit,
        "neorgb".into(),
    )
}

// --- licence handling -----------------------------------------------------------------------

/// SPDX identifier from the first lines of a file.
fn spdx(p: &Path) -> Option<String> {
    let text = fs::read_to_string(p).ok()?;
    for line in text.lines().take(40) {
        if let Some((_, rest)) = line.split_once("SPDX-License-Identifier:") {
            let id = rest
                .trim()
                .trim_end_matches(['|', '\\', '*', '/', ' '])
                .trim();
            return Some(id.to_string());
        }
    }
    None
}

/// All headers (by file name) in the vendored tree that are GPL-2.0-only, plus every header that
/// includes one of them (closure over quoted includes).
fn gpl2_only_headers(root: &Path) -> BTreeSet<String> {
    let mut all_headers: Vec<PathBuf> = Vec::new();
    for dir in ["Controllers", "."] {
        let base = root.join(dir);
        if dir == "." {
            for e in fs::read_dir(&base).unwrap().flatten() {
                let p = e.path();
                if p.extension().is_some_and(|e| e == "h") {
                    all_headers.push(p);
                }
            }
        } else {
            walk(&base, &mut |p| {
                if p.extension().is_some_and(|e| e == "h") {
                    all_headers.push(p.to_path_buf());
                }
            });
        }
    }
    let mut tainted: BTreeSet<String> = BTreeSet::new();
    for h in &all_headers {
        if spdx(h).as_deref() == Some("GPL-2.0-only") {
            tainted.insert(h.file_name().unwrap().to_string_lossy().to_string());
        }
    }
    loop {
        let mut grew = false;
        for h in &all_headers {
            let name = h.file_name().unwrap().to_string_lossy().to_string();
            if tainted.contains(&name) {
                continue;
            }
            if quoted_includes(h)
                .iter()
                .any(|i| tainted.contains(base_name(i)))
            {
                tainted.insert(name);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    tainted
}

fn base_name(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

fn quoted_includes(p: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(p) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| {
            let l = l.trim_start();
            let l = l
                .strip_prefix('#')?
                .trim_start()
                .strip_prefix("include")?
                .trim_start();
            let l = l.strip_prefix('"')?;
            Some(l[..l.find('"')?].to_string())
        })
        .collect()
}

/// Tainted headers a source file includes directly (the closure is already in `tainted`).
fn tainted_includes(
    src: &Path,
    tainted: &BTreeSet<String>,
    cache: &mut HashMap<PathBuf, Vec<String>>,
) -> Vec<String> {
    let inc = cache
        .entry(src.to_path_buf())
        .or_insert_with(|| quoted_includes(src));
    inc.iter()
        .filter(|i| tainted.contains(base_name(i)))
        .map(|i| base_name(i).to_string())
        .collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Removes tainted includes, the listed detection functions and their registrations.
fn patch_detector(rel: &str, text: &str, funcs: &[&str], headers: &[String]) -> String {
    let mut out = String::new();
    let mut lines = text.lines().peekable();
    'outer: while let Some(line) = lines.next() {
        let t = line.trim_start();
        if t.starts_with("#include") && headers.iter().any(|h| t.contains(&format!("\"{h}\""))) {
            continue;
        }
        for f in funcs {
            // Function definition: "<type> f(" at the start of a line.
            if let Some(pos) = find_ident(line, f) {
                let after = &line[pos + f.len()..];
                let is_def = after.trim_start().starts_with('(')
                    && !t.starts_with("REGISTER_")
                    && !t.starts_with("//");
                if is_def {
                    let mut depth = 0i32;
                    let mut started = false;
                    let mut cur = line.to_string();
                    loop {
                        for c in cur.chars() {
                            if c == '{' {
                                depth += 1;
                                started = true;
                            } else if c == '}' {
                                depth -= 1;
                            }
                        }
                        if started && depth == 0 {
                            continue 'outer;
                        }
                        match lines.next() {
                            Some(n) => cur = n.to_string(),
                            None => panic!("{rel}: unterminated function {f}"),
                        }
                    }
                }
                if t.starts_with("REGISTER_") {
                    // Single-line registration using the removed function.
                    assert!(
                        t.trim_end().ends_with(';'),
                        "{rel}: multi-line registration of {f}"
                    );
                    continue 'outer;
                }
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    for f in funcs {
        assert!(
            find_ident(&out, f).is_none(),
            "{rel}: `{f}` still referenced after patching"
        );
    }
    for h in headers {
        assert!(
            !out.contains(&format!("\"{h}\"")),
            "{rel}: {h} still included"
        );
    }
    out
}

fn find_ident(hay: &str, needle: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = hay[from..].find(needle) {
        let s = from + i;
        let e = s + needle.len();
        let before_ok = hay[..s].chars().next_back().is_none_or(|c| !is_ident(c));
        let after_ok = hay[e..].chars().next().is_none_or(|c| !is_ident(c));
        if before_ok && after_ok {
            return Some(s);
        }
        from = e;
    }
    None
}
