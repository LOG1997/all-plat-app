//! IPv4 validation and subnet/broadcast math.
//!
//! Wake-on-LAN sends to the *directed broadcast* address of the target's
//! subnet (e.g. `192.168.1.255` for a `/24`). If the user supplies only an
//! IP (with or without a CIDR prefix) we derive the broadcast address from
//! the subnet mask; otherwise they may supply the broadcast address
//! directly.

use core::fmt;

/// A validated IPv4 address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Ipv4([u8; 4]);

/// Errors from parsing an IPv4 address or subnet specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpError {
    /// Empty input.
    Empty,
    /// The address is not a valid dotted-quad.
    Malformed,
    /// The address has more than 4 octets (IPv6 is not supported for WOL
    /// broadcast).
    WrongFamily,
    /// The CIDR prefix is not a number in `0..=32`.
    BadPrefix,
    /// The CIDR prefix is outside `0..=32`.
    PrefixRange,
    /// The subnet mask is not a contiguous set of `1` bits followed by `0`s
    /// (a dotted-quad mask must be a valid prefix).
    NonContiguousMask,
}

impl fmt::Display for IpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            IpError::Empty => "IP 地址为空",
            IpError::Malformed => "IP 地址不是合法的点分十进制（如 192.168.1.10）",
            IpError::WrongFamily => "仅支持 IPv4 地址（WOL 依赖 IPv4 广播）",
            IpError::BadPrefix => "子网前缀必须是数字",
            IpError::PrefixRange => "子网前缀必须在 0 到 32 之间",
            IpError::NonContiguousMask => "子网掩码必须是连续的前缀（如 255.255.255.0）",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for IpError {}

impl Ipv4 {
    /// Parses a dotted-quad IPv4 address.
    ///
    /// # Errors
    ///
    /// [`IpError::Empty`], [`IpError::Malformed`] or [`IpError::WrongFamily`].
    pub fn parse(input: &str) -> Result<Self, IpError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(IpError::Empty);
        }
        // Reject IPv6 (colons).
        if trimmed.contains(':') {
            return Err(IpError::WrongFamily);
        }
        let parts: Vec<&str> = trimmed.split('.').collect();
        if parts.len() != 4 {
            return Err(IpError::Malformed);
        }
        let mut octets = [0u8; 4];
        for (i, part) in parts.iter().enumerate() {
            if part.is_empty() {
                return Err(IpError::Malformed);
            }
            let value = part.parse::<u8>().map_err(|_| IpError::Malformed)?;
            octets[i] = value;
        }
        Ok(Self(octets))
    }

    /// Parses a host IP with an optional `/prefix` suffix, e.g.
    /// `192.168.1.10/24`. When no prefix is given it returns
    /// [`Host::host_only`].
    ///
    /// # Errors
    ///
    /// [`IpError`] for a bad address or prefix.
    pub fn parse_host(input: &str) -> Result<Host, IpError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(IpError::Empty);
        }
        if let Some((addr, prefix)) = trimmed.split_once('/') {
            let ip = Self::parse(addr)?;
            // The prefix must be all digits (no stray '/24/25' or 'x').
            if prefix.is_empty() || !prefix.bytes().all(|b| b.is_ascii_digit()) {
                return Err(IpError::BadPrefix);
            }
            // Parse wide enough to distinguish "999" (out of range) from
            // "33" (in range but > 32).
            let value: u32 = prefix.parse().map_err(|_| IpError::BadPrefix)?;
            if value > 32 {
                return Err(IpError::PrefixRange);
            }
            Ok(Host {
                ip,
                prefix: Some(value as u8),
            })
        } else {
            Ok(Host {
                ip: Self::parse(trimmed)?,
                prefix: None,
            })
        }
    }

    /// The four octets.
    pub fn octets(&self) -> [u8; 4] {
        self.0
    }

    /// The address as a `u32` in network byte order (big-endian).
    pub fn as_u32(&self) -> u32 {
        u32::from_be_bytes(self.0)
    }

    /// The canonical dotted-quad text form.
    pub fn to_canonical(&self) -> String {
        format!("{}.{}.{}.{}", self.0[0], self.0[1], self.0[2], self.0[3])
    }

    /// `true` for the limited broadcast address `255.255.255.255`.
    pub fn is_limited_broadcast(&self) -> bool {
        self.0 == [255, 255, 255, 255]
    }

    /// The subnet mask for a prefix length.
    pub fn mask_for_prefix(prefix: u8) -> u32 {
        if prefix == 0 {
            0
        } else {
            u32::MAX << (32 - prefix)
        }
    }

    /// The broadcast address of `self` under `prefix` (host bits set to 1).
    pub fn broadcast(&self, prefix: u8) -> Self {
        let host = u32::from_be_bytes(self.0);
        let mask = Self::mask_for_prefix(prefix);
        Self((host | !mask).to_be_bytes())
    }

    /// Converts a dotted-quad subnet mask to a prefix length, or
    /// [`IpError::NonContiguousMask`] if the mask is not a valid prefix.
    pub fn mask_to_prefix(mask: &Ipv4) -> Result<u8, IpError> {
        let value = mask.as_u32();
        let leading = value.leading_ones() as u8;
        // A valid prefix mask has all 1s, then all 0s. Check the rest are
        // zero; the shift is only valid when `leading < 32`.
        let rest_ok = if leading >= 32 {
            true
        } else {
            (value << leading) == 0
        };
        if !rest_ok {
            return Err(IpError::NonContiguousMask);
        }
        Ok(leading)
    }
}

