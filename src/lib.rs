//! The app's Rust UI: its root component, which `nsh run`, `nsh package`
//! and `cargo run` mount.
//!
//! The UI is the "ui" crate of the workspace; the platform-independent
//! WOL logic lives in `wol-core`, and the network adapter in `wol-net`
//! (both under `crates/`). `adapter` binds them to nsh's platform services
//! (`storage`, `fetch`); `blocking` runs background I/O off the UI thread.

mod adapter;
mod blocking;
mod ui;
mod wol;

pub mod module;

pub use ui::App;

use nsh_core::prelude::*;

/// The app's UI set (`nsh.json` `"rust"`): what a TSX entry may import from
/// `my-app/native` (`README.md`, "Adding a TSX entry").
#[native_module("my-app/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
    registry.module::<module::Wol>();
}
