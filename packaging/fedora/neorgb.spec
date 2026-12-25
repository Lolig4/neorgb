# cargo builds its own debug info; the binaries are only stripped
%global debug_package %{nil}
# zstd level 19 takes 40 seconds, 9 takes two and the package is 3 MB bigger
%global _binary_payload w9.zstdio

Name:           neorgb
Version:        1.5.4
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
* Thu Dec 24 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.5.4-1
- Devices: After the login all devices are found again; now and then none were, and the LEDs stayed as they were

* Wed Dec 23 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.5.3-1
- Tray: The icon belongs to the service: it is there from the login on, also without the window
- Tray: Without the service, an open window shows the icon in grey
- Tray: A switch turns all LEDs off and on again; effects and brightness stay as they are
- Tray: Quit NeoRGB ends the window and the service; fan control goes on
- Tray: Desktops without a tray, such as GNOME, work as before
- App: Closing the window ends the app and frees its memory; the service goes on

* Wed Dec 23 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.5.2-1
- Devices: A device plugged in or out is noticed at once instead of after up to 30 seconds
- Devices: Razer devices: values the device did not send, such as firmware 1.0 or sidetone 7, are no longer shown as its own
- Devices: Razer BlackShark V2 Pro: the equalizer no longer turns itself on after the dongle was plugged in, and the settings are there as soon as the headset has connected

* Wed Dec 23 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.5.1-1
- Lighting: Graphics cards that store their colours run their own effects, on both zones together or on each with a tab of its own
- Lighting: Such a card gets a new colour only when it changes, instead of all the time
- Devices: ZOTAC RTX 4070 Ti AMP AIRO: all effects of FireStorm, also the one that follows the sound; the colour goes to the right zone
- Devices: Logitech settings from Solaar: scroll wheel, keyboards, headsets; the scroll wheel keeps them when the mouse connects again
- Devices: Roccat Kone XP Air: lights up again after it was switched off
- Devices: Razer BlackShark V2 Pro: the equalizer stays off after switching the headset off and on, standby and a restart
- Devices: A headset or mouse that is switched off turns grey at once

* Tue Dec 22 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.5.0-1
- Lighting: Zones as tiles on a grid without gaps: strips as bars, shapes in the middle, a yellow pencil where no layout is set up yet
- Lighting: Every zone can be laid out, also a mouse, a dock and a mainboard; memory is a strip by itself
- Lighting: Screen effect: turns LEDs off below a darkness you set, and can invert the colours
- Lighting: Screen layout: larger picture, arcs keep their round shape, the picked part lights green with a white first LED and all else dark
- Lighting: Screen layout: a click takes strips before the boxes over them; fans turned or mirrored in the layout editor are so on the screen too
- Lighting: Layout editor: changing a part no longer makes the LEDs flash, a part without LEDs stays dark
- Lighting: A zone with its own effect offers no layout effects; a click beside the zones selects all of them
- Devices: Razer BlackShark V2 Pro 2.4: battery, presets, equalizer, microphone, sidetone and firmware versions
- Devices: Battery levels of wireless devices in the tray
- Devices: Battery and firmware in the same place on every device
- Devices: Fixed-band equalizers are drawn as a curve too
- Devices: A mouse is one zone
- Devices: The real firmware version of a Zotac graphics card

* Mon Dec 21 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.4.0-1
- Devices: Headsets through HeadsetControl: battery, chat mix, sidetone, volume, equalizer, microphone and light settings
- Devices: Parametric equalizer editor: drag the bands, wheel for Q, fields with plus and minus
- Devices: Equalizer: switch it on and off, and reset it
- Devices: A light switched off under Devices is hidden under Lighting
- API: D-Bus API org.neorgb.NeoRGB1 for device settings and hardware equalizers (docs/API.md)

* Sun Dec 20 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.3.2-1
- App: Much faster: idle it needs a tenth to a thirtieth of the CPU time it took before, on every page
- Lighting: Screen layout: a dragged device sticks to the mouse, smooth also after dropping
- Lighting: Screen layout: the screen picture shows at once and stays still while dragging
- Lighting: WLED: the layout editor can be opened, and starts with one strip per segment
- Devices: Mouse light colour shows and hides at once

* Sun Dec 20 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.3.1-1
- Devices: Mouse buttons: the actions are grouped in one clear list
- Devices: Battery level of every device that reports one
- Devices: A light switch for each device
- Devices: The graphics card shows its real name
- Devices: Corsair Commander Core: its light is on by default
- Devices: Colour of a mouse's own light: always in place, can be picked from black, hidden in the modes without one
- Devices: Only keyboards get the keyboard setup; the LED grid of an AIO pump is a ready-made part in the layout editor
- Devices: Keyboard setup: dragging a key up or down no longer scrolls the page
- Devices: Corsair Lighting Node: about half again as many frames per second
- Cooling: Temperature of every core on AMD Ryzen 7000 with the ryzen_smu kernel module, shown in the heat map (checked on a 7800X3D)
- Cooling: Empty fan connectors of an AIO's hub are hidden, as on mainboards

