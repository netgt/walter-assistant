use chrono::{DateTime, Duration, Local, NaiveDateTime, Utc};

#[derive(Debug, Clone)]
pub struct CalEvent {
    pub uid: String,
    pub summary: String,
    pub location: String,
    pub description: String,
    pub start: Option<DateTime<Local>>,
    pub end: Option<DateTime<Local>>,
    pub all_day: bool,
    pub rrule: String,
}

impl Default for CalEvent {
    fn default() -> Self {
        Self {
            uid: String::new(),
            summary: String::new(),
            location: String::new(),
            description: String::new(),
            start: None,
            end: None,
            all_day: false,
            rrule: String::new(),
        }
    }
}

/// Разбор ICS (RFC 5545): поддерживает VEVENT, разворачивает строки с пробелом.
pub fn parse_ics(text: &str) -> Vec<CalEvent> {
    let mut events = Vec::new();
    let mut current = CalEvent::default();
    let mut in_event = false;

    let mut flush = |event: &mut CalEvent, events: &mut Vec<CalEvent>| {
        if !event.summary.is_empty() {
            events.push(event.clone());
        }
        *event = CalEvent::default();
    };

    let mut unfolded = String::with_capacity(text.len());
    for raw in text.replace("\r\n", "\n").replace('\r', "\n").lines() {
        if raw.starts_with(' ') || raw.starts_with('\t') {
            unfolded.push_str(raw.trim_start());
        } else {
            if !unfolded.is_empty() {
                unfolded.push('\n');
            }
            unfolded.push_str(raw);
        }
    }

    for line in unfolded.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.to_uppercase();
        let key = name.split(';').next().unwrap_or(&name).to_string();
        let value = value.trim().to_string();
        match key.as_str() {
            "BEGIN" if value == "VEVENT" => {
                in_event = true;
                current = CalEvent::default();
            }
            "END" if value == "VEVENT" => {
                if in_event {
                    flush(&mut current, &mut events);
                }
                in_event = false;
            }
            "SUMMARY" if in_event => current.summary = value,
            "LOCATION" if in_event => current.location = value,
            "DESCRIPTION" if in_event => current.description = unescape_ics(&value),
            "UID" if in_event => current.uid = value,
            "DTSTART" if in_event => {
                let (date, all_day) = parse_ics_date(&value);
                current.start = date;
                current.all_day = all_day;
            }
            "DTEND" if in_event => {
                current.end = parse_ics_date(&value).0;
            }
            "DURATION" if in_event => {
                if current.start.is_some() && current.end.is_none() {
                    current.end = parse_duration(&value).map(|d| current.start.unwrap() + d);
                }
            }
            "RRULE" if in_event => current.rrule = value,
            _ => {}
        }
    }
    events
}

fn unescape_ics(text: &str) -> String {
    text.replace("\\n", "\n").replace("\\,", ",").replace("\\;", ";").replace("\\\\", "\\")
}

/// Даты: 20261130T093000Z (UTC), 20261130T093000 (локальная), 20261130 (весь день).
fn parse_ics_date(value: &str) -> (Option<DateTime<Local>>, bool) {
    let trimmed = value.trim();
    if trimmed.len() == 8 {
        return (
            NaiveDateTime::parse_from_str(&format!("{trimmed}000000"), "%Y%m%d%H%M%S")
                .ok()
                .map(|naive| naive.and_local_timezone(Local).earliest().unwrap_or_else(|| Local::now())),
            true,
        );
    }
    let (base, zone) = if trimmed.ends_with('Z') {
        (&trimmed[..trimmed.len() - 1], Some(Utc))
    } else {
        (trimmed, None)
    };
    let naive = NaiveDateTime::parse_from_str(base, "%Y%m%dT%H%M%S").ok();
    let datetime = naive.map(|naive| match zone {
        Some(_) => DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc).with_timezone(&Local),
        None => naive.and_local_timezone(Local).earliest().unwrap_or_else(|| Local::now()),
    });
    (datetime, false)
}

