use std::sync::Mutex;

/// Запросы из инструментов (поток агента) в UI (главный поток GTK).
/// Инструменты не знают про UI-канал событий — они кладут запросы сюда,
/// а главный цикл забирает их по таймеру.
#[derive(Debug, Clone)]
pub enum UiRequest {
    OpenUrl(String),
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
