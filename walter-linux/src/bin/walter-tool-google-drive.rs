//! Внешний JSON stdio-инструмент Walter «google-drive» (через rclone).
//!
//! Действия: `gdrive_setup`, `gdrive_status`, `gdrive_list`, `gdrive_read`,
//! `gdrive_write`. Хранит изолированный конфиг rclone
//! `$XDG_CONFIG_HOME/walter/rclone.conf` (по умолчанию `~/.config/walter/rclone.conf`)
//! с remote `wdrive`. Токен/refresh_token/содержимое конфига/QR никогда не
//! выводятся на stdout/stderr и не попадают в argv.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;

use walter_linux::tool_runtime;

/// Имя remote в изолированном конфиге rclone.
const REMOTE_NAME: &str = "wdrive";
/// Таймаут интерактивной авторизации (браузер), секунды.
const SETUP_TIMEOUT_SECS: &str = "300";
/// Таймаут обычных команд rclone, секунды.
const CMD_TIMEOUT_SECS: &str = "60";
/// Предел символов вывода `gdrive_read` (UTF-8 lossy).
const MAX_READ_CHARS: usize = 200_000;
/// Предел строк списка `gdrive_list`.
const MAX_LIST_ITEMS: usize = 200;

fn main() {
    tool_runtime::run(handle);
}

fn handle(action: &str, args: &Value) -> Result<Value, String> {
    match action {
        "gdrive_setup" => gdrive_setup(args),
        "gdrive_status" => gdrive_status(args),
        "gdrive_settings" => gdrive_status(args),
        "gdrive_list" => gdrive_list(args),
        "gdrive_read" => gdrive_read(args),
        "gdrive_write" => gdrive_write(args),
        other => Err(format!("google-drive: неизвестное действие «{other}»")),
    }
}

// ---------------------------------------------------------------------------
// Настройка
// ---------------------------------------------------------------------------

/// Путь к изолированному конфигу rclone.
fn config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("walter")
        .join("rclone.conf")
}

/// Поиск исполняемого rclone: сначала переменная окружения `RCLONE`, затем PATH.
fn find_rclone() -> Result<String, String> {
    if let Ok(env) = std::env::var("RCLONE") {
        let trimmed = env.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_string());
        }
    }
    let path_var = std::env::var("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join("rclone");
        if candidate.is_file() {
            return Ok(candidate.to_string_lossy().into_owned());
        }
    }
    Err("Google Drive не настроен: rclone не найден (задай переменную RCLONE или установи rclone).".to_string())
}

/// Понятное сообщение «нужна настройка» для действий, требующих готового remote.
fn setup_required_message() -> String {
    "Google Drive не настроен: сначала выполни действие gdrive_setup (нужен установленный rclone).".to_string()
}

/// Запуск `timeout <sec> rclone <args>` с `RCLONE_CONFIG` на изолированный конфиг.
/// stdout/stderr захватываются и наружу не возвращаются.
fn run_rclone(rclone: &str, timeout_secs: &str, args: &[&str]) -> Result<Output, String> {
    let cfg = config_path();
    Command::new("timeout")
        .arg(timeout_secs)
        .arg(rclone)
        .args(args)
        .env("RCLONE_CONFIG", &cfg)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("не удалось запустить rclone: {e}"))
}

/// `timeout` завершает процесс кодом 124, когда время вышло.
fn was_timed_out(output: &Output) -> bool {
    output.status.code() == Some(124)
}

/// Извлечение токена из stdout `rclone authorize`: JSON между маркерами
/// `--->` и `<---`. Возвращает компактный однострочный JSON токена.
/// Никогда не возвращает содержимое вне маркеров.
fn parse_auth_token(stdout: &str) -> Result<String, String> {
    let start = stdout
        .find("--->")
        .ok_or("в выводе rclone не найден маркер начала токена (--->)")?;
    let after_marker = &stdout[start + "--->".len()..];
    let end = after_marker
        .find("<---")
        .ok_or("в выводе rclone не найден маркер конца токена (<---)")?;
    let raw = after_marker[..end].trim();
    if raw.is_empty() {
        return Err("между маркерами не найден токен".to_string());
    }
    validate_token_json(raw)?;
    let value: Value = serde_json::from_str(raw).map_err(|e| format!("токен не является JSON: {e}"))?;
    serde_json::to_string(&value).map_err(|e| format!("не удалось сериализовать токен: {e}"))
}

