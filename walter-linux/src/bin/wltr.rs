//! `wltr` — минимальный CLI-клиент Walter.
//!
//! Без аргументов выводит список сохранённых бесед (включая Home) с временем
//! последнего обновления и завершается с кодом 0. С аргументами
//! `<беседа> <запрос...>` отправляет один запрос в работающий `walterd` через
//! [`walter_linux::backend::run_query_in`] и линейно печатает поток событий:
//! шаги статуса, рассуждения, действия инструментов и финальный ответ.
//!
//! Сырые Delta-события (JSON для GTK-превью) не выводятся; OpenUrl, Incoming,
//! Error, MailCards и CalendarCards превращаются в короткие текстовые сводки.
//! Scoped-события фильтруются по активной беседе, ConversationSwitched обновляет
//! активное имя и печатает переход.

use std::io::{self, Write};
use std::sync::mpsc;

use walter_linux::backend::{run_query_shared, UiEvent};
use walter_linux::conversations::{ConversationStore, ConversationSummary};
use walter_linux::tools::tool_label;
use walter_linux::ui_event::{CalendarCardData, MailCardData};

const EXIT_OK: i32 = 0;
const EXIT_ERROR: i32 = 1;
const EXIT_USAGE: i32 = 2;

const USAGE: &str = "Использование: wltr [<беседа> <запрос...>]";

/// Команда, разобранная из аргументов командной строки.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Command {
    /// Список бесед (`wltr` без аргументов).
    List,
    /// Один запрос в указанную беседу.
    Query { conversation: String, query: String },
}

/// Разбирает аргументы (без имени программы).
fn parse_args(args: &[String]) -> Result<Command, String> {
    if args.is_empty() {
        return Ok(Command::List);
    }
    let conversation = args[0].clone();
    let query = args[1..].join(" ");
    if query.trim().is_empty() {
        return Err("запрос не указан".to_string());
    }
    Ok(Command::Query { conversation, query })
}

/// Состояние одного запуска запроса: активная беседа и факт ответа/ошибки.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct RunState {
    active: String,
    saw_reply: bool,
    saw_error: bool,
}

/// Результат форматирования одного события UI.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Render {
    /// Ничего не печатать (шум: Delta, BusyState, StartupHome, «Готов»).
    None,
    /// Целая строка (или блок) на stdout.
    Line(String),
    /// Фрагмент рассуждения: печатается без перевода строки.
    Reasoning(String),
    /// Финальный ответ: отделяется пустой строкой после reasoning.
    Reply(String),
    /// Сообщение об ошибке на stderr.
    Error(String),
}

/// Каноническая форма имени беседы, совпадающая с канонизацией backend.
fn canonical_name(name: &str) -> String {
    let slug = ConversationStore::sanitize(name.trim());
    if slug == "home" { "Home".to_string() } else { slug }
}

/// Текстовое представление события Status (шаги и действия инструментов).
fn render_status(text: &str) -> Render {
    if text == "Готов" {
        return Render::None;
    }
    if text == "step" {
        return Render::Line("Думаю…".to_string());
    }
    if let Some(action) = text.strip_prefix("tool:") {
        return Render::Line(tool_label(action).to_string());
    }
    Render::Line(text.to_string())
}

/// Форматирует одно событие, обновляя состояние запуска.
fn render_event(state: &mut RunState, event: &UiEvent) -> Render {
    match event {
        UiEvent::Scoped { conversation, event } => {
            if conversation == &state.active {
                render_event(state, event)
            } else {
                Render::None
            }
        }
        UiEvent::ConversationSwitched { name, .. } => {
            state.active = name.clone();
            Render::Line(format!("→ Беседа: {name}"))
        }
        UiEvent::Status(text) => render_status(text),
        UiEvent::Reasoning(text) => Render::Reasoning(text.clone()),
        UiEvent::Delta(_) => Render::None,
        UiEvent::Reply { reply, .. } => {
            state.saw_reply = true;
            Render::Reply(reply.clone())
        }
        UiEvent::Error(message) => {
            state.saw_error = true;
            Render::Error(format!("Ошибка: {message}"))
        }
        UiEvent::OpenUrl(url) => Render::Line(format!("Открыть: {url}")),
        UiEvent::Incoming(text) => Render::Line(format!("Входящее: {text}")),
        UiEvent::BackgroundEvent { event } => Render::Line(format!("Фоновое событие [{}]\n{}", event.source, event.text)),
        UiEvent::MailCards { items } => format_mail_cards(items),
        UiEvent::CalendarCards { items } => format_calendar_cards(items),
        UiEvent::BusyState { .. } => Render::None,
        UiEvent::StartupHome { .. } => Render::None,
    }
}

