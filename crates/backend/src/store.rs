//! A file-backed [`Store`] for the backend: the device ledger in a JSON file.
//!
//! Reads the whole file on `load_all`, writes atomically (temp file +
//! rename) on every mutation. The backend is single-process; a `Mutex` would
//! be overkill for one writer, but writes go through a lock to keep
//! concurrent requests from interleaving a partial save.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use wol_core::device::{Device, DeviceId};
use wol_core::store::{Store, StoreError};

pub struct FileStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl FileStore {
    pub fn new(path: &str) -> Result<Self, String> {
        let path = PathBuf::from(path);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建数据目录失败: {e}"))?;
            }
        }
        Ok(Self {
            path,
            lock: Mutex::new(()),
        })
    }
}

impl Store for FileStore {
    fn load_all(&self) -> Result<BTreeMap<DeviceId, Device>, StoreError> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(StoreError::Write(e.to_string())),
        };
        let devices = wol_core::store::json::parse(&text)?;
        Ok(devices
            .into_iter()
            .map(|d| (d.id.clone(), d))
            .collect())
    }

    fn save(&self, device: &Device) -> Result<(), StoreError> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut map = self.load_all_unlocked()?;
        map.insert(device.id.clone(), device.clone());
        self.write_unlocked(&map.into_values().collect::<Vec<_>>())
    }

    fn remove(&self, id: &DeviceId) -> Result<(), StoreError> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut map = self.load_all_unlocked()?;
        map.remove(id);
        self.write_unlocked(&map.into_values().collect::<Vec<_>>())
    }

    fn save_all(&self, devices: &[Device]) -> Result<(), StoreError> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        self.write_unlocked(devices)
    }
}

impl FileStore {
    fn load_all_unlocked(&self) -> Result<BTreeMap<DeviceId, Device>, StoreError> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(StoreError::Write(e.to_string())),
        };
        let devices = wol_core::store::json::parse(&text)?;
        Ok(devices.into_iter().map(|d| (d.id.clone(), d)).collect())
    }

    fn write_unlocked(&self, devices: &[Device]) -> Result<(), StoreError> {
        let text = wol_core::store::json::serialize(devices);
        // Atomic write: temp file in the same directory, then rename.
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| StoreError::Write(e.to_string()))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| StoreError::Write(e.to_string()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wol_core::device::ProbeConfig;

    fn tmp_path(name: &str) -> String {
        let dir = std::env::temp_dir();
        dir.join(format!("wol-test-{name}-{}.json", std::process::id()))
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn roundtrips() {
        let path = tmp_path("store");
        let _ = std::fs::remove_file(&path);
        let store = FileStore::new(&path).unwrap();

        let d = Device::new(
            "NAS".into(),
            "00:11:22:33:44:55".into(),
            "192.168.1.255".into(),
            "".into(),
            ProbeConfig::default(),
        )
        .unwrap();

        store.save(&d).unwrap();
        let loaded = store.load_all().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded.get(&d.id).unwrap().name, "NAS");

        store.remove(&d.id).unwrap();
        assert!(store.load_all().unwrap().is_empty());
        let _ = std::fs::remove_file(&path);
    }
}
