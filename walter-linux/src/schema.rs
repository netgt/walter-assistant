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

/// Разбор действия: строгий JSON, затем ремонт регулярками (обрезка/битый JSON).
pub fn parse_action(content: &str) -> Option<IntendedAction> {
    if let Ok(root) = serde_json::from_str::<Value>(content.trim()) {
        let obj = root.as_object()?;
        let s = |key: &str| -> String {
            obj.get(key)
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_default()
        };
        return Some(IntendedAction {
            action: s("action"),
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
        });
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
}
