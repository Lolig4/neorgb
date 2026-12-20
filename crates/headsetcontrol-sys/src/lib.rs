//! Headsets, through HeadsetControl's library.  `hsc_discover` only lists the USB devices that
//! are plugged in; every query opens the device, so a [`Discovery`] is meant to be short lived:
//! make one, ask what you need, drop it (that closes the devices again).  The library is not
//! thread safe: a [`Discovery`] and its [`Headset`]s stay on one thread, which the raw pointers
//! in both make sure of.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::marker::PhantomData;
use std::ptr;

#[allow(non_camel_case_types)]
mod ffi {
    use super::*;

    pub type hsc_headset_t = *mut c_void;
    pub type hsc_result_t = c_int;

    #[repr(C)]
    #[derive(Default)]
    pub struct hsc_battery_t {
        pub level_percent: c_int,
        pub status: c_int,
        pub voltage_mv: c_int,
        pub time_to_full_min: c_int,
        pub time_to_empty_min: c_int,
    }

    #[repr(C)]
    pub struct hsc_sidetone_status_t {
        pub current_level: u8,
        pub min_level: u8,
        pub max_level: u8,
        pub device_level: u8,
        pub device_min: u8,
        pub device_max: u8,
        pub level_name: *const c_char,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct hsc_chatmix_t {
        pub level: c_int,
        pub game_volume_percent: c_int,
        pub chat_volume_percent: c_int,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct hsc_headset_volume_t {
        pub volume: u8,
        pub min_volume: u8,
        pub max_volume: u8,
        pub device_volume: u8,
        pub device_min: u8,
        pub device_max: u8,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct hsc_equalizer_info_t {
        pub bands_count: c_int,
        pub bands_baseline: c_int,
        pub bands_step: f32,
        pub bands_min: c_int,
        pub bands_max: c_int,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct hsc_parametric_equalizer_info_t {
        pub bands_count: c_int,
        pub gain_base: f32,
        pub gain_step: f32,
        pub gain_min: f32,
        pub gain_max: f32,
        pub q_factor_min: f32,
        pub q_factor_max: f32,
        pub freq_min: c_int,
        pub freq_max: c_int,
        pub filter_types: c_int,
    }

    #[repr(C)]
    pub struct hsc_parametric_band_t {
        pub frequency: f32,
        pub gain: f32,
        pub q_factor: f32,
        pub kind: c_int,
    }

    #[repr(C)]
    pub struct hsc_anc_button_modes_t {
        pub off: bool,
        pub anc: bool,
        pub ambient: bool,
    }

    #[repr(C)]
    pub struct neorgb_hsc_id {
        pub vendor: u16,
        pub product: u16,
        pub serial: u8,
    }

    unsafe extern "C" {
        pub fn hsc_discover(headsets: *mut *mut hsc_headset_t) -> c_int;
        pub fn hsc_free_headsets(headsets: *mut hsc_headset_t, count: c_int);
        pub fn hsc_version() -> *const c_char;
        pub fn hsc_supported_device_count() -> c_int;
        pub fn hsc_supported_device_name(index: c_int) -> *const c_char;
        pub fn hsc_get_name(h: hsc_headset_t) -> *const c_char;
        pub fn hsc_get_vendor_id(h: hsc_headset_t) -> u16;
        pub fn hsc_get_product_id(h: hsc_headset_t) -> u16;
        pub fn hsc_get_product_name(h: hsc_headset_t) -> *const c_char;
        pub fn hsc_get_capabilities(h: hsc_headset_t) -> c_int;
        pub fn hsc_get_readable_capabilities(h: hsc_headset_t) -> c_int;
        pub fn hsc_get_battery(h: hsc_headset_t, out: *mut hsc_battery_t) -> hsc_result_t;
        pub fn hsc_get_chatmix(h: hsc_headset_t, out: *mut hsc_chatmix_t) -> hsc_result_t;
        pub fn hsc_get_sidetone_mode(h: hsc_headset_t) -> c_int;
        pub fn hsc_get_sidetone(h: hsc_headset_t, out: *mut hsc_sidetone_status_t) -> hsc_result_t;
        pub fn hsc_get_mic_mute_status(h: hsc_headset_t, muted: *mut bool) -> hsc_result_t;
        pub fn hsc_get_mic_attachment_status(h: hsc_headset_t, attached: *mut bool)
        -> hsc_result_t;
        pub fn hsc_set_sidetone(h: hsc_headset_t, level: u8, result: *mut c_void) -> hsc_result_t;
        pub fn hsc_set_volume_limiter(h: hsc_headset_t, enabled: bool) -> hsc_result_t;
        pub fn hsc_set_headset_volume(
            h: hsc_headset_t,
            volume: u8,
            result: *mut c_void,
        ) -> hsc_result_t;
        pub fn hsc_get_headset_volume(
            h: hsc_headset_t,
            out: *mut hsc_headset_volume_t,
        ) -> hsc_result_t;
        pub fn hsc_set_equalizer_preset(h: hsc_headset_t, preset: u8) -> hsc_result_t;
        pub fn hsc_get_equalizer_preset(h: hsc_headset_t, preset: *mut u8) -> hsc_result_t;
        pub fn hsc_set_equalizer(h: hsc_headset_t, bands: *const f32, count: c_int)
        -> hsc_result_t;
        pub fn hsc_get_equalizer_info(
            h: hsc_headset_t,
            out: *mut hsc_equalizer_info_t,
        ) -> hsc_result_t;
        pub fn hsc_get_parametric_equalizer_info(
            h: hsc_headset_t,
            out: *mut hsc_parametric_equalizer_info_t,
        ) -> hsc_result_t;
        pub fn hsc_set_parametric_equalizer(
            h: hsc_headset_t,
            bands: *const hsc_parametric_band_t,
            count: c_int,
        ) -> hsc_result_t;
        pub fn hsc_get_equalizer_presets_count(h: hsc_headset_t) -> c_int;
        pub fn hsc_get_equalizer_preset_name(h: hsc_headset_t, preset: c_int) -> *const c_char;
        pub fn hsc_get_equalizer_preset_band_count(h: hsc_headset_t, preset: c_int) -> c_int;
        pub fn hsc_get_equalizer_preset_bands(
            h: hsc_headset_t,
            preset: c_int,
            bands: *mut f32,
            count: c_int,
        ) -> hsc_result_t;
        pub fn hsc_set_mic_volume(h: hsc_headset_t, volume: u8) -> hsc_result_t;
        pub fn hsc_set_mic_mute_led_brightness(h: hsc_headset_t, brightness: u8) -> hsc_result_t;
        pub fn hsc_set_noise_filter(h: hsc_headset_t, level: u8) -> hsc_result_t;
        pub fn hsc_get_noise_filter(h: hsc_headset_t, level: *mut u8) -> hsc_result_t;
        pub fn hsc_set_rotate_to_mute(h: hsc_headset_t, enabled: bool) -> hsc_result_t;
        pub fn hsc_set_lights(h: hsc_headset_t, enabled: bool) -> hsc_result_t;
        pub fn hsc_set_light_color(h: hsc_headset_t, r: u8, g: u8, b: u8) -> hsc_result_t;
        pub fn hsc_set_voice_prompts(h: hsc_headset_t, enabled: bool) -> hsc_result_t;
        pub fn hsc_play_notification_sound(h: hsc_headset_t, sound: u8) -> hsc_result_t;
        pub fn hsc_set_inactive_time(
            h: hsc_headset_t,
            minutes: u8,
            result: *mut c_void,
        ) -> hsc_result_t;
        pub fn hsc_set_bluetooth_when_powered_on(h: hsc_headset_t, enabled: bool) -> hsc_result_t;
        pub fn hsc_set_bluetooth_call_volume(h: hsc_headset_t, volume: u8) -> hsc_result_t;
        pub fn hsc_set_anc(h: hsc_headset_t, mode: u8) -> hsc_result_t;
        pub fn hsc_set_anc_startup_mode(h: hsc_headset_t, mode: u8) -> hsc_result_t;
        pub fn hsc_set_anc_button_modes(
            h: hsc_headset_t,
            modes: *const hsc_anc_button_modes_t,
        ) -> hsc_result_t;
        pub fn hsc_set_device_timeout(ms: c_int);
        pub fn neorgb_hsc_ids(out: *mut neorgb_hsc_id, room: usize) -> usize;
    }
}

/// The capabilities, as the bit numbers of `hsc_capability_t`.
pub mod cap {
    pub const SIDETONE: u32 = 0;
    pub const BATTERY_STATUS: u32 = 1;
    pub const NOTIFICATION_SOUND: u32 = 2;
    pub const LIGHTS: u32 = 3;
    pub const INACTIVE_TIME: u32 = 4;
    pub const CHATMIX_STATUS: u32 = 5;
    pub const VOICE_PROMPTS: u32 = 6;
    pub const ROTATE_TO_MUTE: u32 = 7;
    pub const EQUALIZER_PRESET: u32 = 8;
    pub const EQUALIZER: u32 = 9;
    pub const PARAMETRIC_EQUALIZER: u32 = 10;
    pub const MICROPHONE_MUTE_LED_BRIGHTNESS: u32 = 11;
    pub const MICROPHONE_VOLUME: u32 = 12;
    pub const VOLUME_LIMITER: u32 = 13;
    pub const BT_WHEN_POWERED_ON: u32 = 14;
    pub const BT_CALL_VOLUME: u32 = 15;
    pub const NOISE_FILTER: u32 = 16;
    pub const SIDETONE_STATUS: u32 = 17;
    pub const ANC: u32 = 18;
    pub const ANC_STARTUP_MODE: u32 = 19;
    pub const ANC_BUTTON_MODES: u32 = 20;
    pub const MICROPHONE_ATTACHMENT_STATUS: u32 = 21;
    pub const MICROPHONE_MUTE_STATUS: u32 = 22;
    pub const HEADSET_VOLUME: u32 = 23;
    pub const LIGHT_COLOR: u32 = 24;
}

/// What a call can answer instead of a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Failed,
    NotSupported,
    Offline,
    Timeout,
    Hid,
    InvalidParameter,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::Failed => "The headset reported an error",
            Error::NotSupported => "The headset does not support this",
            Error::Offline => "The headset is switched off or out of reach",
            Error::Timeout => "The headset did not answer",
            Error::Hid => "Talking to the headset failed",
            Error::InvalidParameter => "The headset does not take this value",
        })
    }
}

