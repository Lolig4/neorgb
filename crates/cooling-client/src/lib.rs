//! Typed blocking client for the CoolerControl daemon (`coolercontrold`), which NeoRGB
//! builds from `coolercontrol` and runs as root for fan control.
//!
//! # Transport choice: plain HTTP REST on loopback
//!
//! The daemon offers exactly two network surfaces, both on one TCP listener
//! (`coolercontrol/coolercontrold/daemon/src/api/mod.rs`): the REST API on port
//! **11987** and a gRPC `DeviceService` on the same listener (`grpc_api/`, advertised in
//! its docs as port+1, but served by the same router). There is **no unix socket** for the
//! API (the `UnixListener`s in the source are for its own liquidctl and plugin helpers).
//! REST was chosen over gRPC because:
//!
//! * the gRPC service is read-only device/status streaming; profiles, functions and
//!   per-channel settings exist only in REST (`openapi/openapi.json` is the full contract);
//! * gRPC would add tonic, prost and protoc to this crate, REST needs a small HTTP client
//!   (`ureq`, blocking, no TLS) plus serde;
//! * a blocking client suits a cooling poll loop and keeps async runtimes out of the
//!   caller. Use it from async code via `spawn_blocking`.
//!
//! Only `http://` is supported (TLS is off by default; keep the daemon on loopback).
//!
//! # Authentication
//!
//! Everything except `GET /handshake` needs credentials (`api/route_auth.rs`):
//!
//! * **Bearer token** (`Authorization: Bearer cc_<uuid>`): the right credential for a
//!   service. A token is read-only or has write access; writes (manual duty, profiles,
//!   settings) with a read token get 403. Create one once with [`Client::create_token`].
//!   Use [`Client::with_token`].
//! * **Session cookie** `cc`, obtained by `POST /login` with HTTP Basic user `CCAdmin`
//!   and the admin password (factory default `coolAdmin`, stored hashed under
//!   `/etc/coolercontrol/`). The session has admin rights, and is needed to manage
//!   tokens. [`Client::login`] stores the cookie in the client.
//!
//! The usual setup flow: `Client::new(url).login(password)`, then `create_token`, save
//! the token (mode 0600), and from then on `Client::new(url).with_token(token)`.
//!
//! # Example
//!
//! ```no_run
//! use cooling_client::Client;
//! let c = Client::new("http://127.0.0.1:11987").with_token("cc_...");
//! for d in c.devices()? { println!("{} ({:?})", d.name, d.device_type); }
//! # Ok::<(), cooling_client::Error>(())
//! ```

mod error;
mod types;

pub use error::{Error, Result};
pub use types::*;

use std::time::Duration;

/// Name of the admin user for `POST /login` (`SESSION_USER_ID` in the daemon).
pub const ADMIN_USER: &str = "CCAdmin";
/// Default daemon address.
pub const DEFAULT_URL: &str = "http://127.0.0.1:11987";
/// Our own daemon (neorgb-cooling.service). Not the default port, so that it never mixes
/// with a CoolerControl the user installed separately.
pub const NEORGB_URL: &str = "http://127.0.0.1:11990";
/// Access token for our daemon, written by neorgb-cooling-setup, readable by group neorgb.
pub const NEORGB_TOKEN_FILE: &str = "/var/lib/neorgb/cooling-token";

/// Handle to one daemon. Cheap to clone-by-rebuild; holds a connection pool.
pub struct Client {
    base: String,
    agent: ureq::Agent,
    token: Option<String>,
    cookie: Option<String>,
}

