//! The Arch, Debian and Fedora packages.
//!
//! Each one is built in a container of its distribution, installed there and the
//! UI loaded once (neorgb --smoke-test).  The GitHub workflow runs the same code.

use crate::{Result, container_runtime, images, output, read, root, sh, version};
use std::fs;
use std::path::Path;
use std::process::Command;

struct Distro {
    name: &'static str,
    image: &'static str,
    /// What the build needs, from /src.  Runs once into an image of its own that is used
    /// again until the dependencies in `deps` change or the images are renewed (images.rs).
    setup: &'static str,
    /// The file in /src that names the build dependencies.
    deps: &'static str,
    /// Runs in the container with $VER; /src is the checkout, /out is dist/ with the source archive.
    script: &'static str,
}

const DISTROS: [Distro; 3] = [
    Distro {
        name: "arch",
        image: "docker.io/library/archlinux:latest",
        setup: r#"
            pacman -Syu --noconfirm --needed base-devel sccache >/dev/null
            bash -c '. /src/packaging/arch/PKGBUILD && pacman -S --noconfirm --needed "${depends[@]}" "${makedepends[@]}"' >/dev/null
            rm -rf /var/cache/pacman/pkg/*"#,
        deps: "packaging/arch/PKGBUILD",
        script: r#"
            # the same level as in the other two packages
            sed -i 's/^COMPRESSZST=.*/COMPRESSZST=(zstd -c -T0 -9 -)/' /etc/makepkg.conf
            useradd -m b
            echo "b ALL=(ALL) NOPASSWD: ALL" > /etc/sudoers.d/b
            mkdir /home/b/pkg
            cp /src/packaging/arch/PKGBUILD /out/neorgb-$VER.tar.gz /home/b/pkg/
            chown -R b /home/b/pkg /cache
            su b -c "cd ~/pkg && makepkg -s --noconfirm"
            cp /home/b/pkg/neorgb-$VER-*.pkg.tar.zst /out/
            pacman -U --noconfirm /home/b/pkg/neorgb-$VER-*.pkg.tar.zst >/dev/null"#,
    },
    Distro {
        name: "debian",
        image: "docker.io/library/debian:13",
        setup: r#"
            export DEBIAN_FRONTEND=noninteractive
            apt-get update -qq
            apt-get install -y -qq build-essential rustup sccache >/dev/null
            mkdir /tmp/deps && cp -r /src/packaging/debian /tmp/deps/debian
            apt-get build-dep -y -qq /tmp/deps >/dev/null
            rm -r /tmp/deps
            rustup default stable >/dev/null 2>&1
            apt-get clean"#,
        deps: "packaging/debian/control",
        script: r#"
            export DEBIAN_FRONTEND=noninteractive
            rm -rf /cache/rustup # up to 1.3.0 it was there, now it is in the image
            mkdir /b && cd /b && tar xf /out/neorgb-$VER.tar.gz && cd neorgb-$VER
            cp -r packaging/debian debian
            apt-get build-dep -y -qq . >/dev/null
            dpkg-buildpackage -us -uc -b
            cp ../neorgb_$VER-*.deb /out/
            apt-get update -qq
            apt-get install -y -qq --no-install-recommends ../neorgb_$VER-*.deb >/dev/null"#,
    },
    Distro {
        name: "fedora",
        image: "registry.fedoraproject.org/fedora:45",
        setup: r#"
            dnf -y -q install rpm-build sccache 'dnf-command(builddep)' >/dev/null
            dnf -y -q builddep /src/packaging/fedora/neorgb.spec >/dev/null
            dnf -q clean all >/dev/null"#,
        deps: "packaging/fedora/neorgb.spec",
        script: r#"
            rpmbuild -bb -D "_sourcedir /out" -D "_rpmdir /rpms" /src/packaging/fedora/neorgb.spec
            cp /rpms/*/neorgb-$VER-*.rpm /out/
            dnf -y -q --setopt=install_weak_deps=False install /rpms/*/neorgb-$VER-*.rpm >/dev/null"#,
    },
];