fn check(code: c_int) -> Result<(), Error> {
    match code {
        0 => Ok(()),
        -2 => Err(Error::NotSupported),
        -3 => Err(Error::Offline),
        -4 => Err(Error::Timeout),
        -5 => Err(Error::Hid),
        -6 => Err(Error::InvalidParameter),
        _ => Err(Error::Failed),
    }
}

fn string(p: *const c_char) -> Option<String> {
    // SAFETY: the library gives NULL or a NUL-terminated string that outlives the call.
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
}

/// The version of HeadsetControl that is built in.
pub fn version() -> String {
    // SAFETY: a constant string.
    string(unsafe { ffi::hsc_version() }).unwrap_or_default()
}

/// How long the library waits for an answer of a headset.
pub fn set_timeout_ms(ms: i32) {
    // SAFETY: stores a number.
    unsafe { ffi::hsc_set_device_timeout(ms) }
}

/// Names of the supported devices.
pub fn supported_names() -> Vec<String> {
    // SAFETY: indices are checked by the library, which answers NULL when out of range.
    let n = unsafe { ffi::hsc_supported_device_count() };
    (0..n)
        .filter_map(|i| string(unsafe { ffi::hsc_supported_device_name(i) }))
        .collect()
}

/// A USB device the library supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DeviceId {
    pub vendor: u16,
    pub product: u16,
    /// Also talks to a USB serial port (`ttyACM*`).
    pub serial: bool,
}

