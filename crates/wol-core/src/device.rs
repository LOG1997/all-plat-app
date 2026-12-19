//! The device ledger: the platform-independent data model for a woken device.
//!
//! A [`Device`] is a pure-data record with no behavior tied to any platform.
//! CRUD lives behind the [`Store`] trait (see [`crate::store`]) so that each
//! platform supplies its own persistence (local JSON, `nsh` key-value
//! storage, the backend's file) without the core knowing which.

use crate::ip::Host;
use crate::mac::Mac;

/// A unique, stable identifier for a device. Newly-generated as a
/// `v4`-style random string by the UI; persisted with the record.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(pub String);

impl DeviceId {
    /// Generates a fresh id from `urandom`-quality randomness, or from the
    /// wall clock when the OS source is unavailable (not on any supported
    /// target, but kept fallible-free for wasm).
    pub fn new() -> Self {
        // No dependency on `uuid`: a 16-byte random hex string is plenty for
        // a small local ledger and avoids pulling a crate.
        let mut bytes = [0u8; 16];
        let mut have_random = false;
        #[cfg(not(target_arch = "wasm32"))]
        {
            use std::io::Read;
            if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
                if f.read_exact(&mut bytes).is_ok() {
                    have_random = true;
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = &mut have_random;
        if !have_random {
            // Fallback: mix the monotonic clock and wall clock. Not secure,
            // but unique enough for a device id.
            let seed = time_now_millis();
            bytes[0..8].copy_from_slice(&seed.to_le_bytes());
            let mut x: u64 = seed ^ 0x9E37_79B9_7F4A_7C15;
            for byte in bytes.iter_mut().skip(8) {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                *byte = (x & 0xFF) as u8;
            }
        }
        Self(format_hex(&bytes))
    }
}

impl core::fmt::Display for DeviceId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

fn format_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// How the target's online state is probed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeConfig {
    /// Probe method.
    pub method: ProbeMethod,
    /// For a TCP port probe: the port to try.
    pub port: u16,
    /// For an HTTP probe: the URL to request.
    pub url: String,
    /// How long to wait before declaring the probe timed out, in
    /// milliseconds. A UI cannot block that long: the adapter enforces a
    /// hard ceiling and the caller runs probes asynchronously.
    pub timeout_ms: u64,
}

impl Default for ProbeConfig {
    fn default() -> Self {
        Self {
            method: ProbeMethod::Ping,
            port: 22,
            url: String::new(),
            timeout_ms: 3_000,
        }
    }
}

/// The strategy used to decide whether a device is online.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProbeMethod {
    /// ICMP echo. Note: many hosts and networks drop ICMP, and raw ICMP
    /// sockets need special privilege on Linux/Windows; a port probe is
    /// usually more reliable.
    #[default]
    Ping,
    /// TCP connect to a known-open port (SSH 22, RDP 3389, ...).
    TcpPort,
    /// An HTTP request to a self-hosted endpoint (also the entry point for
    /// the extension interface).
    Http,
    /// No automatic probing; status stays "unknown".
    Manual,
}

/// The observed online state of a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeviceStatus {
    /// Not probed yet, or probing disabled.
    #[default]
    Unknown,
    /// The probe succeeded: the host answered.
    Online,
    /// The probe failed cleanly (refused / unreachable): the host is down.
    Offline,
    /// The probe neither succeeded nor failed within the timeout.
    Timeout,
}

impl DeviceStatus {
    /// The status's label, used by UIs.
    pub fn label(&self) -> &'static str {
        match self {
            DeviceStatus::Unknown => "未知",
            DeviceStatus::Online => "在线",
            DeviceStatus::Offline => "离线",
            DeviceStatus::Timeout => "超时",
        }
    }
}

/// A device in the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: DeviceId,
    /// Human-readable name.
    pub name: String,
    /// The target MAC address (canonical text form).
    pub mac: String,
    /// The target broadcast address or host-with-prefix as the user entered
    /// it. Interpreted by [`crate::ip`].
    pub broadcast_ip: String,
    /// Free-form notes.
    pub notes: String,
    /// Probe settings.
    pub probe: ProbeConfig,
    /// The last known status; not persisted (recomputed on each probe).
    pub status: DeviceStatus,
}

impl Device {
    /// Builds a device from raw fields, validating what it can validate
    /// without touching the platform.
    ///
    /// # Errors
    ///
    /// [`ValidateError`] if the MAC or broadcast IP is invalid.
    pub fn new(
        name: String,
        mac: String,
        broadcast_ip: String,
        notes: String,
        probe: ProbeConfig,
    ) -> Result<Self, ValidateError> {
        let validated = validate_fields(&name, &mac, &broadcast_ip)?;
        Ok(Self {
            id: DeviceId::new(),
            name: validated.name,
            mac: validated.mac,
            broadcast_ip: broadcast_ip.trim().to_owned(),
            notes,
            probe,
            status: DeviceStatus::Unknown,
        })
    }

    /// The parsed [`Mac`], if the stored text is valid.
    pub fn parsed_mac(&self) -> Result<Mac, crate::mac::MacError> {
        Mac::parse(&self.mac)
    }

    /// The parsed [`Host`] (address with optional prefix) for the broadcast
    /// target.
    pub fn parsed_host(&self) -> Result<Host, crate::ip::IpError> {
        crate::ip::Ipv4::parse_host(&self.broadcast_ip)
    }