/// Проверка, что токен — JSON-объект с непустыми access_token и refresh_token.
fn validate_token_json(raw: &str) -> Result<(), String> {
    let value: Value =
        serde_json::from_str(raw).map_err(|e| format!("токен не является валидным JSON: {e}"))?;
    let obj = value.as_object().ok_or("токен должен быть JSON-объектом")?;
    let access_ok = obj
        .get("access_token")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.is_empty());
    if !access_ok {
        return Err("в токене отсутствует непустое поле access_token".to_string());
    }
    let refresh_ok = obj
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.is_empty());
    if !refresh_ok {
        return Err("в токене отсутствует непустое поле refresh_token".to_string());
    }
    Ok(())
}

/// Содержимое INI-конфига для remote `wdrive`.
fn config_ini(token_json: &str) -> String {
    format!("[{REMOTE_NAME}]\ntype = drive\nscope = drive\ntoken = {token_json}\n")
}

/// Запись конфига: родительский каталог 0700, файл 0600. Токен в argv не попадает.
fn write_config_at(path: &Path, token_json: &str) -> Result<(), String> {
    let parent = path.parent().ok_or("не удалось определить каталог конфига")?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)
        .map_err(|e| format!("не удалось создать каталог конфига: {e}"))?;
    // Нормализуем права уже существующего каталога.
    std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("не удалось выставить права каталога конфига: {e}"))?;

    let content = config_ini(token_json);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("не удалось записать конфиг: {e}"))?;
    file.write_all(content.as_bytes())
        .map_err(|e| format!("не удалось записать конфиг: {e}"))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("не удалось выставить права конфига: {e}"))?;
    Ok(())
}

