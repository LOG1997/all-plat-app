//! A minimal, dependency-free HTTP/1.1 server sufficient for the WOL
//! backend: request line + headers + body, JSON responses, one route table.
//!
//! Deliberately small: no Tokio/hyper. Each connection is a thread (fine for
//! a single-LAN admin tool). It supports only what the endpoints need.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;

use wol_core::device::{DeviceStatus, ProbeConfig, ProbeMethod};
use wol_core::probe::{probe_device, ProbeTransport};
use wol_core::store::Store;

/// A parsed HTTP request.
pub struct Request {
    pub method: String,
    pub path: String,
    pub body: String,
}

/// Handles one connection: parses the request, dispatches by path and
/// writes the response.
pub fn handle(
    mut stream: TcpStream,
    store: &dyn Store,
    transport: &dyn ProbeTransport,
) -> Result<(), String> {
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;

    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);

    let mut request_line = String::new();
    reader.read_line(&mut request_line).map_err(|e| e.to_string())?;
    let request_line = request_line.trim_end();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_uppercase();
    let path = parts.next().unwrap_or("/").to_owned();

    // Read headers until blank line; parse Content-Length.
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|e| e.to_string())?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse().unwrap_or(0);
            }
        }
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body).map_err(|e| e.to_string())?;
    }
    let body = String::from_utf8_lossy(&body).into_owned();

    let req = Request { method, path, body };
    let response = dispatch(&req, store, transport);

    stream
        .write_all(response.concat().as_bytes())
        .map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())
}

/// A minimal response builder.
struct Response {
    status: u16,
    reason: &'static str,
    body: String,
}

impl Response {
    fn concat(self) -> String {
        let headers = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, PUT, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nConnection: close\r\n\r\n",
            self.status,
            self.reason,
            self.body.len()
        );
        format!("{headers}{}", self.body)
    }
}

fn json(status: u16, reason: &'static str, body: String) -> Response {
    Response {
        status,
        reason,
        body,
    }
}

