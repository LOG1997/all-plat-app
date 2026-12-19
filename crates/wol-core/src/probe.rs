//! Online-status probing, abstracted away from the transport.
//!
//! The core defines *what* a probe is and *how to interpret its outcome*;
//! the platform supplies the actual I/O through [`ProbeTransport`]. This
//! keeps scheduling and result-classification logic testable and shared
//! across every platform, while the network primitives (ICMP, TCP, HTTP)
//! live in the adapter.
//!
//! # Platform notes
//!
//! - **ICMP (`ping`)** needs a raw socket (`SOCK_RAW`, `IPPROTO_ICMP`), which
//!   on Linux requires `CAP_NET_RAW` (often root) and on Windows requires
//!   an administrator token (or an ICMP API the adapter may prefer). A TCP
//!   port probe avoids these privileges and is usually more reliable.
//! - **TCP port** needs only an ordinary socket.
//! - **HTTP** needs an outbound TCP connection to the target's self-hosted
//!   service; this is also the extension interface's transport.

use crate::device::{DeviceStatus, ProbeConfig, ProbeMethod};

/// The outcome of a single probe attempt, before classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// The target answered.
    Reached,
    /// The target refused or was unreachable (a clean failure).
    Unreached,
    /// Neither an answer nor a clean failure arrived before the deadline.
    TimedOut,
    /// The probe method is not supported by this platform (e.g. ICMP on a
    /// wasm web front-end).
    Unsupported,
}

impl ProbeOutcome {
    /// Maps an outcome to the stored [`DeviceStatus`].
    pub fn status(self) -> DeviceStatus {
        match self {
            ProbeOutcome::Reached => DeviceStatus::Online,
            ProbeOutcome::Unreached => DeviceStatus::Offline,
            ProbeOutcome::TimedOut => DeviceStatus::Timeout,
            ProbeOutcome::Unsupported => DeviceStatus::Unknown,
        }
    }
}

/// The platform's probe I/O. Each method returns the raw [`ProbeOutcome`];
/// the caller is responsible for running it within the configured timeout
/// (the transport holds the deadline internally and must not block forever).
pub trait ProbeTransport: Send + Sync {
    /// Probes `address` per `config` and returns the raw outcome.
    ///
    /// `address` is an IPv4 dotted-quad (the host's own address, *not* the
    /// broadcast address). `config` carries the method, port/URL and the
    /// timeout. Implementations must respect `config.timeout_ms` as an
    /// upper bound and return [`ProbeOutcome::TimedOut`] past it.
    fn probe(
        &self,
        address: &str,
        config: &ProbeConfig,
    ) -> Result<ProbeOutcome, ProbeError>;
}

/// Errors the transport reports (as opposed to the probe's own outcome).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeError {
    /// The host address is not valid.
    BadAddress(String),
    /// The method/payload is misconfigured (e.g. HTTP probe without a URL).
    BadConfig(String),
    /// The platform has no transport for this method.
    Unsupported,
    /// An OS-level failure.
    Io(String),
}

impl core::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ProbeError::BadAddress(m) => write!(f, "探测地址无效：{m}"),
            ProbeError::BadConfig(m) => write!(f, "探测配置无效：{m}"),
            ProbeError::Unsupported => f.write_str("当前平台不支持该探测方式"),
            ProbeError::Io(m) => write!(f, "探测失败：{m}"),
        }
    }
}

impl std::error::Error for ProbeError {}

/// The classifiable result of probing one device: status plus a
/// human-readable detail for logs and the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeReport {
    pub status: DeviceStatus,
    /// A short, user-safe detail ("连接被拒绝", "3 秒内无响应").
    pub detail: String,
}

impl ProbeReport {
    fn new(outcome: ProbeOutcome, method: ProbeMethod) -> Self {
        let (status, detail) = match outcome {
            ProbeOutcome::Reached => (DeviceStatus::Online, "有响应".to_owned()),
            ProbeOutcome::Unreached => (
                DeviceStatus::Offline,
                match method {
                    ProbeMethod::TcpPort => "连接被拒绝或不可达".to_owned(),
                    ProbeMethod::Http => "HTTP 请求失败".to_owned(),
                    _ => "无响应".to_owned(),
                },
            ),
            ProbeOutcome::TimedOut => (DeviceStatus::Timeout, "探测超时".to_owned()),
            ProbeOutcome::Unsupported => (DeviceStatus::Unknown, "探测方式不可用".to_owned()),
        };
        Self { status, detail }
    }
}

