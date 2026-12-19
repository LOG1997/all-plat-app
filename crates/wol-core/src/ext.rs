//! The extension interface: a generic, transport-agnostic call mechanism
//! reserved for later self-hosted services on the target host.
//!
//! Wake-on-LAN only wakes a machine; it can't *do* anything with it. The
//! extension interface is the forward-compatible seam for the next steps
//! (querying a power-state agent, issuing "suspend", retrieving sensor data,
//! running a custom command on a self-hosted agent). It models calls as
//! named requests over a pluggable [`Transport`], so the platform supplies
//! the actual channel (HTTP to the agent, a future socket protocol, or — on
//! the web — routed through the backend proxy just like WOL) without the
//! core knowing which.
//!
//! # Why a generic interface?
//!
//! The target host must run *some* listener to be useful beyond WOL. By
//! defining [`CallRequest`]/[`CallResponse`] up front we can add agents
//! later without touching the device ledger, the UI shell or the adapters:
//! each new capability is just a new `method` string handled by the agent.

/// A request to a self-hosted service on a target host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRequest {
    /// The service/action to invoke, namespaced by a dotted path such as
    /// `"power.suspend"` or `"sensors.read"`. The agent decides what names
    /// exist; the core only carries them.
    pub method: String,
    /// A JSON-encoded parameter object (or `"null"`). Validation belongs to
    /// the agent, not the core.
    pub params: String,
    /// An idempotency/correlation token chosen by the caller, echoed back.
    pub request_id: String,
}

/// The response from a self-hosted service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallResponse {
    /// The request's correlation token.
    pub request_id: String,
    /// `true` when the method succeeded; `false` when the agent reported an
    /// error (details in `message`).
    pub ok: bool,
    /// A JSON-encoded result (or `"null"`), or an error message when
    /// `ok == false`.
    pub message: String,
}

/// The transport a platform supplies for extension calls.
///
/// Implementing this is how the web backend proxies extension calls to a
/// target (the browser itself cannot open raw sockets to arbitrary hosts),
/// while the desktop/mobile app may call the agent directly.
pub trait Extension: Send + Sync {
    /// Performs `request` against the service running on `host` (`address`
    /// is an IPv4 or a hostname; `port` is the agent's port) and returns
    /// the response.
    fn call(
        &self,
        host: &str,
        port: u16,
        request: &CallRequest,
    ) -> Result<CallResponse, CallError>;
}

/// Errors from an extension call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// The host or port is invalid.
    BadTarget(String),
    /// The request is malformed (empty method).
    BadRequest(String),
    /// The transport could not complete the call (network, timeout).
    Transport(String),
    /// The transport is not available on this platform.
    Unsupported,
}

impl core::fmt::Display for CallError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            CallError::BadTarget(m) => write!(f, "目标无效：{m}"),
            CallError::BadRequest(m) => write!(f, "请求无效：{m}"),
            CallError::Transport(m) => write!(f, "调用失败：{m}"),
            CallError::Unsupported => f.write_str("当前平台不支持扩展调用"),
        }
    }
}

impl std::error::Error for CallError {}

/// Validates a [`CallRequest`] is well-formed before dispatch.
pub fn validate_request(request: &CallRequest) -> Result<(), CallError> {
    if request.method.trim().is_empty() {
        return Err(CallError::BadRequest("method 不能为空".into()));
    }
    if request.request_id.trim().is_empty() {
        return Err(CallError::BadRequest("request_id 不能为空".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_requests() {
        let bad = CallRequest {
            method: "".into(),
            params: "null".into(),
            request_id: "r1".into(),
        };
        assert!(validate_request(&bad).is_err());

        let ok = CallRequest {
            method: "power.suspend".into(),
            params: "{}".into(),
            request_id: "r1".into(),
        };
        assert!(validate_request(&ok).is_ok());
    }
}
