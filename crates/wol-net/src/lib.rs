//! `wol-net`: the platform adapter connecting the core's pure logic to real
//! network I/O.
//!
//! Split by platform:
//!
//! - [`native`] (`target_os = linux/windows/android/macos`): a `std::net`
//!   [`UdpSocket`] with `SO_BROADCAST` sends the magic packet directly.
//! - [`proxy`]: builds the JSON request the companion HTTP backend expects.
//!   On the web (`target_arch = wasm32`) the browser forbids raw UDP
//!   broadcast (a hard platform constraint), so the front-end POSTs this
//!   request to the backend; the actual HTTP transport is supplied by the
//!   caller through [`ProxyClient`], keeping this crate free of any
//!   HTTP-client or UI dependency.
//!
//! Both paths go through one entry point: [`wake`]. Callers that may run on
//! the web supply a [`ProxyClient`] (the nsh UI uses the engine's `fetch`;
//! the `backend` binary serves the other end).

use wol_core::ip::Ipv4;
use wol_core::mac::{BuildError, MagicPacket};

#[cfg(not(target_arch = "wasm32"))]
pub mod native;
pub mod proxy;

/// The result of one wake attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakeResult {
    /// The target MAC (canonical form).
    pub mac: String,
    /// The broadcast address the packet went to.
    pub broadcast: String,
    /// Bytes sent (102 for a native send).
    pub bytes_sent: usize,
}

/// Errors from sending a wake packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WakeError {
    /// The MAC was invalid or not a valid wake target.
    BadMac(BuildError),
    /// The broadcast IP was invalid.
    BadAddress(wol_core::ip::IpError),
    /// The platform has no raw UDP and no proxy client was supplied.
    NoRawUdp,
    /// The proxy (web backend) reported an error.
    Proxy(String),
    /// An OS-level send failure.
    Io(String),
}

impl core::fmt::Display for WakeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            WakeError::BadMac(e) => write!(f, "{e}"),
            WakeError::BadAddress(e) => write!(f, "{e}"),
            WakeError::NoRawUdp => f.write_str(
                "该平台不允许直接发送 UDP 广播（如浏览器），必须通过后端代理",
            ),
            WakeError::Proxy(m) => write!(f, "后端代理唤醒失败：{m}"),
            WakeError::Io(m) => write!(f, "发送唤醒包失败：{m}"),
        }
    }
}

impl std::error::Error for WakeError {}

/// The HTTP transport a web (or proxy-routing) caller supplies to reach the
/// companion backend's `/wake` endpoint.
///
/// Implementations must be `Send + Sync`; the nsh UI supplies one that calls
/// the engine's `fetch`, the backend is the server (and tests use a trivial
/// implementation).
pub trait ProxyClient: Send + Sync {
    /// POSTs `body` (a JSON wake request) to `url` and returns the response
    /// body. An `Err` is a transport failure (offline, refused, HTTP not-ok).
    fn post(&self, url: &str, body: &str) -> Result<String, String>;
}

/// Sends a magic packet for `mac` to `broadcast_ip`.
///
/// On native targets the packet is sent directly. On wasm (or whenever
/// `proxy` is `Some`), the request is POSTed to the backend proxy instead;
/// without a proxy on a no-raw-UDP platform this returns
/// [`WakeError::NoRawUdp`].
///
/// `broadcast_ip` may be a broadcast address (`192.168.1.255`) or a
/// host-with-prefix (`192.168.1.10/24`) that resolves to one.
///
/// # Errors
///
/// [`WakeError`].
pub fn wake(
    mac: &str,
    broadcast_ip: &str,
    proxy: Option<(&dyn ProxyClient, &str)>,
) -> Result<WakeResult, WakeError> {
    let packet = MagicPacket::for_address(mac).map_err(WakeError::BadMac)?;
    let host = Ipv4::parse_host(broadcast_ip).map_err(WakeError::BadAddress)?;
    let (broadcast, _prefix) = host.broadcast();
    let broadcast = broadcast.to_canonical();

    #[cfg(target_arch = "wasm32")]
    let can_raw_udp = false;
    #[cfg(not(target_arch = "wasm32"))]
    let can_raw_udp = true;

    if let Some((client, base_url)) = proxy {
        let body = proxy::wake_request_json(&packet, &broadcast);
        let url = format!("{}/wake", base_url.trim_end_matches('/'));
        let _response = client.post(&url, &body).map_err(WakeError::Proxy)?;
        return Ok(WakeResult {
            mac: proxy::packet_mac(&packet),
            broadcast,
            bytes_sent: packet.payload().len(),
        });
    }

    if !can_raw_udp {
        return Err(WakeError::NoRawUdp);
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        native::send(&packet, &broadcast)
    }
    #[cfg(target_arch = "wasm32")]
    {
        // Unreachable: `can_raw_udp` is false on wasm, so we returned above.
        let _ = (&packet, &broadcast);
        Err(WakeError::NoRawUdp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_mac() {
        assert!(matches!(
            wake("nope", "255.255.255.255", None),
            Err(WakeError::BadMac(_))
        ));
    }

    #[test]
    fn rejects_bad_ip() {
        assert!(matches!(
            wake("00:11:22:33:44:55", "999.1.1.1", None),
            Err(WakeError::BadAddress(_))
        ));
    }

    #[test]
    fn rejects_broadcast_target() {
        assert!(matches!(
            wake("ff:ff:ff:ff:ff:ff", "255.255.255.255", None),
            Err(WakeError::BadMac(_))
        ));
    }

    struct FakeProxy;
    impl ProxyClient for FakeProxy {
        fn post(&self, _url: &str, body: &str) -> Result<String, String> {
            assert!(body.contains("\"mac\""));
            Ok("{\"ok\":true}".into())
        }
    }

    #[test]
    fn routes_through_proxy_when_supplied() {
        let r = wake(
            "00:11:22:33:44:55",
            "192.168.1.255",
            Some((&FakeProxy, "http://localhost:8080")),
        )
        .unwrap();
        assert_eq!(r.mac, "00:11:22:33:44:55");
        assert_eq!(r.broadcast, "192.168.1.255");
    }
}