/// Probes one device using `transport` and classifies the outcome into a
/// [`ProbeReport`].
///
/// For a `Manual` probe method this returns `Unknown` without touching the
/// transport. For a device whose broadcast IP is the *host* address (with a
/// prefix) the host part is used as the probe target; an explicit broadcast
/// address is not a valid probe target and yields `Unknown`.
pub fn probe_device(
    transport: &dyn ProbeTransport,
    address: &str,
    config: &ProbeConfig,
) -> ProbeReport {
    if config.method == ProbeMethod::Manual {
        return ProbeReport::new(ProbeOutcome::Unsupported, ProbeMethod::Manual);
    }
    // Resolve the host address from a possible "host/prefix" or broadcast
    // string: strip a CIDR prefix, and refuse a pure broadcast address (we
    // cannot meaningfully "probe" a subnet's broadcast).
    let host = match crate::ip::Ipv4::parse_host(address) {
        Ok(host) => host,
        Err(_) => {
            return ProbeReport {
                status: DeviceStatus::Unknown,
                detail: format!("探测地址无效：{address}"),
            }
        }
    };
    let host_ip = host.ip.to_canonical();
    if host_ip.ends_with(".255") || host_ip == "255.255.255.255" {
        // A broadcast address can't be a probe target.
        return ProbeReport {
            status: DeviceStatus::Unknown,
            detail: "广播地址不能作为探测目标".to_owned(),
        };
    }
    match transport.probe(&host_ip, config) {
        Ok(outcome) => ProbeReport::new(outcome, config.method),
        Err(ProbeError::Unsupported) => ProbeReport::new(ProbeOutcome::Unsupported, config.method),
        Err(ProbeError::BadAddress(m)) | Err(ProbeError::BadConfig(m)) => ProbeReport {
            status: DeviceStatus::Unknown,
            detail: m,
        },
        Err(ProbeError::Io(m)) => ProbeReport {
            status: DeviceStatus::Unknown,
            detail: m,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeTransport;
    impl ProbeTransport for FakeTransport {
        fn probe(
            &self,
            _address: &str,
            config: &ProbeConfig,
        ) -> Result<ProbeOutcome, ProbeError> {
            if config.method == ProbeMethod::Http && config.url.is_empty() {
                return Err(ProbeError::BadConfig("no url".into()));
            }
            Ok(ProbeOutcome::Reached)
        }
    }

    #[test]
    fn manual_probe_is_unknown_without_io() {
        let cfg = ProbeConfig {
            method: ProbeMethod::Manual,
            ..Default::default()
        };
        let report = probe_device(&FakeTransport, "192.168.1.10", &cfg);
        assert_eq!(report.status, DeviceStatus::Unknown);
    }

    #[test]
    fn reaches_online_host() {
        let cfg = ProbeConfig::default();
        let report = probe_device(&FakeTransport, "192.168.1.10", &cfg);
        assert_eq!(report.status, DeviceStatus::Online);
    }

    #[test]
    fn strips_prefix() {
        let cfg = ProbeConfig::default();
        let report = probe_device(&FakeTransport, "192.168.1.10/24", &cfg);
        assert_eq!(report.status, DeviceStatus::Online);
    }

    #[test]
    fn refuses_broadcast_target() {
        let cfg = ProbeConfig::default();
        let report = probe_device(&FakeTransport, "192.168.1.255", &cfg);
        assert_eq!(report.status, DeviceStatus::Unknown);
    }

    #[test]
    fn bad_http_config_is_unknown() {
        let cfg = ProbeConfig {
            method: ProbeMethod::Http,
            url: String::new(),
            ..Default::default()
        };
        let report = probe_device(&FakeTransport, "192.168.1.10", &cfg);
        assert_eq!(report.status, DeviceStatus::Unknown);
    }

    #[test]
    fn outcome_classification() {
        assert_eq!(ProbeOutcome::Reached.status(), DeviceStatus::Online);
        assert_eq!(ProbeOutcome::Unreached.status(), DeviceStatus::Offline);
        assert_eq!(ProbeOutcome::TimedOut.status(), DeviceStatus::Timeout);
        assert_eq!(ProbeOutcome::Unsupported.status(), DeviceStatus::Unknown);
    }
}
