use chrono::{Local, Timelike};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ScheduleTask {
    pub id: String,
    pub name: String,
    pub prompt: String,
    /// "interval" (minutes) или "daily" (at "HH:MM")
    pub kind: String,
    pub minutes: u32,
    pub at: String,
    pub enabled: bool,
    pub last_run: u64,
}

/// Наступило ли время задачи.
pub fn is_due(task: &ScheduleTask, now: u64) -> bool {
    if !task.enabled {
        return false;
    }
    if task.prompt.trim().is_empty() {
        return false;
    }
    if task.kind == "daily" {
        let now_local = Local::now();
        let parts: Vec<u32> = task.at.split(':').filter_map(|p| p.parse().ok()).collect();
        if parts.len() != 2 {
            return false;
        }
        let target = (parts[0] * 60 + parts[1]) as i64;
        let current = now_local.hour() as i64 * 60 + now_local.minute() as i64;
        if current < target {
            return false;
        }
        let last = chrono::DateTime::<chrono::Utc>::from_timestamp(task.last_run as i64, 0)
            .map(|d| d.with_timezone(&Local).date_naive())
            .unwrap_or_else(|| Local::now().date_naive());
        return last < Local::now().date_naive();
    }
    let minutes = task.minutes.max(1) as u64;
    now.saturating_sub(task.last_run) >= minutes * 60
}

pub fn now_epoch() -> u64 {
    chrono::Utc::now().timestamp() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_due_after_minutes() {
        let mut task = ScheduleTask {
            id: "t1".into(),
            name: "Проверка".into(),
            prompt: "сделай сводку".into(),
            kind: "interval".into(),
            minutes: 30,
            enabled: true,
            last_run: 0,
            ..Default::default()
        };
        assert!(is_due(&task, 31 * 60));
        assert!(!is_due(&task, 10 * 60));
        task.enabled = false;
        assert!(!is_due(&task, 31 * 60));
    }

    #[test]
    fn daily_requires_new_day() {
        let now = Local::now();
        let hhmm = format!("{:02}:{:02}", now.hour().max(1), 0);
        let task = ScheduleTask {
            id: "t2".into(),
            name: "Утро".into(),
            prompt: "сводка".into(),
            kind: "daily".into(),
            at: hhmm,
            enabled: true,
            last_run: now.timestamp() as u64,
            ..Default::default()
        };
        // уже запускалась сегодня — не пора
        assert!(!is_due(&task, now.timestamp() as u64));
        // вчерашний запуск — пора
        let yesterday = now.timestamp() as u64 - 86400;
        assert!(is_due(&ScheduleTask { last_run: yesterday, ..task.clone() }, now.timestamp() as u64));
    }

    #[test]
    fn disabled_and_empty_prompt_never_due() {
        let task = ScheduleTask::default();
        assert!(!is_due(&task, now_epoch()));
    }
}