* Sun Dec 20 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.3.0-1
- Razer: Settings of Razer devices through the drivers of OpenRazer, without its kernel driver: DPI, polling rate, battery, scroll wheel, indicator lights. Not tried on real devices yet
- Razer: Light for 30 more Razer devices; those that only know simple effects get them as settings
- Razer: With the OpenRazer driver installed: macro keys, tilting the wheel, blocking the Windows key, Alt+Tab and Alt+F4
- Razer: The settings page says whether that driver is there and shows the commands to install it on this system, with notes on Secure Boot and Easy Anti-Cheat
- Devices: Programs that control the same devices (OpenRGB, OpenRazer's service) are closed, with a notification. Can be switched off
- Devices: A mouse that is asleep keeps its last battery level, greyed out
- Devices: Kone XP Air: its lights follow again after it was switched off or slept
- Devices: ZOTAC RTX 4070 Ti AMP Extreme AIRO is recognised, with the zones FireStorm uses
- Cooling: The sensor selection shows which device can run the curve itself, and inputs without a valid reading
- Cooling: Fan control and fancontrol no longer run at the same time

* Thu Dec 17 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.2.2-1
- Cooling: A curve in the mainboard chip follows the curve's own sensor, not the one the BIOS had chosen
- Cooling: The switch is greyed out while the curve follows another device's sensor or several; the device can only use one of its own
- Devices: OpenRGB updated: ASUS ROG STRIX RTX 2060 A6G, Gainward RTX 5090 Phantom GS, ASUS ROG Strix G16 G614PM, ASUS ROG Omni Receiver (LampArray), Motospeed V70, Akko 5075B Plus
- Devices: Logitech G213: direct colours no longer override hardware effects
- Devices: CoolerControl updated
- Packages: Releases reuse the compiled C++ of the last one

* Thu Dec 17 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.2.1-1
- Cooling: The switch for running a curve in the device itself sits small in the fan card's title, its label under it, purple while on
- Cooling: It shows for every fan whose chip can run a curve (AIO, mainboard, AMD card), labelled "In AIO", "In chip" or "In card"
- Cooling: A short hint above the fan cards instead of the long subtitle

* Thu Dec 17 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.2.0-1
- Lighting: Headers are built from parts: fans, rings, strips, arcs, grids or freely set LEDs
- Lighting: Parts are edited in a popup with live colours, can be turned, mirrored and saved for reuse
- Lighting: Zone tiles show the parts as they hang; LEDs behind a header's count stay off
- Lighting: Effects and layout effects in two tabs
- Lighting: Breathing is smooth in the dark; every effect keeps its own settings
- Lighting: Up to 60 fps, busy devices no longer hold up the others
- Screen effect: Own layout: place parts and keyboards one by one on a picture of the screen
- Screen effect: Every LED shows the colour of its spot live
- Screen effect: Fans stretch into ovals; proportions can be locked, strips set horizontal or vertical
- Screen effect: Anything not on the screen stays off
- Screen effect: The shared screen can be chosen again; capture stops a second after the effect ends
- Screen effect: Response in ms, Colour boost as a factor
- Cooling: Curves can run in the AIO or an AMD RDNA 3/4 card itself, where the device supports it, and keep running without NeoRGB
- Cooling: "Sensor counts as failed after" now works, 10 s by default
- Cooling: The selected fan is tinted in its curve's colour
- Devices: Keyboards key by key on an ISO or ANSI layout, with a setup page
- Devices: Home Assistant: room lights can flash when the screen gets bright
- Devices: WLED can be split into segments
- Devices: A charging mouse shows within seconds
- Devices: Devices are found again once the login gives access to them
- General: Lights go off before standby, restart and shutdown
- General: Mouse wheel and touchpad scroll differently on Wayland; scroll distance adjustable
- General: All texts in English, German as translation
- General: Fixed a hang when a device gets a new name

* Wed Dec 16 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.1.0-1
- Mice: DPI, polling rate, buttons and light, stored in the mouse (all libratbag mice and the ROCCAT Kone XP Air)
- Mice: Buttons are assigned on a drawing of the mouse
- Mice: Battery of wireless mice
- Lighting: ROCCAT Vulcan TKL Pro
- Lighting: Devices are taken over again after standby or replugging
- Lighting: The first LEDs light green while a header's LED count is set
- Lighting: Lighting zones grouped by device on the overview
- Cooling: The selected fan is marked in its curve's colour

* Tue Dec 15 2026 Lolig4 <Lolig4@users.noreply.github.com> - 1.0.0-1
- General: Rewritten in Rust, with packages for Fedora 45, Debian 13 and Arch
- General: Autostart switches; the service restarts itself after an update
- Lighting: Everything OpenRGB supports, built in, plus the ROCCAT Kone XP Air and its dock
- Lighting: WLED, and improved drivers for Corsair Lighting Node, LS100 and LT100
- Lighting: Screen effect through the desktop portal
- Lighting: Corsair Commander CORE lighting stays off until tested on real hardware
- Cooling: Fan control through CoolerControl that keeps running without the app; the BIOS takes over after a crash
- Cooling: Curves follow one sensor, or the average or hottest of several, each in its own colour
- Cooling: A failsafe speed when a sensor is lost
- Cooling: Names for ASUS fan headers and GPU fans, fans can be renamed
- Cooling: Heat map of the CPU cores and the graphics card, with NVIDIA hotspot and memory

* Tue Dec 15 2026 Lolig4 <Lolig4@users.noreply.github.com> - 0.3.0-1
- Rewritten in Rust on top of the OpenRGB drivers and CoolerControl
- NVIDIA temperatures and fans, heat map for CPU and graphics card

* Wed Nov 11 2026 Noronus <74186111+Noronus@users.noreply.github.com> - 0.2.0-1
- Mainboard and AMD GPU fans, screen lighting effect, tray icon, WLED
- English user interface; the language is asked on first start

* Sun Nov 08 2026 Noronus <74186111+Noronus@users.noreply.github.com> - 0.1.0-1
- First release
