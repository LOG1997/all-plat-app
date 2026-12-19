//! The platform adapter: binds the framework-free [`wol_core`] and
//! [`wol_net`] crates to the nsh engine.
//!
//! This is the *only* place in the UI crate that touches nsh's platform
//! services (`nsh` key-value storage for persistence, the engine's `fetch`
//! for the web backend proxy, the platform name). Everything else in the UI
//! works against the core's abstract types.
//!
//! # Responsibilities
//!
//! - **Persist** the device ledger into nsh's [`storage`] (a single JSON
//!   document under one key). On the web, the backend also holds a ledger;
//!   this app keeps its own copy locally in the browser's storage.
//! - **Wake**: on native targets call [`wol_net::wake`] directly (native UDP
//!   broadcast); on the web, POST to the configured backend proxy via the
//!   engine's `fetch` (the browser cannot send raw UDP — a hard limit).
//! - **Probe**: a best-effort TCP connect on native; on the web, POST to the
//!   backend's `/probe` endpoint.

use nsh_core::prelude::*;
use nsh_core::storage::Storage;

use wol_core::device::{Device, DeviceStatus};
use wol_core::store::{Store, StoreError};

/// The key under which the whole ledger is stored as one JSON array.
const LEDGER_KEY: &str = "wol.ledger.v1";

/// The backend proxy base URL for web builds (and optional desktop routing).
/// Configured at build/packaging time; see the docs and `scripts/`.
const DEFAULT_PROXY_URL: &str = "";

/// The nsh-backed [`Store`]: a single JSON document in key-value storage.
pub struct NshStore;

impl Store for NshStore {
    fn load_all(&self) -> Result<std::collections::BTreeMap<wol_core::device::DeviceId, Device>, StoreError> {
        match Storage::get_item(LEDGER_KEY) {
            Some(text) => {
                let devices = wol_core::store::json::parse(&text).map_err(|e| {
                    StoreError::Corrupt(e.to_string())
                })?;
                Ok(devices.into_iter().map(|d| (d.id.clone(), d)).collect())
            }
            None => Ok(Default::default()),
        }
    }

    fn save(&self, device: &Device) -> Result<(), StoreError> {
        let mut map = self.load_all()?;
        map.insert(device.id.clone(), device.clone());
        self.persist(map.into_values().collect())
    }

    fn remove(&self, id: &wol_core::device::DeviceId) -> Result<(), StoreError> {
        let mut map = self.load_all()?;
        map.remove(id);
        self.persist(map.into_values().collect())
    }

    fn save_all(&self, devices: &[Device]) -> Result<(), StoreError> {
        self.persist(devices.to_vec())
    }
}

impl NshStore {
    fn persist(&self, devices: Vec<Device>) -> Result<(), StoreError> {
        let text = wol_core::store::json::serialize(&devices);
        Storage::set_item(LEDGER_KEY, text).map_err(|e| {
            StoreError::Write(format!("存储配额不足或写入被拒绝: {e:?}"))
        })
    }
}

/// Whether the current target is the web (wasm), where raw UDP is forbidden.
pub fn is_web() -> bool {
    cfg!(target_arch = "wasm32")
}

/// The platform name for display and diagnostics.
pub fn platform_name() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        "linux"
    }
    #[cfg(target_os = "windows")]
    {
        "windows"
    }
    #[cfg(target_os = "macos")]
    {
        "macos"
    }
    #[cfg(target_os = "android")]
    {
        "android"
    }
    #[cfg(target_arch = "wasm32")]
    {
        "web"
    }
}

