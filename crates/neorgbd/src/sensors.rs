//! Temperatures from hwmon, for the temperature effect and the app.
//! What hwmon does not have (NVIDIA cards) is pushed in by `cooling`.
//! The cores of some AMD CPUs come from the `ryzen_smu` kernel module, if it is loaded.

use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Sensor {
    id: String,
    label: String,
    /// None for values pushed in by `cooling`.
    path: Option<PathBuf>,
    core: &'static str,
    combined: bool,
    value: Option<(f64, Instant)>,
    /// The critical temperature the driver gives for this input.
    crit: Option<f64>,
    /// The driver reports a broken or missing probe.
    fault: bool,
}

#[derive(Default)]
struct Inner {
    /// After how long without a reading a sensor counts as lost; None: the default.
    max_age: Option<Duration>,
    sensors: Vec<Sensor>,
    history: HashMap<String, VecDeque<(f64, f64)>>,
}

#[derive(Clone, Default)]
pub struct Sensors(Arc<Mutex<Inner>>);

/// "Sensor counts as failed after", unless set otherwise (cooling.settings.sensor_timeout).
const MAX_AGE: Duration = Duration::from_secs(10);

/// From here on a reading is no temperature, whatever limit the driver gives.
const TOO_HOT: f64 = 120.0;

/// The files of the `ryzen_smu` kernel module.
const AMD_SMU: &str = "/sys/kernel/ryzen_smu_drv";

/// Ids of the sensors only we can read: no fan curve can follow them.
const AMD_CORE: &str = "smu:core";

impl Inner {
    fn max_age(&self) -> Duration {
        self.max_age.unwrap_or(MAX_AGE)
    }
}

fn read(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// Core ids of the E cores of an Intel hybrid CPU, empty on all others.
fn efficiency_cores() -> HashSet<String> {
    let mut out = HashSet::new();
    for part in read("/sys/devices/cpu_atom/cpus").split(',') {
        let (lo, hi) = part.split_once('-').unwrap_or((part, part));
        if let (Ok(lo), Ok(hi)) = (lo.parse::<u32>(), hi.parse::<u32>()) {
            out.extend((lo..=hi).map(|c| read(format!("/sys/devices/system/cpu/cpu{c}/topology/core_id"))));
        }
    }
    out
}

/// "P", "E" or "C" (all cores alike, or a chiplet); "" for anything but a CPU core.
fn core_kind(chip: &str, label: &str, ecores: &HashSet<String>) -> &'static str {
    match (chip, label.strip_prefix("Core ")) {
        ("coretemp", Some(_)) if ecores.is_empty() => "C",
        ("coretemp", Some(id)) if ecores.contains(id) => "E",
        ("coretemp", Some(_)) => "P",
        ("k10temp", _) if label.starts_with("Tccd") => "C",
        _ => "",
    }
}

/// The temperature of every core of an AMD CPU, which the kernel's own driver does not have.
/// The table has no public description.  Only the one layout checked on a real CPU is read
/// (7800X3D: a load on one core warms exactly its value), with all eight cores in place.
fn amd_cores(smu: &Path, cpus: &Path) -> Option<Vec<f64>> {
    const VERSION: u32 = 0x54_0104;
    const SIZE: usize = 1704;
    const FIRST_CORE: usize = 309;
    if fs::read(smu.join("pm_table_version")).ok()? != VERSION.to_le_bytes() {
        return None;
    }
    let cpus = fs::read_dir(cpus).ok()?.flatten().map(|e| read(e.path().join("topology/core_id")));
    let ids: HashSet<u32> = cpus.filter_map(|id| id.parse().ok()).collect();
    let table = fs::read(smu.join("pm_table")).ok()?;
    if ids != (0..8).collect() || table.len() != SIZE {
        return None;
    }
    let value = |i: usize| f32::from_le_bytes(table.as_chunks().0[FIRST_CORE + i]);
    let cores: Vec<f64> = (0..8).map(|i| f64::from(value(i))).collect();
    cores.iter().all(|t| *t > 0.0 && *t < TOO_HOT).then_some(cores)
}

