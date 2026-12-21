//! Compiles OpenRazer's kernel drivers (the submodule in the root, unchanged) against the
//! stand-in kernel in `shim/`, and turns the daemon's `hardware/*.py` into a Rust table.
//!
//! `OPENRAZER_SOURCE` points at another checkout than the submodule (the update test).
//! `OPENRAZER_SYS_SANITIZE=1` builds the C with AddressSanitizer and UBSan (clang) and links the
//! tests with them; the final link then needs clang too:
//! `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=clang`.

#[path = "build/pyclasses.rs"]
mod pyclasses;

use pyclasses::{Resolved, Value};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=OPENRAZER_SOURCE");
    println!("cargo:rerun-if-env-changed=OPENRAZER_SYS_SANITIZE");
    println!("cargo:rerun-if-changed=shim");
    println!("cargo:rerun-if-changed=build");

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = match std::env::var_os("OPENRAZER_SOURCE") {
        Some(p) => PathBuf::from(p),
        None => manifest.join("../../openrazer"),
    };
    let driver = root.join("driver");
    let hardware = root.join("daemon/openrazer_daemon/hardware");
    assert!(
        driver.join("razercommon.c").exists() && hardware.is_dir(),
        "openrazer is empty - run `git submodule update --init openrazer`"
    );
    let root = root.canonicalize().unwrap();
    let driver = root.join("driver");
    let hardware = root.join("daemon/openrazer_daemon/hardware");
    println!("cargo:rerun-if-changed={}", driver.display());
    println!("cargo:rerun-if-changed={}", hardware.display());
    println!("cargo:rustc-env=OPENRAZER_SOURCE_DIR={}", root.display());

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    compile_drivers(&manifest, &driver, &out);

    let devices = match python_devices(&hardware) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };
    std::fs::write(out.join("devices.rs"), devices).unwrap();
}

// ---- the C side ---------------------------------------------------------------------------

fn compile_drivers(manifest: &Path, driver: &Path, out: &Path) {
    let shim = manifest.join("shim");
    let sanitize = std::env::var_os("OPENRAZER_SYS_SANITIZE").is_some_and(|v| v != "0");
    let base = || {
        let mut b = cc::Build::new();
        // the kernel is built this way too: the drivers cast between report structs freely
        b.std("gnu11")
            .warnings(false)
            .opt_level(2)
            .flag("-fno-strict-aliasing")
            .flag("-fwrapv")
            .include(&shim)
            .include(driver);
        if sanitize {
            // gcc's sanitizer runtimes are often missing; clang's come with the compiler
            if std::env::var_os("CC").is_none() {
                b.compiler("clang");
            }
            b.flag("-fsanitize=address,undefined")
                .flag("-fno-omit-frame-pointer")
                .flag("-fsanitize-recover=all"); // report every finding of a run, not just the first
        }
        b
    };
    if sanitize {
        for kind in ["tests", "examples"] {
            println!("cargo:rustc-link-arg-{kind}=-fsanitize=address,undefined");
        }
    }

    let mut files: Vec<PathBuf> = std::fs::read_dir(driver)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|f| f.extension().is_some_and(|e| e == "c"))
        .collect();
    files.sort();
    // one driver file = one unit (its own -D); the rest is shared code, compiled once
    let (units, common): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| {
        f.file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with("_driver.c")
    });
    assert!(!units.is_empty(), "no *_driver.c in {}", driver.display());

    let mut objects = vec![];
    let mut names = vec![];
    for f in &units {
        let name = f
            .file_name()
            .unwrap()
            .to_string_lossy()
            .trim_end_matches("_driver.c")
            .to_string();
        assert!(
            name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "driver file name {name} cannot be a C identifier"
        );
        objects.extend(
            base()
                .define("NEORGB_UNIT", name.as_str())
                .file(f)
                .compile_intermediates(),
        );
        names.push(name);
    }

    // the table that tells kernel.c which units exist
    let mut table = String::from("struct hid_driver;\n");
    for n in &names {
        let _ = writeln!(
            table,
            "extern const struct hid_driver *neorgb_unit_{n}(void);"
        );
    }
    table.push_str(
        "struct neorgb_unit { const char *name; const struct hid_driver *(*driver)(void); };\n",
    );
    table.push_str("const struct neorgb_unit neorgb_units[] = {\n");
    for n in &names {
        let _ = writeln!(table, "    {{ \"{n}\", neorgb_unit_{n} }},");
    }
    let _ = writeln!(table, "}};\nconst int neorgb_unit_total = {};", names.len());
    let units_c = out.join("units.c");
    std::fs::write(&units_c, table).unwrap();

    let mut lib = base();
    lib.define("NEORGB_UNIT", "common")
        .file(shim.join("kernel.c"))
        .file(&units_c);
    for f in &common {
        lib.file(f);
    }
    for o in objects {
        lib.object(o);
    }
    lib.compile("neorgb_openrazer");
    println!("cargo:rustc-link-lib=pthread");
}

