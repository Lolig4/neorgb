//! Build everything and lay it out as a package wants it.  The spec, debian/rules
//! and the PKGBUILD all call this, so the file list exists once.

use crate::{Result, cargo, cooling, output, read, root, sh, source_time};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn run(args: &[String]) -> Result {
    let (mut dest, mut libexec) = (None, "/usr/libexec/neorgb".to_string());
    for pair in args.chunks(2) {
        match pair {
            [k, v] if k == "--destdir" => dest = Some(PathBuf::from(v)),
            [k, v] if k == "--libexec" => libexec = v.clone(),
            _ => return Err("install --destdir DIR [--libexec DIR]".into()),
        }
    }
    let dest = dest.ok_or("install needs --destdir; it is meant for package builds")?;
    let dest = std::path::absolute(dest).map_err(|e| e.to_string())?;
    let root = root();

    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let built = fixed_tree(&root)?;
    sh(cargo()
        .args(["build", "--locked", "--release", "-p", "neorgbd", "-p", "neorgb-gui", "-p", "cooling-client"])
        .env("SOURCE_DATE_EPOCH", source_time(&built.join("openrgb/OpenRGB.pro"))?)
        .env("NEORGB_REQUIRE_QT", "1") // no app without a window in a package
        .current_dir(&built))?;
    cooling::build_in(&built)?;

    let put = |from: PathBuf, to: &str, mode: u32| -> Result {
        let to = dest.join(to.trim_start_matches('/'));
        let err = |e: std::io::Error| format!("{} -> {}: {e}", from.display(), to.display());
        fs::create_dir_all(to.parent().unwrap()).map_err(err)?;
        fs::copy(&from, &to).map_err(err)?;
        fs::set_permissions(&to, fs::Permissions::from_mode(mode)).map_err(err)
    };
    let release = target.join("release");
    for bin in ["neorgb", "neorgbd", "neorgbctl"] {
        put(release.join(bin), &format!("/usr/bin/{bin}"), 0o755)?;
    }
    put(release.join("neorgb-cooling-setup"), &format!("{libexec}/neorgb-cooling-setup"), 0o755)?;
    put(built.join("target/cooling/coolercontrold"), &format!("{libexec}/coolercontrold"), 0o755)?;

    let pkg = root.join("packaging");
    let icon = "/usr/share/icons/hicolor/scalable/apps/neorgb.svg";
    put(root.join("crates/neorgb-gui/icons/neorgb.svg"), icon, 0o644)?;
    put(pkg.join("neorgb.desktop"), "/usr/share/applications/neorgb.desktop", 0o644)?;
    put(pkg.join("neorgbd.service"), "/usr/lib/systemd/user/neorgbd.service", 0o644)?;
    put(pkg.join("neorgb.sysusers"), "/usr/lib/sysusers.d/neorgb.conf", 0o644)?;
    put(pkg.join("neorgb-modules.conf"), "/usr/lib/modules-load.d/neorgb.conf", 0o644)?;

    for f in fs::read_dir(root.join("libratbag/data/devices")).map_err(|e| e.to_string())? {
        let f = f.map_err(|e| e.to_string())?;
        put(f.path(), &format!("/usr/share/neorgb/mice/{}", f.file_name().to_string_lossy()), 0o644)?;
    }

    let text = |to: &str, body: String| -> Result {
        let tmp = target.join("install.tmp");
        fs::write(&tmp, body).map_err(|e| e.to_string())?;
        put(tmp, to, 0o644)
    };
    let unit = read(&pkg.join("neorgb-cooling.service"))?.replace("@LIBEXEC@", &libexec);
    text("/usr/lib/systemd/system/neorgb-cooling.service", unit)?;
    text("/usr/lib/udev/rules.d/60-neorgb.rules", udev_rules(&release.join("neorgbd"))?)?;
    if let Ok(stats) = Command::new("sccache").arg("--show-stats").output() {
        for l in String::from_utf8_lossy(&stats.stdout).lines().filter(|l| l.starts_with("Cache hits")) {
            println!("sccache: {l}");
        }
    }
    Ok(())
}

/// Where to compile.  The package builds unpack the sources into a directory named after
/// the version, and cargo and sccache tell crates apart by their path: a new version would
/// compile everything again.  With NEORGB_BUILD_ROOT (set by `cargo xtask package`) the
/// sources are copied to that fixed place first, so only what changed is built again.
fn fixed_tree(root: &Path) -> Result<PathBuf> {
    let Some(fixed) = std::env::var_os("NEORGB_BUILD_ROOT").map(PathBuf::from) else { return Ok(root.to_path_buf()) };
    let _ = fs::remove_dir_all(&fixed);
    fs::create_dir_all(&fixed).map_err(|e| format!("{}: {e}", fixed.display()))?;
    sh(Command::new("cp").arg("-a").arg(root.join(".")).arg(&fixed))?;
    Ok(fixed)
}

/// The rules OpenRGB's drivers need, without the one for /dev/port: raw port access lets
/// any program of the user take over the machine, for a few very old mainboards.
fn udev_rules(neorgbd: &Path) -> Result<String> {
    let all = output(
        Command::new(neorgbd).arg("--udev-rules").env("NEORGB_MICE_DIR", root().join("libratbag/data/devices")),
    )?;
    let rules: Vec<&str> =
        all.lines().filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("KERNEL==\"port\"")).collect();
    if rules.len() < 100 {
        return Err(format!("only {} udev rules", rules.len()));
    }
    Ok(format!(
        "# Access to RGB devices for the logged-in user; generated by neorgbd --udev-rules\n{}\n",
        rules.join("\n")
    ))
}
