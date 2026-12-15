//! The version is written down in four places; they have to agree.

use crate::{Result, read, root};

/// First line starting with `key`, without it and without quotes.
fn field(text: &str, key: &str) -> Option<String> {
    let line = text.lines().find_map(|l| l.strip_prefix(key))?;
    Some(line.trim().trim_matches('"').to_string())
}

/// `neorgb (0.2.0-1) unstable; ...` -> `0.2.0`
fn debian(changelog: &str) -> Option<String> {
    let inner = changelog.lines().next()?.split_once('(')?.1.split_once(')')?.0;
    Some(inner.rsplit_once('-').map_or(inner, |(v, _)| v).to_string())
}

pub fn current() -> Result<String> {
    field(&read(&root().join("pyproject.toml"))?, "version = ").ok_or_else(|| "no version in pyproject.toml".into())
}

/// Check all files against `want`, or against pyproject.toml.
pub fn check(want: Option<&str>) -> Result<String> {
    let want = match want {
        Some(v) => v.trim_start_matches('v').to_string(),
        None => current()?,
    };
    let text = |p: &str| read(&root().join(p));
    let found = [
        ("pyproject.toml", Some(current()?)),
        ("packaging/fedora/neorgb.spec", field(&text("packaging/fedora/neorgb.spec")?, "Version:")),
        ("packaging/arch/PKGBUILD", field(&text("packaging/arch/PKGBUILD")?, "pkgver=")),
        ("packaging/debian/changelog", debian(&text("packaging/debian/changelog")?)),
    ];
    let wrong: Vec<String> = found
        .iter()
        .filter(|(_, v)| v.as_deref() != Some(want.as_str()))
        .map(|(f, v)| format!("{f} has {}, expected {want}", v.as_deref().unwrap_or("no version")))
        .collect();
    if wrong.is_empty() { Ok(want) } else { Err(wrong.join("\n       ")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_found() {
        assert_eq!(field("Name: x\nVersion:        0.2.0\n", "Version:").as_deref(), Some("0.2.0"));
        assert_eq!(field("version = \"1.2.3\"", "version = ").as_deref(), Some("1.2.3"));
        assert_eq!(debian("neorgb (0.2.0-1) unstable; urgency=medium").as_deref(), Some("0.2.0"));
    }

    #[test]
    fn package_files_agree() {
        check(None).unwrap();
        assert!(check(Some("99.0")).is_err());
    }
}
