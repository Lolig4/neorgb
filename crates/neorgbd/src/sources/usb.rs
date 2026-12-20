//! One lock per USB device, for everything that talks to it: the light drivers and the
//! sources.  A command and its answer happen under one hold, so two of them never mix.
//!
//! A ticket lock: the next in line gets it, so a busy light cannot starve a settings change
//! or the other way round.  `acquire` and `release` are separate calls because the drivers
//! hold it across their own calls; code of ours takes a [`UsbGuard`] with [`UsbLock::lock`].

use crate::Shared;
use std::cell::RefCell;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

#[derive(Default)]
struct Line {
    /// The ticket the next arrival takes.
    next: u64,
    /// The ticket whose turn it is.
    serving: u64,
}

#[derive(Default)]
pub struct UsbLock {
    line: Mutex<Line>,
    turn: Condvar,
}

fn held(line: &Mutex<Line>) -> MutexGuard<'_, Line> {
    line.lock().unwrap_or_else(PoisonError::into_inner)
}

impl UsbLock {
    /// Waits for the turn.  Not reentrant: a thread that holds the lock and asks again waits
    /// for itself.
    pub fn acquire(&self) {
        let mut line = held(&self.line);
        let ticket = line.next;
        line.next += 1;
        while line.serving != ticket {
            line = self.turn.wait(line).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Gives the turn to the next in line.  Only the holder may call it.
    pub fn release(&self) {
        held(&self.line).serving += 1;
        self.turn.notify_all();
    }

    /// Holds the lock until the guard is dropped, also when the thread panics.
    pub fn lock(&self) -> UsbGuard<'_> {
        self.acquire();
        UsbGuard(self)
    }
}

pub struct UsbGuard<'a>(&'a UsbLock);

impl Drop for UsbGuard<'_> {
    fn drop(&mut self) {
        self.0.release();
    }
}

thread_local! {
    /// What this thread holds for the drivers: path and lock, so that a release finds the
    /// lock its acquire took even if the device has gone from sysfs meanwhile.
    static HELD: RefCell<Vec<(String, Arc<UsbLock>)>> = const { RefCell::new(Vec::new()) };
}

/// The place of a device node as the sources see it (`watch::nodes`), or the path itself for
/// one that is not in sysfs.
fn place(path: &str) -> String {
    place_in(std::path::Path::new("/sys"), path)
}

fn place_in(sys: &std::path::Path, path: &str) -> String {
    path.strip_prefix("/dev/")
        .and_then(|node| std::fs::canonicalize(sys.join("class/hidraw").join(node).join("device")).ok())
        .map_or_else(|| path.to_string(), |p| p.to_string_lossy().into_owned())
}

/// What the drivers call around each command and its answer.
pub struct Drivers(Arc<Shared>);

impl openrgb_sys::DeviceLock for Drivers {
    fn acquire(&self, path: &str) {
        let lock = self.0.usb_lock(&place(path));
        lock.acquire();
        HELD.with(|h| h.borrow_mut().push((path.to_string(), lock)));
    }

    fn release(&self, path: &str) {
        let lock = HELD.with(|h| {
            let mut h = h.borrow_mut();
            let at = h.iter().rposition(|(p, _)| p == path)?;
            Some(h.remove(at).1)
        });
        if let Some(lock) = lock {
            lock.release();
        }
    }
}

