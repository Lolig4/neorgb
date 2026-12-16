//! Compiles the Qt shell (cpp/), runs moc and rcc, and embeds the QML pages and
//! icons.  Without the Qt development files the crate still
//! builds (the Rust logic and its tests), it just cannot start a window.

use std::path::{Path, PathBuf};
use std::process::Command;

const MODULES: [&str; 6] = ["Qt6Core", "Qt6Gui", "Qt6Widgets", "Qt6Network", "Qt6Qml", "Qt6QuickControls2"];

fn pkg_config(args: &[&str]) -> Option<String> {
    let out = Command::new("pkg-config").args(args).args(MODULES).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// moc and rcc live in different places per distro; MOC and RCC override.
fn qt_tool(name: &str) -> PathBuf {
    if let Some(p) = std::env::var_os(name.to_uppercase()) {
        return p.into();
    }
    let from_pc = Command::new("pkg-config").args(["--variable=libexecdir", "Qt6Core"]).output().ok();
    let from_pc = from_pc.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let dirs = [
        from_pc.as_str(),
        "/usr/lib64/qt6/libexec",
        "/usr/lib/qt6/libexec",
        "/usr/lib/qt6",
        "/usr/lib/x86_64-linux-gnu/qt6/libexec",
        "/usr/lib/aarch64-linux-gnu/qt6/libexec",
    ];
    dirs.iter().map(|d| Path::new(d).join(name)).find(|p| p.exists()).unwrap_or_else(|| name.into())
}

fn run(cmd: &mut Command) {
    let st = cmd.status().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    assert!(st.success(), "{cmd:?} failed");
}

/// The resource file: the QML and icons keep their place next to each other, so
/// `../icons/x.svg` in the pages resolves inside the resources too.
fn qrc(gui: &Path, out: &Path) -> PathBuf {
    let mut xml = String::from("<RCC>\n <qresource prefix=\"/\">\n");
    for (dir, ext) in
        [("qml", Some("qml")), ("qml", Some("js")), ("qml", None), ("icons", Some("svg")), ("mice", Some("svg"))]
    {
        let mut files: Vec<_> = std::fs::read_dir(gui.join(dir)).unwrap().flatten().map(|e| e.path()).collect();
        files.sort();
        for f in files {
            let ok = match ext {
                Some(e) => f.extension().is_some_and(|x| x == e),
                None => f.file_name().is_some_and(|n| n == "qmldir"),
            };
            if ok {
                let name = f.file_name().unwrap().to_string_lossy();
                xml += &format!("  <file alias=\"{dir}/{name}\">{}</file>\n", f.display());
            }
        }
    }
    xml += " </qresource>\n</RCC>\n";
    let path = out.join("neorgb.qrc");
    std::fs::write(&path, xml).unwrap();
    path
}

fn main() {
    println!("cargo::rustc-check-cfg=cfg(no_qt)");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=cpp");
    println!("cargo::rerun-if-env-changed=MOC");
    println!("cargo::rerun-if-env-changed=NEORGB_REQUIRE_QT");
    println!("cargo::rerun-if-env-changed=RCC");
    let (Some(cflags), Some(libs)) = (pkg_config(&["--cflags"]), pkg_config(&["--libs"])) else {
        assert!(std::env::var_os("NEORGB_REQUIRE_QT").is_none(), "Qt 6 development files not found");
        println!("cargo::warning=Qt 6 development files not found: neorgb-gui builds without a window");
        println!("cargo::rustc-cfg=no_qt");
        return;
    };
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let gui = root.clone();
    println!("cargo::rerun-if-changed={}", gui.join("qml").display());
    println!("cargo::rerun-if-changed={}", gui.join("icons").display());
    println!("cargo::rerun-if-changed={}", gui.join("mice").display());

    let incs: Vec<_> = cflags.split_whitespace().filter(|f| f.starts_with("-I")).map(|f| &f[2..]).collect();
    let rcc_cpp = out.join("qrc_neorgb.cpp");
    run(Command::new(qt_tool("rcc")).args(["--name", "neorgb", "-o"]).arg(&rcc_cpp).arg(qrc(&gui, &out)));
    let moc_cpp = out.join("moc_backend.cpp");
    let mut moc = Command::new(qt_tool("moc"));
    moc.args(incs.iter().map(|i| format!("-I{i}"))).arg(root.join("cpp/backend.h")).arg("-o").arg(&moc_cpp);
    run(&mut moc);

    let mut cc = cc::Build::new();
    cc.cpp(true).std("c++17").warnings(true).include(root.join("cpp")).include(&out);
    cc.files([root.join("cpp/backend.cpp"), root.join("cpp/main.cpp"), moc_cpp, rcc_cpp]);
    for f in cflags.split_whitespace() {
        if let Some(i) = f.strip_prefix("-I") {
            cc.include(i);
        } else if f.starts_with("-D") {
            cc.flag(f);
        }
    }
    cc.compile("neorgbshim");
    for f in libs.split_whitespace() {
        if let Some(l) = f.strip_prefix("-l") {
            println!("cargo::rustc-link-lib={l}");
        } else if let Some(d) = f.strip_prefix("-L") {
            println!("cargo::rustc-link-search=native={d}");
        }
    }
}
