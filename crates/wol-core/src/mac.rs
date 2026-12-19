//! MAC address validation and standard magic-packet construction.
//!
//! A magic packet is 6 bytes of `0xFF` followed by the target's 6-byte MAC
//! repeated 16 times (102 bytes total). It is sent as a single UDP datagram
//! to the broadcast address of the target's subnet, conventionally on
//! port [`WOL_PORT`](crate::WOL_PORT) = 9.

use crate::WOL_PORT;

/// A validated, normalized 48-bit MAC address.
///
/// The canonical text form is `aa:bb:cc:dd:ee:ff` (lowercase, colon
/// separated). Parsing accepts dashes and dots too, and bare 12-hex-digit
/// strings, normalizing everything to the canonical form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Mac([u8; 6]);

/// Errors from parsing a MAC address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacError {
    /// The string is empty.
    Empty,
    /// A byte pair is not a valid hex numeral.
    InvalidHex,
    /// The address did not have exactly 6 octets.
    InvalidLength,
}

impl core::fmt::Display for MacError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let msg = match self {
            MacError::Empty => "MAC 地址为空",
            MacError::InvalidHex => "MAC 地址包含非十六进制字符",
            MacError::InvalidLength => "MAC 地址必须是 6 组字节（如 aa:bb:cc:dd:ee:ff）",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for MacError {}

impl Mac {
    /// Parses `input`. Accepted separators are `:`, `-` and `.`, and a bare
    /// 12-hex-digit string; group widths may be mixed (`aa-bbcc.ddeeff`).
    ///
    /// # Errors
    ///
    /// Returns [`MacError`] for empty input, non-hex bytes or a length other
    /// than six octets.
    pub fn parse(input: &str) -> Result<Self, MacError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(MacError::Empty);
        }
        // Strip the accepted separators, then read hex pairs.
        let digits: String = trimmed
            .chars()
            .filter(|c| !matches!(c, ':' | '-' | '.'))
            .collect();
        if digits.len() != 12 {
            return Err(MacError::InvalidLength);
        }
        let mut bytes = [0u8; 6];
        for (i, byte) in bytes.iter_mut().enumerate() {
            let pair = &digits[i * 2..i * 2 + 2];
            let value = u8::from_str_radix(pair, 16).map_err(|_| MacError::InvalidHex)?;
            *byte = value;
        }
        Ok(Self(bytes))
    }

    /// The raw 6 octets.
    pub fn octets(&self) -> [u8; 6] {
        self.0
    }

    /// `true` when the address is the broadcast MAC (`ff:ff:ff:ff:ff:ff`),
    /// which is not a valid wake target.
    pub fn is_broadcast(&self) -> bool {
        self.0 == [0xFF; 6]
    }

    /// `true` when the address is all zeros (`00:00:00:00:00:00`), which is
    /// not a valid wake target.
    pub fn is_zero(&self) -> bool {
        self.0 == [0u8; 6]
    }

    /// `true` when the address is a multicast address (least-significant bit
    /// of the first octet set). Such an address cannot be woken by broadcast
    /// magic packets and is rejected up front.
    pub fn is_multicast(&self) -> bool {
        self.0[0] & 0x01 != 0
    }

    /// The canonical lowercase colon-separated text form.
    pub fn to_canonical(&self) -> String {
        format!(
            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            self.0[0], self.0[1], self.0[2], self.0[3], self.0[4], self.0[5]
        )
    }

    /// Stands in for the target in log lines even when parsing failed.
    pub fn display_lossy(input: &str) -> String {
        Self::parse(input)
            .map(|m| m.to_canonical())
            .unwrap_or_else(|_| input.trim().to_owned())
    }
}

impl core::fmt::Display for Mac {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.to_canonical())
    }
}

impl core::str::FromStr for Mac {
    type Err = MacError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// A fully constructed magic packet: the 102-byte UDP payload ready to be
/// sent to a broadcast address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MagicPacket([u8; crate::MAGIC_PACKET_LEN]);

impl MagicPacket {
    /// Builds the standard magic packet for `mac`.
    ///
    /// # Errors
    ///
    /// Returns [`MacError`] if `mac` does not parse, and an [`InvalidTarget`]
    /// error if it parses to a broadcast, zero or multicast address.
    ///
    /// [`InvalidTarget`]: self::BuildError::InvalidTarget
    pub fn for_address(mac: &str) -> Result<Self, BuildError> {
        let mac = Mac::parse(mac).map_err(BuildError::Mac)?;
        Self::for_mac(mac)
    }

