//! The storage abstraction: what the core asks of each platform to keep the
//! device ledger.
//!
//! The core only stores and loads a serialized list of devices; it never
//! decides *where* that goes. The desktop/mobile app stores it in `nsh`'s
//! key-value storage or an app-data JSON file; the web backend stores it in
//! a JSON file on the server. Both implement [`Store`].

use std::collections::BTreeMap;

use crate::device::{Device, DeviceId};

/// Errors from storing or loading the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// The persisted data was not valid JSON or not a list of devices.
    Corrupt(String),
    /// The platform refused to write (quota, disk, permissions).
    Write(String),
    /// Serialization of a device failed (should be impossible).
    Serialize(String),
}

impl core::fmt::Display for StoreError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            StoreError::Corrupt(m) => write!(f, "设备数据损坏：{m}"),
            StoreError::Write(m) => write!(f, "写入设备数据失败：{m}"),
            StoreError::Serialize(m) => write!(f, "序列化设备失败：{m}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// Persistence for the device ledger, implemented per platform.
///
/// Implementations must be coherent under concurrent access: a read after a
/// successful write returns the written data.
pub trait Store: Send + Sync {
    /// Loads every device, keyed by id. Returns an empty map when nothing is
    /// stored yet (a fresh install), and [`StoreError::Corrupt`] only when
    /// there *is* data but it cannot be parsed.
    fn load_all(&self) -> Result<BTreeMap<DeviceId, Device>, StoreError>;

    /// Persists `device`, keyed by its id (insert or update).
    fn save(&self, device: &Device) -> Result<(), StoreError>;

    /// Removes the device with `id`.
    fn remove(&self, id: &DeviceId) -> Result<(), StoreError>;

    /// Persists every device at once (a bulk save that replaces the ledger).
    /// Implementations may serialize this as one write for atomicity.
    fn save_all(&self, devices: &[Device]) -> Result<(), StoreError> {
        for device in devices {
            self.save(device)?;
        }
        Ok(())
    }
}

/// A minimal, serde-free JSON (de)serialization for devices.
///
/// The core avoids a serde dependency to stay light; a tiny hand-rolled
/// codec is enough for this fixed schema. It serializes to a JSON array of
/// objects. The format is versioned with a `"v"` field so it can evolve.
pub mod json {
    use super::*;

    /// Serializes `devices` to a pretty-printed JSON array.
    pub fn serialize(devices: &[Device]) -> String {
        let mut inner = Vec::with_capacity(devices.len());
        for d in devices {
            inner.push(format!(
                concat!(
                    "{{\"v\":1,\"id\":{},\"name\":{},\"mac\":{},\"broadcast_ip\":{},",
                    "\"notes\":{},\"probe\":{{\"method\":{},\"port\":{},\"url\":{},\"timeout_ms\":{}}}}}"
                ),
                quote(&d.id.0),
                quote(&d.name),
                quote(&d.mac),
                quote(&d.broadcast_ip),
                quote(&d.notes),
                quote(probe_method_name(&d.probe.method)),
                d.probe.port,
                quote(&d.probe.url),
                d.probe.timeout_ms,
            ));
        }
        format!("[{}]", inner.join(","))
    }

    /// Parses a JSON array previously produced by [`serialize`] (or
    /// hand-written in the same shape).
    pub fn parse(text: &str) -> Result<Vec<Device>, StoreError> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        if !trimmed.starts_with('[') {
            return Err(StoreError::Corrupt("expected a JSON array".into()));
        }

        let mut devices = Vec::new();
        let mut rest = &trimmed[1..];
        loop {
            rest = rest.trim_start();
            if rest.is_empty() || rest.starts_with(']') {
                break;
            }
            let (value, tail) = take_value(rest)
                .ok_or_else(|| StoreError::Corrupt("unterminated device object".into()))?;
            let device = parse_device(&value)
                .map_err(|e| StoreError::Corrupt(format!("device {len}: {e}", len = devices.len())))?;
            devices.push(device);
            rest = tail.trim_start();
            if rest.is_empty() || rest.starts_with(']') {
                break;
            }
            if !rest.starts_with(',') {
                return Err(StoreError::Corrupt("expected ',' between devices".into()));
            }
            rest = &rest[1..];
        }
        Ok(devices)
    }

    fn parse_device(obj: &str) -> Result<Device, String> {
        let obj = obj.trim();
        if !obj.starts_with('{') || !obj.ends_with('}') {
            return Err("device is not an object".into());
        }
        let fields = split_fields(&obj[1..obj.len() - 1])?;
        let mut id = None;
        let mut name = None;
        let mut mac = None;
        let mut broadcast_ip = None;
        let mut notes = None;
        let mut probe = ProbeConfig::default();

        for field in fields {
            let (key, value) = field.split_once(':').ok_or("bad field")?;
            let key = key.trim().trim_matches('"');
            match key {
                "id" => id = Some(unquote(value.trim())?),
                "name" => name = Some(unquote(value.trim())?),
                "mac" => mac = Some(unquote(value.trim())?),
                "broadcast_ip" => broadcast_ip = Some(unquote(value.trim())?),
                "notes" => notes = Some(unquote(value.trim())?),
                "probe" => probe = parse_probe(value.trim())?,
                "v" => {} // version marker, ignored for v1
                _ => {}   // forward-compatible: ignore unknown fields
            }
        }

        let device = Device {
            id: DeviceId(id.ok_or("missing id")?),
            name: name.unwrap_or_default(),
            mac: mac.unwrap_or_default(),
            broadcast_ip: broadcast_ip.unwrap_or_default(),
            notes: notes.unwrap_or_default(),
            probe,
            status: DeviceStatus::Unknown,
        };
        Ok(device)
    }

    fn parse_probe(obj: &str) -> Result<ProbeConfig, String> {
        if !obj.starts_with('{') || !obj.ends_with('}') {
            return Err("probe is not an object".into());
        }
        let mut probe = ProbeConfig::default();
        for field in split_fields(&obj[1..obj.len() - 1])? {
            let (key, value) = field.split_once(':').ok_or("bad probe field")?;
            match key.trim().trim_matches('"') {
                "method" => {
                    probe.method = match unquote(value.trim())?.as_str() {
                        "ping" => ProbeMethod::Ping,
                        "tcp" => ProbeMethod::TcpPort,
                        "http" => ProbeMethod::Http,
                        "manual" => ProbeMethod::Manual,
                        other => return Err(format!("unknown probe method {other}")),
                    }
                }
                "port" => probe.port = parse_u16(value.trim())?,
                "url" => probe.url = unquote(value.trim())?,
                "timeout_ms" => probe.timeout_ms = parse_u64(value.trim())?,
                _ => {}
            }
        }
        Ok(probe)
    }

    fn parse_u16(s: &str) -> Result<u16, String> {
        s.parse().map_err(|_| "port is not a number".into())
    }

    fn parse_u64(s: &str) -> Result<u64, String> {
        s.parse().map_err(|_| "timeout_ms is not a number".into())
    }

    fn probe_method_name(m: &ProbeMethod) -> &'static str {
        match m {
            ProbeMethod::Ping => "ping",
            ProbeMethod::TcpPort => "tcp",
            ProbeMethod::Http => "http",
            ProbeMethod::Manual => "manual",
        }
    }

    /// Splits top-level `,`-separated fields, respecting nested braces and
    /// quotes.
    fn split_fields(s: &str) -> Result<Vec<&str>, String> {
        let mut out = Vec::new();
        let mut depth = 0i32;
        let mut in_string = false;
        let mut escaped = false;
        let mut start = 0usize;
        for (i, c) in s.char_indices() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    in_string = false;
                }
                continue;
            }
            match c {
                '"' => in_string = true,
                '{' | '[' => depth += 1,
                '}' | ']' => depth -= 1,
                ',' if depth == 0 => {
                    out.push(&s[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        if depth != 0 || in_string {
            return Err("unbalanced braces or quotes".into());
        }
        out.push(&s[start..]);
        Ok(out)
    }

    /// Takes one complete JSON value (object/array/string/number) from the
    /// front of `s`, returning the value and the remaining text.
    fn take_value(s: &str) -> Option<(String, &str)> {
        let s = s.trim_start();
        let bytes = s.as_bytes();
        let first = *bytes.first()?;
        if first == b'{' || first == b'[' {
            let mut depth = 0i32;
            let mut in_string = false;
            let mut escaped = false;
            for (i, c) in s.char_indices() {
                if in_string {
                    if escaped {
                        escaped = false;
                    } else if c == '\\' {
                        escaped = true;
                    } else if c == '"' {
                        in_string = false;
                    }
                    continue;
                }
                match c {
                    '"' => in_string = true,
                    '{' | '[' => depth += 1,
                    '}' | ']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some((s[..i + 1].to_owned(), &s[i + 1..]));
                        }
                    }
                    _ => {}
                }
            }
            return None;
        }
        if first == b'"' {
            let mut escaped = false;
            for (i, c) in s.char_indices().skip(1) {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    return Some((s[..i + 1].to_owned(), &s[i + 1..]));
                }
            }
            return None;
        }
        // A bare number / true / false / null.
        let end = s
            .find(|c: char| c == ',' || c == ']' || c == '}' || c.is_whitespace())
            .unwrap_or(s.len());
        Some((s[..end].to_owned(), &s[end..]))
    }

    fn unquote(s: &str) -> Result<String, String> {
        if !s.starts_with('"') || !s.ends_with('"') {
            return Err("expected a string".into());
        }
        Ok(unescape(&s[1..s.len() - 1]))
    }

    fn quote(s: &str) -> String {
        format!("\"{}\"", escape(s))
    }

    fn escape(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        }
        out
    }

    fn unescape(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('u') => {
                    let mut hex = String::new();
                    for _ in 0..4 {
                        if let Some(h) = chars.next() {
                            hex.push(h);
                        }
                    }
                    if let Ok(code) = u32::from_str_radix(&hex, 16) {
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                        }
                    }
                }
                Some(other) => out.push(other),
                None => {}
            }
        }
        out
    }
}

