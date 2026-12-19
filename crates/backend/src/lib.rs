//! `wol-backend`: the companion HTTP proxy that enables the web front-end.
//!
//! Browsers cannot send raw UDP broadcasts (a hard platform limit — no
//! amount of WebSocket or `fetch` changes this), so the web build of the UI
//! POSTs wake requests here and this server performs the actual UDP send on
//! the LAN. It also proxies probes and holds the shared device ledger so the
//! web app has somewhere network-attached to persist it.
//!
//! Endpoints (all JSON bodies, UTF-8):
//!
//! - `POST /wake` — `{"mac":"..","broadcast":"..","port":9}` → sends the
//!   magic packet on the server's LAN. Re-validates inputs.
//! - `GET  /devices` — returns the ledger as a JSON array.
//! - `PUT  /devices` — replaces the whole ledger (the web UI persists via
//!   this).
//! - `POST /probe` — `{"address":"..","method":"..","port":22,"url":"..","timeout_ms":3000}`
//!   → probes a host (TCP or HTTP) and returns its status.
//! - `POST /call` — generic extension-call proxy (reserved).
//!
//! # Security note
//!
//! This server can wake *any* machine on its LAN and holds a device ledger.
//! It listens with no authentication; deploy it only on a trusted network,
//! bind it to a private interface if possible, and put it behind a reverse
//! proxy with auth for anything internet-facing. See the docs on the
//! cross-internet-wake limitations.

mod http;
mod store;

use std::net::TcpListener;
use std::sync::Arc;

use wol_core::device::Device;
use wol_core::probe::{ProbeOutcome, ProbeTransport};
use wol_core::store::Store;

use crate::store::FileStore;

/// The server configuration.
#[derive(Debug, Clone)]
pub struct Config {
    /// The address to bind, e.g. `0.0.0.0`.
    pub bind: String,
    /// The port to listen on.
    pub port: u16,
    /// Where to persist the device ledger (JSON file path).
    pub store_path: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: "0.0.0.0".into(),
            port: 8787,
            store_path: "devices.json".into(),
        }
    }
}

/// Runs the server, blocking until the listener errors (or the process is
/// killed).
pub fn run(config: Config) -> Result<(), String> {
    let listener = TcpListener::bind((config.bind.as_str(), config.port))
        .map_err(|e| format!("绑定 {}:{} 失败: {e}", config.bind, config.port))?;
    log::info!("WOL backend 监听 {}:{}", config.bind, config.port);

    let store = Arc::new(FileStore::new(&config.store_path)?);
    let transport = Arc::new(TcpProbeTransport::default());

    for stream in listener.incoming() {
        let stream = match stream {
            Ok(s) => s,
            Err(e) => {
                log::warn!("接受连接失败: {e}");
                continue;
            }
        };
        let store = Arc::clone(&store);
        let transport = Arc::clone(&transport);
        std::thread::spawn(move || {
            if let Err(e) = http::handle(stream, &*store, &*transport) {
                log::debug!("请求处理失败: {e}");
            }
        });
    }
    Ok(())
}

/// A [`ProbeTransport`] that performs TCP connects and plain HTTP GETs
/// natively (the backend runs on a real OS, so it *can* open sockets the
/// browser cannot).
#[derive(Default)]
pub struct TcpProbeTransport;

impl ProbeTransport for TcpProbeTransport {
    fn probe(
        &self,
        address: &str,
        config: &wol_core::device::ProbeConfig,
    ) -> Result<ProbeOutcome, wol_core::probe::ProbeError> {
        use wol_core::probe::ProbeError;
        let timeout = std::time::Duration::from_millis(config.timeout_ms.max(100).min(60_000));

        match config.method {
            wol_core::device::ProbeMethod::Manual => Ok(ProbeOutcome::Unsupported),
            wol_core::device::ProbeMethod::Ping => {
                // ICMP needs a raw socket (privileges). Fall back to a TCP
                // connect to the configured port as a best-effort stand-in,
                // or report unsupported.
                Err(ProbeError::Unsupported)
            }
            wol_core::device::ProbeMethod::TcpPort => {
                let target = format!("{address}:{}", config.port.max(1));
                match std::net::TcpStream::connect_timeout(
                    &std::net::ToSocketAddrs::to_socket_addrs(&target)
                        .map_err(|e| ProbeError::BadAddress(e.to_string()))?
                        .next()
                        .ok_or_else(|| ProbeError::BadAddress("无法解析地址".into()))?,
                    timeout,
                ) {
                    Ok(_) => Ok(ProbeOutcome::Reached),
                    Err(e) if e.kind() == std::io::ErrorKind::TimedOut
                        || e.kind() == std::io::ErrorKind::WouldBlock =>
                    {
                        Ok(ProbeOutcome::TimedOut)
                    }
                    Err(_) => Ok(ProbeOutcome::Unreached),
                }
            }
            wol_core::device::ProbeMethod::Http => {
                if config.url.is_empty() {
                    return Err(ProbeError::BadConfig("HTTP 探测缺少 URL".into()));
                }
                // A minimal HTTP GET with the configured timeout.
                match http::get_with_timeout(&config.url, timeout) {
                    Ok(true) => Ok(ProbeOutcome::Reached),
                    Ok(false) => Ok(ProbeOutcome::TimedOut),
                    Err(_) => Ok(ProbeOutcome::Unreached),
                }
            }
        }
    }
}

/// Re-exported for the `store` module and tests.
pub(crate) fn ledger(store: &dyn Store) -> Vec<Device> {
    store
        .load_all()
        .map(|m| m.into_values().collect())
        .unwrap_or_default()
}
