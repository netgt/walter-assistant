use std::path::{Path, PathBuf};
use std::time::Duration;

use quick_xml::events::Event;
use serde_json::Value;

use walter_linux::calendar;
use walter_linux::config::Config;
use walter_linux::tool_runtime;
use walter_linux::ui_event::CalendarCardData;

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

fn calendar_read(args: &Value) -> Result<Value, String> {
    let query = tool_runtime::string_arg(args, "query");
    let config = Config::load();
    let paths = resolve_paths(&config, query);
    if paths.is_empty() {
        return Err(
            "Не заданы пути: укажи query (путь к .ics или папке) либо calendar_paths в ~/.config/walter/config.json."
                .to_string(),
        );
    }
    let events = load_events(&paths)?;
    Ok(cards_response(calendar::format_events(&events, "КАЛЕНДАРЬ"), &events))
}

fn calendar_agenda(args: &Value) -> Result<Value, String> {
    let config = Config::load();
    let paths = resolve_paths(&config, "");
    if paths.is_empty() {
        return Err("calendar_paths не заданы в ~/.config/walter/config.json.".to_string());
    }
    let events = load_events(&paths)?;
    let query = tool_runtime::string_arg(args, "query");
    let (from, to) = parse_range(&query);
    let selected = calendar::agenda(&events, from, to);
    Ok(cards_response(
        calendar::format_events(&selected, "БЛИЖАЙШИЕ СОБЫТИЯ"),
        &selected,
    ))
}

fn calendar_sync() -> Result<Value, String> {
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
                .request(
                    reqwest::Method::from_bytes(b"REPORT").expect("REPORT — валидный HTTP-метод"),
                    &config.caldav_url,
                )
                .header("Depth", "1")
                .header("Content-Type", "application/xml; charset=utf-8")
                .body(caldav_report_body())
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

    // Прямой ICS или XML multistatus с <calendar-data>.
    let parts = if is_ics(&body) {
        vec![body.clone()]
    } else {
        extract_calendar_data(&body)?
    };
    let combined = combine_ics(&parts);
    let cache = cache_path();
    if let Some(parent) = cache.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&cache, &combined).map_err(|e| e.to_string())?;

    let events = calendar::parse_ics(&combined);
    let count = count_vevents(&combined);
    let selected = calendar::agenda(&events, None, None);
    Ok(cards_response(
        format!(
            "CalDAV обновлён: {count} событий.\n{}",
            calendar::format_events(&selected, "БЛИЖАЙШИЕ 30 ДНЕЙ")
        ),
        &selected,
    ))
}

/// Файлы .ics по пути: один файл или все .ics в папке.
fn ics_files(path: &str) -> Vec<PathBuf> {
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

/// Путь к кэшу CalDAV-синхронизации.
fn cache_path() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| Path::new(".").to_path_buf())
        .join("walter")
        .join("caldav-cache.ics")
}

/// config.calendar_paths (+ query как единственный путь, если задан) + CalDAV-кэш,
/// если файл существует и ещё не в списке (без дублирования).
fn resolve_paths(config: &Config, query: &str) -> Vec<String> {
    resolve_paths_with_cache(config, query, &cache_path())
}

/// То же, что [`resolve_paths`], но с явным путём кэша (для тестов без сети).
fn resolve_paths_with_cache(config: &Config, query: &str, cache: &Path) -> Vec<String> {
    let mut paths: Vec<String> = if query.trim().is_empty() {
        config.calendar_paths.clone()
    } else {
        vec![query.trim().to_string()]
    };
    if cache.is_file() {
        let cache_str = cache.to_string_lossy().to_string();
        if !paths.iter().any(|p| p == &cache_str) {
            paths.push(cache_str);
        }
    }
    paths
}

/// Читает и разбирает все .ics по списку путей.
fn load_events(paths: &[String]) -> Result<Vec<calendar::CalEvent>, String> {
    let mut events = Vec::new();
    for path in paths {
        for file in ics_files(path) {
            let text =
                std::fs::read_to_string(&file).map_err(|e| format!("calendar: {file:?}: {e}"))?;
            events.extend(calendar::parse_ics(&text));
        }
    }
    Ok(events)
}

