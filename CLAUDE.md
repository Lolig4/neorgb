# NeoRGB: notes for coding agents

RGB lighting, fan control and mouse settings for Linux. Rust workspace with a Qt/QML
interface. What each part is for: table "Structure" in `README.md`.

## How the parts talk

- `neorgb` (window, `crates/neorgb-gui`) and `neorgbctl` send JSON lines to `neorgbd` over
  `$XDG_RUNTIME_DIR/neorgb.sock`. Commands: `crates/neorgbd/src/api.rs`.
- `neorgbd` (user service) drives lights through `openrgb-sys`, mice through `ratbag-sys` and headsets through
  `headsetcontrol-sys`.
- `neorgbd` controls fans through `cooling-client`, which talks to `coolercontrold`, a
  separate root service on 127.0.0.1:11990.
- Settings that devices store come from sources (`crates/neorgbd/src/sources`): libratbag,
  OpenRazer and HeadsetControl. The app draws them by type and knows no vendor.
- `conflicts.rs` closes other programs that control the same devices. Runs with `--only` do not.
- `openrazer/` is a submodule of the original project, unchanged. After updating it, run
  `cargo xtask razer-devices` and the tests.
- `headsetcontrol/` is a submodule of the original project, unchanged. `headsetcontrol-sys` compiles
  its `lib/` and takes the udev rules from its device registry, so they follow the submodule.
- `openrgb/`, `libratbag/`, `coolercontrol/` are submodules: our forks, branch `neorgb`.
  Driver changes belong there. Push the submodule commit before the one here that points to it.

## Build and test

```sh
git submodule update --init
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p neorgb-gui -- --smoke-test    # loads every page; run after QML changes
```

This needs the libraries listed in `README.md`. If some are missing (the build of
`ratbag-sys` fails, or `neorgb was built without the Qt 6 development files`), run the same
commands in the build container, with a target directory of its own:

```sh
cargo xtask dev env CARGO_TARGET_DIR=/src/target/container cargo test --workspace
```

## Screenshots of the app

`tools/screenshot/shot.sh` builds the app and photographs one page against a fake service
with a fixed state from `tools/screenshot/states/`. It needs no hardware and leaves the running
service, the user's app and its settings alone. Use it to check QML changes:

```sh
tools/screenshot/shot.sh lighting 2 /tmp/out.png                    # page 2: lighting
tools/screenshot/shot.sh lighting 2 /tmp/out.png 'Layout-Effekte'   # presses buttons by text
NEORGB_LANG=en tools/screenshot/shot.sh devices 3 /tmp/out.png
```

Pages: 0 overview, 1 cooling, 2 lighting, 3 devices, 4 settings, 5 keyboard. The states are
written by hand: fields the real service always sends (a fan's `rot`, a part's `name`) must
be there, or QML drawing code stops at the first missing one without an error.

## Rules

- **Real hardware.** Never run two services on the same devices: ask the user, then
  `systemctl --user stop neorgbd`, and start it again afterwards. Limit a trial run to one
  device with `neorgbd --only "<detector>"`.
- `neorgbd` also applies fan curves. With an empty `NEORGB_CONFIG_DIR` it can reset the
  user's curves, so set `NEORGB_COOLING_TOKEN_FILE=/nonexistent` in such test runs.
- Try a driver change on the device before committing it. Never send undocumented commands;
  some devices have a factory reset among them.
- Build or install packages (`cargo xtask package`) only when the user asks.
- The package builds use fixed images with compilers and libraries, dated in
  `packaging/build-images`. `cargo xtask check-version` and the Packages workflow warn when they
  are over 30 days old. Run the check before every release and tell the user about the warning;
  to renew them: `cargo xtask update-images`, commit, push, run the workflow once by hand.
- Commits: one subject line, no body apart from trailers.
- Interface texts are English in the QML and in what the daemon sends, German in
  `crates/neorgb-gui/data/de.json`. A test fails if a translation is missing.
- Some files in `openrgb/` have CRLF line endings. Keep them.
