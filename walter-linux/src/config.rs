use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MailAccount {
    pub label: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub user: String,
    pub pass: String,
    pub last_uid: u32,
}

/// Ассоциация типа файла с внешней командой открытия (как в файловых менеджерах).
/// Команда может содержать %f — заменяется путём файла.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FileAssociation {
    pub ext: String,
    pub command: String,
}

impl Default for FileAssociation {
    fn default() -> Self {
        Self { ext: String::new(), command: String::new() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    // --- Модель ---
    pub api_key: String,
    pub base_url: String,
    pub model_name: String,
    /// Пусто — поведение API по умолчанию; low/medium/high/max.
    pub reasoning_effort: String,
    // --- Поиск ---
    pub yandex_key: String,
    pub yandex_url: String,
    pub deepseek_search_url: String,
    pub deepseek_search_key: String,
    pub deepseek_search_model: String,
    pub deepseek_search_max_uses: u32,
    // --- Визуальные инструменты ---
    /// Команда браузера (Chromium для CLI-рендера --render).
    pub browser_executable: String,
    /// Одна строка: команда терминала вместе с оболочкой (напр. "alacritty -e bash" или "fish").
    pub terminal_command: String,
    // --- Просмотр файлов ---
    pub file_associations: Vec<FileAssociation>,
    pub default_text_editor: String,
    // --- Интеграции: настраиваются через чат (конструктор навыков, config_set) ---
    pub calendar_paths: Vec<String>,
    pub caldav_url: String,
    pub caldav_user: String,
    pub caldav_pass: String,
    pub mail_accounts: Vec<MailAccount>,
    pub schedule_tasks: Vec<crate::schedule::ScheduleTask>,
    pub event_filters: Vec<crate::filters::EventRule>,
    pub watch_mail_minutes: u32,
    pub notifications_enabled: bool,
    pub yandex_disk_token: String,
    pub google_drive_token: String,
    pub tg_api_id: i32,
    pub tg_api_hash: String,
    pub loop_server_url: String,
    pub loop_token: String,
    pub loop_last_ts: i64,
    pub max_token: String,
    pub max_offset: i64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            base_url: "https://api.deepseek.com/chat/completions".to_string(),
            model_name: "deepseek-chat".to_string(),
            reasoning_effort: String::new(),
            yandex_key: String::new(),
            yandex_url: "https://yandex.ru/search/xml".to_string(),
            deepseek_search_url: "https://api.deepseek.com/anthropic/v1".to_string(),
            deepseek_search_key: String::new(),
            deepseek_search_model: "deepseek-v4-flash".to_string(),
            deepseek_search_max_uses: 5,
            browser_executable: default_browser_executable(),
            terminal_command: default_shell(),
            file_associations: Vec::new(),
            default_text_editor: "alacritty -e micro %f".to_string(),
            calendar_paths: Vec::new(),
            caldav_url: String::new(),
            caldav_user: String::new(),
            caldav_pass: String::new(),
            mail_accounts: Vec::new(),
            schedule_tasks: Vec::new(),
            event_filters: Vec::new(),
            watch_mail_minutes: 5,
            notifications_enabled: true,
            yandex_disk_token: String::new(),
            google_drive_token: String::new(),
            tg_api_id: 0,
            tg_api_hash: String::new(),
            loop_server_url: String::new(),
            loop_token: String::new(),
            loop_last_ts: 0,
            max_token: String::new(),
            max_offset: 0,
        }
    }
}

fn default_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "/bin/bash".to_string())
}

fn default_browser_executable() -> String {
    let local = dirs::home_dir()
        .map(|home| home.join(".local/bin/chromium-walter"))
        .filter(|path| path.exists())
        .map(|path| path.to_string_lossy().to_string());
    local.unwrap_or_else(|| "chromium".to_string())
}

impl Config {
    pub fn path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("walter")
            .join("config.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)
    }

    /// Команда открытия файла: ассоциация по расширению или текстовый редактор по умолчанию.
    /// Возвращает argv (первый элемент — программа), %f уже заменён.
    pub fn open_command_for(&self, path: &str) -> Vec<String> {
        let ext = std::path::Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .unwrap_or_default();
        let template = self
            .file_associations
            .iter()
            .find(|a| !a.ext.is_empty() && a.ext.to_lowercase() == ext)
            .map(|a| a.command.clone())
            .unwrap_or_else(|| self.default_text_editor.clone());
        split_command(&template, path)
    }
}

/// Разбивает команду-шаблон на argv, заменяя %f путём файла.
fn split_command(template: &str, path: &str) -> Vec<String> {
    if template.trim().is_empty() {
        return Vec::new();
    }
    let mut argv: Vec<String> = template.split_whitespace().map(str::to_string).collect();
    for arg in argv.iter_mut() {
        if arg == "%f" {
            *arg = path.to_string();
        } else if arg.contains("%f") {
            *arg = arg.replace("%f", path);
        }
    }
    argv
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_json_gets_defaults() {
        let config: Config = serde_json::from_str(r#"{"api_key":"k"}"#).unwrap();
        assert_eq!(config.api_key, "k");
        assert_eq!(config.base_url, Config::default().base_url);
        assert_eq!(config.model_name, "deepseek-chat");
        assert_eq!(config.reasoning_effort, "");
        assert!(config.notifications_enabled);
        assert!(config.calendar_paths.is_empty());
        assert_eq!(config.deepseek_search_key, "");
    }

    #[test]
    fn open_command_replaces_percent_f() {
        let mut config = Config::default();
        config.default_text_editor = "alacritty -e micro %f".to_string();
        let argv = config.open_command_for("/tmp/a b.txt");
        assert_eq!(argv, vec!["alacritty", "-e", "micro", "/tmp/a b.txt"]);
    }

    #[test]
    fn open_command_uses_association() {
        let mut config = Config::default();
        config.file_associations = vec![FileAssociation { ext: "docx".to_string(), command: "r7-office --view=%f".to_string() }];
        let argv = config.open_command_for("/tmp/договор.docx");
        assert_eq!(argv, vec!["r7-office", "--view=/tmp/договор.docx"]);
    }
}