/// Wakes `device`, choosing native UDP or the backend proxy by platform.
///
/// On the web this performs an async `fetch`; on native targets it sends
/// synchronously (a UDP send is non-blocking and fast). Returns a
/// human-readable outcome or an error message.
pub async fn wake_device(device: &Device) -> Result<String, String> {
    if is_web() {
        wake_via_backend(device).await
    } else {
        // Native: build and send directly.
        match wol_net::wake(&device.mac, &device.broadcast_ip, None) {
            Ok(result) => Ok(format!(
                "已发送唤醒包到 {}（{} 字节）",
                result.broadcast, result.bytes_sent
            )),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// POSTs a wake request to the backend proxy (web builds).
async fn wake_via_backend(device: &Device) -> Result<String, String> {
    let base = proxy_url()?;
    let packet = wol_core::mac::MagicPacket::for_address(&device.mac)
        .map_err(|e| e.to_string())?;
    let host = wol_core::ip::Ipv4::parse_host(&device.broadcast_ip)
        .map_err(|e| e.to_string())?;
    let (broadcast, _) = host.broadcast();
    let body = wol_net::proxy::wake_request_json(&packet, &broadcast.to_canonical());

    let response = fetch(
        nsh_core::platform::HttpRequest::post(format!("{}/wake", base.trim_end_matches('/')), body)
            .header("content-type", "application/json"),
    )
    .await
    .map_err(|e| format!("无法连接后端代理: {e}"))?;

    if response.ok() {
        Ok(format!("已通过后端代理发送唤醒包到 {}", broadcast))
    } else {
        Err(format!("后端代理返回错误 ({}): {}", response.status(), response.text()))
    }
}

/// Probes `device`, choosing a native TCP connect or the backend proxy.
pub async fn probe_device(device: &Device) -> Result<DeviceStatus, String> {
    if device.probe.method == wol_core::device::ProbeMethod::Manual {
        return Ok(DeviceStatus::Unknown);
    }
    if is_web() {
        return probe_via_backend(device).await;
    }

    // Native best-effort: a TCP connect with the configured timeout. ICMP
    // (raw socket) needs privilege; see the docs — we fall back to TCP.
    #[cfg(not(target_arch = "wasm32"))]
    {
        return probe_native(device).await;
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = device;
        return Ok(DeviceStatus::Unknown);
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn probe_native(device: &Device) -> Result<DeviceStatus, String> {
    use wol_core::device::ProbeMethod;
    let host = wol_core::ip::Ipv4::parse_host(&device.broadcast_ip).map_err(|e| e.to_string())?;
    let host_ip = host.ip.to_canonical();
    if host_ip.ends_with(".255") || host_ip == "255.255.255.255" {
        return Ok(DeviceStatus::Unknown); // can't probe a broadcast address
    }

    let target = match device.probe.method {
        ProbeMethod::TcpPort => format!("{host_ip}:{}", device.probe.port.max(1)),
        ProbeMethod::Http => {
            // HTTP probing on native is out of scope for now; treat as TCP
            // to the configured port.
            format!("{host_ip}:{}", device.probe.port.max(1))
        }
        ProbeMethod::Ping | ProbeMethod::Manual => {
            // ICMP (ping) needs a raw socket with `CAP_NET_RAW`/admin; the
            // docs explain. We decline rather than silently mis-report.
            return Ok(DeviceStatus::Unknown);
        }
    };
    let timeout = std::time::Duration::from_millis(device.probe.timeout_ms.max(100).min(60_000));

    // Resolve and connect on a background thread so the UI never stalls.
    let outcome = crate::blocking::run_blocking(move || {
        let addr = match std::net::ToSocketAddrs::to_socket_addrs(&target) {
            Ok(mut it) => it.next(),
            Err(_) => None,
        };
        let Some(addr) = addr else {
            return ProbeNative::BadAddress;
        };
        match std::net::TcpStream::connect_timeout(&addr, timeout) {
            Ok(_) => ProbeNative::Online,
            Err(e)
                if e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::WouldBlock =>
            {
                ProbeNative::Timeout
            }
            Err(_) => ProbeNative::Offline,
        }
    })
    .await;

    Ok(match outcome {
        ProbeNative::Online => DeviceStatus::Online,
        ProbeNative::Timeout => DeviceStatus::Timeout,
        ProbeNative::Offline => DeviceStatus::Offline,
        ProbeNative::BadAddress => DeviceStatus::Unknown,
    })
}

#[cfg(not(target_arch = "wasm32"))]
enum ProbeNative {
    Online,
    Offline,
    Timeout,
    BadAddress,
}

async fn probe_via_backend(device: &Device) -> Result<DeviceStatus, String> {
    let base = proxy_url()?;
    let host = wol_core::ip::Ipv4::parse_host(&device.broadcast_ip).map_err(|e| e.to_string())?;
    let host_ip = host.ip.to_canonical();

    let body = format!(
        concat!(
            "{{\"address\":{},\"method\":{},\"port\":{},\"url\":{},\"timeout_ms\":{}}}"
        ),
        json_str(&host_ip),
        json_str(match device.probe.method {
            wol_core::device::ProbeMethod::Ping => "ping",
            wol_core::device::ProbeMethod::TcpPort => "tcp",
            wol_core::device::ProbeMethod::Http => "http",
            wol_core::device::ProbeMethod::Manual => "manual",
        }),
        device.probe.port,
        json_str(&device.probe.url),
        device.probe.timeout_ms,
    );

    let response = fetch(
        nsh_core::platform::HttpRequest::post(format!("{}/probe", base.trim_end_matches('/')), body)
            .header("content-type", "application/json"),
    )
    .await
    .map_err(|e| format!("无法连接后端代理: {e}"))?;

    if !response.ok() {
        return Err(format!("后端代理返回错误 ({}): {}", response.status(), response.text()));
    }
    let text = response.text();
    match text.as_str() {
        t if t.contains("\"online\"") => Ok(DeviceStatus::Online),
        t if t.contains("\"offline\"") => Ok(DeviceStatus::Offline),
        t if t.contains("\"timeout\"") => Ok(DeviceStatus::Timeout),
        _ => Ok(DeviceStatus::Unknown),
    }
}

fn json_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The backend proxy base URL, from the configured value or user setting.
fn proxy_url() -> Result<String, String> {
    let configured = Storage::get_item("wol.proxy_url")
        .filter(|s| !s.is_empty())
        .or_else(|| {
            if DEFAULT_PROXY_URL.is_empty() {
                None
            } else {
                Some(DEFAULT_PROXY_URL.to_owned())
            }
        });
    configured.ok_or_else(|| {
        "未配置后端代理地址（Web 端无法直接发送 UDP 广播，请在设置中填写后端地址）".to_owned()
    })
}

/// Sets the backend proxy URL (used by the web UI's settings).
pub fn set_proxy_url(url: &str) {
    let _ = Storage::set_item("wol.proxy_url", url);
}

/// Reads the configured proxy URL (empty when unset).
pub fn get_proxy_url() -> String {
    Storage::get_item("wol.proxy_url").unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_name_is_known() {
        assert!(["linux", "windows", "macos", "android", "web"].contains(&platform_name()));
    }

    #[test]
    fn json_str_escapes() {
        assert_eq!(json_str("abc"), "\"abc\"");
        assert_eq!(json_str("a\"b"), "\"a\\\"b\"");
    }
}
