//! The `#[module]` exported to TSX: a programmatic API over the device
//! ledger, the wake action and the reserved extension call interface.
//!
//! This is the *extension interface* the docs describe: a stable set of
//! functions any TSX screen (or a future self-hosted agent integration) can
//! call without reaching into the UI's internals. It mirrors the same
//! validated core types, so the same MAC/IP checks apply whether the caller
//! is the Rust UI or a TSX module.

use nsh_core::element::JsError;
use nsh_core::prelude::*;

use wol_core::device::{Device, ProbeConfig, ProbeMethod};
use wol_core::ext::CallRequest;
use wol_core::store::Store;

/// The app's functions for TSX (`my-app/native` exports `Wol`).
#[module]
pub struct Wol;

/// A device as seen from TSX, as a plain serializable object.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct WolDevice {
    pub id: String,
    pub name: String,
    pub mac: String,
    pub broadcast_ip: String,
    pub notes: String,
    pub status: String,
    pub probe_method: String,
    pub probe_port: u16,
}

/// A response from an extension call, as seen from TSX.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct WolCallResponse {
    pub request_id: String,
    pub ok: bool,
    pub message: String,
}

impl From<&Device> for WolDevice {
    fn from(d: &Device) -> Self {
        Self {
            id: d.id.0.clone(),
            name: d.name.clone(),
            mac: d.mac.clone(),
            broadcast_ip: d.broadcast_ip.clone(),
            notes: d.notes.clone(),
            status: status_name(d.status),
            probe_method: method_name(d.probe.method),
            probe_port: d.probe.port,
        }
    }
}

fn status_name(s: wol_core::device::DeviceStatus) -> String {
    match s {
        wol_core::device::DeviceStatus::Unknown => "unknown".into(),
        wol_core::device::DeviceStatus::Online => "online".into(),
        wol_core::device::DeviceStatus::Offline => "offline".into(),
        wol_core::device::DeviceStatus::Timeout => "timeout".into(),
    }
}

fn method_name(m: ProbeMethod) -> String {
    match m {
        ProbeMethod::Ping => "ping".into(),
        ProbeMethod::TcpPort => "tcp".into(),
        ProbeMethod::Http => "http".into(),
        ProbeMethod::Manual => "manual".into(),
    }
}

#[module]
impl Wol {
    /// Lists every device in the ledger.
    pub fn list() -> Result<Vec<WolDevice>, JsError> {
        let store = crate::adapter::NshStore;
        let devices = store
            .load_all()
            .map_err(|e| JsError::Error(e.to_string()))?;
        Ok(devices.values().map(WolDevice::from).collect())
    }

    /// Adds a device, validating its MAC and broadcast IP.
    pub fn add(
        name: String,
        mac: String,
        broadcast_ip: String,
        notes: Option<String>,
        probe_method: Option<String>,
        probe_port: Option<u16>,
    ) -> Result<WolDevice, JsError> {
        let device = Device::new(
            name,
            mac,
            broadcast_ip,
            notes.unwrap_or_default(),
            ProbeConfig {
                method: parse_method(probe_method.as_deref()),
                port: probe_port.unwrap_or(22),
                ..Default::default()
            },
        )
        .map_err(|e| JsError::Error(e.to_string()))?;

        let store = crate::adapter::NshStore;
        store.save(&device).map_err(|e| JsError::Error(e.to_string()))?;
        Ok(WolDevice::from(&device))
    }

    /// Removes a device by id.
    pub fn remove(id: String) -> Result<(), JsError> {
        let store = crate::adapter::NshStore;
        store
            .remove(&wol_core::device::DeviceId(id))
            .map_err(|e| JsError::Error(e.to_string()))
    }

    /// Wakes a device by id (native UDP, or via the backend proxy on web).
    pub async fn wake(id: String) -> Result<String, JsError> {
        let device = find_device(&id)?.ok_or_else(|| JsError::Error("设备不存在".into()))?;
        crate::adapter::wake_device(&device)
            .await
            .map_err(JsError::Error)
    }

    /// Probes a device by id and returns its status.
    pub async fn probe(id: String) -> Result<String, JsError> {
        let device = find_device(&id)?.ok_or_else(|| JsError::Error("设备不存在".into()))?;
        let status = crate::adapter::probe_device(&device)
            .await
            .map_err(JsError::Error)?;
        Ok(status_name(status))
    }

    /// Performs an extension call against a target host's self-hosted
    /// service (reserved; see the docs).
    pub async fn call(
        host: String,
        port: u16,
        method: String,
        params: Option<String>,
    ) -> Result<WolCallResponse, JsError> {
        let _request = CallRequest {
            method,
            params: params.unwrap_or_else(|| "null".into()),
            request_id: crate::wol::new_request_id(),
        };
        // The core validates the request shape; the transport is supplied by
        // the platform adapter. Reserved until an agent exists.
        let _ = (host, port);
        Err(JsError::Error(
            "扩展调用接口已预留，等待目标主机上的自建服务".into(),
        ))
    }

    /// Sets the backend proxy URL (web builds).
    pub fn set_proxy(url: String) {
        crate::adapter::set_proxy_url(&url);
    }

    /// The backend proxy URL, or `""` when unset.
    pub fn proxy() -> String {
        crate::adapter::get_proxy_url()
    }

    /// The platform name (`"web"`, `"linux"`, `"windows"`, `"android"`, ...).
    pub fn platform() -> String {
        crate::adapter::platform_name().to_owned()
    }
}

fn parse_method(s: Option<&str>) -> ProbeMethod {
    match s {
        Some("ping") => ProbeMethod::Ping,
        Some("http") => ProbeMethod::Http,
        Some("manual") => ProbeMethod::Manual,
        _ => ProbeMethod::TcpPort,
    }
}

fn find_device(id: &str) -> Result<Option<Device>, JsError> {
    let store = crate::adapter::NshStore;
    let map = store.load_all().map_err(|e| JsError::Error(e.to_string()))?;
    Ok(map.get(&wol_core::device::DeviceId(id.to_owned())).cloned())
}