fn parse_duration(value: &str) -> Option<Duration> {
    // ISO 8601: PT1H30M, P1DT2H
    let mut seconds = 0i64;
    let mut number = String::new();
    for ch in value.trim_start_matches('P').chars() {
        if ch.is_ascii_digit() {
            number.push(ch);
            continue;
        }
        let n: i64 = number.parse().unwrap_or(0);
        number.clear();
        match ch {
            'D' => seconds += n * 86400,
            'H' => seconds += n * 3600,
            'M' => seconds += n * 60,
            'S' => seconds += n,
            _ => {}
        }
    }
    if seconds == 0 {
        None
    } else {
        Some(Duration::seconds(seconds))
    }
}

/// События в диапазоне [from, to]; без диапазона — ближайшие 30 дней от сегодня.
pub fn agenda(events: &[CalEvent], from: Option<DateTime<Local>>, to: Option<DateTime<Local>>) -> Vec<CalEvent> {
    let now = Local::now();
    let from = from.unwrap_or_else(|| now.date_naive().and_hms_opt(0, 0, 0).unwrap().and_local_timezone(Local).earliest().unwrap());
    let to = to.unwrap_or_else(|| from + Duration::days(30));
    let mut selected: Vec<CalEvent> = events
        .iter()
        .filter(|e| {
            let start = e.start.unwrap_or(from);
            start >= from && start < to
        })
        .cloned()
        .collect();
    selected.sort_by_key(|e| e.start.unwrap_or(from));
    selected
}

pub fn format_events(events: &[CalEvent], header: &str) -> String {
    if events.is_empty() {
        return format!("{header}\nСобытий нет.");
    }
    let mut out = format!("{header}\nСобытий: {}\n", events.len());
    for (i, e) in events.iter().enumerate() {
        out.push_str(&format!("{}. {}", i + 1, e.summary));
        if let Some(start) = e.start {
            out.push_str(&format!(
                " | {}",
                start.format(if e.all_day { "%d.%m.%Y" } else { "%d.%m.%Y %H:%M" })
            ));
            if let Some(end) = e.end {
                out.push_str(&format!("–{}", end.format(if e.all_day { "%d.%m.%Y" } else { "%H:%M" })));
            }
        }
        if !e.location.is_empty() {
            out.push_str(&format!(" | {}", e.location));
        }
        if !e.rrule.is_empty() {
            out.push_str(" | повторяется");
        }
        if !e.description.is_empty() {
            let desc: String = e.description.chars().take(200).collect();
            out.push_str(&format!("\n   {}", desc));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:evt-1
SUMMARY:Встреча с командой
LOCATION:Переговорка 3
DTSTART:20261201T100000Z
DTEND:20261201T110000Z
DESCRIPTION:Обсудить релиз\, план и риски
END:VEVENT
BEGIN:VEVENT
UID:evt-2
SUMMARY:День рождения
DTSTART;VALUE=DATE:20261215
END:VEVENT
END:VCALENDAR"#;

    #[test]
    fn parses_events_with_fields() {
        let events = parse_ics(FIXTURE);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].summary, "Встреча с командой");
        assert_eq!(events[0].location, "Переговорка 3");
        assert!(events[0].description.contains("риски"));
        assert!(events[0].start.is_some());
        assert!(events[1].all_day);
        assert_eq!(events[1].summary, "День рождения");
    }

    #[test]
    fn unfolds_multiline_description() {
        let ics = "BEGIN:VEVENT\nSUMMARY:X\nDESCRIPTION:первая строка\n вторая строка\nDTSTART:20261201T100000Z\nEND:VEVENT";
        let events = parse_ics(ics);
        assert!(events[0].description.contains("вторая строка"));
    }

    #[test]
    fn agenda_selects_by_range() {
        let events = parse_ics(FIXTURE);
        let from = DateTime::parse_from_rfc3339("2026-11-25T00:00:00+03:00").unwrap().with_timezone(&Local);
        let to = DateTime::parse_from_rfc3339("2026-12-02T00:00:00+03:00").unwrap().with_timezone(&Local);
        let selected = agenda(&events, Some(from), Some(to));
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].uid, "evt-1");
    }

    #[test]
    fn format_includes_times() {
        let events = parse_ics(FIXTURE);
        let text = format_events(&events, "Календарь");
        assert!(text.contains("Встреча с командой"));
        assert!(text.contains("Переговорка 3"));
        assert!(text.contains("День рождения"));
    }
}