// ---- the Python side ----------------------------------------------------------------------

fn python_devices(hardware: &Path) -> Result<String, String> {
    let mut names: Vec<String> = std::fs::read_dir(hardware)
        .map_err(|e| format!("{}: {e}", hardware.display()))?
        .map(|f| f.unwrap().file_name().to_string_lossy().into_owned())
        // what the daemon imports (device_base.py too: its two base classes are the roots)
        .filter(|n| n.ends_with(".py") && n != "__init__.py")
        .collect();
    names.sort();
    let mut modules = vec![];
    for n in &names {
        let path = hardware.join(n);
        let src = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        modules.push(pyclasses::parse_module(n, &src, n != "device_base.py")?);
    }
    let resolved = pyclasses::resolve(&modules, &["RazerDevice", "RazerDeviceBrightnessSuspend"])?;
    let mut rows: Vec<(u16, u16, String)> = vec![];
    for r in &resolved {
        rows.push(row(r)?);
    }
    rows.sort();
    for w in rows.windows(2) {
        if (w[0].0, w[0].1) == (w[1].0, w[1].1) {
            return Err(format!(
                "two device classes with id {:04x}:{:04x}",
                w[0].0, w[0].1
            ));
        }
    }
    let mut out = String::from("pub(crate) static PY_DEVICES: &[PyDevice] = &[\n");
    for (_, _, text) in rows {
        out.push_str(&text);
    }
    out.push_str("];\n");
    Ok(out)
}

