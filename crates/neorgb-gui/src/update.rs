//! Notice that the service is older than the installed files.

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
    fn outdated_service() {
        // started 50 s ago (at 950), files installed at 990: older than the install
        assert!(service_outdated(1000.0, Some(50.0), 990.0));
        // started 5 s ago (at 995), files installed at 990
        assert!(!service_outdated(1000.0, Some(5.0), 990.0));
        assert!(!service_outdated(1000.0, None, 990.0));
    }
}
