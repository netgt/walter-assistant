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
pub struct ApiProfile {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub api_key: String,
    pub model_name: String,
    /// Кеш моделей, загруженный именно для этого профиля через `/models`.
    #[serde(default)]
    pub available_models: Vec<String>,
}

impl Default for ApiProfile {
    fn default() -> Self {
        Self {
            id: "default".to_string(),
            name: "Основной".to_string(),
            base_url: "https://api.deepseek.com/chat/completions".to_string(),
            api_key: String::new(),
            model_name: "deepseek-chat".to_string(),
            available_models: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RemoteDevice {
    pub device_id: String,
    pub email: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    // --- Модель ---
    pub api_profiles: Vec<ApiProfile>,
    pub active_profile: String,
    /// Legacy-поля активного профиля: используются существующим backend кодом.
    pub api_key: String,
    pub base_url: String,
    pub model_name: String,
    /// Пусто — поведение API по умолчанию; low/medium/high/max.
    pub reasoning_effort: String,
    // --- Поиск ---
    pub search_provider: String,
    pub yandex_key: String,
    pub yandex_url: String,
    /// Прямой DeepSeek Search API без model turn.
    pub deepseek_basic_url: String,
    pub deepseek_basic_key: String,
    pub deepseek_basic_count: u32,
    /// Anthropic native web_search_20250305 через model turn.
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
    // --- Связанные устройства по email ---
    pub remote_mail_enabled: bool,
    pub device_id: String,
    pub remote_mail_email: String,
    pub remote_mail_password: String,
    pub remote_mail_imap: String,
    pub remote_mail_smtp: String,
    pub remote_mail_allowed_senders: Vec<String>,
    pub remote_devices: Vec<RemoteDevice>,
    pub remote_mail_poll_seconds: u32,
    pub remote_mail_allow_scoped_system_actions: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            api_profiles: Vec::new(),
            active_profile: "default".to_string(),
            api_key: String::new(),
            base_url: "https://api.deepseek.com/chat/completions".to_string(),
            model_name: "deepseek-chat".to_string(),
            reasoning_effort: String::new(),
            yandex_key: String::new(),
            yandex_url: "https://searchapi.api.cloud.yandex.net/v2/web/search".to_string(),
            deepseek_basic_url: "https://api.deepseek.com/v1/tools".to_string(),
            deepseek_basic_key: String::new(),
            deepseek_basic_count: 10,
            deepseek_search_url: "https://api.deepseek.com/anthropic/v1".to_string(),
            deepseek_search_key: String::new(),
            deepseek_search_model: "deepseek-v4-flash".to_string(),
            search_provider: "yandex".to_string(),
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
            remote_mail_enabled: false,
            device_id: "desktop-home".to_string(),
            remote_mail_email: String::new(),
            remote_mail_password: String::new(),
            remote_mail_imap: "imap.mail.ru:993".to_string(),
            remote_mail_smtp: "smtp.mail.ru:465".to_string(),
            remote_mail_allowed_senders: Vec::new(),
            remote_devices: Vec::new(),
            remote_mail_poll_seconds: 60,
            remote_mail_allow_scoped_system_actions: false,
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
    /// Профили с обратной миграцией старого config и валидный активный id.
    pub fn normalized_profiles(&self) -> (Vec<ApiProfile>, String) {
        let mut profiles = if self.api_profiles.is_empty() {
            vec![ApiProfile {
                id: "default".to_string(),
                name: "Основной".to_string(),
                base_url: self.base_url.clone(),
                api_key: self.api_key.clone(),
                model_name: self.model_name.clone(),
                available_models: Vec::new(),
            }]
        } else {
            self.api_profiles.clone()
        };
        if profiles.is_empty() {
            profiles.push(ApiProfile::default());
        }
        let active = if profiles.iter().any(|profile| profile.id == self.active_profile) {
            self.active_profile.clone()
        } else {
            profiles[0].id.clone()
        };
        (profiles, active)
    }

    pub fn active_api_profile(&self) -> ApiProfile {
        let (profiles, active) = self.normalized_profiles();
        profiles.into_iter().find(|profile| profile.id == active).unwrap_or_default()
    }

    /// Синхронизирует профили и legacy-поля активного профиля.
    pub fn sync_profiles(&mut self) {
        let (profiles, active) = self.normalized_profiles();
        self.api_profiles = profiles;
        self.active_profile = active;
        let profile = self.active_api_profile();
        self.base_url = profile.base_url;
        self.api_key = profile.api_key;
        self.model_name = profile.model_name;
    }

    /// Словарь устройств с миграцией старого allowlist.
    pub fn normalized_remote_devices(&self) -> Vec<RemoteDevice> {
        if !self.remote_devices.is_empty() {
            return self.remote_devices.clone();
        }
        self.remote_mail_allowed_senders
            .iter()
            .map(|email| {
                let id = email
                    .split('@')
                    .next()
                    .unwrap_or("device")
                    .chars()
                    .map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' { ch.to_ascii_lowercase() } else { '-' })
                    .collect::<String>();
                RemoteDevice { device_id: id, email: email.clone() }
            })
            .collect()
    }

    pub fn selected_search_provider(&self) -> &str {
        match self.search_provider.as_str() {
            "deepseek_basic" | "deepseek_advanced" => self.search_provider.as_str(),
            _ => "yandex",
        }
    }

    /// Миграция поисковых endpoints: Yandex v1 больше не принимает запросы,
    /// а DeepSeek Search использует Anthropic `/messages`, не `/v1/tools/search/messages`.
    pub fn normalize_search_urls(&mut self) {
        if self.yandex_url.trim().is_empty() || self.yandex_url.contains("yandex.ru/search/xml") {
            self.yandex_url = "https://searchapi.api.cloud.yandex.net/v2/web/search".to_string();
        }
        if self.deepseek_search_url.trim_end_matches('/').ends_with("/v1/tools/search") {
            self.deepseek_search_url = "https://api.deepseek.com/anthropic/v1".to_string();
        }
    }

    pub fn path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("walter")
            .join("config.json")
    }

    pub fn load() -> Self {
        let mut config: Config = std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        config.sync_profiles();
        config.normalize_search_urls();
        config
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut config = self.clone();
        config.sync_profiles();
        config.normalize_search_urls();
        std::fs::write(path, serde_json::to_string_pretty(&config)?)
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

/// OpenAI-compatible `/models` endpoint из URL chat completions или базового API URL.
pub fn models_endpoint(base_url: &str) -> String {
    let url = base_url.trim().trim_end_matches('/');
    if url.ends_with("/models") {
        return url.to_string();
    }
    if let Some(prefix) = url.strip_suffix("/chat/completions") {
        return format!("{prefix}/models");
    }
    format!("{url}/models")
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

    #[test]
    fn profiles_migrate_and_switch_without_losing_legacy_values() {
        let mut config: Config = serde_json::from_str(
            r#"{"api_key":"secret-placeholder","base_url":"https://example.com/v1/chat/completions","model_name":"fixture-model"}"#,
        ).unwrap();
        config.sync_profiles();
        assert_eq!(config.api_profiles.len(), 1);
        assert_eq!(config.active_profile, "default");
        let second = ApiProfile {
            id: "second".to_string(),
            name: "Second".to_string(),
            base_url: "https://example.org/v1".to_string(),
            api_key: "other-placeholder".to_string(),
            model_name: "other-model".to_string(),
            available_models: vec!["fixture-alpha".to_string(), "fixture-beta".to_string()],
        };
        config.api_profiles.push(second);
        config.active_profile = "second".to_string();
        config.sync_profiles();
        assert_eq!(config.base_url, "https://example.org/v1");
        assert_eq!(config.api_key, "other-placeholder");
        assert_eq!(config.model_name, "other-model");
        assert_eq!(config.api_profiles[1].available_models, vec!["fixture-alpha", "fixture-beta"]);
    }

    #[test]
    fn models_endpoint_handles_common_api_urls() {
        assert_eq!(models_endpoint("https://example.com/v1/chat/completions"), "https://example.com/v1/models");
        assert_eq!(models_endpoint("https://example.com/v1"), "https://example.com/v1/models");
        assert_eq!(models_endpoint("https://example.com/v1/models"), "https://example.com/v1/models");
        assert_eq!(models_endpoint("https://example.com"), "https://example.com/models");
    }

    #[test]
    fn search_urls_migrate_to_supported_gateways() {
        let mut config = Config::default();
        config.yandex_url = "https://yandex.ru/search/xml".to_string();
        config.deepseek_search_url = "https://api.deepseek.com/v1/tools/search".to_string();
        config.normalize_search_urls();
        assert_eq!(config.yandex_url, "https://searchapi.api.cloud.yandex.net/v2/web/search");
        assert_eq!(config.deepseek_search_url, "https://api.deepseek.com/anthropic/v1");
    }

    #[test]
    fn remote_devices_migrate_from_allowlist() {
        let mut config = Config::default();
        config.remote_mail_allowed_senders = vec!["test@example.com".to_string()];
        let devices = config.normalized_remote_devices();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].device_id, "test");
        config.search_provider = "deepseek_basic".to_string();
        assert_eq!(config.selected_search_provider(), "deepseek_basic");
        config.search_provider = "unknown".to_string();
        assert_eq!(config.selected_search_provider(), "yandex");
    }
}
