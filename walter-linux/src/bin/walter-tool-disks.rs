use walter_linux::config::Config;
use walter_linux::disks;
use walter_linux::tool_runtime;

/// Внешний инструмент Walter «disks»: облачные диски (Yandex Disk, Google Drive).
/// Действия: disk_list, disk_read, disk_write, disk_public.
/// Форматы совпадают с одноимёнными actions из src/tools.rs; токены не выводятся.
fn main() {
    tool_runtime::run(|action, args| match action {
        "disk_list" => disk_list(args),
        "disk_read" => disk_read(args),
        "disk_write" => disk_write(args),
        "disk_public" => disk_public(args),
        other => Err(format!("disks: неизвестное действие «{other}»")),
    });
}

fn disk_list(args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let config = Config::load();
    let query = tool_runtime::string_arg(args, "query");
    let parts: Vec<&str> = query.splitn(2, '|').map(str::trim).collect();
    let provider = parts.first().copied().unwrap_or("yandex");
    let arg = parts.get(1).copied().unwrap_or("");
    let text = match provider {
        "google" => {
            if config.google_drive_token.is_empty() {
                return Err(
                    "Google Drive не настроен: google_drive_token в ~/.config/walter/config.json."
                        .to_string(),
                );
            }
            let items = disks::google_list(&config.google_drive_token, arg)?;
            if items.is_empty() {
                "Файлов не найдено.".to_string()
            } else {
                let list = items
                    .iter()
                    .map(|i| {
                        format!(
                            "{} | {} | {} | {} байт | {}",
                            i.kind, i.name, i.path, i.size, i.modified
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                format!("GOOGLE DRIVE (последние):\n{list}")
            }
        }
        _ => {
            if config.yandex_disk_token.is_empty() {
                return Err(
                    "Yandex Disk не настроен: yandex_disk_token в ~/.config/walter/config.json."
                        .to_string(),
                );
            }
            let items = disks::yandex_list(&config.yandex_disk_token, arg)?;
            if items.is_empty() {
                "Папка пуста.".to_string()
            } else {
                let list = items
                    .iter()
                    .map(|i| {
                        format!("{} | {} | {} байт | {}", i.kind, i.name, i.size, i.modified)
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                format!(
                    "YANDEX DISK ({}):\n{list}",
                    if arg.is_empty() { "/" } else { arg }
                )
            }
        }
    };
    Ok(tool_runtime::text(text))
}

fn disk_read(args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let query = tool_runtime::string_arg(args, "query");
    let spec: serde_json::Value = serde_json::from_str(&query).map_err(|_| {
        "disk_read: query JSON {\"provider\":\"yandex|google\",\"path\":\"...\"} или google с id/mime"
            .to_string()
    })?;
    let config = Config::load();
    let provider = spec["provider"].as_str().unwrap_or("yandex");
    if provider == "google" {
        let token = config.google_drive_token;
        if token.is_empty() {
            return Err("google_drive_token не задан.".to_string());
        }
        let id = spec["id"]
            .as_str()
            .or(spec["path"].as_str())
            .ok_or("disk_read google: нужен id")?
            .to_string();
        let mime = spec["mime"].as_str().unwrap_or("").to_string();
        Ok(tool_runtime::text(disks::google_download(&token, &id, &mime)?))
    } else {
        let token = config.yandex_disk_token;
        if token.is_empty() {
            return Err("yandex_disk_token не задан.".to_string());
        }
        let path = spec["path"]
            .as_str()
            .ok_or("disk_read yandex: нужен path")?
            .to_string();
        Ok(tool_runtime::text(disks::yandex_download(&token, &path)?))
    }
}

fn disk_write(args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let query = tool_runtime::string_arg(args, "query");
    let spec: serde_json::Value = serde_json::from_str(&query).map_err(|_| {
        "disk_write: query JSON {\"provider\":\"yandex\",\"local\":\"...\",\"remote\":\"...\"} или google с \"name\""
            .to_string()
    })?;
    let provider = spec["provider"].as_str().unwrap_or("yandex").to_string();
    let local = spec["local"]
        .as_str()
        .ok_or("disk_write: нужен local")?
        .to_string();
    let remote = if provider == "google" {
        spec["name"].as_str().unwrap_or("").to_string()
    } else {
        spec["remote"].as_str().unwrap_or("").to_string()
    };
    if remote.is_empty() {
        return Err("disk_write: укажи remote (yandex) или name (google).".to_string());
    }
    let config = Config::load();
    let result = if provider == "google" {
        if config.google_drive_token.is_empty() {
            return Err("google_drive_token не задан.".to_string());
        }
        disks::google_upload(&config.google_drive_token, &local, &remote)?
    } else {
        if config.yandex_disk_token.is_empty() {
            return Err("yandex_disk_token не задан.".to_string());
        }
        disks::yandex_upload(&config.yandex_disk_token, &local, &remote)?
    };
    Ok(tool_runtime::text(result))
}

fn disk_public(args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let config = Config::load();
    if config.yandex_disk_token.is_empty() {
        return Err("yandex_disk_token не задан.".to_string());
    }
    let public_key = tool_runtime::string_arg(args, "query").trim();
    Ok(tool_runtime::text(disks::yandex_public(
        &config.yandex_disk_token,
        public_key,
    )?))
}