use crate::device::{DeviceStatus, ProbeConfig, ProbeMethod};

#[cfg(test)]
mod tests {
    use super::json::*;
    use super::*;

    fn sample() -> Vec<Device> {
        vec![
            Device::new(
                "NAS".into(),
                "00:11:22:33:44:55".into(),
                "192.168.1.255".into(),
                "backup box".into(),
                ProbeConfig::default(),
            )
            .unwrap(),
            Device::new(
                "Desktop".into(),
                "aa:bb:cc:dd:ee:ff".into(),
                "10.0.0.10/16".into(),
                "".into(),
                ProbeConfig {
                    method: ProbeMethod::TcpPort,
                    port: 3389,
                    ..Default::default()
                },
            )
            .unwrap(),
        ]
    }

    #[test]
    fn roundtrips_devices() {
        let devices = sample();
        let text = serialize(&devices);
        let parsed = parse(&text).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "NAS");
        assert_eq!(parsed[0].mac, "00:11:22:33:44:55");
        assert_eq!(parsed[0].notes, "backup box");
        assert_eq!(parsed[0].broadcast_ip, "192.168.1.255");
        assert_eq!(parsed[1].probe.method, ProbeMethod::TcpPort);
        assert_eq!(parsed[1].probe.port, 3389);
        assert_eq!(parsed[1].probe.timeout_ms, 3000);
    }

    #[test]
    fn parses_empty_and_missing() {
        assert!(parse("").unwrap().is_empty());
        assert!(parse("[]").unwrap().is_empty());
        assert!(parse("   \n").unwrap().is_empty());
        assert!(parse("{}").is_err());
        assert!(parse("not json").is_err());
    }

    #[test]
    fn escapes_special_characters() {
        let devices = vec![Device {
            id: DeviceId("abc".into()),
            name: "a\"b\\c\nd".into(),
            mac: "00:11:22:33:44:55".into(),
            broadcast_ip: "1.2.3.4".into(),
            notes: String::new(),
            probe: ProbeConfig::default(),
            status: DeviceStatus::Unknown,
        }];
        let text = serialize(&devices);
        let parsed = parse(&text).unwrap();
        assert_eq!(parsed[0].name, "a\"b\\c\nd");
    }

    #[test]
    fn ignores_unknown_fields() {
        let text = r#"[{"v":1,"id":"x","name":"n","mac":"00:11:22:33:44:55","broadcast_ip":"1.2.3.4","notes":"","future":"field","probe":{"method":"ping","port":22,"url":"","timeout_ms":3000}}]"#;
        let parsed = parse(text).unwrap();
        assert_eq!(parsed[0].name, "n");
    }
}