fn dispatch(req: &Request, store: &dyn Store, transport: &dyn ProbeTransport) -> Response {
    // CORS preflight.
    if req.method == "OPTIONS" {
        return json(204, "No Content", String::new());
    }

    match (req.method.as_str(), req.path.split('?').next().unwrap_or("/")) {
        ("GET", "/health") => json(200, "OK", r#"{"ok":true,"service":"wol-backend"}"#.into()),

        ("POST", "/wake") => handle_wake(&req.body),

        ("GET", "/devices") => {
            let devices = crate::ledger(store);
            json(200, "OK", wol_core::store::json::serialize(&devices))
        }
        ("PUT", "/devices") => handle_put_devices(store, &req.body),

        ("POST", "/probe") => handle_probe(transport, &req.body),

        ("POST", "/call") => handle_call(&req.body),

        _ => json(404, "Not Found", r#"{"ok":false,"error":"未知端点"}"#.into()),
    }
}

/// Parses a JSON object's string field value.
fn field<'a>(body: &'a str, name: &str) -> Option<String> {
    // A tiny targeted extractor: find `"name":` then the quoted string.
    let needle = format!("\"{name}\"");
    let idx = body.find(&needle)?;
    let after = &body[idx + needle.len()..];
    let colon = after.find(':')?;
    let rest = &after[colon + 1..];
    let rest = rest.trim_start();
    if rest.starts_with('"') {
        let end = rest[1..].find('"')?;
        Some(rest[1..1 + end].to_owned())
    } else {
        // Bare value (number/true/false/null).
        let end = rest
            .find(|c: char| c == ',' || c == '}' || c == ']' || c.is_whitespace())
            .unwrap_or(rest.len());
        Some(rest[..end].to_owned())
    }
}

fn handle_wake(body: &str) -> Response {
    let mac = field(body, "mac").unwrap_or_default();
    let broadcast = field(body, "broadcast").unwrap_or_default();

    match wol_core::mac::MagicPacket::for_address(&mac) {
        Err(e) => json(400, "Bad Request", format!(r#"{{"ok":false,"error":"{}"}}"#, js(e.to_string()))),
        Ok(packet) => {
            match wol_net_native_send(&packet, &broadcast) {
                Ok(result) => json(
                    200,
                    "OK",
                    format!(
                        r#"{{"ok":true,"mac":"{}","broadcast":"{}","bytes_sent":{}}}"#,
                        js(result.mac),
                        js(result.broadcast),
                        result.bytes_sent
                    ),
                ),
                Err(e) => json(500, "Internal Server Error", format!(r#"{{"ok":false,"error":"{}"}}"#, js(e.to_string()))),
            }
        }
    }
}

/// Sends the packet natively (the backend always runs on a real OS).
fn wol_net_native_send(
    packet: &wol_core::mac::MagicPacket,
    broadcast: &str,
) -> Result<wol_net::WakeResult, wol_net::WakeError> {
    wol_net::native::send(packet, broadcast)
}

fn handle_put_devices(store: &dyn Store, body: &str) -> Response {
    match wol_core::store::json::parse(body) {
        Ok(devices) => {
            if let Err(e) = store.save_all(&devices) {
                return json(500, "Internal Server Error", format!(r#"{{"ok":false,"error":"{}"}}"#, js(e.to_string())));
            }
            json(200, "OK", format!(r#"{{"ok":true,"count":{}}}"#, devices.len()))
        }
        Err(e) => json(400, "Bad Request", format!(r#"{{"ok":false,"error":"{}"}}"#, js(e.to_string()))),
    }
}

fn handle_probe(transport: &dyn ProbeTransport, body: &str) -> Response {
    let address = field(body, "address").unwrap_or_default();
    let method = field(body, "method").unwrap_or_else(|| "tcp".into());
    let port: u16 = field(body, "port").and_then(|p| p.parse().ok()).unwrap_or(22);
    let url = field(body, "url").unwrap_or_default();
    let timeout_ms: u64 = field(body, "timeout_ms")
        .and_then(|t| t.parse().ok())
        .unwrap_or(3000);

    let method = match method.as_str() {
        "ping" => ProbeMethod::Ping,
        "http" => ProbeMethod::Http,
        "manual" => ProbeMethod::Manual,
        _ => ProbeMethod::TcpPort,
    };

    let config = ProbeConfig {
        method,
        port,
        url,
        timeout_ms,
    };

    let report = probe_device(transport, &address, &config);
    json(
        200,
        "OK",
        format!(
            r#"{{"ok":true,"status":"{}","detail":"{}"}}"#,
            status_name(report.status),
            js(report.detail)
        ),
    )
}

fn status_name(s: DeviceStatus) -> &'static str {
    match s {
        DeviceStatus::Unknown => "unknown",
        DeviceStatus::Online => "online",
        DeviceStatus::Offline => "offline",
        DeviceStatus::Timeout => "timeout",
    }
}

fn handle_call(_body: &str) -> Response {
    // Reserved: the generic extension-call proxy. The front-end will POST
    // {method, params, host, port} here once self-hosted agents exist.
    json(
        501,
        "Not Implemented",
        r#"{"ok":false,"error":"扩展调用接口尚未启用"}"#.into(),
    )
}

/// Escape a string for embedding in a JSON string literal.
fn js(s: String) -> String {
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

/// A blocking HTTP GET returning `Ok(true)` on a 2xx response, `Ok(false)`
/// on timeout, `Err(())` on any other failure. Used by the HTTP probe.
pub fn get_with_timeout(url: &str, timeout: std::time::Duration) -> Result<bool, ()> {
    let parsed = parse_url(url).ok_or(())?;
    let addr = std::net::ToSocketAddrs::to_socket_addrs(&(parsed.0.as_str(), parsed.1))
        .map_err(|_| ())?
        .next()
        .ok_or(())?;
    let mut stream = std::net::TcpStream::connect_timeout(&addr, timeout).map_err(|_| ())?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|_| ())?;
    let path = parsed.2;
    let host = parsed.0;
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).map_err(|_| ())?;
    let mut response = String::new();
    stream.read_to_string(&mut response).map_err(|_| ())?;
    let status = response.lines().next().unwrap_or("");
    Ok(status.contains(" 200 ") || status.starts_with("HTTP/1.1 2"))
}

/// Splits an `http://host:port/path` URL into (host, port, path).
fn parse_url(url: &str) -> Option<(String, u16, String)> {
    let url = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://"))?;
    let (host, path) = match url.find('/') {
        Some(i) => (&url[..i], &url[i..]),
        None => (url, "/"),
    };
    let (host, port) = match host.split_once(':') {
        Some((h, p)) => (h.to_owned(), p.parse().ok()?),
        None => (host.to_owned(), 80),
    };
    Some((host, port, path.to_owned()))
}
