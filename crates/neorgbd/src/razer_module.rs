//! OpenRazer's kernel module: is it there, and how to install it on this system.  NeoRGB
//! works without it; only special keys, tilting the wheel and blocking keys need it.

use serde_json::{Value, json};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const REPO: &str = "https://download.opensuse.org/repositories/hardware:/razer";
const MODULES: [&str; 4] = ["razerkbd", "razermouse", "razerkraken", "razeraccessory"];

/// What the commands depend on.
#[derive(Default)]
struct System {
    os_release: String,
    kernel: String,
    /// The kernel's headers are installed.
    headers: bool,
    /// Arch: the package the running kernel comes from.
    pkgbase: String,
    secure_boot: bool,
    /// /usr is read-only, the module cannot be built there.
    image_based: bool,
}

/// For the app; the files are read again after a few seconds.
pub fn describe() -> Value {
    static LAST: Mutex<Option<(Instant, Value)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    match &*last {
        Some((at, v)) if at.elapsed() < Duration::from_secs(10) => v.clone(),
        _ => {
            let v = look(Path::new("/"));
            *last = Some((Instant::now(), v.clone()));
            v
        }
    }
}

fn look(root: &Path) -> Value {
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap_or_default();
    let kernel = read("proc/sys/kernel/osrelease").trim().to_string();
    let modules = format!("lib/modules/{kernel}");
    let efi = root.join("sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c");
    let sys = System {
        os_release: Some(read("etc/os-release"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| read("usr/lib/os-release")),
        headers: root.join(&modules).join("build").exists(),
        pkgbase: read(&format!("{modules}/pkgbase")).trim().to_string(),
        secure_boot: std::fs::read(efi).is_ok_and(|v| v.last() == Some(&1)),
        image_based: root.join("run/ostree-booted").exists(),
        kernel,
    };
    let sources = std::fs::read_dir(root.join("usr/src")).into_iter().flatten().flatten();
    let state = if MODULES.iter().any(|m| root.join("sys/bus/hid/drivers").join(m).exists()) {
        "active"
    } else if read(&format!("{modules}/modules.dep")).contains("/razerkbd.ko") {
        "installed"
    } else if sources.into_iter().any(|e| e.file_name().to_string_lossy().starts_with("openrazer-driver-")) {
        "unbuilt" // only for another kernel, or the build failed
    } else {
        "missing"
    };
    // EAC Linux v2 wants every kernel module signed by an organization it knows
    // (https://onlineservices.epicgames.com/news/introducing-easy-anti-cheat-linux-v2).
    // It brings this service along; the older EAC does not mind and has none.
    let units = ["etc/systemd/system", "usr/lib/systemd/system", "lib/systemd/system"];
    let eac = units.iter().any(|d| root.join(d).join("easyanticheat_eos.service").exists());
    let g = guide(&sys, state);
    json!({"state": state, "commands": g.commands, "headers": g.headers, "key": g.key, "secure_boot": sys.secure_boot,
        "eac": eac})
}

/// What to type to get the driver, and what the texts around it depend on.
#[derive(Default, Debug)]
struct Guide {
    commands: Vec<String>,
    /// One of them installs the kernel's headers.
    headers: bool,
    /// One of them enrolls the key the driver is signed with.
    key: bool,
}

/// The distribution, or the one it derives from.  None if there is no package for it.
fn family(id: &str, like: &str) -> Option<&'static str> {
    const ALL: [(&str, &str); 15] = [
        ("nobara", "fedora"),
        ("fedora", "fedora"),
        ("ubuntu", "ubuntu"), // before Debian: Ubuntu's derivatives name both
        ("debian", "debian"),
        ("mageia", "mageia"),
        ("opensuse", "suse"),
        ("opensuse-tumbleweed", "suse"),
        ("opensuse-leap", "suse"),
        ("opensuse-slowroll", "suse"),
        ("alpine", "alpine"),
        ("arch", "arch"),
        ("gentoo", "gentoo"),
        ("nixos", "nixos"),
        ("slackware", "slackware"),
        ("void", "void"),
    ];
    let names = || std::iter::once(id).chain(like.split(' '));
    if id == "solus" {
        return Some("solus");
    }
    // RHEL and its rebuilds call themselves like Fedora, but the repository has nothing for them
    if names().any(|n| n == "rhel" || n == "centos") {
        return None;
    }
    ALL.iter().find(|(n, _)| *n == id).or_else(|| ALL.iter().find(|(n, _)| names().any(|x| x == *n))).map(|(_, f)| *f)
}

