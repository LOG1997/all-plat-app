//! The app's live state: the device ledger as a reactive [`Signal`], plus
//! the CRUD and action operations the UI calls.
//!
//! The source of truth is the [`NshStore`] (nsh key-value storage); this
//! module mirrors it into a signal so the virtual list re-renders on change.
//! All mutations go through here so the UI never touches storage directly.

use nsh_core::prelude::*;

use wol_core::device::{Device, DeviceId, DeviceStatus, ProbeConfig, ProbeMethod};
use wol_core::store::Store;

/// The shared application state, held in one handle the UI clones.
#[derive(Clone, Copy, Debug)]
pub struct AppState {
    pub devices: Signal<Vec<Device>>,
    /// A transient status line shown at the bottom (last action result).
    pub message: Signal<String>,
    /// True while an async action (probe/wake) is in flight.
    pub busy: Signal<bool>,
}

impl AppState {
    pub fn new() -> Self {
        let store = crate::adapter::NshStore;
        let devices = store
            .load_all()
            .map(|m| m.into_values().collect::<Vec<_>>())
            .unwrap_or_default();
        Self {
            devices: signal(devices),
            message: signal(String::new()),
            busy: signal(false),
        }
    }

    /// Reloads from storage (e.g. after an external change).
    #[allow(dead_code)]
    pub fn reload(&self) {
        let store = crate::adapter::NshStore;
        if let Ok(map) = store.load_all() {
            self.devices.set(map.into_values().collect());
        }
    }

    /// Adds a device, validating and persisting it.
    pub fn add(&self, device: Device) -> Result<(), String> {
        let store = crate::adapter::NshStore;
        store.save(&device).map_err(|e| e.to_string())?;
        self.devices.update(|list| list.push(device));
        Ok(())
    }

    /// Updates an existing device (by id), validating and persisting.
    pub fn update(&self, id: &DeviceId, mut new_device: Device) -> Result<(), String> {
        new_device.id = id.clone(); // keep the identity
        let store = crate::adapter::NshStore;
        store.save(&new_device).map_err(|e| e.to_string())?;
        self.devices.update(|list| {
            for d in list.iter_mut() {
                if &d.id == id {
                    *d = new_device.clone();
                }
            }
        });
        Ok(())
    }

    /// Removes a device by id.
    pub fn remove(&self, id: &DeviceId) -> Result<(), String> {
        let store = crate::adapter::NshStore;
        store.remove(id).map_err(|e| e.to_string())?;
        self.devices.update(|list| list.retain(|d| &d.id != id));
        Ok(())
    }

    /// Sets a device's status in place (no persistence).
    pub fn set_status(&self, id: &DeviceId, status: DeviceStatus) {
        self.devices.update(|list| {
            list.iter_mut().for_each(|d| {
                if &d.id == id {
                    d.status = status;
                }
            })
        });
    }

    /// Wakes a device and reports the outcome.
    pub async fn wake(&self, id: DeviceId) {
        let device = self.devices.get().iter().find(|d| d.id == id).cloned();
        let Some(device) = device else {
            self.message.set("设备不存在".into());
            return;
        };
        self.message
            .set(format!("正在向 {} 发送唤醒包…", device.name));
        self.busy.set(true);
        let result = crate::adapter::wake_device(&device).await;
        self.busy.set(false);
        match result {
            Ok(msg) => self.message.set(msg),
            Err(e) => self.message.set(format!("唤醒失败：{e}")),
        }
    }

    /// Probes a device and updates its status.
    pub async fn probe(&self, id: DeviceId) {
        let device = self.devices.get().iter().find(|d| d.id == id).cloned();
        let Some(device) = device else {
            self.message.set("设备不存在".into());
            return;
        };
        self.set_status(&id, DeviceStatus::Timeout); // interim: "probing…"
        self.message.set(format!("正在探测 {}…", device.name));
        self.busy.set(true);
        let result = crate::adapter::probe_device(&device).await;
        self.busy.set(false);
        match result {
            Ok(status) => {
                self.set_status(&id, status);
                self.message
                    .set(format!("{} ({})", device.name, status.label()));
            }
            Err(e) => {
                self.set_status(&id, DeviceStatus::Unknown);
                self.message.set(format!("探测失败：{e}"));
            }
        }
    }

    /// Probes every device with an automatic probe method.
    pub async fn probe_all(&self) {
        let ids = self
            .devices
            .get()
            .into_iter()
            .filter(|device| device.probe.method != ProbeMethod::Manual)
            .map(|device| device.id)
            .collect::<Vec<_>>();
        for id in ids {
            self.probe(id).await;
        }
    }

    /// Runs the extension interface against a device (reserved).
    #[allow(dead_code)]
    pub async fn call(&self, id: DeviceId, method: String, params: String) {
        let _ = (id, method, params);
        self.message
            .set("扩展调用接口已预留，等待目标主机上的自建服务".into());
    }
}

/// A utility to build a [`Device`] from form fields, returning a validated
/// device or an error message.
pub fn build_device(
    name: &str,
    mac: &str,
    broadcast_ip: &str,
    notes: &str,
    probe: ProbeConfig,
) -> Result<Device, String> {
    Device::new(
        name.trim().to_owned(),
        mac.trim().to_owned(),
        broadcast_ip.trim().to_owned(),
        notes.trim().to_owned(),
        probe,
    )
    .map_err(|e| e.to_string())
}

/// A fresh correlation token for extension calls.
pub fn new_request_id() -> String {
    wol_core::device::DeviceId::new().0
}
