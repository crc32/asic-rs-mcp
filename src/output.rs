use std::borrow::Cow;

use schemars::{json_schema, JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Structured tool response. Payload shape varies by tool; schema is a generic object.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ToolOutput(pub Value);

impl From<Value> for ToolOutput {
    fn from(value: Value) -> Self {
        Self(value)
    }
}

impl JsonSchema for ToolOutput {
    fn schema_name() -> Cow<'static, str> {
        "ToolOutput".into()
    }

    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "object",
            "additionalProperties": true
        })
    }
}

#[cfg(test)]
mod tests {
    use rmcp::handler::server::tool::schema_for_output;

    use super::*;

    #[test]
    fn output_schema_is_object() {
        let schema = schema_for_output::<ToolOutput>().expect("valid output schema");
        assert_eq!(schema.get("type").and_then(|v| v.as_str()), Some("object"));
    }
}
