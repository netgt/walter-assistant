//! Внешний JSON stdio-инструмент Walter для Yandex Disk.
//!
//! Реализует действия `yadisk_list` / `yadisk_read` / `yadisk_write` /
//! `yadisk_public` на базе `walter_linux::disks::{yandex_list, yandex_download,
//! yandex_upload, yandex_public}` и токена `Config.yandex_disk_token`.
//!
//! Секреты (токен) на stdout/stderr не выводятся. Результаты отдаются строкой
//! через `tool_runtime::text`, вывод списков и превью ограничен по размеру.

use std::path::Path;

use serde_json::Value;

use walter_linux::config::Config;
use walter_linux::disks;
use walter_linux::tool_runtime;

/// Максимум строк списка в выводе `yadisk_list`, чтобы не раздувать ответ.
const LIST_LIMIT: usize = 200;

fn main() {
    tool_runtime::run(handle);
}

fn handle(action: &str, args: &Value) -> Result<Value, String> {
    match action {
        "yadisk_list" => yadisk_list(args),
        "yadisk_read" => yadisk_read(args),
        "yadisk_write" => yadisk_write(args),
        "yadisk_public" => yadisk_public(args),
        other => Err(format!("yandex-disk: неизвестное действие «{other}»")),
    }
}

/// Токен из конфига (обрезка пробелов). Пусто — понятная ошибка без секретов.
fn require_token(config: &Config) -> Result<&str, String> {
    let token = config.yandex_disk_token.trim();
    if token.is_empty() {
        return Err(
            "Yandex Disk не настроен: yandex_disk_token в ~/.config/walter/config.json."
                .to_string(),
        );
    }
    Ok(token)
}

/// `yadisk_list`: список папки. query — путь (пусто/«/» — корень).
fn yadisk_list(args: &Value) -> Result<Value, String> {
    let config = Config::load();
    let token = require_token(&config)?;
    let path = tool_runtime::string_arg(args, "query").trim();
    let items = disks::yandex_list(token, path)?;
    Ok(tool_runtime::text(format_list(&items, path)))
}

/// `yadisk_read`: скачать файл. query — JSON {"path":"disk:/..."}.
fn yadisk_read(args: &Value) -> Result<Value, String> {
    let path = parse_read_path(tool_runtime::string_arg(args, "query"))?;
    let config = Config::load();
    let token = require_token(&config)?;
    Ok(tool_runtime::text(disks::yandex_download(token, &path)?))
}

/// `yadisk_write`: загрузить локальный файл. query — JSON {"local":"...","remote":"..."}.
/// Относительный `local` резолвится против `args.cwd` (рабочая папка беседы).
fn yadisk_write(args: &Value) -> Result<Value, String> {
    let (local, remote) = parse_write_spec(tool_runtime::string_arg(args, "query"))?;
    let cwd = tool_runtime::string_arg(args, "cwd");
    let local = resolve_local(&local, cwd);
    let config = Config::load();
    let token = require_token(&config)?;
    Ok(tool_runtime::text(disks::yandex_upload(
        token,
        &local,
        &remote,
    )?))
}

/// `yadisk_public`: содержимое публичной ссылки. query — public_key.
fn yadisk_public(args: &Value) -> Result<Value, String> {
    let config = Config::load();
    let token = require_token(&config)?;
    let public_key = tool_runtime::string_arg(args, "query").trim();
    if public_key.is_empty() {
        return Err("yadisk_public: укажи public_key.".to_string());
    }
    Ok(tool_runtime::text(disks::yandex_public(
        token,
        public_key,
    )?))
}

/// Формирует текстовый список папки, ограничивая число строк [`LIST_LIMIT`].
fn format_list(items: &[disks::DiskItem], path: &str) -> String {
    if items.is_empty() {
        return "Папка пуста.".to_string();
    }
    let total = items.len();
    let mut out = format!(
        "YANDEX DISK ({}):\n",
        if path.is_empty() { "/" } else { path }
    );
    let lines = items
        .iter()
        .take(LIST_LIMIT)
        .map(|i| format!("{} | {} | {} байт | {}", i.kind, i.name, i.size, i.modified))
        .collect::<Vec<_>>();
    out.push_str(&lines.join("\n"));
    if total > LIST_LIMIT {
        out.push_str(&format!("\n…сокращено: показано {LIST_LIMIT} из {total}."));
    }
    out
}