    /// Builds the standard magic packet for an already-parsed [`Mac`].
    pub fn for_mac(mac: Mac) -> Result<Self, BuildError> {
        if mac.is_broadcast() || mac.is_zero() || mac.is_multicast() {
            return Err(BuildError::InvalidTarget(mac));
        }
        let mut payload = [0u8; crate::MAGIC_PACKET_LEN];
        payload[..6].fill(0xFF);
        for chunk in payload[6..].chunks_exact_mut(6) {
            chunk.copy_from_slice(&mac.0);
        }
        Ok(Self(payload))
    }

    /// The 102 bytes to send.
    pub fn payload(&self) -> &[u8; crate::MAGIC_PACKET_LEN] {
        &self.0
    }

    /// The conventional destination port for this packet.
    pub fn port(&self) -> u16 {
        WOL_PORT
    }
}

/// Errors from building a magic packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildError {
    /// The MAC did not parse.
    Mac(MacError),
    /// The MAC parsed but is not a valid wake target (broadcast, zero or
    /// multicast).
    InvalidTarget(Mac),
}

impl core::fmt::Display for BuildError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            BuildError::Mac(e) => write!(f, "{e}"),
            BuildError::InvalidTarget(m) => write!(
                f,
                "MAC 地址 {} 不是有效的唤醒目标（广播、全零或组播地址）",
                m.to_canonical()
            ),
        }
    }
}

impl std::error::Error for BuildError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical() {
        let m = Mac::parse("aa:bb:cc:dd:ee:ff").unwrap();
        assert_eq!(m.octets(), [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]);
        assert_eq!(m.to_canonical(), "aa:bb:cc:dd:ee:ff");
    }

    #[test]
    fn parses_dashes_dots_and_bare() {
        let canonical = Mac::parse("aa:bb:cc:dd:ee:ff").unwrap();
        assert_eq!(Mac::parse("aa-bb-cc-dd-ee-ff").unwrap(), canonical);
        assert_eq!(Mac::parse("aabb.ccdd.eeff").unwrap(), canonical);
        assert_eq!(Mac::parse("aabbccddeeff").unwrap(), canonical);
        // Mixed separators and widths are tolerated.
        assert_eq!(Mac::parse("aa-bbcc.ddeeff").unwrap(), canonical);
    }

    #[test]
    fn trims_and_normalizes_case() {
        assert_eq!(
            Mac::parse("  AA:BB:CC:DD:EE:FF  ").unwrap().to_canonical(),
            "aa:bb:cc:dd:ee:ff"
        );
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(Mac::parse(""), Err(MacError::Empty));
        assert_eq!(Mac::parse("   "), Err(MacError::Empty));
        assert_eq!(Mac::parse("aa:bb:cc:dd:ee"), Err(MacError::InvalidLength));
        assert_eq!(Mac::parse("aa:bb:cc:dd:ee:ff:00"), Err(MacError::InvalidLength));
        assert_eq!(Mac::parse("aa:bb:cc:dd:ee:gg"), Err(MacError::InvalidHex));
    }

    #[test]
    fn detects_special_addresses() {
        assert!(Mac::parse("ff:ff:ff:ff:ff:ff").unwrap().is_broadcast());
        assert!(Mac::parse("00:00:00:00:00:00").unwrap().is_zero());
        assert!(Mac::parse("01:00:00:00:00:00").unwrap().is_multicast());
        assert!(Mac::parse("03:00:5e:00:00:01").unwrap().is_multicast());
        assert!(!Mac::parse("00:11:22:33:44:55").unwrap().is_multicast());
    }

    #[test]
    fn builds_standard_packet() {
        let p = MagicPacket::for_address("00:11:22:33:44:55").unwrap();
        let payload = p.payload();
        assert_eq!(payload.len(), 102);
        assert_eq!(&payload[..6], &[0xFF; 6]);
        for i in 0..16 {
            assert_eq!(
                &payload[6 + i * 6..12 + i * 6],
                &[0x00, 0x11, 0x22, 0x33, 0x44, 0x55]
            );
        }
        assert_eq!(p.port(), WOL_PORT);
    }

    #[test]
    fn rejects_invalid_targets() {
        assert!(matches!(
            MagicPacket::for_address("ff:ff:ff:ff:ff:ff"),
            Err(BuildError::InvalidTarget(_))
        ));
        assert!(matches!(
            MagicPacket::for_address("00:00:00:00:00:00"),
            Err(BuildError::InvalidTarget(_))
        ));
        assert!(matches!(
            MagicPacket::for_address("01:00:00:00:00:00"),
            Err(BuildError::InvalidTarget(_))
        ));
        assert!(matches!(
            MagicPacket::for_address("not-a-mac"),
            Err(BuildError::Mac(MacError::InvalidLength))
        ));
    }
}