fn gdrive_setup(_args: &Value) -> Result<Value, String> {
    let rclone = find_rclone()?;
    let output = run_rclone(&rclone, SETUP_TIMEOUT_SECS, &["authorize", "drive"])?;
    if !output.status.success() {
        return Err(rclone_error(&output.stderr, &output.stdout, was_timed_out(&output)));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let token_json = parse_auth_token(&stdout)?;
    write_config_at(&config_path(), &token_json)?;

    let root = build_remote_spec("");
    let check = run_rclone(&rclone, CMD_TIMEOUT_SECS, &["lsd", &root])?;
    if !check.status.success() {
        return Err(rclone_error(&check.stderr, &check.stdout, was_timed_out(&check)));
    }
    Ok(tool_runtime::text(
        "Google Drive настроен: remote «wdrive» готов к работе.",
    ))
}

// ---------------------------------------------------------------------------
// Ошибки (без утечки токена/конфига)
// ---------------------------------------------------------------------------

/// Признак отзыва (retirement) общего OAuth-клиента rclone со стороны Google.
fn detect_retirement(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    const SIGNALS: &[&str] = &[
        "invalid_client",
        "unauthorized_client",
        "disabled_client",
        "deleted_client",
        "oauth client was not found",
        "client is not found",
        "client not found",
        "this app is blocked",
        "access blocked",
        "app is blocked",
        "client is retired",
        "client retired",
    ];
    SIGNALS.iter().any(|s| lower.contains(s))
}

/// Классифицирует вывод rclone в безопасное сообщение. Никогда не включает
/// stdout/stderr целиком (там могут быть токен, URL авторизации, QR).
fn rclone_error(stderr: &[u8], stdout: &[u8], timed_out: bool) -> String {
    if timed_out {
        return "Google Drive: rclone превысил время ожидания.".to_string();
    }
    let mut text = String::new();
    text.push_str(&String::from_utf8_lossy(stderr));
    text.push('\n');
    text.push_str(&String::from_utf8_lossy(stdout));
    let lower = text.to_ascii_lowercase();

    if detect_retirement(&text) {
        return "Google Drive: похоже, общий (встроенный) OAuth-клиент rclone отозван (retired) Google. \
                Настрой remote вручную через «rclone config drive», указав собственные client_id/client_secret, \
                затем импортируй его как wdrive.".to_string();
    }
    if lower.contains("invalid_grant")
        || lower.contains("token has been expired")
        || (lower.contains("refresh token") && lower.contains("invalid"))
    {
        return "Google Drive: токен недействителен или устарел — повтори gdrive_setup.".to_string();
    }
    if lower.contains("couldn't find")
        || lower.contains("directory not found")
        || lower.contains("file not found")
        || lower.contains("not found")
    {
        return "Google Drive: файл или папка не найдены.".to_string();
    }
    if lower.contains("forbidden")
        || lower.contains("insufficient")
        || lower.contains("permission denied")
        || lower.contains("403")
    {
        return "Google Drive: нет доступа (недостаточно прав).".to_string();
    }
    "Google Drive: rclone вернул ошибку (детали скрыты в целях безопасности).".to_string()
}

// ---------------------------------------------------------------------------
// Статус
// ---------------------------------------------------------------------------

fn gdrive_status(_args: &Value) -> Result<Value, String> {
    let rclone = find_rclone().map_err(|_| setup_required_message())?;
    if !config_path().is_file() {
        return Err(setup_required_message());
    }
    let root = build_remote_spec("");
    let output = run_rclone(&rclone, CMD_TIMEOUT_SECS, &["lsd", &root])?;
    if !output.status.success() {
        return Err(rclone_error(&output.stderr, &output.stdout, was_timed_out(&output)));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let count = stdout.lines().filter(|l| !l.trim().is_empty()).count();
    let text = format!(
        "Google Drive настроен через rclone OAuth: remote wdrive, доступ работает. \
         Legacy google_drive_token не используется и не нужен. Папок в корне My Drive: {count}. \
         Пустой корень не означает ошибку авторизации; Shared with me и Shared drives не входят в этот список."
    );
    Ok(serde_json::json!({
        "text": text,
        "ready": true,
        "count": count,
        "backend": "rclone",
        "legacy_token_required": false,
    }))
}

// ---------------------------------------------------------------------------
// Список
// ---------------------------------------------------------------------------

/// Один элемент вывода `rclone lsjson`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LsItem {
    name: String,
    path: String,
    size: i64,
    mime_type: String,
    mod_time: String,
    is_dir: bool,
}

/// Разбор JSON-массива `rclone lsjson` (поля Name/Path/Size/MimeType/ModTime/IsDir).
fn parse_lsjson(stdout: &str) -> Result<Vec<LsItem>, String> {
    let value: Value =
        serde_json::from_str(stdout).map_err(|e| format!("rclone lsjson: неверный JSON: {e}"))?;
    let arr = value.as_array().ok_or("rclone lsjson: ожидался JSON-массив")?;
    let mut items = Vec::with_capacity(arr.len());
    for entry in arr {
        let obj = entry.as_object().ok_or("rclone lsjson: элемент не является объектом")?;
        let name = obj
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let path = obj
            .get("Path")
            .and_then(|v| v.as_str())
            .unwrap_or(&name)
            .to_string();
        let size = obj.get("Size").and_then(|v| v.as_i64()).unwrap_or(0);
        let mime_type = obj
            .get("MimeType")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let mod_time = obj
            .get("ModTime")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let is_dir = obj.get("IsDir").and_then(|v| v.as_bool()).unwrap_or(false);
        items.push(LsItem { name, path, size, mime_type, mod_time, is_dir });
    }
    Ok(items)
}

/// Человекочитаемый размер.
fn human_size(bytes: i64) -> String {
    if bytes < 0 {
        return "?".to_string();
    }
    const UNITS: &[&str] = &["Б", "КБ", "МБ", "ГБ", "ТБ"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} Б")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// Ограниченный текстовый список для модели (без полного дампа имён сверх лимита).
fn format_ls(items: &[LsItem], path: &str) -> String {
    let location = if path.is_empty() { "/".to_string() } else { format!("/{path}") };
    let total = items.len();
    if total == 0 {
        return format!("GOOGLE DRIVE ({location}): пусто в My Drive. Это не ошибка OAuth; Shared with me и Shared drives не включены в этот список.");
    }
    let mut lines: Vec<String> = Vec::with_capacity(items.len().min(MAX_LIST_ITEMS));
    for item in items.iter().take(MAX_LIST_ITEMS) {
        let kind = if item.is_dir { "DIR " } else { "    " };
        let size = if item.is_dir { "-".to_string() } else { human_size(item.size) };
        let mime = if item.mime_type.is_empty() { "-".to_string() } else { item.mime_type.clone() };
        lines.push(format!("{kind} {size:>8} | {mime} | {} | {}", item.name, item.mod_time));
    }
    let mut out = format!("GOOGLE DRIVE ({location}, {total} объектов):\n");
    out.push_str(&lines.join("\n"));
    if total > MAX_LIST_ITEMS {
        out.push_str(&format!(
            "\n… и ещё {} объектов (показаны первые {MAX_LIST_ITEMS}).",
            total - MAX_LIST_ITEMS
        ));
    }
    out
}

fn gdrive_list(args: &Value) -> Result<Value, String> {
    let rclone = find_rclone().map_err(|_| setup_required_message())?;
    if !config_path().is_file() {
        return Err(setup_required_message());
    }
    let path = tool_runtime::string_arg(args, "query");
    let cleaned = clean_remote_path(path)?;
    let spec = build_remote_spec(&cleaned);
    let output =
        run_rclone(&rclone, CMD_TIMEOUT_SECS, &["lsjson", &spec, "--max-depth", "1"])?;
    if !output.status.success() {
        return Err(rclone_error(&output.stderr, &output.stdout, was_timed_out(&output)));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let items = parse_lsjson(&stdout)?;
    let text = format_ls(&items, &cleaned);
    Ok(serde_json::json!({ "text": text, "count": items.len() }))
}

// ---------------------------------------------------------------------------
// Чтение
// ---------------------------------------------------------------------------

fn gdrive_read(args: &Value) -> Result<Value, String> {
    let rclone = find_rclone().map_err(|_| setup_required_message())?;
    if !config_path().is_file() {
        return Err(setup_required_message());
    }
    let query = tool_runtime::string_arg(args, "query");
    let spec: Value = serde_json::from_str(query)
        .map_err(|_| "gdrive_read: query должен быть JSON {\"path\":\"...\"}".to_string())?;
    let path = spec["path"].as_str().ok_or("gdrive_read: нет path")?.to_string();
    let cleaned = clean_remote_path(&path)?;
    if cleaned.is_empty() {
        return Err("gdrive_read: path пуст".to_string());
    }
    let remote = build_remote_spec(&cleaned);
    let output = run_rclone(&rclone, CMD_TIMEOUT_SECS, &["cat", &remote])?;
    if !output.status.success() {
        return Err(rclone_error(&output.stderr, &output.stdout, was_timed_out(&output)));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let total = text.chars().count();
    let bounded: String = text.chars().take(MAX_READ_CHARS).collect();
    if total > MAX_READ_CHARS {
        return Ok(tool_runtime::text(format!(
            "{bounded}\n\n[файл обрезан: показано {MAX_READ_CHARS} из {total} символов]"
        )));
    }
    Ok(tool_runtime::text(bounded))
}

// ---------------------------------------------------------------------------
// Запись
// ---------------------------------------------------------------------------

/// Разрешение локального пути относительно `args.cwd`; абсолютный — как есть.
fn resolve_local(cwd: &str, local: &str) -> PathBuf {
    let local_path = Path::new(local);
    if local_path.is_absolute() {
        local_path.to_path_buf()
    } else {
        Path::new(cwd).join(local_path)
    }
}

/// Очистка remote-пути: без «:», без NUL, без «..», без ведущих «/».
fn clean_remote_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.contains('\0') {
        return Err("gdrive: путь содержит недопустимый символ".to_string());
    }
    if trimmed.contains(':') {
        return Err("gdrive: путь не должен содержать «:»".to_string());
    }
    let cleaned = trimmed.trim_start_matches('/');
    if cleaned.split('/').any(|c| c == "..") {
        return Err("gdrive: путь не должен содержать «..»".to_string());
    }
    Ok(cleaned.to_string())
}

/// Полный remote `wdrive:<path>` (пустой путь → `wdrive:`).
fn build_remote_spec(cleaned: &str) -> String {
    if cleaned.is_empty() {
        format!("{REMOTE_NAME}:")
    } else {
        format!("{REMOTE_NAME}:{cleaned}")
    }
}

fn gdrive_write(args: &Value) -> Result<Value, String> {
    let rclone = find_rclone().map_err(|_| setup_required_message())?;
    if !config_path().is_file() {
        return Err(setup_required_message());
    }
    let query = tool_runtime::string_arg(args, "query");
    let spec: Value = serde_json::from_str(query).map_err(|_| {
        "gdrive_write: query должен быть JSON {\"local\":\"...\",\"remote\":\"...\"}".to_string()
    })?;
    let local = spec["local"].as_str().ok_or("gdrive_write: нет local")?.to_string();
    let remote = spec["remote"].as_str().ok_or("gdrive_write: нет remote")?.to_string();
    let cwd = tool_runtime::string_arg(args, "cwd");

    let local_path = resolve_local(cwd, &local);
    let local_str = local_path.to_string_lossy().to_string();
    if !local_path.is_file() {
        return Err(format!("gdrive_write: локальный файл не найден: {local_str}"));
    }
    let cleaned = clean_remote_path(&remote)?;
    if cleaned.is_empty() {
        return Err("gdrive_write: remote пуст".to_string());
    }
    let remote_spec = build_remote_spec(&cleaned);
    let output = run_rclone(&rclone, CMD_TIMEOUT_SECS, &["copyto", &local_str, &remote_spec])?;
    if !output.status.success() {
        return Err(rclone_error(&output.stderr, &output.stdout, was_timed_out(&output)));
    }
    Ok(tool_runtime::text(format!(
        "Загружено: {local_str} → {remote_spec}"
    )))
}

// ---------------------------------------------------------------------------
// Тесты (dummy-фикстуры; реальные OAuth/файлы не используются)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const DUMMY_TOKEN: &str = r#"{"access_token":"DUMMY_ACCESS_TOKEN","token_type":"Bearer","refresh_token":"DUMMY_REFRESH_TOKEN","expiry":"2099-01-01T00:00:00Z"}"#;

    const LSJSON: &str = r#"[
      {"Path":"report.docx","Name":"report.docx","Size":12345,"MimeType":"application/vnd.openxmlformats-officedocument.wordprocessingml.document","ModTime":"2024-01-02T10:00:00Z","IsDir":false},
      {"Path":"photos","Name":"photos","Size":-1,"MimeType":"inode/directory","ModTime":"2024-01-01T09:00:00Z","IsDir":true}
    ]"#;

    fn unique_tmp_dir() -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("walter-gdrive-test-{}-{nanos}", std::process::id()))
    }

    // 1. Извлечение токена по маркерам.
    #[test]
    fn parse_auth_token_extracts_between_markers() {
        let stdout = format!(
            "If your browser doesn't open automatically go to the link\nWaiting for code...\n\
             Got code\nPaste the following into your remote config --->\n{DUMMY_TOKEN}\n<---\n"
        );
        let token = parse_auth_token(&stdout).unwrap();
        let parsed: Value = serde_json::from_str(&token).unwrap();
        assert_eq!(parsed["access_token"], "DUMMY_ACCESS_TOKEN");
        assert_eq!(parsed["refresh_token"], "DUMMY_REFRESH_TOKEN");
    }

    #[test]
    fn parse_auth_token_rejects_missing_markers() {
        assert!(parse_auth_token("no markers here").is_err());
        assert!(parse_auth_token("---> token <---").is_err(), "невалидный JSON");
        assert!(parse_auth_token(&format!("--->\n{DUMMY_TOKEN}\n<---")).is_ok());
    }

    #[test]
    fn validate_token_requires_access_and_refresh() {
        assert!(validate_token_json(DUMMY_TOKEN).is_ok());
        assert!(validate_token_json(r#"{"access_token":"a"}"#).is_err());
        assert!(validate_token_json(r#"{"refresh_token":"r"}"#).is_err());
        assert!(validate_token_json(r#"{"access_token":"","refresh_token":"r"}"#).is_err());
        assert!(validate_token_json("[]").is_err());
    }

    // 2. Права/содержимое конфига, roundtrip (без печати токена).
    #[test]
    fn config_roundtrip_permissions_and_content() {
        let dir = unique_tmp_dir();
        let conf = dir.join("walter").join("rclone.conf");
        write_config_at(&conf, DUMMY_TOKEN).unwrap();

        let read_back = std::fs::read_to_string(&conf).unwrap();
        assert_eq!(read_back, config_ini(DUMMY_TOKEN), "содержимое конфига не должно меняться");

        let file_mode = std::fs::metadata(&conf).unwrap().permissions().mode() & 0o777;
        assert_eq!(file_mode, 0o600, "файл конфига должен быть 0600");

        let parent = conf.parent().unwrap();
        let parent_mode = std::fs::metadata(parent).unwrap().permissions().mode() & 0o777;
        assert_eq!(parent_mode, 0o700, "каталог конфига должен быть 0700");

        // Токен никуда не печатается: проверяем только факт записи, не значение.
        let _ = std::fs::remove_dir_all(&dir);
    }

    // 3. Разбор lsjson.
    #[test]
    fn parse_lsjson_fields() {
        let items = parse_lsjson(LSJSON).unwrap();
        assert_eq!(items.len(), 2);

        assert_eq!(items[0].name, "report.docx");
        assert_eq!(items[0].path, "report.docx");
        assert_eq!(items[0].size, 12345);
        assert!(!items[0].is_dir);

        assert_eq!(items[1].name, "photos");
        assert_eq!(items[1].size, -1);
        assert!(items[1].is_dir);
        assert_eq!(items[1].mime_type, "inode/directory");
    }

    #[test]
    fn parse_lsjson_rejects_non_array() {
        assert!(parse_lsjson(r#"{"x":1}"#).is_err());
        assert!(parse_lsjson("not json").is_err());
    }

    #[test]
    fn format_ls_is_bounded() {
        let many: Vec<LsItem> = (0..250)
            .map(|i| LsItem {
                name: format!("file-{i}.txt"),
                path: format!("file-{i}.txt"),
                size: 10,
                mime_type: "text/plain".to_string(),
                mod_time: "2024-01-01T00:00:00Z".to_string(),
                is_dir: false,
            })
            .collect();
        let text = format_ls(&many, "folder");
        assert!(text.contains("250 объектов"));
        assert!(text.contains("показаны первые 200"));
        assert_eq!(text.lines().count(), MAX_LIST_ITEMS + 2);
    }

    // 4. Пути: локальный (против cwd) и remote.
    #[test]
    fn resolve_local_relative_and_absolute() {
        assert_eq!(
            resolve_local("/work", "data/report.txt"),
            Path::new("/work/data/report.txt")
        );
        assert_eq!(resolve_local("/work", "/tmp/abs.txt"), Path::new("/tmp/abs.txt"));
        assert_eq!(resolve_local("", "rel.txt"), Path::new("rel.txt"));
    }

    #[test]
    fn clean_remote_path_rules() {
        assert_eq!(clean_remote_path("folder/file.txt").unwrap(), "folder/file.txt");
        assert_eq!(clean_remote_path("  /folder/  ").unwrap(), "folder/");
        assert_eq!(clean_remote_path("").unwrap(), "");
        assert!(clean_remote_path("other:a").is_err());
        assert!(clean_remote_path("../a").is_err());
        assert!(clean_remote_path("a/../b").is_err());
        assert!(clean_remote_path("a\0b").is_err());
    }

    #[test]
    fn build_remote_spec_root_and_path() {
        assert_eq!(build_remote_spec(""), "wdrive:");
        assert_eq!(build_remote_spec("a/b.txt"), "wdrive:a/b.txt");
    }

    // 5. Редакция ошибок: без токена/URL/QR, с честным признаком retirement.
    #[test]
    fn error_redaction_hides_secrets_and_detects_retirement() {
        let stderr = format!(
            "oauth2: cannot fetch token: 400 Bad Request\ninvalid_client: The OAuth client was not found.\nrefresh_token={DUMMY_TOKEN}\nopen http://127.0.0.1:53682/auth?state=SECRET"
        );
        let msg = rclone_error(stderr.as_bytes(), b"", false);
        assert!(msg.contains("отозван") || msg.contains("retired"), "должен честно указать retirement: {msg}");
        assert!(!msg.contains("DUMMY_ACCESS_TOKEN"), "токен не должен протечь: {msg}");
        assert!(!msg.contains("DUMMY_REFRESH_TOKEN"));
        assert!(!msg.contains("127.0.0.1"));
    }

    #[test]
    fn error_redaction_generic_and_timeout() {
        let msg = rclone_error(b"some internal output", b"", false);
        assert!(!msg.contains("internal output"));
        assert!(msg.contains("rclone"));

        let timeout = rclone_error(b"", b"", true);
        assert!(timeout.contains("время ожидания"));
    }

    #[test]
    fn error_redaction_invalid_grant() {
        let msg = rclone_error(b"invalid_grant: token expired", b"", false);
        assert!(msg.contains("недействителен") || msg.contains("устарел"));
    }
}