impl Client {
    /// `base_url` like `http://127.0.0.1:11987` (trailing slash allowed).
    pub fn new(base_url: &str) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            // Handle non-2xx ourselves so the daemon's error body is kept.
            .http_status_as_error(false)
            .build()
            .into();
        Client { base: base_url.trim_end_matches('/').to_string(), agent, token: None, cookie: None }
    }

    /// Authenticate with an access token (`cc_...`).
    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(token.into());
        self
    }

    /// Log in with the admin password and keep the session cookie.
    pub fn login(mut self, password: &str) -> Result<Self> {
        let basic = format!("Basic {}", base64(format!("{ADMIN_USER}:{password}").as_bytes()));
        let resp =
            self.agent.post(&self.url("/login")).header("Authorization", &basic).send_empty().map_err(transport)?;
        let cookie = resp
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(|v| v.strip_prefix("cc=").map(|rest| format!("cc={}", rest.split(';').next().unwrap_or(""))));
        let (status, body) = status_body(resp)?;
        if !(200..300).contains(&status) {
            return Err(Error::Status { status, body });
        }
        self.cookie = Some(cookie.ok_or_else(|| Error::Transport("login gave no session cookie".into()))?);
        Ok(self)
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    fn auth(&self) -> Option<(&'static str, String)> {
        match (&self.token, &self.cookie) {
            (Some(t), _) => Some(("Authorization", format!("Bearer {t}"))),
            (None, Some(c)) => Some(("Cookie", c.clone())),
            _ => None,
        }
    }

    fn get_text(&self, path: &str) -> Result<String> {
        let mut req = self.agent.get(&self.url(path));
        if let Some((k, v)) = self.auth() {
            req = req.header(k, &v);
        }
        let (status, body) = status_body(req.call().map_err(transport)?)?;
        ok_or_status(status, body)
    }

    /// `body = None` sends an empty request (used by reset and login-less POSTs).
    fn send(&self, method: &str, path: &str, body: Option<String>) -> Result<String> {
        let url = self.url(path);
        let auth = self.auth();
        macro_rules! go {
            ($b:expr) => {{
                let mut req = $b;
                if let Some((k, v)) = &auth {
                    req = req.header(*k, v);
                }
                match body {
                    Some(b) => req.header("Content-Type", "application/json").send(b),
                    None => req.send_empty(),
                }
            }};
        }
        let resp = match method {
            "POST" => go!(self.agent.post(&url)),
            "PUT" => go!(self.agent.put(&url)),
            other => unreachable!("unsupported method {other}"),
        }
        .map_err(transport)?;
        let (status, text) = status_body(resp)?;
        ok_or_status(status, text)
    }

    fn delete(&self, path: &str) -> Result<()> {
        let mut req = self.agent.delete(&self.url(path));
        if let Some((k, v)) = self.auth() {
            req = req.header(k, &v);
        }
        let (status, body) = status_body(req.call().map_err(transport)?)?;
        ok_or_status(status, body).map(|_| ())
    }

    // ---- handshake / health / auth ------------------------------------------------

    /// `GET /handshake`: unauthenticated reachability check.
    pub fn handshake(&self) -> Result<Handshake> {
        let mut resp = self.agent.get(&self.url("/handshake")).call().map_err(transport)?;
        let status = resp.status().as_u16();
        let body = resp.body_mut().read_to_string().map_err(transport)?;
        Ok(serde_json::from_str(&ok_or_status(status, body)?)?)
    }

    /// `GET /health`: daemon version, uptime, safe-mode flag. Needs credentials.
    pub fn health(&self) -> Result<Health> {
        Ok(serde_json::from_str(&self.get_text("/health")?)?)
    }

    /// `POST /set-passwd`: replace the admin password. Ends every session; log in again.
    pub fn set_password(&self, current: &str, new: &str) -> Result<()> {
        let mut req = self.agent.post(&self.url("/set-passwd"));
        if let Some(cookie) = &self.cookie {
            req = req.header("Cookie", cookie);
        }
        let basic = format!("Basic {}", base64(format!("{ADMIN_USER}:{new}").as_bytes()));
        let body = serde_json::json!({ "current_password": current }).to_string();
        let resp = req
            .header("Authorization", &basic)
            .header("Content-Type", "application/json")
            .send(body)
            .map_err(transport)?;
        let (status, body) = status_body(resp)?;
        ok_or_status(status, body).map(|_| ())
    }

    /// `POST /tokens` (session required, see [`Client::login`]). The raw token is
    /// returned once. `expires_at` is RFC 3339 or `None` for no expiry.
    pub fn create_token(&self, label: &str, write_access: bool, expires_at: Option<&str>) -> Result<CreatedToken> {
        let body = serde_json::json!({"label": label, "write_access": write_access, "expires_at": expires_at});
        Ok(serde_json::from_str(&self.send("POST", "/tokens", Some(body.to_string()))?)?)
    }

    // ---- devices / status ---------------------------------------------------------

    /// `GET /devices`: every device with channels (fans, loads) and temps.
    pub fn devices(&self) -> Result<Vec<Device>> {
        let r: DevicesResponse = serde_json::from_str(&self.get_text("/devices")?)?;
        Ok(r.devices)
    }

    /// `GET /status`: newest reading per device (temps, fan rpm, duty).
    pub fn status(&self) -> Result<Vec<DeviceStatus>> {
        let r: StatusResponse = serde_json::from_str(&self.get_text("/status")?)?;
        Ok(r.devices)
    }

    /// `GET /status?all=true`: the daemon's whole in-memory history (about 30 minutes).
    pub fn status_history(&self) -> Result<Vec<DeviceStatus>> {
        let r: StatusResponse = serde_json::from_str(&self.get_text("/status?all=true")?)?;
        Ok(r.devices)
    }

    /// `GET /devices/{uid}/settings`: what is applied to each channel now.
    pub fn device_settings(&self, device_uid: &str) -> Result<Vec<ChannelSetting>> {
        let path = format!("/devices/{}/settings", enc(device_uid));
        let r: SettingsResponse = serde_json::from_str(&self.get_text(&path)?)?;
        Ok(r.settings)
    }

    /// `GET /settings/devices/{uid}`: the daemon's own settings of a device (disabled
    /// channels, channel extensions such as the curve in the device's firmware).
    pub fn cc_device(&self, device_uid: &str) -> Result<serde_json::Value> {
        Ok(serde_json::from_str(&self.get_text(&format!("/settings/devices/{}", enc(device_uid)))?)?)
    }

    /// `PUT /settings/devices/{uid}`: replaces those settings, so send back what `cc_device` gave.
    pub fn update_cc_device(&self, device_uid: &str, settings: &serde_json::Value) -> Result<()> {
        let path = format!("/settings/devices/{}", enc(device_uid));
        self.send("PUT", &path, Some(settings.to_string())).map(|_| ())
    }

    // ---- per-channel control ------------------------------------------------------

    /// `PUT .../settings/{channel}/manual`: fixed duty in percent (0-100, within the
    /// channel's `min_duty..=max_duty`; the daemon rejects values outside).
    pub fn set_manual_duty(&self, device_uid: &str, channel: &str, duty: u8) -> Result<()> {
        let body = serde_json::json!({ "speed_fixed": duty }).to_string();
        self.send("PUT", &channel_path(device_uid, channel, "manual"), Some(body)).map(|_| ())
    }

    /// `PUT .../settings/{channel}/profile`: let the daemon drive the channel from a profile.
    pub fn set_channel_profile(&self, device_uid: &str, channel: &str, profile_uid: &str) -> Result<()> {
        let body = serde_json::json!({ "profile_uid": profile_uid }).to_string();
        self.send("PUT", &channel_path(device_uid, channel, "profile"), Some(body)).map(|_| ())
    }

    /// `PUT .../settings/{channel}/reset`: clear the setting, back to device default.
    /// Note: for most hwmon fans this leaves the last duty in place (no firmware mode
    /// to hand back to); NVIDIA fans return to the driver's automatic curve.
    pub fn reset_channel(&self, device_uid: &str, channel: &str) -> Result<()> {
        self.send("PUT", &channel_path(device_uid, channel, "reset"), None).map(|_| ())
    }

    // ---- profiles -----------------------------------------------------------------

    /// `GET /profiles`.
    pub fn profiles(&self) -> Result<Vec<Profile>> {
        let r: ProfilesDto = serde_json::from_str(&self.get_text("/profiles")?)?;
        Ok(r.profiles)
    }

    /// `POST /profiles`: create. `profile.uid` must be unique (caller-chosen).
    pub fn create_profile(&self, profile: &Profile) -> Result<()> {
        self.send("POST", "/profiles", Some(serde_json::to_string(profile)?)).map(|_| ())
    }

    /// `PUT /profiles`: update the profile with the same `uid`.
    pub fn update_profile(&self, profile: &Profile) -> Result<()> {
        self.send("PUT", "/profiles", Some(serde_json::to_string(profile)?)).map(|_| ())
    }

    /// `DELETE /profiles/{uid}`.
    pub fn delete_profile(&self, uid: &str) -> Result<()> {
        self.delete(&format!("/profiles/{}", enc(uid)))
    }

    // ---- functions ----------------------------------------------------------------

    /// The custom sensors that mix temperatures; other kinds are left out.
    pub fn mixed_temps(&self) -> Result<Vec<MixedTemp>> {
        let r: CustomSensorsDto = serde_json::from_str(&self.get_text("/custom-sensors")?)?;
        Ok(r.custom_sensors.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
    }

    /// Every source must have a reading now, or the daemon refuses.
    pub fn create_mixed_temp(&self, m: &MixedTemp) -> Result<()> {
        self.send("POST", "/custom-sensors", Some(serde_json::to_string(m)?)).map(|_| ())
    }

    pub fn update_mixed_temp(&self, m: &MixedTemp) -> Result<()> {
        self.send("PUT", "/custom-sensors", Some(serde_json::to_string(m)?)).map(|_| ())
    }

    /// `GET /functions`.
    pub fn functions(&self) -> Result<Vec<Function>> {
        let r: FunctionsDto = serde_json::from_str(&self.get_text("/functions")?)?;
        Ok(r.functions)
    }

    /// `POST /functions`.
    pub fn create_function(&self, f: &Function) -> Result<()> {
        self.send("POST", "/functions", Some(serde_json::to_string(f)?)).map(|_| ())
    }

    /// `PUT /functions`.
    pub fn update_function(&self, f: &Function) -> Result<()> {
        self.send("PUT", "/functions", Some(serde_json::to_string(f)?)).map(|_| ())
    }

    /// `DELETE /functions/{uid}`.
    pub fn delete_function(&self, uid: &str) -> Result<()> {
        self.delete(&format!("/functions/{}", enc(uid)))
    }
}

fn channel_path(device_uid: &str, channel: &str, action: &str) -> String {
    format!("/devices/{}/settings/{}/{action}", enc(device_uid), enc(channel))
}

fn transport(e: ureq::Error) -> Error {
    Error::Transport(e.to_string())
}

fn status_body(mut resp: ureq::http::Response<ureq::Body>) -> Result<(u16, String)> {
    let status = resp.status().as_u16();
    let body = resp.body_mut().read_to_string().map_err(transport)?;
    Ok((status, body))
}

fn ok_or_status(status: u16, body: String) -> Result<String> {
    if (200..300).contains(&status) { Ok(body) } else { Err(Error::Status { status, body }) }
}

/// Percent-encode a path segment (RFC 3986 unreserved characters stay).
pub(crate) fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn base64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"CCAdmin:coolAdmin"), "Q0NBZG1pbjpjb29sQWRtaW4=");
    }

    #[test]
    fn path_segments_are_encoded() {
        assert_eq!(enc("GPU Temp/1"), "GPU%20Temp%2F1");
        assert_eq!(enc("fan1"), "fan1");
    }
}
