use std::io::Read;

use crate::tool_protocol::{ToolRequest, ToolResponse, PROTOCOL_VERSION};

/// Запуск одного внешнего действия по JSON-протоколу Walter.
/// Ошибки не печатаются в stderr вместе с аргументами, чтобы не раскрывать секреты.
pub fn run(handler: impl FnOnce(&str, &serde_json::Value) -> Result<serde_json::Value, String>) {
    let mut raw = String::new();
    if let Err(error) = std::io::stdin().take(2_000_000).read_to_string(&mut raw) {
        emit_error("", error.to_string());
        return;
    }
    let request = match serde_json::from_str::<ToolRequest>(&raw) {
        Ok(request) => request,
        Err(error) => {
            emit_error("", format!("request JSON: {error}"));
            return;
        }
    };
    if request.protocol != PROTOCOL_VERSION {
        emit_error(&request.request_id, format!("protocol {} unsupported", request.protocol));
        return;
    }
    let response = match handler(&request.action, &request.args) {
        Ok(data) => ToolResponse {
            request_id: request.request_id,
            ok: true,
            data,
            error: None,
        },
        Err(error) => ToolResponse {
            request_id: request.request_id,
            ok: false,
            data: serde_json::Value::Null,
            error: Some(error),
        },
    };
    println!("{}", serde_json::to_string(&response).unwrap_or_else(|_| "{\"ok\":false}".to_string()));
}

fn emit_error(request_id: &str, error: String) {
    let response = ToolResponse {
        request_id: request_id.to_string(),
        ok: false,
        data: serde_json::Value::Null,
        error: Some(error),
    };
    println!("{}", serde_json::to_string(&response).unwrap_or_else(|_| "{\"ok\":false}".to_string()));
}

pub fn text(value: impl Into<String>) -> serde_json::Value {
    serde_json::Value::String(value.into())
}

pub fn string_arg<'a>(args: &'a serde_json::Value, key: &str) -> &'a str {
    args.get(key).and_then(|value| value.as_str()).unwrap_or("")
}
