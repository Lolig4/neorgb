//! The Arch, Debian and Fedora packages.
//!
//! Each one is built in a container of its distribution, installed there and the
//! UI loaded once (tests/smoke_gui.py).  The GitHub workflow runs the same code.

use crate::{Result, container_runtime, output, root, sh, version};
use std::fs;
use std::path::Path;
use std::process::Command;

struct Distro {
    name: &'static str,
    image: &'static str,
    /// Runs in the container with $VER and $SHA; /src is the checkout, /out is dist/.
    script: &'static str,
}

const DISTROS: [Distro; 3] = [
    Distro {
        name: "arch",
        image: "docker.io/library/archlinux:latest",
        script: r#"
            pacman -Syu --noconfirm --needed base-devel git python-build python-installer \
                python-setuptools python-wheel pyside6 qt6-svg >/dev/null
            useradd -m b
            mkdir /home/b/pkg
            sed "s|^source=.*|source=(\"neorgb::git+file:///src#commit=$SHA\")|" /src/packaging/arch/PKGBUILD > /home/b/pkg/PKGBUILD
            chown -R b /home/b/pkg
            su b -c "git config --global --add safe.directory \"*\" && cd ~/pkg && makepkg -f --noconfirm"
            cp /home/b/pkg/neorgb-$VER-*.pkg.tar.zst /out/
            pacman -U --noconfirm /home/b/pkg/neorgb-$VER-*.pkg.tar.zst >/dev/null"#,
    },
    Distro {
        name: "debian",
        image: "docker.io/library/debian:13",
        script: r#"
            export DEBIAN_FRONTEND=noninteractive
            apt-get update -qq
            apt-get install -y -qq build-essential debhelper dh-python pybuild-plugin-pyproject \
                python3-all python3-setuptools >/dev/null
            mkdir /b && cd /b && tar xf /out/neorgb-$VER.tar.gz && cd neorgb-$VER
            cp -r packaging/debian debian
            dpkg-buildpackage -us -uc -b
            cp ../neorgb_$VER-*.deb /out/
            apt-get install -y -qq ../neorgb_$VER-*.deb >/dev/null"#,
    },
    Distro {
        name: "fedora",
        image: "registry.fedoraproject.org/fedora:45",
        script: r#"
            dnf -y -q install rpm-build 'dnf-command(builddep)' >/dev/null
            dnf -y -q builddep /src/packaging/fedora/neorgb.spec >/dev/null
            rpmbuild -bb -D "_sourcedir /out" -D "_rpmdir /rpms" /src/packaging/fedora/neorgb.spec
            cp /rpms/*/neorgb-$VER-*.rpm /out/
            dnf -y -q install /rpms/*/neorgb-$VER-*.rpm >/dev/null"#,
    },
];

/// After installing: the commands start, the group exists, every page loads.
const SMOKE: &str = "
            cd /
            neorgbctl --help >/dev/null
            getent group neorgb >/dev/null
            python3 /src/tests/smoke_gui.py";

struct Options {
    local: bool,
    git_ref: String,
    distros: Vec<&'static Distro>,
}

fn parse(args: &[String]) -> Result<Options> {
    let mut o = Options { local: false, git_ref: "HEAD".into(), distros: vec![] };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--local" => o.local = true,
            "--ref" => o.git_ref = it.next().ok_or("--ref needs a value")?.clone(),
            name => {
                let d = DISTROS.iter().find(|d| d.name == name);
                o.distros.push(d.ok_or_else(|| format!("unknown distribution {name:?} (arch, debian, fedora)"))?);
            }
        }
    }
    if o.local && !o.distros.is_empty() {
        return Err("--local builds for the running system and takes no distribution".into());
    }
    if o.distros.is_empty() {
        o.distros = DISTROS.iter().collect();
    }
    Ok(o)
}

pub fn run(args: &[String]) -> Result {
    let o = parse(args)?;
    let root = root();
    let ver = version::check(None)?;
    let git = |args: &[&str]| output(Command::new("git").args(args).current_dir(&root));
    let sha = git(&["rev-parse", "--verify", &format!("{}^{{commit}}", o.git_ref)])?;
    let dist = root.join("dist");
    fs::create_dir_all(&dist).map_err(|e| e.to_string())?;
    let tarball = dist.join(format!("neorgb-{ver}.tar.gz"));
    git(&["archive", "--format=tar.gz", &format!("--prefix=neorgb-{ver}/"), "-o", &tarball.to_string_lossy(), &sha])?;
    println!("== {} ({sha})", o.git_ref);

    if o.local {
        local(&root, &dist)?;
    } else {
        let rt = container_runtime()?;
        for d in &o.distros {
            println!("== {}", d.name);
            container(rt, d, &root, &dist, &ver, &sha)?;
        }
    }
    println!("== done:");
    let mut files: Vec<_> = fs::read_dir(&dist).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
    files.sort();
    for f in files {
        println!("{}", f.display());
    }
    Ok(())
}

fn container(rt: &str, d: &Distro, root: &Path, dist: &Path, ver: &str, sha: &str) -> Result {
    // Docker runs as root, so hand the results back to the calling user.
    // Rootless podman already maps root in the container to that user.
    let chown = if rt == "docker" {
        format!("chown -R {}:{} /out", output(Command::new("id").arg("-u"))?, output(Command::new("id").arg("-g"))?)
    } else {
        String::new()
    };
    sh(Command::new(rt)
        // label=disable: SELinux hosts would block the mounts; no effect elsewhere
        .args(["run", "--rm", "--security-opt", "label=disable"])
        .args(["-e", &format!("VER={ver}"), "-e", &format!("SHA={sha}")])
        .args(["-v", &format!("{}:/out", dist.display()), "-v", &format!("{}:/src:ro", root.display())])
        .args([d.image, "sh", "-euc", &format!("{}{SMOKE}\n{chown}", d.script)]))
    .map_err(|e| format!("{}: {e}", d.name))
}

/// rpmbuild on the host; no container and no test installation.
fn local(root: &Path, dist: &Path) -> Result {
    let spec = root.join("packaging/fedora/neorgb.spec");
    let top = root.join("target/rpmbuild");
    let define = |k: &str, v: &Path| format!("{k} {}", v.display());
    sh(Command::new("rpmbuild")
        .arg("-bb")
        .args(["-D", &define("_topdir", &top), "-D", &define("_sourcedir", dist), "-D", &define("_rpmdir", dist)])
        .args(["-D", "_build_name_fmt %%{NAME}-%%{VERSION}-%%{RELEASE}.%%{ARCH}.rpm"])
        .arg(&spec))
    .map_err(|e| format!("{e}\nmissing build dependencies?  sudo dnf builddep {}", spec.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn options() {
        let o = parse(&[]).unwrap();
        assert_eq!((o.local, o.git_ref.as_str(), o.distros.len()), (false, "HEAD", 3));
        let o = parse(&args("--ref v0.2.0 fedora")).unwrap();
        assert_eq!((o.git_ref.as_str(), o.distros[0].name, o.distros.len()), ("v0.2.0", "fedora", 1));
        assert!(parse(&args("--local")).unwrap().local);
        assert!(parse(&args("--local arch")).is_err());
        assert!(parse(&args("suse")).is_err());
        assert!(parse(&args("--ref")).is_err());
    }
}