fn row(r: &Resolved) -> Result<(u16, u16, String), String> {
    let c = &r.class;
    let fail = |m: &str| format!("{}:{}: class {}: {m}", c.file, c.line, c.name);
    let get = |k: &str| r.attrs.get(k);
    let int = |k: &str| -> Result<Option<i64>, String> {
        match get(k) {
            None | Some(Value::None) => Ok(None),
            Some(Value::Int(n)) => Ok(Some(*n)),
            Some(v) => Err(fail(&format!("{k} is {v:?}, a number is expected"))),
        }
    };
    let boolean = |k: &str| -> Result<bool, String> {
        match get(k) {
            None => Ok(false),
            Some(Value::Bool(b)) => Ok(*b),
            Some(v) => Err(fail(&format!("{k} is {v:?}, True or False is expected"))),
        }
    };
    let ints = |k: &str| -> Result<Option<Vec<i64>>, String> {
        match get(k) {
            None | Some(Value::None) => Ok(None),
            Some(Value::List(l) | Value::Tuple(l)) => l
                .iter()
                .map(|v| match v {
                    Value::Int(n) => Ok(*n),
                    v => Err(fail(&format!("{k} has {v:?}, numbers are expected"))),
                })
                .collect::<Result<_, _>>()
                .map(Some),
            Some(v) => Err(fail(&format!(
                "{k} is {v:?}, a list of numbers is expected"
            ))),
        }
    };
    let id = |k: &str| -> Result<u16, String> {
        let n = int(k)?.ok_or_else(|| fail(&format!("{k} is missing")))?;
        u16::try_from(n).map_err(|_| fail(&format!("{k} {n} does not fit 16 bits")))
    };
    let (vid, pid) = (id("USB_VID")?, id("USB_PID")?);

    let mut methods: Vec<String> = match get("METHODS") {
        Some(Value::List(l)) => l
            .iter()
            .map(|v| match v {
                Value::Str(s) => Ok(s.clone()),
                v => Err(fail(&format!("METHODS has {v:?}, strings are expected"))),
            })
            .collect::<Result<_, _>>()?,
        _ => return Err(fail("METHODS is not a list")),
    };
    for m in &r.extra_methods {
        if !methods.contains(m) {
            methods.push(m.clone());
        }
    }
    let kinds: Vec<&str> = methods
        .iter()
        .filter_map(|m| m.strip_prefix("get_device_type_"))
        .collect();
    let kind = match kinds.as_slice() {
        ["keyboard" | "keypad"] => "Keyboard",
        ["mouse"] => "Mouse",
        ["accessory" | "core" | "mousemat"] => "Accessory",
        ["headset"] => "Headset",
        k => {
            return Err(fail(&format!(
                "kind from METHODS get_device_type_*: {k:?} is not understood"
            )));
        }
    };
    // not every class has a docstring (Python does not inherit it): the driver names those
    let name = match c.doc.as_deref().map(str::trim) {
        None => "None".to_string(),
        Some(doc) => {
            let line = doc.lines().next().unwrap_or("").trim();
            let name = line
                .strip_prefix("Class for the ")
                .or_else(|| line.strip_prefix("Class for "))
                .ok_or_else(|| fail("docstring does not start with `Class for the <name>`"))?;
            format!("Some({:?})", name.trim())
        }
    };

    let dims = match ints("MATRIX_DIMS")? {
        None => "None".to_string(),
        Some(d) if d.len() == 2 && d.iter().all(|&n| (0..=255).contains(&n)) => {
            format!("Some(({}, {}))", d[0], d[1])
        }
        Some(d) => return Err(fail(&format!("MATRIX_DIMS {d:?} is not two small numbers"))),
    };
    // device_base.py gives every device with a poll rate setting these when it names none
    let mut poll = ints("POLL_RATES")?.unwrap_or_default();
    if poll.is_empty() && methods.iter().any(|m| m == "set_poll_rate") {
        poll = vec![125, 500, 1000];
    }
    let list = |v: &[i64]| {
        format!(
            "&[{}]",
            v.iter().map(i64::to_string).collect::<Vec<_>>().join(", ")
        )
    };
    let strs = methods
        .iter()
        .map(|m| format!("{m:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let opt = |v: Option<i64>| v.map_or("None".to_string(), |n| format!("Some({n})"));
    let text = format!(
        "    PyDevice {{ class: {:?}, name: {name}, vid: {vid:#06x}, pid: {pid:#06x}, kind: Kind::{kind}, \
         methods: &[{strs}], has_matrix: {}, matrix_dims: {dims}, dpi_max: {}, poll_rates: {}, driver_mode: {}, \
         dedicated_macro_keys: {}, wave_dirs: {}, available_dpi: {}, num_channels: {}, sidetone_max: {} }},\n",
        c.name,
        boolean("HAS_MATRIX")?,
        opt(int("DPI_MAX")?),
        list(&poll),
        boolean("DRIVER_MODE")?,
        boolean("DEDICATED_MACRO_KEYS")?,
        list(&ints("WAVE_DIRS")?.unwrap_or_default()),
        list(&ints("AVAILABLE_DPI")?.unwrap_or_default()),
        opt(int("NUM_CHANNELS")?),
        opt(int("SIDETONE_MAX")?),
    );
    Ok((vid, pid, text))
}