/// CalEvent → карточка для UI.
fn event_card(e: &calendar::CalEvent) -> CalendarCardData {
    let fmt = |d: Option<chrono::DateTime<chrono::Local>>, all_day: bool| -> String {
        d.map(|d| d.format(if all_day { "%d.%m.%Y" } else { "%d.%m.%Y %H:%M" }).to_string())
            .unwrap_or_default()
    };
    CalendarCardData {
        title: e.summary.clone(),
        start: fmt(e.start, e.all_day),
        end: fmt(e.end, e.all_day),
        location: e.location.clone(),
        description: e.description.clone(),
        all_day: e.all_day,
        recurring: !e.rrule.is_empty(),
    }
}

/// Текст + карточки календаря для UI.
fn cards_response(text: String, events: &[calendar::CalEvent]) -> Value {
    let items: Vec<Value> = events
        .iter()
        .map(event_card)
        .map(|c| serde_json::to_value(c).unwrap_or(Value::Null))
        .collect();
    serde_json::json!({
        "text": text,
        "ui": { "kind": "calendar_cards", "items": items }
    })
}

/// Прямой ли это ICS (не XML multistatus)?
fn is_ics(body: &str) -> bool {
    let trimmed = body.trim_start_matches('\u{feff}').trim_start();
    trimmed.starts_with("BEGIN:VCALENDAR") || trimmed.starts_with("BEGIN:VEVENT")
}

/// Извлекает содержимое всех <calendar-data> из multistatus CalDAV ответа.
/// Учитывает namespace-префиксы и XML-экранирование.
fn extract_calendar_data(xml: &str) -> Result<Vec<String>, String> {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut out = Vec::new();
    let mut in_calendar_data = false;
    let mut buf = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if e.local_name().as_ref() == b"calendar-data" {
                    in_calendar_data = true;
                    buf.clear();
                }
            }
            Ok(Event::End(e)) => {
                if e.local_name().as_ref() == b"calendar-data" && in_calendar_data {
                    out.push(buf.clone());
                    in_calendar_data = false;
                    buf.clear();
                }
            }
            Ok(Event::Empty(e)) => {
                if e.local_name().as_ref() == b"calendar-data" {
                    out.push(String::new());
                }
            }
            Ok(Event::Text(t)) => {
                if in_calendar_data {
                    buf.push_str(&t.unescape().unwrap_or_default());
                }
            }
            Ok(Event::CData(t)) => {
                if in_calendar_data {
                    buf.push_str(&String::from_utf8_lossy(&*t));
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    Ok(out)
}

/// Объединяет части ICS (VCALENDAR целиком или голые VEVENT) в один VCALENDAR.
fn combine_ics(parts: &[String]) -> String {
    let mut body = String::new();
    for part in parts {
        for line in part.replace("\r\n", "\n").replace('\r', "\n").lines() {
            let trimmed = line.trim();
            let upper = trimmed.to_ascii_uppercase();
            if upper == "BEGIN:VCALENDAR"
                || upper == "END:VCALENDAR"
                || upper.starts_with("VERSION:")
                || upper.starts_with("PRODID:")
                || upper.starts_with("CALSCALE:")
                || trimmed.is_empty()
            {
                continue;
            }
            body.push_str(line);
            body.push('\n');
        }
    }
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Walter//CalDAV Sync//RU\r\n{body}END:VCALENDAR\r\n"
    )
}

/// Фактическое число VEVENT в ICS-тексте.
fn count_vevents(ics: &str) -> usize {
    ics.replace("\r\n", "\n")
        .replace('\r', "\n")
        .lines()
        .filter(|l| l.trim().eq_ignore_ascii_case("BEGIN:VEVENT"))
        .count()
}