/// All supported devices, from the registry of the library; reads nothing from hardware.  The
/// library's own test device is left out.
pub fn supported_ids() -> Vec<DeviceId> {
    // SAFETY: first call asks for the count only, second fills a buffer of that size.
    let total = unsafe { ffi::neorgb_hsc_ids(ptr::null_mut(), 0) };
    let mut raw: Vec<ffi::neorgb_hsc_id> = (0..total)
        .map(|_| ffi::neorgb_hsc_id {
            vendor: 0,
            product: 0,
            serial: 0,
        })
        .collect();
    let got = unsafe { ffi::neorgb_hsc_ids(raw.as_mut_ptr(), raw.len()) }.min(raw.len());
    let mut ids: Vec<DeviceId> = raw[..got]
        .iter()
        .map(|r| DeviceId {
            vendor: r.vendor,
            product: r.product,
            serial: r.serial != 0,
        })
        .filter(|d| d.vendor != TEST_VENDOR)
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// Vendor id of the library's test device.
const TEST_VENDOR: u16 = 0xf00b;

/// udev rules that give the logged-in user the nodes of every supported device, in the form
/// `ratbag_sys::udev_rules` uses (the serial ports of some devices by their USB ids).
pub fn udev_rules() -> Vec<String> {
    let mut rules = vec![];
    for d in supported_ids() {
        rules.push(format!(
            "KERNEL==\"hidraw*\", KERNELS==\"0003:{:04X}:{:04X}.*\", TAG+=\"uaccess\"",
            d.vendor, d.product
        ));
        if d.serial {
            rules.push(format!(
                "KERNEL==\"ttyACM*\", SUBSYSTEM==\"tty\", ATTRS{{idVendor}}==\"{:04x}\", ATTRS{{idProduct}}==\"{:04x}\", TAG+=\"uaccess\"",
                d.vendor, d.product
            ));
        }
    }
    rules.sort();
    rules.dedup();
    rules
}

/// The headsets that are plugged in now.  Dropping it closes everything it opened.
pub struct Discovery {
    list: *mut ffi::hsc_headset_t,
    count: c_int,
}

impl Discovery {
    pub fn new() -> Self {
        let mut list = ptr::null_mut();
        // SAFETY: fills `list` with an array of `count` handles, or leaves NULL.
        let count = unsafe { ffi::hsc_discover(&mut list) };
        if count <= 0 || list.is_null() {
            return Discovery {
                list: ptr::null_mut(),
                count: 0,
            };
        }
        Discovery { list, count }
    }

    pub fn headsets(&self) -> Vec<Headset<'_>> {
        // SAFETY: the array has `count` entries while `self` lives.
        (0..self.count as usize)
            .map(|i| Headset {
                h: unsafe { *self.list.add(i) },
                _own: PhantomData,
            })
            .collect()
    }
}

