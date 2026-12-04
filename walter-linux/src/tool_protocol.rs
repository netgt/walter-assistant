//! Протокол внешних инструментов Walter, версия 1.
//!
//! Языконезависимый JSON-контракт между Walter и внешними исполняемыми
//! инструментами. Внешний инструмент — отдельный исполняемый файл, описанный
//! манифестом [`ToolManifest`]. Walter пишет на stdin процесса один
//! [`ToolRequest`] (JSON) и читает из stdout один [`ToolResponse`] (JSON).
//!
//! `args` — произвольный [`serde_json::Value`]: формат определяет сам
//! инструмент, поэтому протокол работает с инструментами на любом языке.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Версия протокола, которую объявляют и ожидают обе стороны.
pub const PROTOCOL_VERSION: &str = "1";

/// Таймаут действия по умолчанию, секунды.
pub const DEFAULT_TIMEOUT_SECS: u64 = 60;

/// Манифест одного внешнего инструмента (файл `*.json` в каталоге инструментов).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolManifest {
    pub name: String,
    pub version: String,
    pub protocol: String,
    pub executable: String,
    pub description: String,
    pub actions: Vec<ToolAction>,
    pub background: Option<BackgroundSpec>,
}

impl Default for ToolManifest {
    fn default() -> Self {
        Self {
            name: String::new(),
            version: String::new(),
            protocol: PROTOCOL_VERSION.to_string(),
            executable: String::new(),
            description: String::new(),
            actions: Vec::new(),
            background: None,
        }
    }
}

/// Одно действие инструмента, которое модель может вызвать по имени.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolAction {
    pub name: String,
    pub description: String,
    pub usage: String,
    pub timeout_secs: u64,
    /// Служебные poll/watch действия не показываются модели.
    pub hidden: bool,
}

impl Default for ToolAction {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            usage: String::new(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            hidden: false,
        }
    }
}

/// Параметры фонового (периодического) режима инструмента.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackgroundSpec {
    pub enabled: bool,
    pub interval_secs: u64,
    /// Скрытое poll/watch действие манифеста.
    pub action: String,
    /// poll — периодический вызов; stream — долгоживущий JSON Lines процесс.
    pub mode: String,
}

impl Default for BackgroundSpec {
    fn default() -> Self {
        Self { enabled: false, interval_secs: 0, action: String::new(), mode: "poll".to_string() }
    }
}

/// Запрос, который Walter пишет на stdin процесса инструмента.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolRequest {
    pub protocol: String,
    pub request_id: String,
    pub action: String,
    pub args: Value,
    pub cwd: String,
}

impl Default for ToolRequest {
    fn default() -> Self {
        Self {
            protocol: PROTOCOL_VERSION.to_string(),
            request_id: String::new(),
            action: String::new(),
            args: Value::Null,
            cwd: String::new(),
        }
    }
}

/// Ответ инструмента (один JSON-объект на stdout).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolResponse {
    pub request_id: String,
    pub ok: bool,
    pub data: Value,
    pub error: Option<String>,
}

impl Default for ToolResponse {
    fn default() -> Self {
        Self { request_id: String::new(), ok: false, data: Value::Null, error: None }
    }
}

/// Событие инструмента (для фоновых инструментов; ядро в v1 не обрабатывает).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolEvent {
    pub protocol: String,
    pub tool: String,
    pub source: String,
    pub text: String,
    /// Время события, миллисекунды Unix-эпохи.
    pub at: i64,
}

impl Default for ToolEvent {
    fn default() -> Self {
        Self {
            protocol: PROTOCOL_VERSION.to_string(),
            tool: String::new(),
            source: String::new(),
            text: String::new(),
            at: 0,
        }
    }
}

impl ToolManifest {
    /// Разобрать манифест из JSON-строки.
    pub fn parse(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| format!("неверный JSON манифеста: {e}"))
    }

    /// Загрузить и разобрать манифест из файла.
    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("читать {}: {e}", path.display()))?;
        Self::parse(&raw)
    }

    /// Проверка манифеста. Не исполняет код инструмента.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("имя инструмента пусто".to_string());
        }
        if !self.name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-') {
            return Err(format!("имя «{}» должно быть строчным (a-z, 0-9, _, -)", self.name));
        }
        if self.protocol != PROTOCOL_VERSION {
            return Err(format!(
                "протокол «{}» не поддерживается (ожидается «{PROTOCOL_VERSION}»)",
                self.protocol
            ));
        }
        if self.executable.trim().is_empty() {
            return Err(format!("«{}»: executable пуст", self.name));
        }
        if self.actions.is_empty() {
            return Err(format!("«{}»: нужен хотя бы один action", self.name));
        }
        let mut seen = std::collections::HashSet::new();
        for action in &self.actions {
            action.validate().map_err(|e| format!("«{}»: {e}", self.name))?;
            if !seen.insert(action.name.as_str()) {
                return Err(format!("«{}»: дубликат action «{}»", self.name, action.name));
            }
        }
        if let Some(bg) = &self.background {
            if bg.enabled && bg.interval_secs == 0 {
                return Err(format!(
                    "«{}»: background.interval_secs должен быть > 0 при enabled",
                    self.name
                ));
            }
        }
        Ok(())
    }
}