/// Короткая текстовая сводка карточек писем.
fn format_mail_cards(items: &[MailCardData]) -> Render {
    if items.is_empty() {
        return Render::None;
    }
    let lines: Vec<String> = items
        .iter()
        .map(|card| {
            let mark = if card.seen { "" } else { " [новое]" };
            format!(
                "Почта [{}]: {} — {}{}",
                card.account, card.from, card.subject, mark
            )
        })
        .collect();
    Render::Line(lines.join("\n"))
}

/// Короткая текстовая сводка карточек календаря.
fn format_calendar_cards(items: &[CalendarCardData]) -> Render {
    if items.is_empty() {
        return Render::None;
    }
    let lines: Vec<String> = items
        .iter()
        .map(|card| {
            let mut line = format!("Календарь: {}", card.title);
            if !card.start.is_empty() {
                line.push_str(&format!(" · {}", card.start));
                if !card.end.is_empty() {
                    line.push_str(&format!(" – {}", card.end));
                }
            }
            if !card.location.is_empty() {
                line.push_str(&format!(" · {}", card.location));
            }
            line
        })
        .collect();
    Render::Line(lines.join("\n"))
}

/// RFC3339 → локальное время «ДД.ММ.ГГГГ ЧЧ:ММ:СС»; нечитаемое — как есть.
fn format_updated_at(raw: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(raw)
        .map(|date| date.with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M:%S").to_string())
        .unwrap_or_else(|_| raw.to_string())
}

/// Строки списка бесед: `имя\tобновлено`.
fn format_conversation_list(items: &[ConversationSummary]) -> String {
    items
        .iter()
        .map(|item| format!("{}\t{}", item.name, format_updated_at(&item.updated_at)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Стриминговый принтер: reasoning — dim/italic, ответ — обычный и после пустой строки.
struct Printer {
    open: bool,
    styled: bool,
    needs_reply_gap: bool,
    color: bool,
}

impl Printer {
    fn new() -> Self {
        Self {
            open: false,
            styled: false,
            needs_reply_gap: false,
            color: std::env::var_os("NO_COLOR").is_none()
                && std::env::var_os("WLTR_NO_COLOR").is_none(),
        }
    }

    fn close_reasoning(&mut self) {
        if self.open {
            if self.color && self.styled {
                print!("\x1b[0m");
            }
            println!();
            self.open = false;
            self.styled = false;
            self.needs_reply_gap = true;
        }
    }

    fn line(&mut self, text: &str) {
        self.close_reasoning();
        println!("{text}");
        let _ = io::stdout().flush();
    }

    fn fragment(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.color && !self.open {
            print!("\x1b[2;3m");
            self.styled = true;
        }
        print!("{text}");
        self.open = true;
        let _ = io::stdout().flush();
    }

    fn reply(&mut self, text: &str) {
        self.close_reasoning();
        if self.needs_reply_gap {
            println!();
            self.needs_reply_gap = false;
        }
        if self.color {
            print!("\x1b[0m");
        }
        println!("{text}");
        let _ = io::stdout().flush();
    }

    fn error(&mut self, text: &str) {
        self.close_reasoning();
        eprintln!("{text}");
        let _ = io::stderr().flush();
    }

    fn finish(&mut self) {
        self.close_reasoning();
        let _ = io::stdout().flush();
    }
}

fn run_list() -> i32 {
    let items = ConversationStore::new().list();
    let text = format_conversation_list(&items);
    if !text.is_empty() {
        println!("{text}");
    }
    let _ = io::stdout().flush();
    EXIT_OK
}

fn run_query(conversation: &str, query: &str) -> i32 {
    let active_name = canonical_name(conversation);
    let (sender, receiver) = mpsc::channel::<UiEvent>();
    let conversation = conversation.to_string();
    let query = query.to_string();
    let worker = std::thread::spawn(move || run_query_shared(conversation, query, sender));

    let mut state = RunState {
        active: active_name,
        saw_reply: false,
        saw_error: false,
    };
    let mut printer = Printer::new();
    for event in receiver {
        match render_event(&mut state, &event) {
            Render::None => {}
            Render::Line(text) => printer.line(&text),
            Render::Reply(text) => printer.reply(&text),
            Render::Reasoning(text) => printer.fragment(&text),
            Render::Error(text) => printer.error(&text),
        }
    }
    printer.finish();

    match worker.join() {
        Ok(Ok(())) => {
            if state.saw_error {
                EXIT_ERROR
            } else {
                EXIT_OK
            }
        }
        Ok(Err(message)) => {
            eprintln!("Ошибка: {message}");
            EXIT_ERROR
        }
        Err(_) => {
            eprintln!("Ошибка: поток backend упал");
            EXIT_ERROR
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match parse_args(&args) {
        Ok(command) => command,
        Err(_) => {
            eprintln!("{USAGE}");
            std::process::exit(EXIT_USAGE);
        }
    };
    let code = match command {
        Command::List => run_list(),
        Command::Query { conversation, query } => run_query(&conversation, &query),
    };
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;
    use walter_linux::backend::UiEvent;
    use walter_linux::conversations::ConversationSummary;
    use walter_linux::ui_event::{CalendarCardData, MailCardData};

    #[test]
    fn no_args_is_list() {
        assert_eq!(parse_args(&[]).unwrap(), Command::List);
    }

    #[test]
    fn query_joins_words_with_spaces() {
        let command = parse_args(&["Home".into(), "привет".into(), "мир".into()]).unwrap();
        assert_eq!(
            command,
            Command::Query {
                conversation: "Home".into(),
                query: "привет мир".into(),
            }
        );
    }

    #[test]
    fn missing_or_blank_query_is_usage_error() {
        assert!(parse_args(&["Home".into()]).is_err());
        assert!(parse_args(&["Home".into(), "   ".into()]).is_err());
        assert!(parse_args(&["Home".into(), "".into()]).is_err());
    }

    #[test]
    fn canonical_name_normalizes_home_and_cyrillic() {
        assert_eq!(canonical_name("Home"), "Home");
        assert_eq!(canonical_name("  home  "), "Home");
        assert_eq!(canonical_name("Моя Беседа!"), "моя-беседа");
    }

    #[test]
    fn status_maps_steps_tools_and_ready() {
        assert_eq!(render_status("Готов"), Render::None);
        assert_eq!(render_status("step"), Render::Line("Думаю…".into()));
        assert_eq!(
            render_status("tool:mail_list"),
            Render::Line("Читаю почту".into())
        );
        assert_eq!(
            render_status("Сетевая ошибка"),
            Render::Line("Сетевая ошибка".into())
        );
    }

    #[test]
    fn scoped_is_filtered_by_active_conversation() {
        let mut state = RunState {
            active: "Home".into(),
            saw_reply: false,
            saw_error: false,
        };
        let other = UiEvent::Scoped {
            conversation: "work".into(),
            event: Box::new(UiEvent::Status("step".into())),
        };
        assert_eq!(render_event(&mut state, &other), Render::None);

        let mine = UiEvent::Scoped {
            conversation: "Home".into(),
            event: Box::new(UiEvent::Status("step".into())),
        };
        assert_eq!(render_event(&mut state, &mine), Render::Line("Думаю…".into()));
    }

    #[test]
    fn conversation_switch_updates_active_and_prints_transition() {
        let mut state = RunState::default();
        let event = UiEvent::ConversationSwitched {
            name: "work".into(),
            history: vec![],
        };
        assert_eq!(
            render_event(&mut state, &event),
            Render::Line("→ Беседа: work".into())
        );
        assert_eq!(state.active, "work");
    }

    #[test]
    fn reply_prints_text_and_sets_flag() {
        let mut state = RunState::default();
        let event = UiEvent::Reply {
            query: "вопрос".into(),
            reply: "ответ".into(),
        };
        assert_eq!(render_event(&mut state, &event), Render::Reply("ответ".into()));
        assert!(state.saw_reply);
    }

    #[test]
    fn error_prints_summary_and_sets_flag() {
        let mut state = RunState::default();
        let event = UiEvent::Error("модель недоступна".into());
        assert_eq!(
            render_event(&mut state, &event),
            Render::Error("Ошибка: модель недоступна".into())
        );
        assert!(state.saw_error);
    }

    #[test]
    fn delta_and_busy_state_are_silent() {
        let mut state = RunState::default();
        assert_eq!(
            render_event(&mut state, &UiEvent::Delta("{\"x\":1}".into())),
            Render::None
        );
        assert_eq!(
            render_event(
                &mut state,
                &UiEvent::BusyState {
                    conversation: "Home".into(),
                    busy: false,
                },
            ),
            Render::None
        );
        assert_eq!(
            render_event(
                &mut state,
                &UiEvent::StartupHome {
                    history: vec![],
                    busy: false,
                },
            ),
            Render::None
        );
    }

    #[test]
    fn mail_cards_format_placeholder_summary() {
        let cards = vec![MailCardData {
            account: "test@example.com".into(),
            folder: "INBOX".into(),
            uid: 1,
            date: "01.12.2026".into(),
            from: "test@example.com".into(),
            subject: "Тема письма".into(),
            seen: false,
            preview: String::new(),
        }];
        assert_eq!(
            format_mail_cards(&cards),
            Render::Line("Почта [test@example.com]: test@example.com — Тема письма [новое]".into())
        );
        assert_eq!(format_mail_cards(&[]), Render::None);
    }

    #[test]
    fn calendar_cards_format_placeholder_summary() {
        let cards = vec![CalendarCardData {
            title: "Встреча".into(),
            start: "10:00".into(),
            end: "11:00".into(),
            location: "Офис".into(),
            description: String::new(),
            all_day: false,
            recurring: false,
        }];
        assert_eq!(
            format_calendar_cards(&cards),
            Render::Line("Календарь: Встреча · 10:00 – 11:00 · Офис".into())
        );
        assert_eq!(format_calendar_cards(&[]), Render::None);
    }

    #[test]
    fn updated_at_falls_back_to_raw_when_unparseable() {
        assert_eq!(format_updated_at("не-дата"), "не-дата");
        let formatted = format_updated_at("2026-06-15T12:00:00.000Z");
        assert!(formatted.contains("2026"), "ожидался год в «{formatted}»");
    }

    #[test]
    fn conversation_list_includes_home_and_tab_separator() {
        let items = vec![
            ConversationSummary {
                name: "Home".into(),
                created_at: "2026-01-01T00:00:00.000Z".into(),
                updated_at: "2026-06-15T12:00:00.000Z".into(),
            },
            ConversationSummary {
                name: "work".into(),
                created_at: "2026-01-01T00:00:00.000Z".into(),
                updated_at: "2026-06-16T12:00:00.000Z".into(),
            },
        ];
        let text = format_conversation_list(&items);
        assert!(text.contains("Home"), "Home должен быть в списке: {text}");
        assert!(text.contains("work"), "work должен быть в списке: {text}");
        assert!(text.contains('\t'), "имя и дата разделены табом: {text}");
    }

    #[test]
    fn printer_separates_reasoning_from_reply() {
        let mut printer = Printer { open: false, styled: false, needs_reply_gap: false, color: false };
        printer.fragment("рассуждение");
        printer.line("Шаг инструмента");
        assert!(printer.needs_reply_gap);
        printer.reply("Ответ");
        assert!(!printer.open);
        assert!(!printer.needs_reply_gap);
    }
}