impl Default for Discovery {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        if !self.list.is_null() {
            // SAFETY: the array and count are those `hsc_discover` gave.
            unsafe { ffi::hsc_free_headsets(self.list, self.count) }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    /// 0 to 100; `None` when the headset does not say.
    pub percent: Option<u8>,
    pub charging: bool,
    /// The headset is there and says its charge (or that it charges).
    pub available: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatMix {
    pub level: i32,
    pub game_percent: i32,
    pub chat_percent: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidetoneMode {
    Unknown,
    OnOff,
    Levels,
}

/// A level with its range, 0 to 128 as HeadsetControl normalises them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    pub value: u8,
    pub min: u8,
    pub max: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqualizerInfo {
    pub bands: usize,
    pub baseline: i32,
    pub step: f32,
    pub min: i32,
    pub max: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParametricInfo {
    pub bands: usize,
    pub gain_base: f32,
    pub gain_step: f32,
    pub gain_min: f32,
    pub gain_max: f32,
    pub q_min: f32,
    pub q_max: f32,
    pub freq_min: i32,
    pub freq_max: i32,
    /// Bit `1 << type` for each filter type.
    pub filter_types: i32,
}

/// Filter types of the parametric equalizer, as numbered in the C header.
pub mod filter {
    pub const LOW_SHELF: i32 = 0;
    pub const LOW_PASS: i32 = 1;
    pub const PEAKING: i32 = 2;
    pub const HIGH_PASS: i32 = 3;
    pub const HIGH_SHELF: i32 = 4;
    pub const NOTCH: i32 = 5;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParametricBand {
    pub frequency: f32,
    pub gain: f32,
    pub q_factor: f32,
    pub kind: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AncButtonModes {
    pub off: bool,
    pub anc: bool,
    pub ambient: bool,
}

/// One headset of a [`Discovery`].
#[derive(Clone, Copy)]
pub struct Headset<'a> {
    h: ffi::hsc_headset_t,
    _own: PhantomData<&'a Discovery>,
}

impl Headset<'_> {
    pub fn name(&self) -> String {
        // SAFETY: a valid handle while the discovery lives.
        string(unsafe { ffi::hsc_get_name(self.h) }).unwrap_or_default()
    }

    /// The USB product string; it may get refined after the first query.
    pub fn product_name(&self) -> Option<String> {
        string(unsafe { ffi::hsc_get_product_name(self.h) }).filter(|n| !n.is_empty())
    }

    pub fn vendor_id(&self) -> u16 {
        unsafe { ffi::hsc_get_vendor_id(self.h) }
    }

    pub fn product_id(&self) -> u16 {
        unsafe { ffi::hsc_get_product_id(self.h) }
    }

    /// Bit mask of what the headset can do, bit numbers in [`cap`].
    pub fn capabilities(&self) -> u32 {
        unsafe { ffi::hsc_get_capabilities(self.h) as u32 }
    }

    /// Bit mask of what can also be read back.
    pub fn readable(&self) -> u32 {
        unsafe { ffi::hsc_get_readable_capabilities(self.h) as u32 }
    }

    pub fn battery(&self) -> Result<Battery, Error> {
        let mut b = ffi::hsc_battery_t::default();
        check(unsafe { ffi::hsc_get_battery(self.h, &mut b) })?;
        // status: 1 charging, 2 available
        Ok(Battery {
            percent: u8::try_from(b.level_percent).ok().filter(|p| *p <= 100),
            charging: b.status == 1,
            available: matches!(b.status, 1 | 2),
        })
    }

    pub fn chatmix(&self) -> Result<ChatMix, Error> {
        let mut c = ffi::hsc_chatmix_t::default();
        check(unsafe { ffi::hsc_get_chatmix(self.h, &mut c) })?;
        Ok(ChatMix {
            level: c.level,
            game_percent: c.game_volume_percent,
            chat_percent: c.chat_volume_percent,
        })
    }

    /// Reads no HID data.
    pub fn sidetone_mode(&self) -> SidetoneMode {
        match unsafe { ffi::hsc_get_sidetone_mode(self.h) } {
            1 => SidetoneMode::OnOff,
            2 => SidetoneMode::Levels,
            _ => SidetoneMode::Unknown,
        }
    }

    pub fn sidetone(&self) -> Result<Level, Error> {
        let mut s = ffi::hsc_sidetone_status_t {
            current_level: 0,
            min_level: 0,
            max_level: 0,
            device_level: 0,
            device_min: 0,
            device_max: 0,
            level_name: ptr::null(),
        };
        check(unsafe { ffi::hsc_get_sidetone(self.h, &mut s) })?;
        Ok(Level {
            value: s.current_level,
            min: s.min_level,
            max: s.max_level,
        })
    }

    pub fn mic_muted(&self) -> Result<bool, Error> {
        let mut v = false;
        check(unsafe { ffi::hsc_get_mic_mute_status(self.h, &mut v) })?;
        Ok(v)
    }

    pub fn mic_attached(&self) -> Result<bool, Error> {
        let mut v = false;
        check(unsafe { ffi::hsc_get_mic_attachment_status(self.h, &mut v) })?;
        Ok(v)
    }

    pub fn headset_volume(&self) -> Result<Level, Error> {
        let mut v = ffi::hsc_headset_volume_t::default();
        check(unsafe { ffi::hsc_get_headset_volume(self.h, &mut v) })?;
        Ok(Level {
            value: v.volume,
            min: v.min_volume,
            max: v.max_volume,
        })
    }

    pub fn equalizer_preset(&self) -> Result<u8, Error> {
        let mut p = 0;
        check(unsafe { ffi::hsc_get_equalizer_preset(self.h, &mut p) })?;
        Ok(p)
    }

    pub fn noise_filter(&self) -> Result<u8, Error> {
        let mut l = 0;
        check(unsafe { ffi::hsc_get_noise_filter(self.h, &mut l) })?;
        Ok(l)
    }

    /// `NotSupported` until the device has learnt its layout, for some.
    pub fn equalizer_info(&self) -> Result<EqualizerInfo, Error> {
        let mut i = ffi::hsc_equalizer_info_t::default();
        check(unsafe { ffi::hsc_get_equalizer_info(self.h, &mut i) })?;
        Ok(EqualizerInfo {
            bands: usize::try_from(i.bands_count).unwrap_or(0),
            baseline: i.bands_baseline,
            step: i.bands_step,
            min: i.bands_min,
            max: i.bands_max,
        })
    }

    pub fn parametric_info(&self) -> Result<ParametricInfo, Error> {
        let mut i = ffi::hsc_parametric_equalizer_info_t::default();
        check(unsafe { ffi::hsc_get_parametric_equalizer_info(self.h, &mut i) })?;
        Ok(ParametricInfo {
            bands: usize::try_from(i.bands_count).unwrap_or(0),
            gain_base: i.gain_base,
            gain_step: i.gain_step,
            gain_min: i.gain_min,
            gain_max: i.gain_max,
            q_min: i.q_factor_min,
            q_max: i.q_factor_max,
            freq_min: i.freq_min,
            freq_max: i.freq_max,
            filter_types: i.filter_types,
        })
    }

    /// Names of the equalizer presets, in the order of their numbers.
    pub fn preset_names(&self) -> Vec<String> {
        let n = unsafe { ffi::hsc_get_equalizer_presets_count(self.h) };
        (0..n)
            .map(|i| {
                string(unsafe { ffi::hsc_get_equalizer_preset_name(self.h, i) }).unwrap_or_default()
            })
            .collect()
    }

    /// The bands of a preset.
    pub fn preset_bands(&self, preset: i32) -> Vec<f32> {
        let n = unsafe { ffi::hsc_get_equalizer_preset_band_count(self.h, preset) };
        let mut bands = vec![0.0; usize::try_from(n).unwrap_or(0)];
        if bands.is_empty()
            || check(unsafe {
                ffi::hsc_get_equalizer_preset_bands(self.h, preset, bands.as_mut_ptr(), n)
            })
            .is_err()
        {
            return vec![];
        }
        bands
    }

    pub fn set_sidetone(&self, level: u8) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_sidetone(self.h, level, ptr::null_mut()) })
    }

