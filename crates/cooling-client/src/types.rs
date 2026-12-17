//! Wire types, written against `coolercontrol/openapi/openapi.json` (daemon API 5.2.0).
//! Unknown fields are ignored so a newer daemon does not break parsing; fields the
//! daemon documents as nullable or that vary by hardware are `Option`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// `GET /handshake` (no credentials needed).
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Handshake {
    pub shake: bool,
    /// An invalid config file stops all device control until repaired.
    pub safe_mode: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct HealthDetails {
    pub version: String,
    pub uptime: String,
    pub pid: u32,
    pub memory_mb: f64,
    pub warnings: u64,
    pub errors: u64,
    pub liquidctl_connected: bool,
    pub safe_mode: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct SystemDetails {
    pub name: String,
}

/// `GET /health`.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Health {
    pub status: String,
    pub description: String,
    pub details: HealthDetails,
    pub system: SystemDetails,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
pub enum DeviceType {
    #[serde(rename = "CPU")]
    Cpu,
    #[serde(rename = "GPU")]
    Gpu,
    Liquidctl,
    Hwmon,
    CustomSensors,
    ServicePlugin,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct SpeedOptions {
    pub min_duty: u8,
    pub max_duty: u8,
    /// Manual duty is accepted. False means the channel is monitoring only.
    pub fixed_enabled: bool,
    /// "AutoHWCurve": the device can run a curve on its own temperature in its firmware.
    #[serde(default)]
    pub extension: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct ChannelInfo {
    pub label: Option<String>,
    /// Present only for channels that can have a speed (fans, pumps).
    pub speed_options: Option<SpeedOptions>,
}

impl ChannelInfo {
    /// A fan or pump whose duty may be set.
    pub fn is_controllable(&self) -> bool {
        self.speed_options.as_ref().is_some_and(|s| s.fixed_enabled)
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct TempInfo {
    pub label: String,
    pub number: u8,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct DriverInfo {
    pub drv_type: String,
    pub name: Option<String>,
    pub version: Option<String>,
    #[serde(default)]
    pub locations: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct DeviceInfo {
    /// Keyed by the channel name used in every channel URL.
    #[serde(default)]
    pub channels: BTreeMap<String, ChannelInfo>,
    /// Keyed by the internal temp name (what a profile's `temp_source.temp_name` uses).
    #[serde(default)]
    pub temps: BTreeMap<String, TempInfo>,
    pub model: Option<String>,
    pub driver_info: DriverInfo,
    pub temp_min: u8,
    pub temp_max: u8,
}

/// One entry of `GET /devices`.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Device {
    pub uid: String,
    pub name: String,
    pub system_name: String,
    #[serde(rename = "type")]
    pub device_type: DeviceType,
    pub type_index: u8,
    pub info: DeviceInfo,
}

impl Device {
    /// Channels whose duty can be set, with their names.
    pub fn controllable_channels(&self) -> impl Iterator<Item = (&str, &ChannelInfo)> {
        self.info.channels.iter().filter(|(_, c)| c.is_controllable()).map(|(n, c)| (n.as_str(), c))
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct TempStatus {
    pub name: String,
    pub temp: f64,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct ChannelStatus {
    pub name: String,
    /// Percent.
    pub duty: Option<f64>,
    pub rpm: Option<u32>,
    pub watts: Option<f64>,
    pub freq: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Status {
    pub timestamp: String,
    #[serde(default)]
    pub temps: Vec<TempStatus>,
    #[serde(default)]
    pub channels: Vec<ChannelStatus>,
}

/// One device of `GET /status`. `status_history` has one entry (the newest) unless
/// the full history was requested.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct DeviceStatus {
    pub uid: String,
    #[serde(rename = "type")]
    pub device_type: DeviceType,
    pub type_index: u8,
    #[serde(default)]
    pub status_history: Vec<Status>,
}

impl DeviceStatus {
    pub fn latest(&self) -> Option<&Status> {
        self.status_history.last()
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub(crate) struct StatusResponse {
    pub devices: Vec<DeviceStatus>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub(crate) struct DevicesResponse {
    pub devices: Vec<Device>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TempSource {
    pub device_uid: String,
    /// The internal temp name (key of `DeviceInfo::temps`), not the label.
    pub temp_name: String,
}

/// Several temperatures as one ("custom sensor" of the daemon). `id` is also its temp name
/// on the daemon's custom sensors device. While a source is missing it reads 100 °C.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MixedTemp {
    pub id: String,
    pub cs_type: MixedTag,
    pub mix_function: MixFunction,
    pub sources: Vec<MixedSource>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum MixedTag {
    Mix,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MixedSource {
    pub temp_source: TempSource,
    pub weight: u8,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct CustomSensorsDto {
    pub custom_sensors: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum MixFunction {
    Min,
    Max,
    Avg,
    Diff,
    Sum,
}

/// The type-specific part of a profile (discriminator `p_type`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "p_type")]
pub enum ProfileKind {
    /// Device default: no daemon-controlled speed.
    Default,
    Fixed {
        speed_fixed: Option<u8>,
    },
    Graph {
        /// (temp C, duty %) points, ascending in temp.
        speed_profile: Option<Vec<(f64, u8)>>,
        temp_source: Option<TempSource>,
        temp_min: Option<f64>,
        temp_max: Option<f64>,
    },
    Mix {
        member_profile_uids: Vec<String>,
        mix_function_type: Option<MixFunction>,
    },
    Overlay {
        member_profile_uids: Vec<String>,
        /// (duty %, offset) pairs.
        offset_profile: Option<Vec<(u8, i8)>>,
    },
}

/// A fan profile. The daemon never invents `uid`s for you on create: pick a unique
/// string (a UUID is what its own UI uses).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub uid: String,
    pub name: String,
    /// Uid of the function applied to the profile; "0" is the built-in default identity function.
    pub function_uid: String,
    #[serde(flatten)]
    pub kind: ProfileKind,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(crate) struct ProfilesDto {
    pub profiles: Vec<Profile>,
}

/// The type-specific part of a function (discriminator `f_type`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "f_type")]
pub enum FunctionKind {
    Identity,
    Standard { deviance: Option<f64>, only_downward: Option<bool>, response_delay: Option<u8> },
}

/// A function post-processes a profile's target duty (hysteresis, step limits).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Function {
    pub uid: String,
    pub name: String,
    pub duty_minimum: u8,
    pub duty_maximum: u8,
    pub step_size_min_decreasing: u8,
    pub step_size_max_decreasing: u8,
    pub threshold_hopping: bool,
    #[serde(default)]
    pub bypass_min_at_extremes: bool,
    #[serde(flatten)]
    pub kind: FunctionKind,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(crate) struct FunctionsDto {
    pub functions: Vec<Function>,
}

/// An applied per-channel setting from `GET /devices/{uid}/settings`. Exactly one of the
/// optional fields is normally set; lighting and LCD settings are not modelled.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct ChannelSetting {
    pub channel_name: String,
    pub speed_fixed: Option<u8>,
    pub profile_uid: Option<String>,
    pub reset_to_default: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub(crate) struct SettingsResponse {
    pub settings: Vec<ChannelSetting>,
}

/// Result of `POST /tokens`. `token` is shown only once.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct CreatedToken {
    pub id: String,
    pub label: String,
    pub token: String,
    pub write_access: bool,
    pub expires_at: Option<String>,
}
