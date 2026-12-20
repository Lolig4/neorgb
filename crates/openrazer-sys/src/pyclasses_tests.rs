// Tests of build/pyclasses.rs (included next to it, since a build script has no tests).
#[allow(dead_code)]
#[path = "../build/pyclasses.rs"]
mod pyclasses;
use pyclasses::*;

fn devices(files: &[(&str, &str)]) -> Result<Vec<Resolved>, String> {
    let mut mods = vec![parse_module(
        "device_base.py",
        "class RazerDevice(DBusService):\n    METHODS: list[str] = []\n    HAS_MATRIX = False\n    USB_VID: int\n\
         \n    def f(self):\n        return f\"{self.x}\" + 2.5\n\nclass RazerDeviceBrightnessSuspend(RazerDevice):\n    pass\n",
        false,
    )?];
    for (n, s) in files {
        mods.push(parse_module(n, s, true)?);
    }
    resolve(&mods, &["RazerDevice", "RazerDeviceBrightnessSuspend"])
}

const HEAD: &str =
    "from openrazer_daemon.hardware.device_base import RazerDevice as __RazerDevice\n\n\n";

#[test]
fn inheritance_overrides_and_extends() {
    let src = format!(
        "{HEAD}class A(__RazerDevice):\n    \"\"\"\n    Class for the A\n    \"\"\"\n    USB_PID = 0x10  # c\n    METHODS = ['a',\n               'b']\n    HAS_MATRIX = True\n\n\
         class B(A):\n    USB_PID = 0x11\n    METHODS = A.METHODS + ['c']\n"
    );
    let r = devices(&[("x.py", &src)]).unwrap();
    assert_eq!(r.len(), 2);
    let b = r.iter().find(|r| r.class.name == "B").unwrap();
    assert_eq!(b.attrs["USB_PID"], Value::Int(0x11));
    assert_eq!(b.attrs["HAS_MATRIX"], Value::Bool(true));
    let Value::List(m) = &b.attrs["METHODS"] else {
        panic!()
    };
    assert_eq!(m.len(), 3);
    let a = r.iter().find(|r| r.class.name == "A").unwrap();
    assert_eq!(
        a.class.doc.as_deref().map(str::trim),
        Some("Class for the A")
    );
}

#[test]
fn unknown_things_fail_with_file_and_class() {
    for (body, what) in [
        ("    FROBNICATE = 1\n", "attribute"),
        ("    USB_PID = 1.5\n", "number"),
        ("    USB_PID = foo()\n", "name"),
        ("    USB_PID = f'x'\n", "literal"),
        ("    METHODS = list(range(3))\n", "name"),
        ("    if True:\n        pass\n", "statement"),
        ("    def helper(self):\n        pass\n", "function"),
        (
            "    USB_PID = 1\n\n\nclass B(A):\n    USB_PID = A.NOPE\n",
            "has no value",
        ),
    ] {
        let src = format!("{HEAD}class A(__RazerDevice):\n{body}");
        let e = devices(&[("x.py", &src)])
            .err()
            .unwrap_or_else(|| panic!("{body} was accepted"));
        assert!(e.starts_with("x.py:"), "{e}");
        assert!(e.contains(what), "{what}: {e}");
    }
    let e = devices(&[("y.py", "class C(Nobody):\n    USB_PID = 1\n")])
        .err()
        .unwrap();
    assert!(
        e.contains("y.py") && e.contains("class C") && e.contains("Nobody"),
        "{e}"
    );
}

#[test]
fn known_functions_may_exist_and_extra_methods_are_seen() {
    let src = format!(
        "{HEAD}class _K(__RazerDevice):\n    def __init__(self, *args, **kwargs):\n        if 'additional_methods' in kwargs:\n            \
         kwargs['additional_methods'].extend(['get_keyboard_layout'])\n        else:\n            kwargs['additional_methods'] = ['get_keyboard_layout']\n\
         \n\nclass D(_K):\n    USB_PID = 3\n"
    );
    let r = devices(&[("x.py", &src)]).unwrap();
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].extra_methods, vec!["get_keyboard_layout".to_string()]);
}

#[test]
fn strings_and_regexes() {
    let src = format!(
        "{HEAD}class A(__RazerDevice):\n    EVENT_FILE_REGEX = re.compile(r'.*if0(1|2)-event-kbd')\n    DEVICE_IMAGE = \"a\" \"b\"\n    USB_PID = 0xAB\n"
    );
    let r = devices(&[("x.py", &src)]).unwrap();
    assert_eq!(r[0].attrs["EVENT_FILE_REGEX"], Value::Regex);
    assert_eq!(r[0].attrs["DEVICE_IMAGE"], Value::Str("ab".into()));
    assert_eq!(r[0].attrs["USB_PID"], Value::Int(0xAB));
}

#[test]
fn the_same_class_name_twice_is_refused() {
    let a = format!("{HEAD}class A(__RazerDevice):\n    USB_PID = 1\n");
    let e = devices(&[("a.py", &a), ("b.py", &a)]).err().unwrap();
    assert!(e.contains("also in"), "{e}");
}