/// Sort key that puts "Core 4" before "Core 12".
fn natural(text: &str) -> Vec<(u64, String)> {
    let mut out: Vec<(u64, String)> = vec![];
    for c in text.chars() {
        let digit = c.to_digit(10).map(u64::from);
        match (digit, out.last_mut()) {
            (Some(d), Some((n, s))) if s.is_empty() => *n = n.saturating_mul(10).saturating_add(d),
            (Some(d), _) => out.push((d, String::new())),
            (None, Some((_, s))) if !s.is_empty() => s.push(c),
            (None, _) => out.push((u64::MAX, c.to_string())),
        }
    }
    out
}

fn scan(hwmon: &Path, ecores: &HashSet<String>) -> Vec<Sensor> {
    let mut chips: Vec<PathBuf> = fs::read_dir(hwmon).into_iter().flatten().flatten().map(|e| e.path()).collect();
    chips.sort();
    let mut out: Vec<Sensor> = vec![];
    for hw in chips {
        let chip = read(hw.join("name"));
        let device = fs::canonicalize(hw.join("device")).unwrap_or_default();
        let device = device.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // the discrete card is the one with a fan or a power cap
        let dgpu = chip == "amdgpu" && (hw.join("fan1_input").exists() || hw.join("power1_cap").exists());
        let mut inputs: Vec<PathBuf> = fs::read_dir(&hw).into_iter().flatten().flatten().map(|e| e.path()).collect();
        inputs.sort();
        for path in inputs {
            let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let Some(idx) = file.strip_prefix("temp").and_then(|f| f.strip_suffix("_input")) else { continue };
            let label = Some(read(hw.join(format!("temp{idx}_label")))).filter(|l| !l.is_empty());
            let label = label.unwrap_or_else(|| format!("temp{idx}"));
            let nice = match chip.as_str() {
                "amdgpu" if dgpu => format!("GPU {label}"),
                "amdgpu" => format!("iGPU {label}"),
                "k10temp" | "coretemp" => format!("CPU {label}"),
                "nvme" => format!("NVMe {label}"),
                _ => format!("{chip} {label}"),
            };
            let crit = read(hw.join(format!("temp{idx}_crit"))).parse::<f64>().ok().map(|c| c / 1000.0);
            let crit = crit.filter(|c| *c > 0.0); // 0: never set, as on many memory modules
            let mut add = |id: String, label: String, core, combined| {
                out.retain(|s| s.id != id);
                let path = Some(path.clone());
                out.push(Sensor { id, label, path, core, combined, value: None, crit, fault: false });
            };
            let whole = label.starts_with("Package id ") || ["Tctl", "Tdie", "Composite"].contains(&label.as_str());
            add(format!("hwmon:{chip}:{device}:{label}"), nice, core_kind(&chip, &label, ecores), whole);
            match (chip.as_str(), label.as_str()) {
                ("k10temp", "Tctl") | ("coretemp", "Package id 0") => add("cpu".into(), "CPU".into(), "", true),
                ("amdgpu", "junction") if dgpu => add("gpu".into(), "GPU (Hotspot)".into(), "", true),
                _ => {}
            }
        }
    }
    sort(&mut out);
    out
}

fn sort(sensors: &mut [Sensor]) {
    let first = |id: &str| ["liquid", "cpu", "gpu"].iter().position(|x| *x == id).unwrap_or(9);
    sensors.sort_by_cached_key(|s| (!s.combined, first(&s.id), natural(&s.label), s.id.clone()));
}

impl Inner {
    fn set(&mut self, id: &str, value: f64) {
        let wall = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64();
        let h = self.history.entry(id.to_string()).or_default();
        h.push_back((wall, value));
        if h.len() > 600 {
            h.pop_front();
        }
        if let Some(s) = self.sensors.iter_mut().find(|s| s.id == id) {
            s.value = Some((value, Instant::now()));
        }
    }
}

impl Inner {
    fn fresh(&self, s: &Sensor) -> Option<f64> {
        s.value.filter(|(_, at)| at.elapsed() < self.max_age()).map(|(v, _)| v)
    }

    /// Whether the reading is a temperature.  It is none if there is no value, if the driver
    /// reports a fault, from `TOO_HOT` on, or if an input stands still on 0 or above its own
    /// critical temperature, as one without a probe does.  A hot part moves.
    fn valid(&self, s: &Sensor) -> bool {
        let Some(v) = self.fresh(s) else { return false };
        let still = || self.history.get(&s.id).is_none_or(|h| h.iter().all(|(_, x)| *x == v));
        !s.fault && v < TOO_HOT && !((v == 0.0 || s.crit.is_some_and(|c| v > c)) && still())
    }
}

