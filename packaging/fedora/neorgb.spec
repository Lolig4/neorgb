# cargo builds its own debug info; the binaries are only stripped
%global debug_package %{nil}

Name:           neorgb
Version:        1.2.0
Release:        1%{?dist}
Summary:        RGB lighting and fan control for Linux
License:        GPL-3.0-or-later
URL:            https://github.com/Lolig4/neorgb
Source0:        %{url}/releases/download/v%{version}/%{name}-%{version}.tar.gz
ExclusiveArch:  x86_64 aarch64

BuildRequires:  cargo >= 1.95
BuildRequires:  rust >= 1.95
BuildRequires:  gcc-c++
BuildRequires:  clang-devel
BuildRequires:  cmake
BuildRequires:  protobuf-compiler
BuildRequires:  protobuf-devel
BuildRequires:  pkgconfig(libdrm)
BuildRequires:  pkgconfig(libusb-1.0)
BuildRequires:  pkgconfig(libpipewire-0.3)
BuildRequires:  pkgconfig(hidapi-hidraw)
BuildRequires:  pkgconfig(Qt6Widgets)
BuildRequires:  pkgconfig(Qt6QuickControls2)
BuildRequires:  mbedtls-devel
BuildRequires:  pkgconfig(libudev)
BuildRequires:  pkgconfig(libevdev)
BuildRequires:  pkgconfig(glib-2.0)
BuildRequires:  systemd-rpm-macros
Requires:       qt6-qtdeclarative
Requires:       qt6-qtsvg
Recommends:     qt6-qtwayland
# the screen effect asks the desktop for the picture
Recommends:     xdg-desktop-portal
Recommends:     pipewire
# coolercontrold drives AIOs through it
Recommends:     liquidctl

%description
NeoRGB controls RGB lighting, fans and pumps. The lighting service uses the
OpenRGB device drivers, fan curves run in a separate system service built from
CoolerControl, so fans keep their curve while the app is closed.

%prep
%autosetup

%build
# everything is built by the install step

%install
# Fedora's flags mean one thread per crate and full debug info, which nobody would see
unset RUSTFLAGS
cargo xtask install --destdir %{buildroot} --libexec %{_libexecdir}/%{name}

%check
%{buildroot}%{_bindir}/neorgb --smoke-test

%post
%systemd_post neorgb-cooling.service
%systemd_user_post neorgbd.service

%preun
%systemd_preun neorgb-cooling.service
%systemd_user_preun neorgbd.service

%postun
%systemd_postun_with_restart neorgb-cooling.service

%files
%license LICENSE
%doc README.md
%{_bindir}/neorgb
%{_bindir}/neorgbd
%{_bindir}/neorgbctl
%{_libexecdir}/%{name}/
%{_datadir}/applications/neorgb.desktop
%{_datadir}/icons/hicolor/scalable/apps/neorgb.svg
%{_unitdir}/neorgb-cooling.service
%{_userunitdir}/neorgbd.service
%{_udevrulesdir}/60-neorgb.rules
%{_datadir}/neorgb/
%{_sysusersdir}/neorgb.conf
%{_modulesloaddir}/neorgb.conf

%changelog
* Thu Dec 17 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.2.0-1
- Lighting: headers built from parts (fans, rings, double rings, strips, arcs, grids and freely set LEDs), edited in a popup with live colours, turned, mirrored and saved as own parts
- Lighting: zone tiles draw the parts as they hang and the LEDs not set up yet as a bar; LEDs behind a header's count stay off
- Lighting: effects and layout effects in two tabs, switching tab runs its first effect
- Lighting: breathing smooth in the dark and adjustable, settings per effect, wide sparkles
- Lighting: up to 60 fps, RAM updated up to 60 times a second, busy devices no longer hold up the others
- Screen effect: own layout with parts and keyboards placed one by one on a picture of the screen, each LED showing the colour of its spot live
- Screen effect: fans stretch into ovals, proportions lockable (locked by default), default size, horizontal and vertical strips
- Screen effect: what is not on the screen stays off, the shared screen can be chosen again, capture stops a second after the effect ends
- Screen effect: Response in ms, Colour boost as a factor
- Keyboards key by key on an ISO or ANSI layout, with a setup page that lights each key to check it
- Home Assistant under Devices like WLED, with its own card; room lights can flash when the screen spikes bright
- WLED split into segments by LED address
- Devices are looked for again once access to them comes with the login at the screen
- Lights off before standby, restart and shutdown
- A charging mouse shows within seconds
- Cooling: a picked fan is tinted in its curve's colour, its percentage too
- Scrolling: mouse wheel and touchpad told apart on Wayland, scroll distance adjustable in the settings
- Fixed a deadlock when device settings move to a new name
- All texts in English with German as translation

* Wed Dec 16 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.1.0-1
- Mice: DPI, polling rate, buttons and light stored in the mouse, for all mice libratbag supports and the ROCCAT Kone XP Air
- Mice: buttons assigned in a window with a drawing of the mouse (from Piper, and our own)
- Mice: battery of wireless mice
- ROCCAT Vulcan TKL Pro lighting; the Kone XP Air's receiver is locked while its light is driven
- Devices are taken over again after standby or replugging, RAM is updated more often
- Overview: lighting zones grouped by device
- LED count of a header: the first LEDs light green while it is set, a typed count applies at once
- Cooling: the selected fan is marked in the colour of its curve

* Tue Dec 15 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.0.0-1
- Rewritten in Rust: one service for lighting, a desktop app with the familiar pages, packages for Fedora 45, Debian 13 and Arch
- Lighting for everything OpenRGB supports, built in without a separate OpenRGB server, plus the ROCCAT Kone XP Air and its dock
- WLED through OpenRGB's DDP driver; improved drivers for Corsair Lighting Node, LS100 and LT100
- Screen effect through the desktop portal and PipeWire
- Fan control through CoolerControl that keeps running without the app; a root helper hands the fans back to the BIOS after a crash
- Curves follow one sensor or the average or hottest of several, go to a failsafe speed when a sensor is lost, and have their own colours
- Fan settings apply at once, curves without a sensor are allowed, presets fit the cooler
- Fans: names of ASUS mainboard headers, renaming, proper names for GPU fans, ordered by AIO, CPU, GPU and case
- Heat map with one tile per CPU core and the graphics card, including NVIDIA hotspot and memory, with the CPU and GPU model
- Sensors grouped into combined and single ones, with the hottest reading and the average per chip
- Autostart switches; an outdated service is restarted after an update
- Device settings kept when OpenRGB renames a device
- Faster, smooth scrolling with the mouse wheel
- Lighting on Corsair Commander CORE is off by default until it has been tested on real hardware

* Tue Dec 15 2026 Lolig4 <Lolig4@users.noreply.github.com> - 0.3.0-1
- Rewritten in Rust on top of the OpenRGB drivers and CoolerControl
- NVIDIA temperatures and fans, heat map for CPU and graphics card

* Wed Nov 11 2026 Noronus <74186111+Noronus@users.noreply.github.com> - 0.2.0-1
- Mainboard and AMD GPU fans, screen lighting effect, tray icon, WLED
- English user interface; the language is asked on first start

* Sun Nov 08 2026 Noronus <74186111+Noronus@users.noreply.github.com> - 0.1.0-1
- First release
