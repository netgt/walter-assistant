use regex::Regex;
use serde_json::Value;

/// Одно действие модели для исполнения приложением.
#[derive(Debug, Clone, Default)]
pub struct IntendedAction {
    pub action: String,
    pub app: String,
    pub title: String,
    pub when_: String,
    pub address: String,
    pub reply: String,
    pub query: String,
    pub path: String,
    pub new: String,
    pub from: String,
    pub to: String,
}

const ACTION_PATTERN: &str = r#""action"\s*:\s*"([a-z_]+)""#;

fn field_re(name: &str) -> String {
    format!(r#""{name}"\s*:\s*"((?:[^"\\]|\\.)*)""#)
}

fn unescape(raw: &str) -> String {
    raw.replace("\\\"", "\"").replace("\\n", "\n").replace("\\\\", "\\")
}

fn xml_unescape(raw: &str) -> String {
    raw.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// Значение параметра может быть без закрывающего тега, а после него Flash
/// иногда дописывает JSON-хвост (`","path":null,...`). Отрезаем только хвост.
fn parameter_value(raw: &str) -> String {
    let mut value = raw.trim();
    if let Some(position) = value.find("</parameter>") {
        value = &value[..position];
    } else {
        for close in ["</invoke>", "</tool_calls>", "</calls>"] {
            if let Some(position) = value.find(close) {
                value = &value[..position];
                break;
            }
        }
    }
    for field in ["path", "new", "from", "to"] {
        let needle = format!("\",\"{field}\":");
        if let Some(position) = value.rfind(&needle) {
            value = &value[..position];
            break;
        }
    }
    let decoded = xml_unescape(value.trim());
    if decoded.trim() == "null" { String::new() } else { decoded }
}

/// Некоторые DeepSeek-совместимые ответы используют XML/DSML вместо IntendedAction
/// JSON. Параметры разбираются терпимо к незакрытым тегам и JSON-хвосту; имена
/// действий всё равно проверяются обычным CORE_ACTIONS.
fn parse_xml_tool_call(content: &str) -> Option<IntendedAction> {
    let invoke = Regex::new(r#"(?s)<invoke\s+name=[\"']([a-zA-Z_]+)[\"'][^>]*>(.*)"#).ok()?;
    let captures = invoke.captures(content)?;
    let action = captures.get(1)?.as_str().to_lowercase();
    let body = captures.get(2)?.as_str();
    let parameter = Regex::new(r#"(?s)<parameter\s+name=[\"']([a-zA-Z_]+)[\"'][^>]*>"#).ok()?;
    let matches: Vec<_> = parameter.captures_iter(body).collect();
    let mut fields: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for (index, captures) in matches.iter().enumerate() {
        let name = captures.get(1)?.as_str().to_string();
        let value_start = captures.get(0)?.end();
        let value_end = matches
            .get(index + 1)
            .and_then(|next| next.get(0))
            .map(|m| m.start())
            .unwrap_or(body.len());
        fields.insert(name, parameter_value(&body[value_start..value_end]));
    }
    let s = |name: &str| fields.get(name).cloned().unwrap_or_default();
    Some(IntendedAction {
        action,
        app: s("app"),
        title: s("title"),
        when_: s("when"),
        address: s("address"),
        reply: s("reply"),
        query: s("query"),
        path: s("path"),
        new: s("new"),
        from: s("from"),
        to: s("to"),
    })
}

/// Собирает IntendedAction из плоского объекта аргументов.
fn action_from_fields(fields: &serde_json::Map<String, Value>, action: String) -> IntendedAction {
    let s = |key: &str| -> String {
        fields
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_default()
    };
    IntendedAction {
        action,
        app: s("app"),
        title: s("title"),
        when_: s("when"),
        address: s("address"),
        reply: s("reply"),
        query: s("query"),
        path: s("path"),
        new: s("new"),
        from: s("from"),
        to: s("to"),
    }
}

/// Аргументы native function-call: объект либо JSON-строка с объектом.
fn function_arguments(value: Option<&Value>) -> Option<serde_json::Map<String, Value>> {
    match value? {
        Value::Object(map) => Some(map.clone()),
        Value::String(raw) => serde_json::from_str::<Value>(raw)
            .ok()?
            .as_object()
            .cloned(),
        _ => None,
    }
}

/// Flash иногда использует native-style `{"name":"shell_run","arguments":{...}}`
/// или вложенный `{"function":{...}}`. Это тот же IntendedAction, только с другим
/// конвертом; имена действий всё равно проверяются обычным CORE_ACTIONS.
fn action_from_native_call(root: &Value) -> Option<IntendedAction> {
    let object = root.as_object()?;
    if let Some(calls) = object.get("tool_calls").and_then(Value::as_array) {
        return calls.first().and_then(action_from_native_call);
    }
    let function = object.get("function").and_then(Value::as_object).unwrap_or(object);
    let name = function
        .get("name")
        .or_else(|| object.get("tool"))
        .and_then(Value::as_str)?
        .trim()
        .to_lowercase();
    if name.is_empty() {
        return None;
    }
    let arguments = function
        .get("arguments")
        .or_else(|| function.get("parameters"))
        .or_else(|| object.get("arguments"))
        .or_else(|| object.get("parameters"));
    let fields = function_arguments(arguments).unwrap_or_default();
    Some(action_from_fields(&fields, name))
}

/// JSON-конверт function call внутри `<tool_call>` / `<function_call>`.
fn parse_native_tag(content: &str) -> Option<IntendedAction> {
    for tag in ["tool_call", "function_call"] {
        let pattern = format!(r#"(?s)<{tag}[^>]*>(.*?)</{tag}>"#);
        let regex = Regex::new(&pattern).ok()?;
        let Some(captures) = regex.captures(content) else {
            continue;
        };
        let body = captures.get(1)?.as_str().trim();
        let body = body.strip_prefix("```json").or_else(|| body.strip_prefix("```")).unwrap_or(body);
        let body = body.strip_suffix("```").unwrap_or(body).trim();
        if let Ok(root) = serde_json::from_str::<Value>(body) {
            if let Some(action) = action_from_native_call(&root) {
                return Some(action);
            }
        }
    }
    None
}

/// Разбор действия: строгий JSON, XML tool_calls (DeepSeek XML fallback), затем ремонт регулярками.
pub fn parse_action(content: &str) -> Option<IntendedAction> {
    let normalized = normalize_dsml(content);
    if normalized.contains("<invoke") {
        if let Some(action) = parse_xml_tool_call(&normalized) {
            return Some(action);
        }
    }
    if let Some(action) = parse_native_tag(&normalized) {
        return Some(action);
    }
    if let Ok(root) = serde_json::from_str::<Value>(content.trim()) {
        if let Some(action) = root.as_object().and_then(|obj| obj.get("action")).and_then(Value::as_str) {
            return Some(action_from_fields(root.as_object()?, action.to_lowercase()));
        }
        // Flash иногда присылает финальный JSON без поля action: {"reply":"..."}.
        // Это однозначный финальный ответ, поэтому трактуем его как chat.
        if let Some(object) = root.as_object() {
            if let Some(reply) = object.get("reply").and_then(Value::as_str) {
                return Some(action_from_fields(object, "chat".to_string()));
            }
        }
        if let Some(action) = action_from_native_call(&root) {
            return Some(action);
        }
        if let Some(array) = root.as_array() {
            if let Some(action) = array.first().and_then(action_from_native_call) {
                return Some(action);
            }
        }
        return None;
    }
    let action = Regex::new(ACTION_PATTERN).ok()?.captures(content)?.get(1)?.as_str().to_string();
    let grab = |name: &str| -> String {
        Regex::new(&field_re(name))
            .ok()
            .and_then(|r| r.captures(content))
            .and_then(|c| c.get(1))
            .map(|m| unescape(m.as_str()))
            .unwrap_or_default()
    };
    Some(IntendedAction {
        action,
        app: grab("app"),
        title: grab("title"),
        when_: grab("when"),
        address: grab("address"),
        reply: grab("reply"),
        query: grab("query"),
        path: grab("path"),
        new: grab("new"),
        from: grab("from"),
        to: grab("to"),
    })
}

/// DeepSeek Flash иногда использует нативную разметку DSML вместо JSON:
/// `<｜｜DSML｜｜ invoke name="shell_run">...`. Приводим её к обычному XML,
/// который разбирает существующий parse_xml_tool_call. Содержимое не меняется.
fn normalize_dsml(content: &str) -> String {
    let opening = Regex::new(r"<\s*[｜|]{1,2}\s*DSML\s*[｜|]{1,2}\s*").unwrap();
    let closing = Regex::new(r"</\s*[｜|]{1,2}\s*DSML\s*[｜|]{1,2}\s*").unwrap();
    let normalized = opening.replace_all(content, "<");
    closing.replace_all(&normalized, "</").to_string()
}

/// Каноническое представление действия для контекста модели. Любой принятый
/// формат (DSML/XML/native) превращается в один и тот же JSON, чтобы модель
/// не копировала собственную нестандартную разметку в следующих шагах.
pub fn action_to_json(action: &IntendedAction) -> String {
    let field = |value: &str| -> Value {
        if value.is_empty() {
            Value::Null
        } else {
            Value::String(value.to_string())
        }
    };
    serde_json::json!({
        "action": action.action,
        "app": field(&action.app),
        "title": field(&action.title),
        "when": field(&action.when_),
        "address": field(&action.address),
        "reply": field(&action.reply),
        "query": field(&action.query),
        "path": field(&action.path),
        "new": field(&action.new),
        "from": field(&action.from),
        "to": field(&action.to),
    })
    .to_string()
}

/// Безопасная классификация сбоя схемы для journal и текста автоповтора.
/// Содержимое ответа модели не логируется и не отправляется наружу.
pub fn schema_failure_reason(content: &str) -> &'static str {
    let text = content.trim();
    if text.is_empty() {
        return "пустой ответ";
    }
    if text.contains("DSML") {
        return "нераспознанный DSML tool call";
    }
    if text.contains("<tool_call") || text.contains("<function_call") {
        return "нераспознанный native tool call";
    }
    if text.contains("\"name\"") && text.contains("\"arguments\"") {
        return "native call без корректных аргументов";
    }
    if !text.contains("\"action\"") {
        if text.contains("\"reply\"") {
            return "JSON без поля action";
        }
        return "обычный текст вместо JSON-действия";
    }
    if text.contains("```") {
        return "markdown-блок без распознанного JSON-действия";
    }
    "JSON вокруг action не распознан"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_strict_json() {
        let raw = r#"{"action":"file_read","query":null,"path":"/home/user/a.txt","new":null,"reply":null}"#;
        let a = parse_action(raw).unwrap();
        assert_eq!(a.action, "file_read");
        assert_eq!(a.path, "/home/user/a.txt");
    }

    #[test]
    fn repairs_truncated_json() {
        let raw = r#"{"action":"chat","reply":"Привет, мир"}"#;
        let a = parse_action(raw).unwrap();
        assert_eq!(a.action, "chat");
        assert_eq!(a.reply, "Привет, мир");
    }

    #[test]
    fn extracts_action_from_broken_wrapper() {
        let raw = r#"Текст {"action":"web_search","query":"rust gtk4 wayland"}"#;
        let a = parse_action(raw).unwrap();
        assert_eq!(a.action, "web_search");
        assert_eq!(a.query, "rust gtk4 wayland");
    }

    #[test]
    fn unescapes_newlines() {
        let raw = r#"{"action":"chat","reply":"строка1\nстрока2"}"#;
        let a = parse_action(raw).unwrap();
        assert!(a.reply.contains('\n'));
    }

    #[test]
    fn parses_xml_tool_calls_with_multiline_query() {
        let raw = r#"<tool_calls>
<invoke name="shell_run">
<parameter name="query" string="true">python3 - <<'PY'
if 2 < 3:
    print('ok')
PY</parameter>
</invoke>
</tool_calls>"#;
        let action = parse_action(raw).unwrap();
        assert_eq!(action.action, "shell_run");
        assert!(action.query.contains("if 2 < 3:"));
        assert!(action.query.contains("print('ok')"));
    }

    #[test]
    fn parses_xml_chat_and_entities() {
        let raw = r#"<tool_calls><invoke name="chat"><parameter name="reply">A &lt; B &amp; C</parameter></invoke></tool_calls>"#;
        let action = parse_action(raw).unwrap();
        assert_eq!(action.action, "chat");
        assert_eq!(action.reply, "A < B & C");
    }

    #[test]
    fn parses_deepseek_dsml_tool_calls() {
        let raw = r#"
<｜｜DSML｜｜ calls>
<｜｜DSML｜｜ invoke name="shell_run">
<｜｜DSML｜｜ parameter name="app" string="false">null</｜｜DSML｜｜ parameter>
<｜｜DSML｜｜ parameter name="query" string="true">echo "ok"
uname -a</｜｜DSML｜｜ parameter>
</｜｜DSML｜｜ invoke>
</｜｜DSML｜｜ calls>"#;
        let action = parse_action(raw).expect("DSML call should parse");
        assert_eq!(action.action, "shell_run");
        assert_eq!(action.query, "echo \"ok\"\nuname -a");
        assert!(action.app.is_empty());
    }

    #[test]
    fn parses_native_function_call_json_and_string_arguments() {
        let raw = r#"{"name":"shell_run","arguments":{"query":"echo ok"}}"#;
        let action = parse_action(raw).unwrap();
        assert_eq!(action.action, "shell_run");
        assert_eq!(action.query, "echo ok");

        let raw = r#"{"function":{"name":"chat","arguments":"{\"reply\":\"Готово\"}"}}"#;
        let action = parse_action(raw).unwrap();
        assert_eq!(action.action, "chat");
        assert_eq!(action.reply, "Готово");
    }

    #[test]
    fn parses_flash_tool_call_tag_and_normalizes_action_case() {
        let raw = r#"<tool_call>{"name":"Chat","arguments":{"reply":"Ответ"}}</tool_call>"#;
        let action = parse_action(raw).unwrap();
        assert_eq!(action.action, "chat");
        assert_eq!(action.reply, "Ответ");

        let action = parse_action(r#"{"action":"Chat","reply":"Ответ"}"#).unwrap();
        assert_eq!(action.action, "chat");
    }

    #[test]
    fn parses_hybrid_dsml_without_closing_tags_or_with_json_tail() {
        let raw = r#"
<｜｜DSML｜｜calls>
<｜｜DSML｜｜invoke name="shell_run">
<｜｜DSML｜｜parameter name="app" string="false">null</｜｜DSML｜｜ parameter>
<｜｜DSML｜｜parameter name="query" string="true">echo 'ok'","path":null,"new":null,"from":null,"to":null}"#;
        let action = parse_action(raw).expect("hybrid DSML should parse");
        assert_eq!(action.action, "shell_run");
        assert_eq!(action.query, "echo 'ok'");
        assert!(action.app.is_empty());
    }

    #[test]
    fn canonical_action_json_round_trips() {
        let original = parse_action(r#"{"action":"chat","reply":"Готово","query":null}"#).unwrap();
        let canonical = action_to_json(&original);
        let parsed = parse_action(&canonical).unwrap();
        assert_eq!(parsed.action, "chat");
        assert_eq!(parsed.reply, "Готово");
        assert!(canonical.starts_with("{\"action\":\"chat\""));
    }

    #[test]
    fn treats_reply_without_action_as_final_chat() {
        let action = parse_action(r#"{"reply":"Готово, всё проверено."}"#).unwrap();
        assert_eq!(action.action, "chat");
        assert_eq!(action.reply, "Готово, всё проверено.");
    }

    #[test]
    fn classifies_schema_failure_without_exposing_content() {
        assert_eq!(schema_failure_reason("  "), "пустой ответ");
        let prose = "Готово, всё проверено: секретный текст";
        let reason = schema_failure_reason(prose);
        assert_eq!(reason, "обычный текст вместо JSON-действия");
        assert!(!reason.contains("секретный"));
        assert_eq!(
            schema_failure_reason(r#"{"name":"shell_run","arguments":42}"#),
            "native call без корректных аргументов"
        );
        assert_eq!(
            schema_failure_reason("<｜｜DSML｜｜ calls><｜｜DSML｜｜ invoke name=\"x\">"),
            "нераспознанный DSML tool call"
        );
    }
}