impl Sensors {
    /// After how many seconds without a reading a sensor counts as lost.
    pub fn set_max_age(&self, seconds: f64) {
        self.0.lock().unwrap().max_age = Some(Duration::from_secs_f64(seconds.clamp(2.0, 120.0)));
    }

    /// Find the sensors and read them once a second from here on.
    pub fn start() -> Self {
        let me = Sensors::default();
        me.0.lock().unwrap().sensors = scan(Path::new("/sys/class/hwmon"), &efficiency_cores());
        let bg = me.clone();
        std::thread::spawn(move || {
            loop {
                bg.poll();
                if let Some(cores) = amd_cores(Path::new(AMD_SMU), Path::new("/sys/devices/system/cpu")) {
                    bg.set_cores(&cores);
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        me
    }

    fn poll(&self) {
        // read without the lock: a chip that hangs must not block the app
        let paths: Vec<_> = {
            let g = self.0.lock().unwrap();
            g.sensors.iter().filter_map(|s| Some((s.id.clone(), s.path.clone()?))).collect()
        };
        for (id, path) in paths {
            let fault = path.to_str().and_then(|p| p.strip_suffix("_input")).map(|p| read(format!("{p}_fault")));
            let raw = read(path).parse::<f64>();
            let mut g = self.0.lock().unwrap();
            if let Some(s) = g.sensors.iter_mut().find(|s| s.id == id) {
                s.fault = fault.is_some_and(|f| f == "1");
            }
            if let Ok(raw) = raw {
                g.set(&id, raw / 1000.0);
            }
        }
    }

    /// A value read elsewhere.  The first one adds the sensor to the list.
    pub fn push(&self, id: &str, label: &str, combined: bool, value: Option<f64>) {
        let Some(value) = value else { return }; // goes stale by itself
        let mut g = self.0.lock().unwrap();
        if !g.sensors.iter().any(|s| s.id == id) {
            let (id, label) = (id.into(), label.into());
            g.sensors.push(Sensor { id, label, path: None, core: "", combined, value: None, crit: None, fault: false });
            sort(&mut g.sensors);
        }
        g.set(id, value);
    }

    /// The cores take the place of the chiplet in the heat map.
    fn set_cores(&self, cores: &[f64]) {
        for (i, t) in cores.iter().enumerate() {
            self.push(&format!("{AMD_CORE}{i}"), &format!("CPU Core {i}"), false, Some(*t));
        }
        // all cores of these CPUs are performance cores: P1 to P8
        for s in &mut self.0.lock().unwrap().sensors {
            s.core = if s.id.starts_with(AMD_CORE) { "P" } else { "" };
        }
    }

    /// The hwmon file of a sensor.
    pub fn path(&self, id: &str) -> Option<PathBuf> {
        self.0.lock().unwrap().sensors.iter().find(|s| s.id == id)?.path.clone()
    }

    pub fn label(&self, id: &str) -> String {
        let g = self.0.lock().unwrap();
        g.sensors.iter().find(|s| s.id == id).map_or(id, |s| &s.label).to_string()
    }

    pub fn get(&self, id: &str) -> Option<f64> {
        let g = self.0.lock().unwrap();
        g.fresh(g.sensors.iter().find(|s| s.id == id)?)
    }

    /// The sensors whose reading is a temperature.
    pub fn valid_ids(&self) -> Vec<String> {
        let g = self.0.lock().unwrap();
        g.sensors.iter().filter(|s| g.valid(s)).map(|s| s.id.clone()).collect()
    }

    /// It had a reading and has none any more.
    pub fn lost(&self, id: &str) -> bool {
        let g = self.0.lock().unwrap();
        let age = g.max_age();
        g.sensors.iter().any(|s| s.id == id && s.value.is_some_and(|(_, at)| at.elapsed() >= age))
    }

    /// `[[unix time, °C], ...]` of the last `seconds`.
    pub fn history(&self, id: &str, seconds: f64) -> Value {
        let g = self.0.lock().unwrap();
        let Some(h) = g.history.get(id) else { return json!([]) };
        let from = h.back().map_or(0.0, |l| l.0) - seconds;
        h.iter().filter(|(t, _)| *t >= from).map(|(t, v)| json!([t, v])).collect()
    }

    /// Stale sensors have no value, so a hung chip reads "–" in the app.
    pub fn listing(&self) -> Value {
        let g = self.0.lock().unwrap();
        let has = |id: &str| g.sensors.iter().any(|x| x.id == id);
        // "cpu" and "gpu" are one of the single sensors under a short name; the app offers only one of the two
        let alias = |s: &Sensor| match s.id.as_str() {
            "cpu" | "gpu" => "",
            "gpu:hotspot" if has("gpu") => "gpu",
            "gpu:core" if has("gpu") && !has("gpu:hotspot") => "gpu",
            _ => ["cpu", "gpu"]
                .into_iter()
                .find(|id| s.path.is_some() && g.sensors.iter().any(|x| x.id == *id && x.path == s.path))
                .unwrap_or(""),
        };
        let one = |s: &Sensor| {
            json!({"id": s.id, "label": s.label, "value": g.fresh(s), "valid": g.valid(s), "alias": alias(s),
                   "group": if s.combined { "combined" } else { "single" }, "core": s.core,
                   "curve": !s.id.starts_with(AMD_CORE)})
        };
        g.sensors.iter().map(one).collect()
    }
}

/// "Intel Core i5-13600KF" from what /proc/cpuinfo says.
pub fn cpu_model() -> &'static str {
    static NAME: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let line = info.lines().find(|l| l.starts_with("model name"));
        line.and_then(|l| l.split_once(':')).map(|(_, n)| short_model(n)).unwrap_or_default()
    });
    &NAME
}

fn short_model(name: &str) -> String {
    let name = name.replace("(R)", "").replace("(TM)", "");
    let name = name.split(" @ ").next().unwrap_or_default();
    let name = name.split_once(" Gen ").filter(|(n, _)| n.trim().len() <= 4).map_or(name, |(_, rest)| rest);
    let words = name.split_whitespace().filter(|w| !["CPU", "Processor"].contains(w) && !w.ends_with("-Core"));
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_models_are_short() {
        assert_eq!(short_model(" 13th Gen Intel(R) Core(TM) i5-13600KF"), "Intel Core i5-13600KF");
        assert_eq!(short_model(" Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz"), "Intel Core i7-8700K");
        assert_eq!(short_model(" AMD Ryzen 7 7800X3D 8-Core Processor"), "AMD Ryzen 7 7800X3D");
    }

    #[test]
    fn finds_and_orders_sensors() {
        let dir = std::env::temp_dir().join(format!("neorgb-hwmon-{}", std::process::id()));
        for (i, (chip, labels)) in
            [("nvme", vec!["Composite"]), ("coretemp", vec!["Package id 0", "Core 12", "Core 4", "Core 24"])]
                .into_iter()
                .enumerate()
        {
            let hw = dir.join(format!("hwmon{i}"));
            fs::create_dir_all(&hw).unwrap();
            fs::write(hw.join("name"), format!("{chip}\n")).unwrap();
            for (n, l) in labels.iter().enumerate() {
                fs::write(hw.join(format!("temp{n}_label")), l).unwrap();
                fs::write(hw.join(format!("temp{n}_input")), "41000\n").unwrap();
            }
        }
        let found = scan(&dir, &HashSet::from(["24".to_string()]));
        let got: Vec<_> = found.iter().map(|s| (s.label.as_str(), s.core)).collect();
        assert_eq!(
            got,
            [
                ("CPU", ""),
                ("CPU Package id 0", ""),
                ("NVMe Composite", ""),
                ("CPU Core 4", "P"),
                ("CPU Core 12", "P"),
                ("CPU Core 24", "E")
            ]
        );
        let s = Sensors(Arc::new(Mutex::new(Inner { sensors: found, history: HashMap::new(), max_age: None })));
        let aliases = |s: &Sensors| -> Vec<(String, String)> {
            let l = s.listing();
            let text = |v: &Value| v.as_str().unwrap().to_string();
            let all = l.as_array().unwrap().iter().map(|x| (text(&x["label"]), text(&x["alias"])));
            all.filter(|(_, a)| !a.is_empty()).collect()
        };
        assert_eq!(aliases(&s), [("CPU Package id 0".into(), "cpu".into())]);
        // an NVIDIA card without a hotspot: "gpu" is the chip
        s.push("gpu", "GPU", true, Some(40.0));
        s.push("gpu:core", "GPU Chip", false, Some(40.0));
        assert!(aliases(&s).contains(&("GPU Chip".into(), "gpu".into())));
        s.push("gpu:hotspot", "GPU Hotspot", false, Some(50.0));
        assert!(aliases(&s).contains(&("GPU Hotspot".into(), "gpu".into())));
        assert!(!aliases(&s).contains(&("GPU Chip".into(), "gpu".into())));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cores_of_an_amd_cpu() {
        let dir = std::env::temp_dir().join(format!("neorgb-smu-{}", std::process::id()));
        for c in 0..16 {
            let topology = dir.join(format!("cpu{c}/topology"));
            fs::create_dir_all(&topology).unwrap();
            fs::write(topology.join("core_id"), format!("{}\n", c % 8)).unwrap();
        }
        let mut table = vec![0f32; 426];
        for (i, t) in table[309..317].iter_mut().enumerate() {
            *t = 50.0 + i as f32;
        }
        let write = |version: u32, table: &[f32]| {
            fs::write(dir.join("pm_table_version"), version.to_le_bytes()).unwrap();
            fs::write(dir.join("pm_table"), table.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<_>>()).unwrap();
        };
        write(0x54_0104, &table);
        let cores = amd_cores(&dir, &dir).unwrap();
        assert_eq!(cores, [50.0, 51.0, 52.0, 53.0, 54.0, 55.0, 56.0, 57.0]);
        let s = Sensors::default();
        s.push("hwmon:k10temp:x:Tccd1", "CPU Tccd1", false, Some(60.0));
        s.0.lock().unwrap().sensors[0].core = "C";
        s.set_cores(&cores);
        let l = s.listing();
        let cells: Vec<_> = l.as_array().unwrap().iter().filter(|x| x["core"] != "").collect();
        assert_eq!(cells.len(), 8);
        assert!(cells.iter().all(|x| x["curve"] == false));
        // a layout nobody checked, a short table, a value that is no temperature, fewer cores
        write(0x54_0105, &table);
        assert!(amd_cores(&dir, &dir).is_none());
        write(0x54_0104, &table[..400]);
        assert!(amd_cores(&dir, &dir).is_none());
        table[312] = f32::NAN;
        write(0x54_0104, &table);
        assert!(amd_cores(&dir, &dir).is_none());
        table[312] = 53.0;
        write(0x54_0104, &table);
        assert!(amd_cores(&dir, &dir).is_some());
        fs::remove_dir_all(dir.join("cpu7")).unwrap();
        fs::remove_dir_all(dir.join("cpu15")).unwrap();
        assert!(amd_cores(&dir, &dir).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_input_without_a_probe_has_no_valid_reading() {
        let dir = std::env::temp_dir().join(format!("neorgb-hwmon-probe-{}", std::process::id()));
        let hw = dir.join("hwmon0");
        fs::create_dir_all(&hw).unwrap();
        let put = |file: &str, text: &str| fs::write(hw.join(file), text).unwrap();
        put("name", "chip");
        // open, nothing, fault, fine, limit unknown, no data, too hot, limit not set
        for (n, input) in ["95000", "0", "30000", "40000", "95000", "", "120000", "41000"].iter().enumerate() {
            put(&format!("temp{n}_input"), input);
        }
        for n in [0, 1, 3] {
            put(&format!("temp{n}_crit"), "90000");
        }
        put("temp7_crit", "0");
        put("temp2_fault", "1");
        let sensors = scan(&dir, &HashSet::new());
        let s = Sensors(Arc::new(Mutex::new(Inner { sensors, ..Inner::default() })));
        let valid = |s: &Sensors| -> Vec<String> {
            s.poll();
            s.valid_ids().iter().map(|id| id.rsplit(':').next().unwrap().to_string()).collect()
        };
        assert_eq!(valid(&s), ["temp3", "temp4", "temp7"]);
        // one that moves up there is a hot part, not an open input
        put("temp0_input", "96000");
        assert_eq!(valid(&s), ["temp0", "temp3", "temp4", "temp7"]);
        fs::remove_dir_all(dir).unwrap();
    }
}