impl ToolAction {
    /// Проверка одного действия.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("имя action пусто".to_string());
        }
        if !self.name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
            return Err(format!("имя action «{}» должно быть snake_case (a-z, 0-9, _)", self.name));
        }
        if self.timeout_secs == 0 {
            return Err(format!("action «{}»: timeout_secs должен быть > 0", self.name));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_manifest() -> ToolManifest {
        ToolManifest {
            name: "echo_tool".to_string(),
            version: "1.0.0".to_string(),
            protocol: PROTOCOL_VERSION.to_string(),
            executable: "echo.sh".to_string(),
            description: "Тестовый инструмент".to_string(),
            actions: vec![ToolAction {
                name: "echo".to_string(),
                description: "Повторяет текст".to_string(),
                usage: "{\"text\":\"...\"}".to_string(),
                timeout_secs: 30,
                hidden: false,
            }],
            background: None,
        }
    }

    #[test]
    fn manifest_roundtrip() {
        let m = valid_manifest();
        let json = serde_json::to_string(&m).unwrap();
        let back: ToolManifest = serde_json::from_str(&json).unwrap();
        assert_eq!(m, back);
    }

    #[test]
    fn request_roundtrip() {
        let req = ToolRequest {
            protocol: PROTOCOL_VERSION.to_string(),
            request_id: "123-4-5".to_string(),
            action: "echo".to_string(),
            args: serde_json::json!({"text": "привет", "n": 2}),
            cwd: "/tmp".to_string(),
        };
        let json = serde_json::to_string(&req).unwrap();
        let back: ToolRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(req, back);
        assert_eq!(back.args["text"], "привет");
        assert_eq!(back.args["n"], 2);
    }

    #[test]
    fn response_roundtrip_ok_and_err() {
        let ok = ToolResponse {
            request_id: "r1".to_string(),
            ok: true,
            data: serde_json::json!({"out": "значение"}),
            error: None,
        };
        let json = serde_json::to_string(&ok).unwrap();
        assert_eq!(serde_json::from_str::<ToolResponse>(&json).unwrap(), ok);

        let err = ToolResponse {
            request_id: "r2".to_string(),
            ok: false,
            data: Value::Null,
            error: Some("сбой".to_string()),
        };
        let json = serde_json::to_string(&err).unwrap();
        assert_eq!(serde_json::from_str::<ToolResponse>(&json).unwrap(), err);
    }

    #[test]
    fn missing_fields_get_defaults() {
        let a: ToolAction = serde_json::from_str(r#"{"name":"x"}"#).unwrap();
        assert_eq!(a.timeout_secs, DEFAULT_TIMEOUT_SECS);
        assert_eq!(a.description, "");

        let m: ToolManifest = serde_json::from_str(r#"{"name":"t","executable":"e","actions":[]}"#).unwrap();
        assert_eq!(m.protocol, PROTOCOL_VERSION);
        assert_eq!(m.version, "");
        assert!(m.background.is_none());

        let r: ToolResponse = serde_json::from_str("{}").unwrap();
        assert!(!r.ok);
        assert_eq!(r.data, Value::Null);
        assert_eq!(r.error, None);
        assert_eq!(r.request_id, "");

        let req: ToolRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(req.protocol, PROTOCOL_VERSION);
        assert_eq!(req.args, Value::Null);
    }

    #[test]
    fn validate_accepts_valid_manifest() {
        assert!(valid_manifest().validate().is_ok());
    }

    #[test]
    fn validate_rejects_empty_name() {
        let mut m = valid_manifest();
        m.name = "".to_string();
        assert!(m.validate().is_err());
    }

    #[test]
    fn validate_rejects_bad_protocol() {
        let mut m = valid_manifest();
        m.protocol = "2".to_string();
        assert!(m.validate().unwrap_err().contains("протокол"));
    }

    #[test]
    fn validate_rejects_empty_executable_and_actions() {
        let mut m = valid_manifest();
        m.executable = "".to_string();
        assert!(m.validate().is_err());

        let mut m2 = valid_manifest();
        m2.actions.clear();
        assert!(m2.validate().is_err());
    }

    #[test]
    fn validate_rejects_duplicate_actions() {
        let mut m = valid_manifest();
        m.actions.push(m.actions[0].clone());
        assert!(m.validate().unwrap_err().contains("дубликат"));
    }

    #[test]
    fn validate_rejects_bad_action_name_and_zero_timeout() {
        let mut m = valid_manifest();
        m.actions[0].name = "Bad-Name".to_string();
        assert!(m.validate().is_err());

        let mut m2 = valid_manifest();
        m2.actions[0].timeout_secs = 0;
        assert!(m2.validate().is_err());
    }

    #[test]
    fn validate_background_interval() {
        let mut m = valid_manifest();
        m.background = Some(BackgroundSpec { enabled: true, interval_secs: 0, ..Default::default() });
        assert!(m.validate().is_err());

        m.background = Some(BackgroundSpec { enabled: true, interval_secs: 60, ..Default::default() });
        assert!(m.validate().is_ok());
    }
}
