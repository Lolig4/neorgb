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
- Layouts: chains of parts on addressable headers (fans, strips, arcs, grids, own parts), edited in a popup with live colours
- Screen effect with an own layout: parts and keyboards placed one by one, live LED colours, stretchable fans, aspect lock and reset tools
- Keyboards key by key, Home Assistant and WLED segments under Devices
- Effects in two tabs, breathing smooth in the dark, Response in ms and Colour boost as a factor
- Lights off before standby and shutdown, up to 60 fps
- English texts with German as translation

* Wed Dec 16 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.1.0-1
- Mice: DPI, polling rate, light, battery and button assignment with a drawing of the mouse
- Roccat Vulcan TKL Pro lighting, devices taken over again after standby
- The first LEDs light green while the LED count of a header is set

* Tue Dec 15 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.0.0-1
- Curves with several sensors and their own colours, fans with proper names
- GPU memory temperature, settings apply at once

* Tue Dec 15 2026 Lolig4 <Lolig4@users.noreply.github.com> - 0.3.0-1
- Rewritten in Rust on top of the OpenRGB drivers and CoolerControl
- NVIDIA temperatures and fans, heat map for CPU and graphics card

* Wed Nov 11 2026 Noronus <74186111+Noronus@users.noreply.github.com> - 0.2.0-1
- Mainboard and AMD GPU fans, screen lighting effect, tray icon, WLED
- English user interface; the language is asked on first start

* Sun Nov 08 2026 Noronus <74186111+Noronus@users.noreply.github.com> - 0.1.0-1
- First release
