//! Notice that an update replaced our files while we were running.

use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

/// Inode and change time of our own files.
///
/// Not the mtime: packages set that to the changelog date, so it stays the
/// same when the same version is built and installed again.  A package manager
/// replaces files through a new inode as well.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot(Vec<(PathBuf, u64, i64, i64)>);

impl Snapshot {
    pub fn of(paths: &[PathBuf]) -> Self {
        Self(
            paths
                .iter()
                .filter_map(|p| {
                    let m = std::fs::metadata(p).ok()?;
                    Some((p.clone(), m.ino(), m.ctime(), m.ctime_nsec()))
                })
                .collect(),
        )
    }

    /// When the newest file arrived, in seconds since the epoch.
    pub fn installed(&self) -> f64 {
        self.0.iter().map(|f| f.2 as f64 + f.3 as f64 / 1e9).fold(0.0, f64::max)
    }

    /// Something to compare with: nothing readable (both gone) is never an update.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The running executable by its path now: Linux appends " (deleted)" to the link once an update replaced it.
pub fn own_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let s = exe.to_string_lossy();
    Some(PathBuf::from(s.strip_suffix(" (deleted)").unwrap_or(&s)))
}

/// The app and the service it starts next to it: both arrive in the same package.
pub fn program_files() -> Vec<PathBuf> {
    let Some(exe) = own_exe() else { return vec![] };
    let daemon = exe.with_file_name("neorgbd");
    [Some(exe), Some(daemon).filter(|d| d.exists())].into_iter().flatten().collect()
}

pub struct Updater {
    seen: Snapshot,
}

pub struct Verdict {
    /// Replace this process with the new version.
    pub restart: bool,
    /// The service was started before the files were installed.
    pub restart_service: bool,
}

/// The service must restart if it started before the new files arrived.
pub fn service_outdated(now: f64, uptime: Option<f64>, installed: f64) -> bool {
    uptime.is_some_and(|u| now - u < installed)
}

/// For an app that was started after the update: is the service still the old one?
/// Only for installed programs, a development build does not belong to the service.
pub fn installed_service_outdated(now: f64, uptime: Option<f64>) -> bool {
    own_exe().is_some_and(|e| e.starts_with("/usr"))
        && service_outdated(now, uptime, Snapshot::of(&program_files()).installed())
}

impl Updater {
    pub fn new() -> Self {
        Self { seen: Snapshot::of(&program_files()) }
    }

    pub fn check(&self, now: f64, uptime: Option<f64>, connected: bool) -> Verdict {
        self.compare(Snapshot::of(&program_files()), now, uptime, connected)
    }

    fn compare(&self, files: Snapshot, now: f64, uptime: Option<f64>, connected: bool) -> Verdict {
        if files.is_empty() || files == self.seen {
            return Verdict { restart: false, restart_service: false };
        }
        Verdict { restart: true, restart_service: connected && service_outdated(now, uptime, files.installed()) }
    }

    /// Exec failed: keep running, and do not ask again for the same files.
    pub fn accept(&mut self) {
        self.seen = Snapshot::of(&program_files());
    }
}

/// Start the new version in place of this process.  Only returns when that failed.
pub fn exec_self() -> std::io::Error {
    use std::os::unix::process::CommandExt;
    match own_exe() {
        Some(exe) => std::process::Command::new(exe).args(std::env::args_os().skip(1)).exec(),
        None => std::io::Error::other("no executable path"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("neorgb-gui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn replaced_file_is_noticed_untouched_is_not() {
        let d = dir("replace");
        let exe = d.join("neorgb");
        std::fs::write(&exe, "old").unwrap();
        let before = Snapshot::of(std::slice::from_ref(&exe));
        assert_eq!(before, Snapshot::of(std::slice::from_ref(&exe)));
        // what a package manager does: a new file renamed over the old one
        std::fs::write(d.join("new"), "new").unwrap();
        std::fs::rename(d.join("new"), &exe).unwrap();
        let after = Snapshot::of(std::slice::from_ref(&exe));
        assert_ne!(before, after);
        assert!(after.installed() > 1.0e9);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn rewritten_in_place_changes_ctime() {
        let d = dir("ctime");
        let f = d.join("neorgb");
        std::fs::write(&f, "a").unwrap();
        let before = Snapshot::of(std::slice::from_ref(&f));
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::OpenOptions::new().append(true).open(&f).unwrap().write_all(b"b").unwrap();
        assert_ne!(before, Snapshot::of(std::slice::from_ref(&f)));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn nothing_readable_is_no_update() {
        let u = Updater { seen: Snapshot::of(&[PathBuf::from("/nonexistent/neorgb")]) };
        let v = u.compare(Snapshot::of(&[]), 100.0, Some(1.0), true);
        assert!(!v.restart && !v.restart_service);
    }

    #[test]
    fn outdated_service() {
        // started 50 s ago (at 950), files installed at 990: older than the install
        assert!(service_outdated(1000.0, Some(50.0), 990.0));
        // started 5 s ago (at 995), files installed at 990
        assert!(!service_outdated(1000.0, Some(5.0), 990.0));
        assert!(!service_outdated(1000.0, None, 990.0));
    }

    #[test]
    fn verdict_restarts_service_only_when_connected_and_outdated() {
        let d = dir("verdict");
        let f = d.join("neorgb");
        std::fs::write(&f, "x").unwrap();
        let u = Updater { seen: Snapshot::of(&[PathBuf::from("/nonexistent")]) };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
        let files = Snapshot::of(std::slice::from_ref(&f));
        let v = u.compare(files.clone(), now, Some(3600.0), true);
        assert!(v.restart && v.restart_service);
        let v = u.compare(files.clone(), now, Some(3600.0), false);
        assert!(v.restart && !v.restart_service);
        let v = u.compare(files, now, Some(0.0), true); // started after the files arrived
        assert!(v.restart && !v.restart_service);
        std::fs::remove_dir_all(d).unwrap();
    }
}