impl fmt::Display for Ipv4 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_canonical())
    }
}

impl core::str::FromStr for Ipv4 {
    type Err = IpError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// A host address with an optional subnet prefix.
///
/// This is the unit the UI reads for a device's "target broadcast IP": the
/// user may enter either the host's IP (with a prefix) or the broadcast
/// address outright.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Host {
    pub ip: Ipv4,
    pub prefix: Option<u8>,
}

impl Host {
    /// A host address with no subnet prefix.
    pub fn host_only(ip: Ipv4) -> Self {
        Self { ip, prefix: None }
    }

    /// The canonical dotted-quad text form of the host address.
    pub fn to_canonical(&self) -> String {
        self.ip.to_canonical()
    }

    /// The text form including the prefix when present (`192.168.1.10/24`).
    pub fn to_canonical_with_prefix(&self) -> String {
        match self.prefix {
            Some(p) => format!("{}/{}", self.ip.to_canonical(), p),
            None => self.ip.to_canonical(),
        }
    }

    /// Computes the broadcast address for the subnet.
    ///
    /// When a prefix is present the broadcast is derived from it. Without a
    /// prefix we fall back on the classful `/24` default — the overwhelmingly
    /// common home/office LAN layout — and note it is an assumption. Callers
    /// should instead encourage a prefix (or an explicit broadcast address)
    /// for correctness.
    pub fn broadcast(&self) -> (Ipv4, u8) {
        let prefix = self.prefix.unwrap_or(24);
        (self.ip.broadcast(prefix), prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ipv4() {
        let ip = Ipv4::parse("192.168.1.10").unwrap();
        assert_eq!(ip.octets(), [192, 168, 1, 10]);
        assert_eq!(ip.to_canonical(), "192.168.1.10");
        assert_eq!(ip.as_u32(), 0xC0A8_010A);
    }

    #[test]
    fn rejects_bad_ipv4() {
        assert_eq!(Ipv4::parse(""), Err(IpError::Empty));
        assert_eq!(Ipv4::parse("192.168.1"), Err(IpError::Malformed));
        assert_eq!(Ipv4::parse("192.168.1.10.5"), Err(IpError::Malformed));
        assert_eq!(Ipv4::parse("192.168.1.256"), Err(IpError::Malformed));
        assert_eq!(Ipv4::parse("192.168.1.x"), Err(IpError::Malformed));
        assert_eq!(Ipv4::parse("fe80::1"), Err(IpError::WrongFamily));
    }

    #[test]
    fn parses_host_with_prefix() {
        let h = Ipv4::parse_host("192.168.1.10/24").unwrap();
        assert_eq!(h.prefix, Some(24));
        assert_eq!(h.to_canonical_with_prefix(), "192.168.1.10/24");

        let no = Ipv4::parse_host("10.0.0.1").unwrap();
        assert_eq!(no.prefix, None);
    }

    #[test]
    fn rejects_bad_prefix() {
        assert_eq!(Ipv4::parse_host("192.168.1.10/"), Err(IpError::BadPrefix));
        assert_eq!(Ipv4::parse_host("192.168.1.10/x"), Err(IpError::BadPrefix));
        assert_eq!(Ipv4::parse_host("192.168.1.10/33"), Err(IpError::PrefixRange));
        assert_eq!(Ipv4::parse_host("192.168.1.10/999"), Err(IpError::PrefixRange));
    }

    #[test]
    fn derives_broadcast() {
        let ip = Ipv4::parse("192.168.1.10").unwrap();
        assert_eq!(ip.broadcast(24).to_canonical(), "192.168.1.255");
        assert_eq!(ip.broadcast(16).to_canonical(), "192.168.255.255");
        assert_eq!(ip.broadcast(28).to_canonical(), "192.168.1.15");
        assert_eq!(ip.broadcast(32).to_canonical(), "192.168.1.10");
    }

    #[test]
    fn mask_roundtrip() {
        let m = Ipv4::parse("255.255.255.0").unwrap();
        assert_eq!(Ipv4::mask_to_prefix(&m).unwrap(), 24);
        assert_eq!(
            Ipv4::mask_to_prefix(&Ipv4::parse("255.255.0.0").unwrap()).unwrap(),
            16
        );
        assert_eq!(
            Ipv4::mask_to_prefix(&Ipv4::parse("255.255.255.255").unwrap()).unwrap(),
            32
        );
        // A non-contiguous mask is rejected.
        assert_eq!(
            Ipv4::mask_to_prefix(&Ipv4::parse("255.0.255.0").unwrap()),
            Err(IpError::NonContiguousMask)
        );
    }

    #[test]
    fn limited_broadcast() {
        assert!(Ipv4::parse("255.255.255.255").unwrap().is_limited_broadcast());
        assert!(!Ipv4::parse("192.168.1.255").unwrap().is_limited_broadcast());
    }
}