/// Makes the light drivers take the lock of the device they talk to.  Once, before they start.
pub fn lock_drivers(shared: &Arc<Shared>) -> Result<(), openrgb_sys::Error> {
    openrgb_sys::set_device_lock(Box::leak(Box::new(Drivers(shared.clone()))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use openrgb_sys::DeviceLock;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    const USB: &str = "usb1/1-10/1-10.1/1-10.1.2";

    fn shared() -> Arc<Shared> {
        Shared::new(Config::load(Path::new("/nonexistent")), Default::default())
    }

    /// A sysfs with two interfaces of one device and a second device.
    fn sysfs(root: &Path) {
        let node = |name: &str, usb: &str, iface: u32, hid: &str| {
            let dir = root
                .join("devices/pci0000:00/0000:00:14.0")
                .join(usb)
                .join(format!("{}:1.{iface}", usb.rsplit('/').next().unwrap()))
                .join(hid);
            std::fs::create_dir_all(&dir).unwrap();
            let class = root.join("class/hidraw").join(name);
            std::fs::create_dir_all(&class).unwrap();
            std::os::unix::fs::symlink(&dir, class.join("device")).unwrap();
        };
        node("hidraw3", USB, 0, "0003:1532:0226.0001");
        node("hidraw4", USB, 2, "0003:1532:0226.0002");
        node("hidraw5", "usb1/1-4", 0, "0003:1532:0227.0003");
    }

    #[test]
    fn interfaces_of_a_device_share_a_key_and_devices_differ() {
        let dir = std::env::temp_dir().join(format!("neorgb-usb-{}", std::process::id()));
        sysfs(&dir);
        let shared = shared();
        let key = |p: &str| shared.usb_lock(&place_in(&dir, p));
        assert!(Arc::ptr_eq(&key("/dev/hidraw3"), &key("/dev/hidraw4")));
        assert!(!Arc::ptr_eq(&key("/dev/hidraw3"), &key("/dev/hidraw5")));
        // the sources' side: the place `watch::nodes` gives, here for hidraw4
        let source = std::fs::canonicalize(dir.join("class/hidraw/hidraw4/device")).unwrap();
        assert!(Arc::ptr_eq(&key("/dev/hidraw3"), &shared.usb_lock(&source.to_string_lossy())));
        // a path that is not in sysfs is its own key
        assert!(Arc::ptr_eq(&key("/dev/hidraw99"), &key("/dev/hidraw99")));
        assert!(!Arc::ptr_eq(&key("/dev/hidraw99"), &key("/dev/hidraw3")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Waits until `n` threads have taken a ticket.
    fn queued(lock: &UsbLock, n: u64) {
        let until = Instant::now() + Duration::from_secs(5);
        while held(&lock.line).next < n {
            assert!(Instant::now() < until, "threads did not queue");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn waiters_get_their_turn_in_the_order_they_came() {
        let lock = Arc::new(UsbLock::default());
        let order = Arc::new(Mutex::new(Vec::new()));
        let first = lock.lock();
        let mut threads = vec![];
        for i in 0..8u64 {
            let (lk, order) = (lock.clone(), order.clone());
            threads.push(std::thread::spawn(move || {
                let _g = lk.lock();
                order.lock().unwrap().push(i);
            }));
            queued(&lock, i + 2); // the holder has ticket 0
        }
        assert!(order.lock().unwrap().is_empty(), "nobody gets in while it is held");
        drop(first);
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(*order.lock().unwrap(), (0..8).collect::<Vec<_>>());
    }

    #[test]
    fn only_one_holds_it_at_a_time() {
        let lock = Arc::new(UsbLock::default());
        let inside = Arc::new(AtomicUsize::new(0));
        let threads: Vec<_> = (0..6)
            .map(|_| {
                let (lock, inside) = (lock.clone(), inside.clone());
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        let _g = lock.lock();
                        assert_eq!(inside.fetch_add(1, Ordering::SeqCst), 0);
                        std::thread::yield_now();
                        inside.fetch_sub(1, Ordering::SeqCst);
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
    }

    #[test]
    fn a_panic_gives_it_back() {
        let lock = Arc::new(UsbLock::default());
        let l = lock.clone();
        assert!(
            std::thread::spawn(move || {
                let _g = l.lock();
                panic!("a source failed");
            })
            .join()
            .is_err()
        );
        drop(lock.lock()); // would hang if the guard had not released it
    }

    #[test]
    fn the_drivers_and_a_source_exclude_each_other() {
        let shared = shared();
        let drivers = Drivers(shared.clone());
        drivers.acquire("/dev/hidraw-none");
        let lock = shared.usb_lock("/dev/hidraw-none");
        let got = Arc::new(AtomicUsize::new(0));
        let g = got.clone();
        let t = std::thread::spawn(move || {
            let _g = lock.lock();
            g.store(1, Ordering::SeqCst);
        });
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(got.load(Ordering::SeqCst), 0, "the source waits for the driver");
        drivers.release("/dev/hidraw-none");
        t.join().unwrap();
        assert_eq!(got.load(Ordering::SeqCst), 1);
        // a release that has no acquire does nothing
        drivers.release("/dev/hidraw-none");
        drop(shared.usb_lock("/dev/hidraw-none").lock());
    }

    #[test]
    fn a_slow_source_delays_only_its_own_device() {
        let shared = shared();
        let slow = shared.usb_lock("/dev/hidraw-a");
        let hold = slow.lock();
        let drivers = Drivers(shared.clone());
        let t = Instant::now();
        drivers.acquire("/dev/hidraw-b");
        drivers.release("/dev/hidraw-b");
        assert!(t.elapsed() < Duration::from_millis(500), "the other device does not wait");
        drop(hold);
    }
}
