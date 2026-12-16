//! Settings in config.json.
//!
//! The file is kept as JSON, not as Rust types, so that keys this version does
//! not know (cooling, WLED, ...) survive a load and save.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// Defaults, effect list and presets, shared with the Python version.
pub static BUILTIN: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("builtin.json")).expect("builtin.json"));

pub struct Config {
    dir: PathBuf,
    pub data: Value,
    pub dirty: bool,
}

/// `over` on top of `base`, objects merged key by key.
fn merge(base: &mut Value, over: Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                merge(b.entry(k).or_insert(Value::Null), v);
            }
        }
        (b, o) => *b = o,
    }
}

/// `$NEORGB_CONFIG_DIR`, else `~/.config/neorgb`.  Debug builds (`cargo run`) use
/// `~/.config/neorgb-dev`, started off with a copy of the real settings, so that
/// trying something out cannot damage them.
pub fn default_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NEORGB_CONFIG_DIR") {
        return dir.into();
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    let real = base.join("neorgb");
    if !cfg!(debug_assertions) {
        return real;
    }
    let dev = base.join("neorgb-dev");
    if !dev.join("config.json").exists() && std::fs::create_dir_all(&dev).is_ok() {
        let _ = std::fs::copy(real.join("config.json"), dev.join("config.json"));
    }
    dev
}

impl Config {
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn load(dir: &Path) -> Self {
        let mut c = Config { dir: dir.to_path_buf(), data: BUILTIN["config"].clone(), dirty: false };
        let file = c.file();
        let text = match std::fs::read_to_string(&file) {
            Ok(t) => t,
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("WARNING {}: {e}, using defaults", file.display());
                }
                return c;
            }
        };
        match serde_json::from_str::<Value>(&text) {
            Ok(v) if v.is_object() => {
                // a deleted curve must not come back from the defaults
                if v["cooling"]["curves"].is_object() {
                    c.data["cooling"]["curves"] = Value::Null;
                }
                merge(&mut c.data, v);
            }
            _ => {
                let bad = file.with_extension("broken.json");
                let _ = std::fs::rename(&file, &bad);
                eprintln!("WARNING config unreadable, moved to {}, using defaults", bad.display());
            }
        }
        if c.data["cooling"]["curves"].as_object().is_none_or(|m| m.is_empty()) {
            c.data["cooling"]["curves"] = BUILTIN["config"]["cooling"]["curves"].clone();
        }
        c
    }

    fn file(&self) -> PathBuf {
        self.dir.join("config.json")
    }

    /// Write to a temporary file first: a crash never leaves half a config.  Only the
    /// user may read it: it holds the Home Assistant token.
    pub fn save(&mut self) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        std::fs::create_dir_all(&self.dir)?;
        let tmp = self.file().with_extension("tmp");
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        f.write_all(serde_json::to_string_pretty(&self.data)?.as_bytes())?;
        drop(f);
        std::fs::rename(tmp, self.file())?;
        self.dirty = false;
        Ok(())
    }

    /// Settings of one device; Null if there are none.
    pub fn device(&self, key: &str) -> &Value {
        &self.data["devices"][key]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unknown_keys_survive_and_defaults_fill_in() {
        let dir = std::env::temp_dir().join(format!("neorgb-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.json"), r#"{"lighting":{"fps":20},"future":{"a":1}}"#).unwrap();
        let mut c = Config::load(&dir);
        assert_eq!(c.data["lighting"]["fps"], 20);
        assert_eq!(c.data["lighting"]["brightness"], 100);
        c.data["lighting"]["fps"] = json!(25);
        c.save().unwrap();
        let c = Config::load(&dir);
        assert_eq!((&c.data["lighting"]["fps"], &c.data["future"]["a"]), (&json!(25), &json!(1)));
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.join("config.json")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "the token is for the user's eyes only");
        assert!(c.data["cooling"]["curves"]["quiet"].is_object());
        std::fs::write(dir.join("config.json"), r#"{"cooling":{"curves":{"cpu":{"name":"Meine"}}}}"#).unwrap();
        let c = Config::load(&dir);
        assert_eq!(c.data["cooling"]["curves"], json!({"cpu": {"name": "Meine"}}));
        assert_eq!(c.data["cooling"]["settings"]["failsafe_duty"], 100.0);
        std::fs::write(dir.join("config.json"), "{kaputt").unwrap();
        assert_eq!(Config::load(&dir).data["lighting"]["fps"], 30);
        assert!(dir.join("config.broken.json").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
