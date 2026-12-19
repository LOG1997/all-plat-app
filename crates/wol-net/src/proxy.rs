//! The proxy request builder: the JSON body the web front-end sends to the
//! companion backend's `/wake` endpoint. Pure data construction, no I/O.

use wol_core::mac::MagicPacket;

/// The JSON request body for `POST {backend}/wake`.
///
/// Conveys everything the backend needs to send the packet server-side:
/// the MAC and the resolved broadcast address. The backend re-derives the
/// packet (it trusts the core's construction, but re-builds to stay
/// self-contained and validates inputs again).
pub fn wake_request_json(packet: &MagicPacket, broadcast: &str) -> String {
    let mac = packet_mac(packet);
    format!(
        concat!(
            "{{\"mac\":{},\"broadcast\":{},\"port\":{}}}"
        ),
        quote(&mac),
        quote(broadcast),
        packet.port(),
    )
}

/// The canonical MAC address carried by a magic packet (the first MAC
/// repetition after the six `0xFF` bytes).
pub fn packet_mac(packet: &MagicPacket) -> String {
    let payload = packet.payload();
    let octets = &payload[6..12];
    format!(
        "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        octets[0], octets[1], octets[2], octets[3], octets[4], octets[5]
    )
}

fn quote(s: &str) -> String {
    // The MAC and broadcast are already constrained to safe characters by
    // the core's validation, but escape defensively.
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_request_body() {
        let packet = MagicPacket::for_address("00:11:22:33:44:55").unwrap();
        let body = wake_request_json(&packet, "192.168.1.255");
        assert!(body.contains("\"mac\":\"00:11:22:33:44:55\""));
        assert!(body.contains("\"broadcast\":\"192.168.1.255\""));
        assert!(body.contains("\"port\":9"));
    }

    #[test]
    fn reports_mac() {
        let packet = MagicPacket::for_address("aa:bb:cc:dd:ee:ff").unwrap();
        assert_eq!(packet_mac(&packet), "aa:bb:cc:dd:ee:ff");
    }
}
