//! Build and packaging commands: `cargo xtask help`.
//!
//! Only the standard library, so it starts quickly and needs nothing but cargo.

mod cooling;
mod dev;
mod images;
mod install;
mod package;
mod version;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

pub type Result<T = ()> = std::result::Result<T, String>;

const HELP: &str = "\
cargo xtask <command>

  package [--ref REF] [DISTRO ...]   build packages in containers and test-install them
                                     DISTRO: arch, debian, fedora (default: all)
  package --local [--ref REF]        build this system's own package without a container
                                     (Fedora, Debian, Arch and distributions based on them)
  check-version [VERSION]            all package files carry the same version;
                                     reminds of old build images
  update-images                      renew the compilers and libraries of the package builds
  cooling                            build coolercontrold into target/cooling/
  razer-devices [--check]            write RazerDevicesOpenRazer.cpp (Razer devices OpenRGB lacks,
                                     derived from the openrazer submodule); lists those left out
  install --destdir DIR              build everything and copy it there (used by the packages)
  dev COMMAND ...                    run a command in the build container,
                                     e.g. cargo xtask dev cargo test

Containers need podman or docker.  Packages land in dist/.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (cmd, rest) = match args.split_first() {
        Some((c, r)) => (c.as_str(), r),
        None => ("help", &[][..]),
    };
    let done = match cmd {
        "package" => package::run(rest),
        "check-version" => version::check(rest.first().map(String::as_str)).and_then(|v| {
            println!("version {v}");
            images::remind()
        }),
        "update-images" => images::update(),
        "cooling" => cooling::build(),
        "razer-devices" => {
            sh(Command::new("cargo").args(["run", "-q", "-p", "razer-light", "--"]).args(rest).current_dir(root()))
        }
        "install" => install::run(rest),
        "dev" => dev::run(rest),
        "help" | "-h" | "--help" => {
            println!("{HELP}");
            Ok(())
        }
        other => Err(format!("unknown command {other:?}\n\n{HELP}")),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Repository root.  Found at run time so that a moved checkout keeps working.
pub fn root() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_default();
    cwd.ancestors()
        .find(|d| d.join("xtask/Cargo.toml").is_file())
        .map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join(".."), Path::to_path_buf)
}

/// Run a command and fail unless it succeeds.
pub fn sh(cmd: &mut Command) -> Result {
    let name = cmd.get_program().to_string_lossy().into_owned();
    match cmd.status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{name} failed ({s})")),
        Err(e) => Err(format!("cannot run {name}: {e}")),
    }
}

/// Run a command and return its trimmed standard output.
pub fn output(cmd: &mut Command) -> Result<String> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let out = cmd.stderr(Stdio::inherit()).output().map_err(|e| format!("cannot run {name}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{name} failed ({})", out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// `podman` if there is one, else `docker`.
pub fn container_runtime() -> Result<&'static str> {
    ["podman", "docker"]
        .into_iter()
        .find(|rt| {
            Command::new(rt)
                .arg("--version")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        })
        .ok_or_else(|| "podman or docker is needed".into())
}

/// `cargo`, with sccache in front of the compilers if it is installed.  It recognises
/// unchanged code by its content, so a fresh source tree does not start from zero.
pub fn cargo() -> Command {
    let mut c = Command::new("cargo");
    let installed = || Command::new("sccache").arg("--version").output().is_ok_and(|o| o.status.success());
    if std::env::var_os("RUSTC_WRAPPER").is_none() && installed() {
        c.env("RUSTC_WRAPPER", "sccache");
    }
    c
}

/// SOURCE_DATE_EPOCH for what is built from a submodule: the age of its file `of`, which the
/// source archive sets to the submodule's commit.  makepkg gives every build a new time and
/// the others every release, and build scripts then compile unchanged code again.
pub fn source_time(of: &Path) -> Result<String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", of.display());
    let time = std::fs::metadata(of).and_then(|m| m.modified()).map_err(|e| err(&e))?;
    Ok(time.duration_since(std::time::UNIX_EPOCH).map_err(|e| err(&e))?.as_secs().to_string())
}

pub fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}
