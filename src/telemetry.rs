//! Frozen span field vocabulary (§6.7).
//!
//! Fields: `tool`, `ip`, `outcome`, `supported`, `cache_hit`. Duration is implicit
//! in the span. No tool arguments or results are ever recorded.

use std::future::Future;

use rmcp::model::Meta;
use serde_json::Value;
use tracing::Span;

pub mod fields {
    pub const TOOL: &str = "tool";
    pub const IP: &str = "ip";
    pub const OUTCOME: &str = "outcome";
    pub const SUPPORTED: &str = "supported";
    pub const CACHE_HIT: &str = "cache_hit";
}

/// Record whether the miner supported the requested capability.
pub fn record_supported(supported: bool) {
    Span::current().record(fields::SUPPORTED, supported);
}

/// Record whether the miner handle came from the connection cache.
pub fn record_cache_hit(cache_hit: bool) {
    Span::current().record(fields::CACHE_HIT, cache_hit);
}

/// Derive the frozen `outcome` value from a tool result payload.
pub fn outcome_from_value(value: &Value) -> &'static str {
    let Some(error) = value.get("error") else {
        return "ok";
    };
    match error.get("kind").and_then(Value::as_str) {
        None => "internal",
        Some("unsupported") => "unsupported",
        Some("not_found") => "not_found",
        Some("timeout") => "timeout",
        Some("connection") => "connection",
        Some("auth") => "auth",
        Some("invalid_input") => "invalid_input",
        Some("gated") => "gated",
        Some("target_denied") => "target_denied",
        Some("internal") => "internal",
        Some(_) => "internal",
    }
}

fn record_outcome(span: &Span, value: &Value) {
    let outcome = outcome_from_value(value);
    span.record(fields::OUTCOME, outcome);
    if outcome == "unsupported" {
        span.record(fields::SUPPORTED, false);
    }
}

fn tool_span(tool: &'static str, ip: Option<&str>, meta: Option<&Meta>) -> Span {
    let ip_field = ip.unwrap_or("");
    let span = tracing::info_span!(
        "mcp.tool",
        { fields::TOOL } = tool,
        { fields::IP } = ip_field,
        { fields::OUTCOME } = tracing::field::Empty,
        { fields::SUPPORTED } = tracing::field::Empty,
        { fields::CACHE_HIT } = tracing::field::Empty,
    );

    #[cfg(feature = "otel")]
    if let Some(meta) = meta {
        attach_remote_parent(&span, meta);
    }

    let _ = meta;
    span
}

/// Run a tool handler inside a single instrumented span.
pub async fn run_tool(
    tool: &'static str,
    ip: Option<&str>,
    meta: Option<&Meta>,
    operation: impl Future<Output = Value>,
) -> Value {
    let span = tool_span(tool, ip, meta);
    let _guard = span.enter();
    let result = operation.await;
    record_outcome(&span, &result);
    result
}

#[cfg(feature = "otel")]
fn attach_remote_parent(span: &Span, meta: &Meta) {
    use opentelemetry::propagation::TextMapPropagator;
    use opentelemetry_sdk::propagation::TraceContextPropagator;
    use tracing_opentelemetry::OpenTelemetrySpanExt;

    let traceparent = meta.get_traceparent();
    if traceparent.is_none() {
        return;
    }

    struct MetaCarrier<'a>(&'a Meta);

    impl opentelemetry::propagation::Extractor for MetaCarrier<'_> {
        fn get(&self, key: &str) -> Option<&str> {
            match key {
                "traceparent" => self.0.get_traceparent(),
                "tracestate" => self.0.get_tracestate(),
                _ => None,
            }
        }

        fn keys(&self) -> Vec<&str> {
            let mut keys = Vec::new();
            if self.0.get_traceparent().is_some() {
                keys.push("traceparent");
            }
            if self.0.get_tracestate().is_some() {
                keys.push("tracestate");
            }
            keys
        }
    }

    let propagator = TraceContextPropagator::new();
    let context = propagator.extract(&MetaCarrier(meta));
    span.set_parent(context);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcome_ok_for_success_payload() {
        let value = serde_json::json!({ "ip": "10.0.0.1", "ok": true });
        assert_eq!(outcome_from_value(&value), "ok");
    }

    #[test]
    fn outcome_reads_error_kind() {
        let value = serde_json::json!({
            "error": { "kind": "timeout", "message": "timed out" }
        });
        assert_eq!(outcome_from_value(&value), "timeout");
    }
}