/// Разбирает query `yadisk_read` в удалённый путь Yandex Disk.
fn parse_read_path(query: &str) -> Result<String, String> {
    let spec: Value = serde_json::from_str(query)
        .map_err(|_| "yadisk_read: query должен быть JSON {\"path\":\"disk:/...\"}".to_string())?;
    spec.get("path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "yadisk_read: нужен непустой path".to_string())
}

/// Разбирает query `yadisk_write` в пару (local, remote).
fn parse_write_spec(query: &str) -> Result<(String, String), String> {
    let spec: Value = serde_json::from_str(query).map_err(|_| {
        "yadisk_write: query должен быть JSON {\"local\":\"...\",\"remote\":\"...\"}".to_string()
    })?;
    let local = spec
        .get("local")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "yadisk_write: нужен local".to_string())?;
    let remote = spec
        .get("remote")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "yadisk_write: нужен remote".to_string())?;
    Ok((local, remote))
}

/// Резолвит локальный путь: абсолютный не меняется, относительный присоединяется
/// к `cwd` (args.cwd). Без `cwd` относительный путь остаётся как есть — его
/// резолвит ОС против cwd процесса (внешний инструмент запускается с current_dir=cwd).
fn resolve_local(local: &str, cwd: &str) -> String {
    let local = local.trim();
    if local.is_empty() || Path::new(local).is_absolute() {
        return local.to_string();
    }
    let base = cwd.trim();
    if base.is_empty() {
        local.to_string()
    } else {
        Path::new(base).join(local).to_string_lossy().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_read_path_valid() {
        assert_eq!(parse_read_path(r#"{"path":"disk:/a.txt"}"#).unwrap(), "disk:/a.txt");
        assert_eq!(
            parse_read_path(r#"{"path":"  disk:/папка/файл.txt  "}"#).unwrap(),
            "disk:/папка/файл.txt"
        );
    }

    #[test]
    fn parse_read_path_missing_or_empty() {
        assert!(parse_read_path(r#"{"path":""}"#).is_err());
        assert!(parse_read_path(r#"{}"#).is_err());
        assert!(parse_read_path("не json").is_err());
    }

    #[test]
    fn parse_write_spec_valid() {
        let (local, remote) =
            parse_write_spec(r#"{"local":"a.txt","remote":"disk:/a.txt"}"#).unwrap();
        assert_eq!(local, "a.txt");
        assert_eq!(remote, "disk:/a.txt");
    }

    #[test]
    fn parse_write_spec_missing_fields() {
        assert!(parse_write_spec(r#"{"local":"a.txt"}"#).is_err());
        assert!(parse_write_spec(r#"{"remote":"disk:/a.txt"}"#).is_err());
        assert!(parse_write_spec(r#"{"local":"","remote":"disk:/a"}"#).is_err());
        assert!(parse_write_spec("not-json").is_err());
    }

    #[test]
    fn resolve_local_absolute_unchanged() {
        assert_eq!(resolve_local("/abs/file.txt", "/home/user"), "/abs/file.txt");
    }

    #[test]
    fn resolve_local_relative_joined_to_cwd() {
        assert_eq!(resolve_local("data/file.txt", "/home/user"), "/home/user/data/file.txt");
        assert_eq!(
            resolve_local("  notes.md  ", "/home/user"),
            "/home/user/notes.md"
        );
    }

    #[test]
    fn resolve_local_without_cwd_keeps_relative() {
        assert_eq!(resolve_local("file.txt", ""), "file.txt");
        assert_eq!(resolve_local("file.txt", "   "), "file.txt");
    }

    #[test]
    fn resolve_local_empty_returns_empty() {
        assert_eq!(resolve_local("", "/home/user"), "");
        assert_eq!(resolve_local("   ", "/home/user"), "");
    }

    #[test]
    fn format_list_empty() {
        assert_eq!(format_list(&[], ""), "Папка пуста.");
    }

    #[test]
    fn format_list_shows_items_and_header() {
        let items = vec![disks::DiskItem {
            name: "a.txt".to_string(),
            path: "disk:/a.txt".to_string(),
            kind: "file".to_string(),
            size: 12,
            modified: "2026-11-30T10:00:00Z".to_string(),
        }];
        let text = format_list(&items, "disk:/docs");
        assert!(text.contains("YANDEX DISK (disk:/docs)"), "{text}");
        assert!(text.contains("file | a.txt | 12 байт | 2026-11-30T10:00:00Z"), "{text}");
    }

    #[test]
    fn format_list_is_bounded() {
        let items: Vec<disks::DiskItem> = (0..LIST_LIMIT + 5)
            .map(|n| disks::DiskItem {
                name: format!("f{n}.txt"),
                path: format!("disk:/f{n}.txt"),
                kind: "file".to_string(),
                size: n as u64,
                modified: "2026-11-30T10:00:00Z".to_string(),
            })
            .collect();
        let text = format_list(&items, "disk:/docs");
        assert!(text.contains(&format!("…сокращено: показано {LIST_LIMIT} из {}.", items.len())), "{text}");
        assert!(text.contains("f0.txt"), "{text}");
        assert!(!text.contains("f204.txt"), "последние элементы должны быть обрезаны: {text}");
    }
}