/// Тело CalDAV REPORT calendar-query.
fn caldav_report_body() -> String {
    r#"<?xml version="1.0" encoding="utf-8"?>
<c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:prop>
    <d:getetag/>
    <c:calendar-data/>
  </d:prop>
  <c:filter>
    <c:comp-filter name="VCALENDAR">
      <c:comp-filter name="VEVENT"/>
    </c:comp-filter>
  </c:filter>
</c:calendar-query>"#
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MULTISTATUS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/cal/one.ics</d:href>
    <d:propstat>
      <d:prop>
        <c:calendar-data>BEGIN:VEVENT
UID:evt-1
SUMMARY:Первое
DTSTART:20261201T100000Z
DTEND:20261201T110000Z
END:VEVENT
</c:calendar-data>
      </d:prop>
    </d:propstat>
  </d:response>
  <d:response>
    <d:href>/cal/two.ics</d:href>
    <d:propstat>
      <d:prop>
        <c:calendar-data>BEGIN:VEVENT
UID:evt-2
SUMMARY:Второе
DTSTART:20261202T100000Z
END:VEVENT
</c:calendar-data>
      </d:prop>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

    #[test]
    fn extracts_two_calendar_data_with_namespaces() {
        let parts = extract_calendar_data(MULTISTATUS).unwrap();
        assert_eq!(parts.len(), 2);
        assert!(parts[0].contains("UID:evt-1"));
        assert!(parts[1].contains("UID:evt-2"));
        assert!(!parts[0].contains("<d:href>"));
    }

    #[test]
    fn extracts_unescaped_entities() {
        let xml = r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response><d:propstat><d:prop><c:calendar-data>BEGIN:VEVENT
SUMMARY:Кофе &amp; чай &lt;встреча&gt;
UID:esc-1
END:VEVENT
</c:calendar-data></d:prop></d:propstat></d:response>
</d:multistatus>"#;
        let parts = extract_calendar_data(xml).unwrap();
        assert_eq!(parts.len(), 1);
        assert!(parts[0].contains("Кофе & чай <встреча>"));
        assert!(!parts[0].contains("&amp;"));
    }

    #[test]
    fn extracts_cdata_calendar_data() {
        let xml = r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response><d:propstat><d:prop><c:calendar-data><![CDATA[BEGIN:VEVENT
UID:cdata-1
SUMMARY:Через CDATA
END:VEVENT]]></c:calendar-data></d:prop></d:propstat></d:response>
</d:multistatus>"#;
        let parts = extract_calendar_data(xml).unwrap();
        assert_eq!(parts.len(), 1);
        assert!(parts[0].contains("UID:cdata-1"));
    }

    #[test]
    fn combines_parts_and_counts_vevents() {
        let part1 = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:A\r\nEND:VEVENT\r\nEND:VCALENDAR";
        let part2 = "BEGIN:VEVENT\r\nUID:b\r\nSUMMARY:B\r\nEND:VEVENT";
        let combined = combine_ics(&[part1.to_string(), part2.to_string()]);
        assert!(combined.starts_with("BEGIN:VCALENDAR"));
        assert_eq!(combined.matches("BEGIN:VCALENDAR").count(), 1);
        assert_eq!(combined.matches("END:VCALENDAR").count(), 1);
        assert!(combined.contains("UID:a"));
        assert!(combined.contains("UID:b"));
        assert_eq!(count_vevents(&combined), 2);
    }

    #[test]
    fn detects_direct_ics_vs_xml() {
        let ics = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:1\nEND:VEVENT\nEND:VCALENDAR";
        assert!(is_ics(ics));
        assert!(is_ics("\u{feff}BEGIN:VEVENT"));
        assert!(!is_ics(MULTISTATUS));
        assert_eq!(count_vevents(ics), 1);
    }

    #[test]
    fn resolve_paths_skips_missing_cache() {
        let mut config = Config::default();
        config.calendar_paths = vec!["/tmp/one.ics".to_string()];
        let missing = std::env::temp_dir().join("walter-test-no-cache.ics");
        let _ = std::fs::remove_file(&missing);
        let paths = resolve_paths_with_cache(&config, "", &missing);
        assert_eq!(paths, vec!["/tmp/one.ics".to_string()]);
    }

    #[test]
    fn resolve_paths_adds_cache_once_without_duplicate() {
        let cache = std::env::temp_dir().join("walter-test-caldav-cache.ics");
        let _ = std::fs::remove_file(&cache);
        std::fs::write(&cache, "BEGIN:VCALENDAR\nEND:VCALENDAR\n").unwrap();
        let cache_str = cache.to_string_lossy().to_string();

        // Уже в списке → не дублируется.
        let mut config = Config::default();
        config.calendar_paths = vec!["/tmp/one.ics".to_string(), cache_str.clone()];
        let paths = resolve_paths_with_cache(&config, "", &cache);
        assert_eq!(paths.len(), 2, "кэш не должен дублироваться");

        // Не в списке → добавляется ровно один раз.
        let mut config2 = Config::default();
        config2.calendar_paths = vec!["/tmp/one.ics".to_string()];
        let paths2 = resolve_paths_with_cache(&config2, "", &cache);
        assert_eq!(paths2, vec!["/tmp/one.ics".to_string(), cache_str]);

        let _ = std::fs::remove_file(&cache);
    }
}