    /// Resolves the actual broadcast address this device should be woken on.
    pub fn broadcast_address(&self) -> Result<crate::ip::Ipv4, ValidateError> {
        let host = self.parsed_host().map_err(|e| ValidateError::BadIp(e))?;
        Ok(host.broadcast().0)
    }

    /// Replaces the device's editable fields, re-validating them.
    ///
    /// # Errors
    ///
    /// [`ValidateError`] on a bad MAC or IP; the device is left unchanged.
    pub fn update(
        &mut self,
        name: String,
        mac: String,
        broadcast_ip: String,
        notes: String,
        probe: ProbeConfig,
    ) -> Result<(), ValidateError> {
        let validated = validate_fields(&name, &mac, &broadcast_ip)?;
        self.name = validated.name;
        self.mac = validated.mac;
        self.broadcast_ip = broadcast_ip.trim().to_owned();
        self.notes = notes;
        self.probe = probe;
        Ok(())
    }
}

/// A name and MAC/IP already checked for validity.
struct Validated {
    name: String,
    mac: String,
}

fn validate_fields(name: &str, mac: &str, broadcast_ip: &str) -> Result<Validated, ValidateError> {
    if name.trim().is_empty() {
        return Err(ValidateError::EmptyName);
    }
    let mac_parsed = Mac::parse(mac).map_err(ValidateError::BadMac)?;
    if mac_parsed.is_broadcast() || mac_parsed.is_zero() || mac_parsed.is_multicast() {
        return Err(ValidateError::BadMacTarget(mac_parsed));
    }
    let host = crate::ip::Ipv4::parse_host(broadcast_ip).map_err(ValidateError::BadIp)?;
    // Reject 0.0.0.0 and use as a broadcast is nonsensical for WOL.
    if host.ip.octets() == [0, 0, 0, 0] {
        return Err(ValidateError::BadIp(crate::ip::IpError::Malformed));
    }
    Ok(Validated {
        name: name.trim().to_owned(),
        mac: mac_parsed.to_canonical(),
    })
}

/// Errors from validating or editing a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidateError {
    /// The name is empty.
    EmptyName,
    /// The MAC address did not parse.
    BadMac(crate::mac::MacError),
    /// The MAC is not a valid wake target.
    BadMacTarget(Mac),
    /// The broadcast IP did not parse.
    BadIp(crate::ip::IpError),
}

impl core::fmt::Display for ValidateError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ValidateError::EmptyName => f.write_str("设备名不能为空"),
            ValidateError::BadMac(e) => write!(f, "{e}"),
            ValidateError::BadMacTarget(m) => {
                write!(f, "MAC 地址 {} 不能作为唤醒目标", m.to_canonical())
            }
            ValidateError::BadIp(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ValidateError {}

/// A wall-clock millisecond counter for id fallback; native targets use the
/// real clock, wasm a coarse one. (Kept private: only [`DeviceId::new`]
/// uses it.)
pub(crate) fn time_now_millis() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
    #[cfg(target_arch = "wasm32")]
    {
        // No system clock; a monotonic-ish counter suffices for a fallback.
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe() -> ProbeConfig {
        ProbeConfig::default()
    }

    #[test]
    fn creates_and_validates_device() {
        let d = Device::new(
            "NAS".into(),
            "00:11:22:33:44:55".into(),
            "192.168.1.255".into(),
            "".into(),
            probe(),
        )
        .unwrap();
        assert_eq!(d.mac, "00:11:22:33:44:55");
        assert_eq!(d.name, "NAS");
        assert_eq!(d.status, DeviceStatus::Unknown);
        assert!(!d.id.0.is_empty());
    }

    #[test]
    fn rejects_bad_device() {
        assert_eq!(
            Device::new(
                "".into(),
                "00:11:22:33:44:55".into(),
                "1.2.3.4".into(),
                "".into(),
                probe()
            ),
            Err(ValidateError::EmptyName)
        );
        assert!(matches!(
            Device::new(
                "x".into(),
                "nope".into(),
                "1.2.3.4".into(),
                "".into(),
                probe()
            ),
            Err(ValidateError::BadMac(_))
        ));
        assert!(matches!(
            Device::new(
                "x".into(),
                "00:11:22:33:44:55".into(),
                "999.1.1.1".into(),
                "".into(),
                probe()
            ),
            Err(ValidateError::BadIp(_))
        ));
    }

    #[test]
    fn derives_broadcast_from_host_prefix() {
        let mut d = Device::new(
            "NAS".into(),
            "00:11:22:33:44:55".into(),
            "192.168.1.10/24".into(),
            "".into(),
            probe(),
        )
        .unwrap();
        // A host with a prefix resolves to the broadcast address.
        assert_eq!(
            d.broadcast_address().unwrap().to_canonical(),
            "192.168.1.255"
        );
        // An explicit broadcast address stays as-is.
        d.broadcast_ip = "10.0.0.255".into();
        assert_eq!(d.broadcast_address().unwrap().to_canonical(), "10.0.0.255");
    }

    #[test]
    fn update_revalidates() {
        let mut d = Device::new(
            "NAS".into(),
            "00:11:22:33:44:55".into(),
            "192.168.1.255".into(),
            "".into(),
            probe(),
        )
        .unwrap();
        let err = d.update(
            "NAS 2".into(),
            "bad".into(),
            "192.168.1.255".into(),
            "".into(),
            probe(),
        );
        assert!(err.is_err());
        // Name unchanged on failed update.
        assert_eq!(d.name, "NAS");
    }
}
