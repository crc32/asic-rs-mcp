use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Unsupported,
    NotFound,
    Timeout,
    Connection,
    Auth,
    InvalidInput,
    Gated,
    TargetDenied,
    Internal,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ErrorPayload {
    pub kind: ErrorKind,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capability: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transient: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ToolErrorResponse {
    pub error: ErrorPayload,
}

impl ToolErrorResponse {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            error: ErrorPayload {
                kind,
                message: message.into(),
                ip: None,
                capability: None,
                transient: None,
            },
        }
    }

    pub fn with_ip(mut self, ip: impl Into<String>) -> Self {
        self.error.ip = Some(ip.into());
        self
    }

    pub fn with_capability(mut self, capability: impl Into<String>) -> Self {
        self.error.capability = Some(capability.into());
        self
    }

    pub fn with_transient(mut self, transient: bool) -> Self {
        self.error.transient = Some(transient);
        self
    }

    pub fn to_value(self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| {
            serde_json::json!({
                "error": {
                    "kind": "internal",
                    "message": "failed to serialize error response"
                }
            })
        })
    }
}

pub fn unsupported(capability: &str, ip: &str) -> Value {
    crate::telemetry::record_supported(false);
    ToolErrorResponse::new(
        ErrorKind::Unsupported,
        format!("miner at {ip} does not support {capability}"),
    )
    .with_ip(ip)
    .with_capability(capability)
    .to_value()
}

pub fn target_denied(ip: &str) -> Value {
    ToolErrorResponse::new(
        ErrorKind::TargetDenied,
        format!("miner IP {ip} is not in the configured allowlist"),
    )
    .with_ip(ip)
    .to_value()
}

pub fn invalid_input(message: impl Into<String>) -> Value {
    ToolErrorResponse::new(ErrorKind::InvalidInput, message).to_value()
}

pub fn gated(tool: &str) -> Value {
    ToolErrorResponse::new(
        ErrorKind::Gated,
        format!("tool {tool} is disabled in server configuration"),
    )
    .to_value()
}

pub fn not_found(ip: &str) -> Value {
    ToolErrorResponse::new(
        ErrorKind::NotFound,
        format!("no miner found at {ip}"),
    )
    .with_ip(ip)
    .to_value()
}

pub fn from_anyhow(err: &anyhow::Error, ip: Option<&str>) -> Value {
    use asic_rs::core::errors::RPCError;

    if let Some(rpc) = err.downcast_ref::<RPCError>() {
        let kind = match rpc {
            RPCError::ReadTimeout | RPCError::WriteTimeout => ErrorKind::Timeout,
            RPCError::ConnectionFailed
            | RPCError::ConnectionReset
            | RPCError::BrokenPipe => ErrorKind::Connection,
            _ => ErrorKind::Internal,
        };
        let mut response = ToolErrorResponse::new(kind, err.to_string());
        if let Some(ip) = ip {
            response = response.with_ip(ip);
        }
        if rpc.is_transient() {
            response = response.with_transient(true);
        }
        return response.to_value();
    }

    let mut response = ToolErrorResponse::new(ErrorKind::Internal, err.to_string());
    if let Some(ip) = ip {
        response = response.with_ip(ip);
    }
    response.to_value()
}