/// After installing: the programs start, the group exists, every page loads.
const SMOKE: &str = "
            cd /
            neorgbctl --help >/dev/null
            neorgbd --help >/dev/null
            $(ls -d /usr/lib*/neorgb | head -1)/coolercontrold --version
            getent group neorgb >/dev/null
            neorgb --smoke-test";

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
    if !o.local {
        images::remind()?;
    }
    let git = |args: &[&str]| output(Command::new("git").args(args).current_dir(&root));
    let sha = git(&["rev-parse", "--verify", &format!("{}^{{commit}}", o.git_ref)])?;
    let dist = root.join("dist");
    fs::create_dir_all(&dist).map_err(|e| e.to_string())?;
    println!("== {} ({sha})", o.git_ref);
    source_archive(&root, &dist, &ver, &sha)?;

    if o.local {
        local(&root, &dist, &ver)?;
    } else {
        let rt = container_runtime()?;
        for d in &o.distros {
            println!("== {}", d.name);
            container(rt, d, &root, &dist, &ver)?;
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

/// neorgb-VER.tar.gz with the submodules, which `git archive` and GitHub leave out.
fn source_archive(root: &Path, dist: &Path, ver: &str, sha: &str) -> Result {
    let work = root.join("target/package/source");
    let _ = fs::remove_dir_all(&work);
    let top = work.join(format!("neorgb-{ver}"));
    fs::create_dir_all(&top).map_err(|e| e.to_string())?;
    let tar = work.join("part.tar");
    let add = |repo: &Path, commit: &str, to: &Path| -> Result {
        sh(Command::new("git").arg("-C").arg(repo).args(["archive", "-o"]).arg(&tar).arg(commit))?;
        sh(Command::new("tar").arg("xf").arg(&tar).arg("-C").arg(to))
    };
    add(root, sha, &top)?;
    for sub in ["openrgb", "coolercontrol", "libratbag", "openrazer", "headsetcontrol"] {
        let commit = output(Command::new("git").args(["rev-parse", &format!("{sha}:{sub}")]).current_dir(root))?;
        add(&root.join(sub), &commit, &top.join(sub))
            .map_err(|e| format!("{sub}: {e}\nnot checked out?  git submodule update --init"))?;
    }
    let out = dist.join(format!("neorgb-{ver}.tar.gz"));
    sh(Command::new("tar").arg("czf").arg(out).arg("-C").arg(&work).arg(format!("neorgb-{ver}")))
}

fn container(rt: &str, d: &Distro, root: &Path, dist: &Path, ver: &str) -> Result {
    // Docker runs as root, so hand the results back to the calling user.
    // Rootless podman already maps root in the container to that user.
    let owner = if rt == "docker" {
        format!("{}:{}", output(Command::new("id").arg("-u"))?, output(Command::new("id").arg("-g"))?)
    } else {
        "0:0".into()
    };
    // Compiler results and downloaded crates survive in a volume per distribution, or in
    // the directory NEORGB_CACHE names (the GitHub workflow saves that one).
    let cache = match std::env::var("NEORGB_CACHE") {
        Ok(dir) => {
            let dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
            fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            dir.display().to_string()
        }
        Err(_) => format!("neorgb-cache-{}", d.name),
    };
    let run = |name: Option<&str>| {
        let mut c = Command::new(rt);
        // label=disable: SELinux hosts would block the mounts; no effect elsewhere
        c.args(["run", "--security-opt", "label=disable"]);
        match name {
            Some(n) => c.args(["--name", n]),
            None => c.arg("--rm"),
        };
        c.args(["-e", &format!("VER={ver}"), "-v", &format!("{cache}:/cache")])
            .args(["-e", "SCCACHE_DIR=/cache/sccache", "-e", "SCCACHE_CACHE_SIZE=2G"])
            .args(["-e", "CARGO_HOME=/cache/cargo", "-e", "RUSTUP_HOME=/opt/rustup"])
            // kept from build to build: only what changed is compiled again
            .args(["-e", "CARGO_TARGET_DIR=/cache/target"])
            // the same source path every time, whatever the version (install.rs fixed_tree)
            .args(["-e", "NEORGB_BUILD_ROOT=/tmp/neorgb-build"])
            .args(["-v", &format!("{}:/out", dist.display()), "-v", &format!("{}:/src:ro", root.display())]);
        c
    };
    let image = prepared(rt, d, root, || run(Some(&format!("neorgb-setup-{}", d.name))))?;
    sh(run(None).args([&image, "sh", "-euc", &format!("{}{SMOKE}\nchown -R {owner} /out /cache", d.script)]))
        .map_err(|e| format!("{}: {e}", d.name))
}

/// The distribution's image with the build dependencies installed, made the first time
/// and again when they change or are renewed; older ones are removed.  With NEORGB_IMAGES
/// (ghcr.io/OWNER, the GitHub workflow sets it) the images are kept there: the same compiler
/// every time is what makes the build cache fit.
fn prepared(rt: &str, d: &Distro, root: &Path, run: impl Fn() -> Command) -> Result<String> {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    (d.image, d.setup, dependencies(&read(&root.join(d.deps))?), images::date()?).hash(&mut h);
    let repo = format!("localhost/neorgb-build-{}", d.name);
    let tag = format!("{repo}:{:016x}", h.finish());
    let kept = std::env::var("NEORGB_IMAGES")
        .ok()
        .filter(|r| !r.is_empty())
        .map(|r| format!("{}/neorgb-build-{}:{:016x}", r.to_lowercase(), d.name, h.finish()));
    let quiet = |c: &mut Command| c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    if quiet(Command::new(rt).args(["image", "inspect", &tag])).is_ok_and(|s| s.success()) {
        return Ok(tag);
    }
    if let Some(kept) = &kept
        && quiet(Command::new(rt).args(["pull", "-q", kept])).is_ok_and(|s| s.success())
    {
        println!("== {}: build dependencies from {kept}", d.name);
        sh(Command::new(rt).args(["tag", kept, &tag]))?;
        return Ok(tag);
    }
    println!("== {}: build dependencies into {tag}", d.name);
    let name = format!("neorgb-setup-{}", d.name);
    let _ = quiet(Command::new(rt).args(["rm", "-f", &name]));
    let made = sh(run().args([d.image, "sh", "-euc", d.setup]))
        .and_then(|()| sh(Command::new(rt).args(["commit", "-q", &name, &tag]).stdout(std::process::Stdio::null())));
    let _ = quiet(Command::new(rt).args(["rm", "-f", &name]));
    made.map_err(|e| format!("{}: setting up the build dependencies: {e}", d.name))?;
    if let Some(kept) = &kept {
        sh(Command::new(rt).args(["tag", &tag, kept]))?;
        // the build goes on without it, only the next one has to make the image again
        if let Err(e) = sh(Command::new(rt).args(["push", "-q", kept])) {
            images::warn(&format!("{kept} could not be stored: {e}"));
        }
    }
    let all = output(Command::new(rt).args(["images", "--format", "{{.Repository}}:{{.Tag}}", &repo]))?;
    for old in all.lines().filter(|t| *t != tag && t.starts_with(&repo)) {
        let _ = quiet(Command::new(rt).args(["rmi", old]));
    }
    Ok(tag)
}

/// The lines of a package file that name what the build needs.  The rest, such as the version,
/// changes with every release and must not make a new image.
fn dependencies(file: &str) -> Vec<&str> {
    let mut inside = false;
    let named =
        |l: &str| ["BuildRequires:", "Build-Depends:", "depends=(", "makedepends=("].iter().any(|k| l.starts_with(k));
    file.lines()
        .filter(|l| {
            inside = named(l) || inside && l.starts_with([' ', '\t']);
            inside
        })
        .collect()
}

/// Build the running system's own package format; no container and no test installation.
fn local(root: &Path, dist: &Path, ver: &str) -> Result {
    let os = read(Path::new("/etc/os-release"))?;
    let family = family(&os).ok_or(
        "--local works on Fedora, Debian, Arch and systems based on them; \
         without --local the packages are built in containers",
    )?;
    println!("== {family} (local)");
    let work = root.join("target/package").join(family);
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    match family {
        "fedora" => local_rpm(root, dist, &work),
        "debian" => local_deb(dist, &work, ver),
        _ => local_arch(root, dist, &work, ver),
    }
}

/// Package family from os-release: the distribution itself, else what it is based on.
fn family(os_release: &str) -> Option<&'static str> {
    let value = |key: &str| {
        let line = os_release.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
        line.unwrap_or("").trim_matches(['"', '\'']).to_string()
    };
    let ids = format!("{} {}", value("ID"), value("ID_LIKE"));
    ids.split_whitespace().find_map(|id| DISTROS.iter().map(|d| d.name).find(|name| *name == id))
}

fn local_rpm(root: &Path, dist: &Path, work: &Path) -> Result {
    let spec = root.join("packaging/fedora/neorgb.spec");
    let define = |k: &str, v: &Path| format!("{k} {}", v.display());
    sh(Command::new("rpmbuild")
        .arg("-bb")
        .args(["-D", &define("_topdir", work), "-D", &define("_sourcedir", dist), "-D", &define("_rpmdir", dist)])
        .args(["-D", "_build_name_fmt %%{NAME}-%%{VERSION}-%%{RELEASE}.%%{ARCH}.rpm"])
        .arg(&spec))
    .map_err(|e| format!("{e}\nmissing build dependencies?  sudo dnf builddep {}", spec.display()))
}

fn local_deb(dist: &Path, work: &Path, ver: &str) -> Result {
    sh(Command::new("tar").arg("xf").arg(dist.join(format!("neorgb-{ver}.tar.gz"))).arg("-C").arg(work))?;
    let src = work.join(format!("neorgb-{ver}"));
    sh(Command::new("cp").arg("-r").arg(src.join("packaging/debian")).arg(src.join("debian")))?;
    sh(Command::new("dpkg-buildpackage").args(["-us", "-uc", "-b"]).current_dir(&src)).map_err(|e| {
        format!("{e}\nmissing build dependencies?  sudo apt install dpkg-dev && sudo apt build-dep {}", src.display())
    })?;
    for f in fs::read_dir(work).map_err(|e| e.to_string())?.flatten().map(|e| e.path()) {
        if f.extension().is_some_and(|x| x == "deb") {
            fs::copy(&f, dist.join(f.file_name().unwrap())).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn local_arch(root: &Path, dist: &Path, work: &Path, ver: &str) -> Result {
    let tarball = format!("neorgb-{ver}.tar.gz");
    for (from, to) in [(root.join("packaging/arch/PKGBUILD"), "PKGBUILD"), (dist.join(&tarball), &tarball)] {
        fs::copy(&from, work.join(to)).map_err(|e| format!("{}: {e}", from.display()))?;
    }
    sh(Command::new("makepkg").args(["-sf"]).env("PKGDEST", dist).current_dir(work))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn families() {
        assert_eq!(family("NAME=Fedora\nID=fedora\n"), Some("fedora"));
        assert_eq!(family("ID=nobara\nID_LIKE=\"rhel centos fedora\"\n"), Some("fedora"));
        assert_eq!(family("ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n"), Some("debian"));
        assert_eq!(family("ID=cachyos\nID_LIKE=arch\n"), Some("arch"));
        assert_eq!(family("ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n"), None);
    }

    #[test]
    fn only_dependencies_make_a_new_image() {
        let spec = "Version: 1\nBuildRequires:  cmake\nRequires: x\n%changelog\n- y\n";
        assert_eq!(dependencies(spec), ["BuildRequires:  cmake"]);
        let control = "Source: n\nBuild-Depends: a,\n               b\nHomepage: h\n\nDepends: c\n";
        assert_eq!(dependencies(control), ["Build-Depends: a,", "               b"]);
        for d in &DISTROS {
            let file = read(&root().join(d.deps)).unwrap();
            let found = dependencies(&file);
            assert!(found.iter().any(|l| l.contains("cmake")), "{}: {found:?}", d.name);
            assert!(!found.iter().any(|l| l.contains(&version::current().unwrap())), "{}: {found:?}", d.name);
        }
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