    pub fn set_volume_limiter(&self, on: bool) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_volume_limiter(self.h, on) })
    }

    pub fn set_headset_volume(&self, volume: u8) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_headset_volume(self.h, volume, ptr::null_mut()) })
    }

    pub fn set_equalizer_preset(&self, preset: u8) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_equalizer_preset(self.h, preset) })
    }

    pub fn set_equalizer(&self, bands: &[f32]) -> Result<(), Error> {
        let n = c_int::try_from(bands.len()).map_err(|_| Error::InvalidParameter)?;
        check(unsafe { ffi::hsc_set_equalizer(self.h, bands.as_ptr(), n) })
    }

    pub fn set_parametric_equalizer(&self, bands: &[ParametricBand]) -> Result<(), Error> {
        let raw: Vec<ffi::hsc_parametric_band_t> = bands
            .iter()
            .map(|b| ffi::hsc_parametric_band_t {
                frequency: b.frequency,
                gain: b.gain,
                q_factor: b.q_factor,
                kind: b.kind,
            })
            .collect();
        let n = c_int::try_from(raw.len()).map_err(|_| Error::InvalidParameter)?;
        check(unsafe { ffi::hsc_set_parametric_equalizer(self.h, raw.as_ptr(), n) })
    }

    pub fn set_mic_volume(&self, volume: u8) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_mic_volume(self.h, volume) })
    }

    pub fn set_mic_mute_led_brightness(&self, brightness: u8) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_mic_mute_led_brightness(self.h, brightness) })
    }

    pub fn set_noise_filter(&self, level: u8) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_noise_filter(self.h, level) })
    }

    pub fn set_rotate_to_mute(&self, on: bool) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_rotate_to_mute(self.h, on) })
    }

    pub fn set_lights(&self, on: bool) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_lights(self.h, on) })
    }

    /// Also turns the lights on.
    pub fn set_light_color(&self, r: u8, g: u8, b: u8) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_light_color(self.h, r, g, b) })
    }

    pub fn set_voice_prompts(&self, on: bool) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_voice_prompts(self.h, on) })
    }

    pub fn play_notification_sound(&self, sound: u8) -> Result<(), Error> {
        check(unsafe { ffi::hsc_play_notification_sound(self.h, sound) })
    }

    pub fn set_inactive_time(&self, minutes: u8) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_inactive_time(self.h, minutes, ptr::null_mut()) })
    }

    pub fn set_bluetooth_when_powered_on(&self, on: bool) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_bluetooth_when_powered_on(self.h, on) })
    }

    pub fn set_bluetooth_call_volume(&self, volume: u8) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_bluetooth_call_volume(self.h, volume) })
    }

    pub fn set_anc(&self, mode: u8) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_anc(self.h, mode) })
    }

    pub fn set_anc_startup_mode(&self, mode: u8) -> Result<(), Error> {
        check(unsafe { ffi::hsc_set_anc_startup_mode(self.h, mode) })
    }

    pub fn set_anc_button_modes(&self, m: AncButtonModes) -> Result<(), Error> {
        let raw = ffi::hsc_anc_button_modes_t {
            off: m.off,
            anc: m.anc,
            ambient: m.ambient,
        };
        check(unsafe { ffi::hsc_set_anc_button_modes(self.h, &raw) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registry_lists_devices_and_rules() {
        let ids = supported_ids();
        assert!(ids.len() > 50, "{} ids", ids.len());
        assert!(ids.iter().all(|d| d.vendor != TEST_VENDOR));
        // the A50 Gen 5 in the field report
        assert!(
            ids.iter()
                .any(|d| (d.vendor, d.product) == (0x046d, 0x0b1c))
        );
        let rules = udev_rules();
        assert!(rules.iter().any(|r| r.contains("0003:046D:0B1C.*")));
        assert!(rules.iter().all(|r| r.ends_with("TAG+=\"uaccess\"")));
        assert!(!version().is_empty());
        assert!(!supported_names().is_empty());
    }

    #[test]
    fn errors_have_codes() {
        assert_eq!(check(0), Ok(()));
        assert_eq!(check(-2), Err(Error::NotSupported));
        assert_eq!(check(-3), Err(Error::Offline));
        assert_eq!(check(-99), Err(Error::Failed));
    }
}
