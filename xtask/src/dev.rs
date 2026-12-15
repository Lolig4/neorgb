//! The build container: compilers and libraries without installing them on the host.

use crate::{Result, container_runtime, root, sh};
use std::process::{Command, Stdio};

const IMAGE: &str = "neorgb-dev";

pub fn run(args: &[String]) -> Result {
    if args.is_empty() {
        return Err("dev needs a command, e.g. cargo xtask dev cargo build".into());
    }
    let (rt, root) = (container_runtime()?, root());
    let exists =
        Command::new(rt).args(["image", "inspect", IMAGE]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    if !exists.is_ok_and(|s| s.success()) {
        let dir = root.join("packaging/dev");
        sh(Command::new(rt).args(["build", "-t", IMAGE, "-f"]).arg(dir.join("Containerfile")).arg(dir))?;
    }
    // podman would copy the hidden directory into the tmpfs unless told not to
    let hide = if rt == "podman" { "/sys/class/hwmon:notmpcopyup" } else { "/sys/class/hwmon" };
    sh(Command::new(rt)
        .args(["run", "--rm", "--security-opt", "label=disable"])
        // hide the host's fans and sensors: a daemon started in here must not see them
        .args(["--tmpfs", hide])
        .arg("-v")
        .arg(format!("{}:/src", root.display()))
        .args(["-w", "/src", "-v", "neorgb-cargo:/root/.cargo", "-e", "CARGO_TERM_COLOR=never", IMAGE])
        .args(args))
}