/// Only the driver where it is a package of its own, not OpenRazer's service: that one would
/// control the same devices as we do.  Packages and repositories as on
/// https://openrazer.github.io/#download.
fn guide(sys: &System, state: &str) -> Guide {
    let field = |key: &str| {
        let line = sys.os_release.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
        line.unwrap_or("").trim_matches(['"', '\'']).to_string()
    };
    let (id, version) = (field("ID"), field("VERSION_ID"));
    let Some(family) = family(&id, &field("ID_LIKE")) else { return Guide::default() };
    if state == "active" || (sys.image_based || id == "steamos") && family != "nixos" {
        return Guide::default();
    }
    let k = &sys.kernel;
    let last = k.rsplit('-').next().unwrap_or("");
    let headers = match family {
        "fedora" => format!("sudo dnf install kernel-devel-{k}"),
        "ubuntu" | "debian" => format!("sudo apt install linux-headers-{k}"),
        "mageia" => format!("sudo urpmi kernel-{}-devel-latest", k.split('-').nth(1).unwrap_or("desktop")),
        "suse" => format!("sudo zypper install kernel-{last}-devel"),
        "alpine" => format!("doas apk add linux-{last}-dev"),
        "arch" if !sys.pkgbase.is_empty() => format!("sudo pacman -S --needed {}-headers", sys.pkgbase),
        "arch" => "sudo pacman -S --needed linux-headers".into(),
        "void" => "sudo xbps-install -S linux-headers".into(),
        _ => String::new(), // the driver comes built, or with the kernel's sources
    };
    let install: Vec<String> = match family {
        "fedora" => vec![
            format!("sudo dnf config-manager addrepo --from-repofile={REPO}/Fedora_{version}/hardware:razer.repo"),
            "sudo dnf install openrazer-kernel-modules-dkms".into(),
        ],
        "ubuntu" => {
            vec!["sudo add-apt-repository ppa:openrazer/stable".into(), "sudo apt install openrazer-driver-dkms".into()]
        }
        "debian" => vec!["sudo apt install openrazer-driver-dkms".into()],
        // urpmi cannot read this repository, dnf can
        "mageia" => vec![
            "sudo urpmi dnf curl".into(),
            format!("sudo curl -L -o /etc/yum.repos.d/hardware_razer.repo {REPO}/Mageia_{version}/hardware:razer.repo"),
            "sudo dnf install openrazer-kernel-modules-dkms".into(),
        ],
        "suse" => {
            let dir = match id.as_str() {
                "opensuse-leap" => format!("openSUSE_Leap_{version}"),
                "opensuse-slowroll" => "openSUSE_Slowroll".into(),
                _ => "openSUSE_Tumbleweed".into(),
            };
            vec![
                format!("sudo zypper addrepo {REPO}/{dir}/hardware:razer.repo"),
                "sudo zypper install openrazer-kernel-modules-dkms".into(),
                "sudo systemctl enable --now dkms.service".into(),
            ]
        }
        "alpine" => vec!["doas apk add openrazer-src openrazer-udev".into()],
        "arch" => vec!["sudo pacman -S --needed openrazer-driver-dkms".into()],
        "gentoo" => vec![
            "echo 'sys-apps/openrazer -client -daemon' | sudo tee /etc/portage/package.use/openrazer".into(),
            "sudo emerge -av --autounmask sys-apps/openrazer".into(),
        ],
        // hardware.openrazer.enable would start the service with every login
        "nixos" => vec![
            "# /etc/nixos/configuration.nix".into(),
            "boot.extraModulePackages = [ config.boot.kernelPackages.openrazer ];".into(),
            "boot.kernelModules = [ \"razerkbd\" \"razermouse\" \"razerkraken\" \"razeraccessory\" ];".into(),
            "services.udev.packages = [ config.boot.kernelPackages.openrazer ];".into(),
            "users.groups.openrazer.members = [ \"USER\" ];".into(),
            "# Terminal".into(),
            "sudo nixos-rebuild switch".into(),
        ],
        "slackware" => vec![
            "wget https://slackbuilds.org/slackbuilds/15.0/system/openrazer-kernel.tar.gz".into(),
            "tar xf openrazer-kernel.tar.gz && cd openrazer-kernel".into(),
            ". ./openrazer-kernel.info && wget $DOWNLOAD".into(),
            "sudo sh openrazer-kernel.SlackBuild".into(),
            "sudo installpkg /tmp/openrazer-kernel-*_SBo.tgz".into(),
            // the package leaves the udev rules to the one with the service
            "sudo make -C /tmp/SBo/openrazer-$VERSION udev_install".into(),
        ],
        // one package per kernel; OpenRazer's service comes along
        "solus" if k.ends_with("current") => vec!["sudo eopkg install openrazer-current".into()],
        "solus" => vec!["sudo eopkg install openrazer".into()],
        _ => vec!["sudo xbps-install -S openrazer-driver-dkms".into()],
    };
    // the driver's files belong to this group
    let group: &[&str] = match family {
        "nixos" => &[],
        "arch" => &["sudo gpasswd -a $USER openrazer"],
        "alpine" => &["getent group plugdev || doas addgroup -S plugdev", "doas addgroup $USER plugdev"],
        "gentoo" | "solus" => &["sudo groupadd -f plugdev", "sudo gpasswd -a $USER plugdev"],
        _ => &["sudo gpasswd -a $USER plugdev"],
    };
    let key = match family {
        _ if !sys.secure_boot => "",
        "ubuntu" => "sudo update-secureboot-policy --enroll-key",
        "fedora" | "debian" | "mageia" | "suse" => "sudo mokutil --import /var/lib/dkms/mok.pub",
        _ => "",
    };
    let rebuild = if family == "alpine" { "doas akms install all" } else { "sudo dkms autoinstall" };

    let mut g = Guide { key: !key.is_empty(), ..Default::default() };
    if state != "installed" && !sys.headers && !headers.is_empty() {
        g.headers = true;
        g.commands.push(headers);
    }
    match state {
        "missing" => {
            g.commands.extend(install);
            g.commands.extend(group.iter().map(|c| c.to_string()));
        }
        "unbuilt" => g.commands.push(rebuild.into()),
        _ => {}
    }
    if g.key {
        g.commands.push(key.into());
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(os_release: &str) -> System {
        System { os_release: os_release.into(), kernel: "7.1.2-300.fc45.x86_64".into(), ..Default::default() }
    }

    fn commands(sys: &System, state: &str) -> Vec<String> {
        guide(sys, state).commands
    }

    /// All distributions of https://openrazer.github.io/#download, and some derivatives.
    #[test]
    fn every_distribution() {
        const OBS: &str = "https://download.opensuse.org/repositories/hardware:/razer";
        for (os, kernel, want) in [
            (
                "ID=fedora\nVERSION_ID=45",
                "7.1.2-300.fc45.x86_64",
                vec![
                    "sudo dnf install kernel-devel-7.1.2-300.fc45.x86_64",
                    &format!("sudo dnf config-manager addrepo --from-repofile={OBS}/Fedora_45/hardware:razer.repo"),
                    "sudo dnf install openrazer-kernel-modules-dkms",
                ],
            ),
            ("ID=nobara\nID_LIKE=\"fedora\"\nVERSION_ID=45", "7.1", vec!["/Fedora_45/"]),
            (
                "ID=ubuntu\nID_LIKE=debian",
                "6.17.0-5-generic",
                vec![
                    "sudo apt install linux-headers-6.17.0-5-generic",
                    "sudo add-apt-repository ppa:openrazer/stable",
                    "sudo apt install openrazer-driver-dkms",
                ],
            ),
            ("ID=linuxmint\nID_LIKE=\"ubuntu debian\"", "6.17", vec!["ppa:openrazer/stable"]),
            ("ID=pop\nID_LIKE=\"ubuntu debian\"", "6.17", vec!["ppa:openrazer/stable"]),
            (
                "ID=debian\nVERSION_ID=\"13\"",
                "6.12.1-amd64",
                vec!["sudo apt install linux-headers-6.12.1-amd64", "sudo apt install openrazer-driver-dkms"],
            ),
            (
                "ID=mageia\nVERSION_ID=9",
                "6.6.101-desktop-1.mga9",
                vec![
                    "sudo urpmi kernel-desktop-devel-latest",
                    "/Mageia_9/hardware:razer.repo",
                    "sudo dnf install openrazer-kernel-modules-dkms",
                ],
            ),
            (
                "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"",
                "7.1.2-1-default",
                vec![
                    "sudo zypper install kernel-default-devel",
                    &format!("sudo zypper addrepo {OBS}/openSUSE_Tumbleweed/hardware:razer.repo"),
                    "sudo zypper install openrazer-kernel-modules-dkms",
                ],
            ),
            ("ID=\"opensuse-leap\"\nVERSION_ID=\"16.0\"", "6.12-default", vec!["/openSUSE_Leap_16.0/"]),
            (
                "ID=alpine",
                "6.12.1-0-lts",
                vec!["doas apk add linux-lts-dev", "doas apk add openrazer-src openrazer-udev"],
            ),
            (
                "ID=arch",
                "7.1",
                vec![
                    "sudo pacman -S --needed linux-headers",
                    "sudo pacman -S --needed openrazer-driver-dkms",
                    "sudo gpasswd -a $USER openrazer",
                ],
            ),
            ("ID=cachyos\nID_LIKE=arch", "7.1", vec!["sudo pacman -S --needed openrazer-driver-dkms"]),
            ("ID=gentoo", "7.1-gentoo", vec!["-client -daemon", "sudo emerge -av --autounmask sys-apps/openrazer"]),
            ("ID=nixos", "7.1", vec!["boot.extraModulePackages", "sudo nixos-rebuild switch"]),
            ("ID=slackware", "5.15.19", vec!["sudo sh openrazer-kernel.SlackBuild", "sudo installpkg"]),
            ("ID=solus", "6.18.69-330.current", vec!["sudo eopkg install openrazer-current"]),
            ("ID=solus", "6.18.69-330.lts", vec!["sudo eopkg install openrazer"]),
            (
                "ID=\"void\"",
                "6.12.1_1",
                vec!["sudo xbps-install -S linux-headers", "sudo xbps-install -S openrazer-driver-dkms"],
            ),
        ] {
            let all = commands(&System { kernel: kernel.into(), ..system(os) }, "missing");
            let mut rest = all.iter();
            for w in want {
                // in this order; a short one may be a part of the command
                let hit = |c: &String| {
                    if w.contains(' ') && w.starts_with(['s', 'd']) { c.starts_with(w) } else { c.contains(w) }
                };
                assert!(rest.any(hit), "{os}: no {w} in {all:#?}");
            }
            // it would fight with us over the devices
            let all = all.join("\n");
            assert!(!all.contains("openrazer-daemon") && !all.contains("openrazer-meta"), "{all}");
        }
        for os in
            ["ID=somethingelse", "ID=\"rhel\"\nID_LIKE=\"fedora\"", "ID=rocky\nID_LIKE=\"rhel centos fedora\"", ""]
        {
            assert!(commands(&system(os), "missing").is_empty(), "{os}");
        }
        assert!(commands(&system("ID=steamos\nID_LIKE=arch"), "missing").is_empty());
        assert!(commands(&System { image_based: true, ..system("ID=fedora") }, "missing").is_empty());
    }

    #[test]
    fn only_what_is_needed() {
        let have = System { headers: true, ..system("ID=fedora\nVERSION_ID=45") };
        assert_eq!(commands(&have, "missing").len(), 3);
        assert_eq!(commands(&have, "unbuilt"), ["sudo dkms autoinstall"]);
        assert!(commands(&have, "installed").is_empty());
        let g = guide(&system("ID=fedora\nVERSION_ID=45"), "unbuilt");
        assert!(g.headers && !g.key && g.commands.len() == 2);
        let locked = System { secure_boot: true, ..have };
        assert_eq!(commands(&locked, "installed"), ["sudo mokutil --import /var/lib/dkms/mok.pub"]);
        assert!(guide(&locked, "installed").key && commands(&locked, "active").is_empty());
        // no key of our own there: the app points to the instructions instead
        assert!(!guide(&System { secure_boot: true, ..system("ID=arch") }, "missing").key);
        let arch = System { pkgbase: "linux-zen".into(), ..system("ID=arch") };
        assert_eq!(commands(&arch, "missing")[0], "sudo pacman -S --needed linux-zen-headers");
        assert!(!guide(&system("ID=solus"), "missing").headers);
    }

    #[test]
    fn states() {
        let root = std::env::temp_dir().join(format!("neorgb-module-{}", std::process::id()));
        let put = |p: &str, text: &str| {
            let p = root.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        put("proc/sys/kernel/osrelease", "7.1\n");
        put("etc/os-release", "ID=arch\n");
        put("lib/modules/7.1/modules.dep", "kernel/drivers/hid/hid-razer.ko.zst:\n");
        assert_eq!(look(&root)["state"], "missing"); // the kernel's own hid-razer is another driver
        put("usr/src/openrazer-driver-3.12.5/dkms.conf", "");
        assert_eq!(look(&root)["state"], "unbuilt");
        put("lib/modules/7.1/modules.dep", "updates/dkms/razerkbd.ko.zst:\n");
        assert_eq!(look(&root)["state"], "installed");
        assert_eq!((&look(&root)["eac"], &look(&root)["secure_boot"]), (&json!(false), &json!(false)));
        put("etc/systemd/system/easyanticheat_eos.service", "");
        put("sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c", "\u{6}\0\0\0\u{1}");
        assert_eq!((&look(&root)["eac"], &look(&root)["secure_boot"]), (&json!(true), &json!(true)));
        put("sys/bus/hid/drivers/razermouse/bind", "");
        let now = look(&root);
        assert_eq!((&now["state"], &now["commands"]), (&json!("active"), &json!([])));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
