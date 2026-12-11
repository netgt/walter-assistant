use std::sync::Mutex;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MailCardData {
    pub account: String,
    pub folder: String,
    pub uid: u32,
    pub date: String,
    pub from: String,
    pub subject: String,
    pub seen: bool,
    pub preview: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CalendarCardData {
    pub title: String,
    pub start: String,
    pub end: String,
    pub location: String,
    pub description: String,
    pub all_day: bool,
    pub recurring: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackgroundEventData {
    pub source: String,
    pub text: String,
    pub at: String,
    #[serde(default)]
    pub link: Option<String>,
    /// Понятный тип события для subtitle карточки.
    #[serde(default)]
    pub kind: String,
}

/// Запросы из инструментов (поток агента) в UI (главный поток GTK).
/// Инструменты не знают про UI-канал событий — они кладут запросы сюда,
/// а главный цикл забирает их по таймеру.
#[derive(Debug, Clone)]
pub enum UiRequest {
    OpenUrl(String),
    MailCards(Vec<MailCardData>),
    CalendarCards(Vec<CalendarCardData>),
}

static QUEUE: Mutex<Vec<UiRequest>> = Mutex::new(Vec::new());

pub fn push(request: UiRequest) {
    if let Ok(mut queue) = QUEUE.lock() {
        queue.push(request);
    }
}

pub fn drain() -> Vec<UiRequest> {
    QUEUE
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}
