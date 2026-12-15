//! Root helper around coolercontrold, run by neorgb-cooling.service.
//!
//!   prepare   before the daemon starts: give fans a crash left in manual mode back
//!             to the BIOS, and remember the BIOS modes
//!   token     once it runs: replace the factory password, create the access token
//!   restore   after it ended, however that happened: fans back to the BIOS
//!
//! and by the app through pkexec:
//!
//!   enable    start the service now and on every boot, and let the calling user use it
//!   disable   the opposite
//!
//! coolercontrold takes the mode a fan has at its start for the one to restore later.
//! After a crash that would be "manual", and the BIOS would never get the fan back.

use cooling_client::{Client, NEORGB_TOKEN_FILE, NEORGB_URL};
use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, chown};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{fs, io};

const HWMON: &str = "/sys/class/hwmon";
const MODES_FILE: &str = "/var/lib/neorgb/fan-modes.json";
const GROUP: &str = "neorgb";
const MANUAL: &str = "1";

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> std::process::ExitCode {
    let done = match std::env::args().nth(1).as_deref() {
        Some("prepare") | Some("restore") => fan_modes(Path::new(HWMON), Path::new(MODES_FILE)),
        Some("token") => token(Path::new(NEORGB_TOKEN_FILE)),
        Some("enable") => enable(Path::new(NEORGB_TOKEN_FILE)),
        Some("disable") => systemctl("disable"),
        _ => Err("usage: neorgb-cooling-setup prepare|token|restore|enable|disable".into()),
    };
    match done {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("neorgb-cooling-setup: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Every `pwmN_enable`, keyed by chip, device and header: hwmon numbers change between boots.
fn headers(hwmon: &Path) -> BTreeMap<String, PathBuf> {
    let mut out = BTreeMap::new();
    for chip in fs::read_dir(hwmon).into_iter().flatten().flatten().map(|e| e.path()) {
        let name = fs::read_to_string(chip.join("name")).unwrap_or_default();
        let device = fs::canonicalize(chip.join("device")).unwrap_or_default();
        let device = device.file_name().unwrap_or_default().to_string_lossy().into_owned();
        for file in fs::read_dir(&chip).into_iter().flatten().flatten() {
            let f = file.file_name().to_string_lossy().into_owned();
            let number = f.strip_prefix("pwm").and_then(|f| f.strip_suffix("_enable"));
            if number.is_some_and(|n| n.parse::<u32>().is_ok()) {
                out.insert(format!("{}:{device}:{f}", name.trim()), file.path());
            }
        }
    }
    out
}

/// Put fans in manual mode back to the mode remembered for them, and remember the modes of
/// the others. Both directions in one step, so a manual mode is never remembered.
fn fan_modes(hwmon: &Path, file: &Path) -> Result {
    let text = fs::read_to_string(file).unwrap_or_default();
    let mut known: BTreeMap<String, String> = serde_json::from_str(&text).unwrap_or_default();
    for (id, path) in headers(hwmon) {
        let Ok(mode) = fs::read_to_string(&path) else { continue };
        let mode = mode.trim();
        if mode != MANUAL {
            known.insert(id, mode.to_string());
            continue;
        }
        // never seen otherwise: the Nuvoton chips' own curve is mode 5 (Smart Fan IV)
        let fallback = id.starts_with("nct6").then(|| "5".to_string());
        let Some(auto) = known.get(&id).cloned().or(fallback) else { continue };
        match fs::write(&path, &auto) {
            Ok(()) => println!("{id}: back to mode {auto}"),
            Err(e) => eprintln!("{id}: cannot restore mode {auto}: {e}"),
        }
    }
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    Ok(fs::write(file, serde_json::to_string_pretty(&known)?)?)
}

fn systemctl(verb: &str) -> Result {
    let done = std::process::Command::new("systemctl").args([verb, "--now", "neorgb-cooling.service"]).status()?;
    if done.success() {
        Ok(())
    } else {
        Err(format!("systemctl {verb} failed, see: journalctl -u neorgb-cooling").into())
    }
}

/// Joining group neorgb would only work after the next login, so the user who switched
/// the service on gets the token as its owner.
fn enable(file: &Path) -> Result {
    systemctl("enable")?; // returns once `token` has run
    if let Some(uid) = std::env::var("PKEXEC_UID").ok().and_then(|u| u.parse().ok()) {
        chown(file, Some(uid), None)?;
    }
    Ok(())
}

fn random_password() -> io::Result<String> {
    let mut b = [0u8; 24];
    fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}

fn group_id(name: &str) -> Option<u32> {
    let groups = fs::read_to_string("/etc/group").ok()?;
    let line = groups.lines().find(|l| l.split(':').next() == Some(name))?;
    line.split(':').nth(2)?.parse().ok()
}

fn token(file: &Path) -> Result {
    let url = std::env::var("NEORGB_COOLING_URL").unwrap_or_else(|_| NEORGB_URL.into());
    let deadline = Instant::now() + Duration::from_secs(30);
    while let Err(e) = Client::new(&url).handshake() {
        if Instant::now() > deadline {
            return Err(e.into());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    if let Ok(t) = fs::read_to_string(file)
        && Client::new(&url).with_token(t.trim()).devices().is_ok()
    {
        return Ok(());
    }
    // Nobody needs the admin password afterwards, so it is not kept. Should the token get
    // lost, delete coolercontrold's .passwd file: that brings the factory password back.
    const FACTORY: &str = "coolAdmin";
    let password = random_password()?;
    Client::new(&url).login(FACTORY)?.set_password(FACTORY, &password)?;
    let created = Client::new(&url).login(&password)?.create_token("NeoRGB", true, None)?;

    let gid = group_id(GROUP).ok_or("group neorgb does not exist")?;
    let owner = fs::metadata(file).ok().map(|m| m.uid());
    let tmp = file.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    io::Write::write_all(&mut f, created.token.as_bytes())?;
    chown(&tmp, owner, Some(gid))?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o640))?;
    Ok(fs::rename(tmp, file)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_fans_go_back_and_are_never_remembered() {
        let dir = std::env::temp_dir().join(format!("neorgb-setup-{}", std::process::id()));
        let (hw, file) = (dir.join("hwmon/hwmon0"), dir.join("modes.json"));
        fs::create_dir_all(&hw).unwrap();
        fs::write(hw.join("name"), "it8620\n").unwrap();
        let (one, two) = (hw.join("pwm1_enable"), hw.join("pwm2_enable"));
        fs::write(&one, "2\n").unwrap();
        fs::write(&two, "1\n").unwrap();
        fan_modes(&dir.join("hwmon"), &file).unwrap();
        fs::write(&one, "1\n").unwrap(); // crashed while driving fan 1
        fan_modes(&dir.join("hwmon"), &file).unwrap();
        assert_eq!(fs::read_to_string(&one).unwrap().trim(), "2");
        assert_eq!(fs::read_to_string(&two).unwrap().trim(), "1", "unknown mode: left alone");
        fs::write(hw.join("name"), "nct6798\n").unwrap();
        fan_modes(&dir.join("hwmon"), &file).unwrap();
        assert_eq!(fs::read_to_string(&two).unwrap().trim(), "5");
        fs::remove_dir_all(dir).unwrap();
    }
}
