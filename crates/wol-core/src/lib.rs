//! `wol-core`: the platform-independent heart of the WOL manager.
//!
//! This crate holds no platform coupling: no sockets, no files, no UI.
//! Every platform adapter (`wol-net`, the nsh `ui`, the `backend`) builds on
//! the pure logic here. Keeping it platform-free is what lets the exact same
//! validation, magic-packet construction and device ledger rules run on
//! Web (wasm), Linux, Windows and Android alike.
//!
//! # Modules
//!
//! - [`mac`]: MAC address validation and magic-packet construction.
//! - [`ip`]: IPv4 validation, broadcast-address derivation and subnet math.
//! - [`device`]: the device ledger model and its status.
//! - [`probe`]: an online-status probe abstraction (ping / TCP port / HTTP).
//! - [`ext`]: the generic call interface reserved for later self-hosted
//!   service extensions (e.g. querying a power-state agent on the target).
//! - [`store`]: the storage trait the platform supplies (local JSON, KV, ...).

pub mod device;
pub mod ext;
pub mod ip;
pub mod mac;
pub mod probe;
pub mod store;

pub use device::{Device, DeviceId, DeviceStatus, ProbeConfig};
pub use ext::{CallError, CallRequest, CallResponse, Extension};
pub use ip::{IpError, Ipv4};
pub use mac::{Mac, MacError};
pub use store::{Store, StoreError};

/// The standard WOL port, as used by most wake-on-LAN implementations.
pub const WOL_PORT: u16 = 9;

/// The standard magic-packet UDP payload, without the explicit broadcast
/// address: six `0xFF` bytes followed by sixteen repetitions of the target
/// MAC. `wol-net` sends exactly these 102 bytes.
pub const MAGIC_PACKET_LEN: usize = 102;
