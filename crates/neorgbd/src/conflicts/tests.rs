use super::*;
use crate::config::Config;
use std::os::unix::process::CommandExt;
use std::path::Path;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("neorgb-conflicts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A harmless program under another name, ended with the test.
struct Prog(std::process::Child);
impl Prog {
    fn copy(dir: &Path, name: &str) -> Self {
        let exe = dir.join(name);
        std::fs::copy(std::fs::canonicalize("/usr/bin/sleep").unwrap(), &exe).unwrap();
        // a multi-call binary goes by the name it was called with
        let start = || Command::new(&exe).arg0("sleep").arg("60").spawn();
        // a program another test starts right now may still hold the file open for writing
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            match start() {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                child => return Prog(child.unwrap()),
            }
        }
    }
    fn pid(&self) -> i32 {
        self.0.id() as i32
    }
    fn ended(&mut self) -> bool {
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            if self.0.try_wait().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }
}
impl Drop for Prog {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const TEST: Conflict = Conflict {
    name: "Test",
    program: "neorgb-test-prog",
    unit: "neorgb-test-prog.service",
    when: When::Light,
    holds: None,
};

#[test]
fn only_the_exact_program_is_ended() {
    let dir = Dir::new("exact");
    let mut it = Prog::copy(&dir.0, "neorgb-test-prog");
    let mut longer = Prog::copy(&dir.0, "neorgb-test-prog2");
    // the name as an argument is not the program
    let mut named = Prog(Command::new("tail").args(["-f", "/dev/null", "--"]).arg0("tail").spawn().unwrap());
    let places = Places { units: dir.0.join("units"), ..Default::default() };
    let until = Instant::now() + Duration::from_secs(5);
    while places.find(&TEST).is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(places.find(&TEST), Some(Running::User(vec![it.pid()])));
    stop(&places, &TEST, &[it.pid()]);
    assert!(it.ended());
    assert_eq!(places.find(&TEST), None);
    assert!(longer.0.try_wait().unwrap().is_none() && named.0.try_wait().unwrap().is_none());
    // a number that belongs to another program by now gets no signal
    stop(&places, &TEST, &[longer.pid()]);
    std::thread::sleep(Duration::from_millis(100));
    assert!(longer.0.try_wait().unwrap().is_none());
}

#[test]
fn python_programs_go_by_their_script() {
    let dir = Dir::new("python");
    let proc = |pid: i32, exe: &str, line: &str| {
        let d = dir.0.join(pid.to_string());
        std::fs::create_dir_all(&d).unwrap();
        std::os::unix::fs::symlink(exe, d.join("exe")).unwrap();
        std::fs::write(d.join("cmdline"), line.replace(' ', "\0")).unwrap();
    };
    proc(1, "/usr/bin/python3.14", "/usr/bin/python3 /usr/bin/openrazer-daemon -F");
    proc(2, "/usr/bin/python3.14", "openrazer-daemon ");
    proc(3, "/usr/bin/python3.14", "/usr/bin/python3 /home/me/notes.py openrazer-daemon");
    proc(4, "/usr/bin/vim", "vim /usr/bin/openrazer-daemon");
    proc(5, "/usr/bin/openrgb (deleted)", "openrgb");
    let places = Places { proc: dir.0.clone(), units: dir.0.join("units"), usb: dir.0.join("usb") };
    assert_eq!(places.find(&CONFLICTS[0]), Some(Running::User(vec![1, 2])));
    assert_eq!(places.find(&CONFLICTS[1]), Some(Running::User(vec![5])));
    assert_eq!(places.find(&CONFLICTS[2]), None);
    std::fs::create_dir_all(dir.0.join("units/ratbagd.service")).unwrap();
    assert!(matches!(places.find(&CONFLICTS[2]), Some(Running::System(_))));
    // its own service, or just any
    std::fs::write(
        dir.0.join("1/cgroup"),
        "0::/user.slice/user-1000.slice/user@1000.service/app.slice/openrazer-daemon.service\n",
    )
    .unwrap();
    std::fs::write(dir.0.join("2/cgroup"), "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-x.scope\n")
        .unwrap();
    assert!(places.in_unit(1, "openrazer-daemon.service") && !places.in_unit(2, "openrazer-daemon.service"));
    // the vendor
    assert!(!places.vendor("1532"));
    std::fs::create_dir_all(dir.0.join("usb/1-2")).unwrap();
    std::fs::write(dir.0.join("usb/1-2/idVendor"), "1532\n").unwrap();
    assert!(places.vendor("1532") && !places.vendor("1b1c"));
}

#[test]
fn a_program_that_comes_back_is_left_alone_after_three_restarts() {
    let (mut t, at) = (Track::default(), Instant::now());
    let user = |pid| Some(Running::User(vec![pid]));
    let sec = |n| at + Duration::from_secs(n);
    for pid in 1..=3 {
        assert_eq!(t.next(user(pid).as_ref(), true, at), Act::Stop);
        assert_eq!(t.next(user(pid).as_ref(), true, sec(1)), Act::Nothing);
        assert_eq!(t.next(None, true, sec(2)), Act::Nothing);
    }
    assert_eq!(t.next(user(4).as_ref(), true, sec(3)), Act::Returns);
    assert_eq!(t.state, Some(State::Left));
    assert_eq!(t.next(user(5).as_ref(), true, sec(4)), Act::Nothing);
    // long gone: a clean record
    t.next(None, true, sec(5));
    t.next(None, true, sec(4) + FORGIVE);
    assert_eq!(t.next(user(6).as_ref(), true, sec(5) + FORGIVE), Act::Stop);
    // it does not end
    assert_eq!(t.next(user(6).as_ref(), true, sec(5) + FORGIVE + PATIENCE), Act::Stays);
    assert_eq!(t.state, Some(State::Left));
}

#[test]
fn what_is_left_of_a_program_is_not_a_restart() {
    let (mut t, at) = (Track::default(), Instant::now());
    assert_eq!(t.next(Some(&Running::User(vec![1, 2])), true, at), Act::Stop);
    assert_eq!(t.next(Some(&Running::User(vec![2])), true, at), Act::Nothing);
    assert_eq!(t.next(Some(&Running::User(vec![2, 3])), true, at), Act::Stop);
}

#[test]
fn the_switch_and_services_of_the_system() {
    let (mut t, at) = (Track::default(), Instant::now());
    let user = Running::User(vec![1]);
    assert_eq!(t.next(Some(&user), false, at), Act::Warn);
    assert_eq!(t.next(Some(&user), false, at), Act::Nothing);
    assert_eq!(t.state, Some(State::Left));
    assert_eq!(t.next(Some(&user), true, at), Act::Stop, "switched on: ended now");
    let mut t = Track::default();
    assert_eq!(t.next(Some(&Running::System(7)), true, at), Act::Ask);
    assert_eq!(t.next(Some(&Running::System(7)), true, at), Act::Nothing);
    assert_eq!(t.state, Some(State::Asked));
}

#[test]
fn razer_devices_are_left_to_openrazer_only_while_it_runs() {
    let s: Arc<Shared> = Shared::new(Config::load(Path::new("/nonexistent")), Default::default());
    assert!(!s.conflicts.holds("1532:0226"));
    let set = |state| {
        s.conflicts.tracks.lock().unwrap().insert("OpenRazer", Track { state, ..Default::default() });
    };
    set(Some(State::Left));
    assert!(s.conflicts.holds("1532:0226") && !s.conflicts.holds("1e7d:2cb6") && !s.conflicts.holds(""));
    assert_eq!(s.conflicts.describe()[0]["state"], "left");
    set(Some(State::Stopping(Instant::now())));
    assert!(!s.conflicts.holds("1532:0226"));
    set(None);
    assert_eq!(s.conflicts.describe(), json!([]));
    // only known programs that run as a service are ever stopped with the password
    assert!(stop_system(&s, "sshd").is_err() && stop_system(&s, "ratbagd").is_err());
}

#[test]
fn the_language_is_the_apps() {
    let dir = Dir::new("lang");
    std::fs::write(dir.0.join("NeoRGB.conf"), "[General]\nlanguage=de\n").unwrap();
    assert!(crate::texts::german(&dir.0));
    std::fs::write(dir.0.join("NeoRGB.conf"), "[General]\nlanguage=en\n").unwrap();
    assert!(!crate::texts::german(&dir.0));
}

#[test]
fn the_rank_of_libratbag() {
    assert_eq!(crate::sources::SOURCES[3]().map(|s| s.name()), Some("libratbag-extras"));
    let src = crate::sources::SOURCES[0]().map(|s| s.name());
    assert!(src.is_none_or(|n| n == "libratbag"));
}
