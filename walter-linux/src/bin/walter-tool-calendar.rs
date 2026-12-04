use std::path::Path;
use std::time::Duration;

use walter_linux::calendar;
use walter_linux::config::Config;
use walter_linux::tool_runtime;

/// Внешний инструмент Walter «calendar»: календарь (.ics локально и CalDAV).
/// Действия: calendar_read, calendar_agenda, calendar_sync.
/// Форматы совпадают с одноимёнными actions из src/tools.rs.
fn main() {
    tool_runtime::run(|action, args| match action {
        "calendar_read" => calendar_read(args),
        "calendar_agenda" => calendar_agenda(args),
        "calendar_sync" => calendar_sync(),
        other => Err(format!("calendar: неизвестное действие «{other}»")),
    });
}

fn calendar_read(args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let query = tool_runtime::string_arg(args, "query");
    let config = Config::load();
    let paths: Vec<String> = if query.trim().is_empty() {
        config.calendar_paths.clone()
    } else {
        vec![query.trim().to_string()]
    };
    if paths.is_empty() {
        return Err(
            "Не заданы пути: укажи query (путь к .ics или папке) либо calendar_paths в ~/.config/walter/config.json."
                .to_string(),
        );
    }
    let mut events = Vec::new();
    for path in paths {
        for file in ics_files(&path) {
            let text = std::fs::read_to_string(&file)
                .map_err(|e| format!("calendar_read: {file:?}: {e}"))?;
            events.extend(calendar::parse_ics(&text));
        }
    }
    Ok(tool_runtime::text(calendar::format_events(&events, "КАЛЕНДАРЬ")))
}

fn calendar_agenda(args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let config = Config::load();
    if config.calendar_paths.is_empty() {
        return Err("calendar_paths не заданы в ~/.config/walter/config.json.".to_string());
    }
    let mut events = Vec::new();
    for path in &config.calendar_paths {
        for file in ics_files(path) {
            if let Ok(text) = std::fs::read_to_string(&file) {
                events.extend(calendar::parse_ics(&text));
            }
        }
    }
    let query = tool_runtime::string_arg(args, "query");
    let (from, to) = parse_range(&query);
    let selected = calendar::agenda(&events, from, to);
    Ok(tool_runtime::text(calendar::format_events(
        &selected,
        "БЛИЖАЙШИЕ СОБЫТИЯ",
    )))
}

fn calendar_sync() -> Result<serde_json::Value, String> {
    let config = Config::load();
    if config.caldav_url.is_empty() {
        return Err(
            "CalDAV не настроен: caldav_url/user/pass в ~/.config/walter/config.json.".to_string(),
        );
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let resp = runtime
        .block_on(async {
            client
                .get(&config.caldav_url)
                .header("Depth", "1")
                .basic_auth(&config.caldav_user, Some(&config.caldav_pass))
                .send()
                .await
        })
        .map_err(|e| format!("caldav: {e:?}"))?;
    let status = resp.status();
    let body = runtime.block_on(resp.text()).map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!(
            "CalDAV HTTP {status}: {}",
            body.chars().take(200).collect::<String>()
        ));
    }
    let cache = dirs::data_dir()
        .unwrap_or_else(|| Path::new(".").to_path_buf())
        .join("walter")
        .join("caldav-cache.ics");
    if let Some(parent) = cache.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&cache, &body).map_err(|e| e.to_string())?;
    let events = calendar::parse_ics(&body);
    Ok(tool_runtime::text(format!(
        "CalDAV обновлён: {} событий.\n{}",
        events.len(),
        calendar::format_events(&calendar::agenda(&events, None, None), "БЛИЖАЙШИЕ 30 ДНЕЙ")
    )))
}

/// Файлы .ics по пути: один файл или все .ics в папке.
fn ics_files(path: &str) -> Vec<std::path::PathBuf> {
    let path_obj = Path::new(path);
    if path_obj.is_dir() {
        std::fs::read_dir(path_obj)
            .map(|it| {
                it.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().map(|e| e == "ics").unwrap_or(false))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        vec![path_obj.to_path_buf()]
    }
}

/// Диапазон "YYYY-MM-DD|YYYY-MM-DD" для agenda; пустые части — None.
fn parse_range(
    query: &str,
) -> (
    Option<chrono::DateTime<chrono::Local>>,
    Option<chrono::DateTime<chrono::Local>>,
) {
    let parse = |part: &str| -> Option<chrono::DateTime<chrono::Local>> {
        let naive = chrono::NaiveDate::parse_from_str(part.trim(), "%Y-%m-%d").ok()?;
        let midnight = naive.and_hms_opt(0, 0, 0)?;
        Some(midnight.and_local_timezone(chrono::Local).earliest()?)
    };
    let parts: Vec<&str> = query.split('|').collect();
    match parts.as_slice() {
        [from] => (parse(from), None),
        [from, to] => (parse(from), parse(to)),
        _ => (None, None),
    }
}
