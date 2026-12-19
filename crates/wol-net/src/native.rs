//! Native UDP wake transmission: `std::net::UdpSocket` with `SO_BROADCAST`.
//!
//! # Platform notes (read before relying on this)
//!
//! ## Linux
//!
//! Sending a UDP datagram to a *directed broadcast* address (e.g.
//! `192.168.1.255`) requires `SO_BROADCAST` on the socket, which an ordinary
//! user may set — **no root needed**. (A *limited* broadcast to
//! `255.255.255.255` likewise works with `SO_BROADCAST`.) What *does* need
//! privilege is the **raw socket** used by the ICMP `ping` probe
//! (`SOCK_RAW`/`IPPROTO_ICMP`, `CAP_NET_RAW`) — that is why the probe layer
//! prefers TCP-port probes and warns about ICMP. This crate does not open raw
//! sockets.
//!
//! ## Windows
//!
//! An unprivileged process may send to a broadcast address via
//! `SO_BROADCAST`; the Windows Firewall may, on first use, block or prompt
//! for inbound/outbound UDP. The packaged app should declare a firewall
//! exception for UDP 9 (see the packaging scripts). Prefer the
//! `subnet-limited` directed broadcast (`192.168.1.255`) over
//! `255.255.255.255`: some Windows stacks and routers drop the limited
//! broadcast.
//!
//! ## Android
//!
//! UDP broadcast is allowed from app code; the manifest must hold
//! `android.permission.INTERNET` (and, for socket reuse across wake-ups,
//! nothing more is required). See the packaging note in the docs.

use std::net::UdpSocket;

use wol_core::mac::MagicPacket;

use super::{WakeError, WakeResult};

/// Sends `packet` to `broadcast` (a dotted-quad broadcast address) on the
/// conventional WOL port, with `SO_BROADCAST` set.
///
/// # Errors
///
/// [`WakeError::Io`] on any socket or send failure.
pub fn send(packet: &MagicPacket, broadcast: &str) -> Result<WakeResult, WakeError> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| WakeError::Io(e.to_string()))?;
    // Required to transmit to a broadcast address.
    socket
        .set_broadcast(true)
        .map_err(|e| WakeError::Io(e.to_string()))?;

    let target = format!("{broadcast}:{}", packet.port());
    let bytes = socket
        .send_to(packet.payload(), &target)
        .map_err(|e| WakeError::Io(e.to_string()))?;

    Ok(WakeResult {
        mac: packet_mac(packet),
        broadcast: broadcast.to_owned(),
        bytes_sent: bytes,
    })
}

fn packet_mac(packet: &MagicPacket) -> String {
    // The MAC is the 7th..12th bytes (after the six 0xFF), repeated; take
    // the first repetition and format canonically.
    let payload = packet.payload();
    let octets = &payload[6..12];
    format!(
        "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        octets[0], octets[1], octets[2], octets[3], octets[4], octets[5]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_mac_reports_target() {
        let packet = MagicPacket::for_address("00:11:22:33:44:55").unwrap();
        assert_eq!(packet_mac(&packet), "00:11:22:33:44:55");
    }
}
