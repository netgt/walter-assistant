mod agent;
mod backend;
mod background;
mod browser_panel;
mod calendar;
mod chat_links;
mod chat_ui;
mod config;
mod conversations;
mod deepseek;
mod disks;
mod doc_sections;
mod docs;
mod external_tools;
mod document_panel;
mod dsh_import;
mod filters;
mod history;
mod mail;
mod memory;
mod messengers;
mod ocr;
mod prompt;
mod quick;
mod remote_mail;
mod schedule;
mod schema;
mod settings;
mod skills;
mod telegram;
mod terminal_panel;
mod tool_protocol;
mod tools;
mod ui_event;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use agent::{Agent, Outcome};
use backend::UiEvent;
use browser_panel::BrowserPanel;
use chat_links::{LinkHandler, scroll_to_bottom};
use chat_ui::Transcript;
use config::Config;
use document_panel::DocumentPanel;
use gtk4 as gtk;
use gtk::prelude::*;
use gtk::{glib, Application, ApplicationWindow, Box as GtkBox, Button, Orientation, ScrolledWindow};
use terminal_panel::TerminalPanel;

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--quick") {
        return quick::run();
    }
    if let Some(index) = args.iter().position(|a| a == "--tg-login") {
        let phone = args.get(index + 1).map(|s| s.as_str()).unwrap_or("");
        let installed = std::path::PathBuf::from("/usr/lib/walter/tools/walter-tool-telegram");
        let debug = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("walter-tool-telegram"))).unwrap_or_default();
        let executable = if installed.exists() { installed } else { debug };
        let status = std::process::Command::new(&executable).arg("--login").arg(phone).status();
        return match status {
            Ok(status) if status.success() => glib::ExitCode::SUCCESS,
            Ok(_) => glib::ExitCode::FAILURE,
            Err(error) => {
                eprintln!("Не удалось запустить внешний Telegram-инструмент: {error}");
                glib::ExitCode::FAILURE
            }
        };
    }
    if let Some(index) = args.iter().position(|a| a == "--agent") {
        let Some(query) = args.get(index + 1) else {
            eprintln!("Использование: --agent 'запрос'");
            return glib::ExitCode::FAILURE;
        };
        let config = Config::load();
        if config.api_key.is_empty() {
            eprintln!("Нет api_key в настройках.");
            return glib::ExitCode::FAILURE;
        }
        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime");
        let result = runtime.block_on(async {
            let mut agent = Agent::new(history::History::load());
            agent.start(query, &config.api_key, &config.base_url, |_| {}, |_| {}, |_| {}).await
        });
        match result {
            Ok(Outcome::Reply(reply)) => println!("\n[reply] {reply}"),
            Ok(Outcome::ConversationSwitched { name, .. }) => println!("\n[conversation] {name}"),
            Err(e) => {
                eprintln!("\n[error] {e}");
                return glib::ExitCode::FAILURE;
            }
        }
        return glib::ExitCode::SUCCESS;
    }
    if let Some(index) = args.iter().position(|a| a == "--render") {
        let Some(url) = args.get(index + 1) else {
            eprintln!("Использование: --render URL [output.png]");
            return glib::ExitCode::FAILURE;
        };
        let output = args.get(index + 2).map(String::as_str).unwrap_or("/tmp/walter-browser.png");
        let config = Config::load();
        match browser_panel::render_once(config.browser_executable, url) {
            Ok((png, title)) => {
                if let Err(e) = std::fs::write(output, png) {
                    eprintln!("Запись {output}: {e}");
                    return glib::ExitCode::FAILURE;
                }
                println!("{title}\n{output}");
                return glib::ExitCode::SUCCESS;
            }
            Err(e) => {
                eprintln!("{e}");
                return glib::ExitCode::FAILURE;
            }
        }
    }
    if let Some(index) = args.iter().position(|a| a == "--tool") {
        if let Some(json) = args.get(index + 1) {
            let action = schema::parse_action(json).unwrap_or_default();
            match tools::execute(&action) {
                Ok(data) => println!("{data}"),
                Err(message) => eprintln!("Ошибка: {message}"),
            }
            return glib::ExitCode::SUCCESS;
        }
    }
    let app = Application::builder().application_id("dev.walter.app").build();
    let open_settings = args.iter().any(|a| a == "--settings");
    let open_url = args.iter().position(|a| a == "--open-url").and_then(|i| args.get(i + 1)).cloned();
    let open_doc = args.iter().position(|a| a == "--open-doc").and_then(|i| args.get(i + 1)).cloned();
    let open_terminal = args.iter().any(|a| a == "--open-terminal");
    let gtk_args: Vec<String> = args
        .iter()
        .enumerate()
        .filter(|(i, a)| {
            a.as_str() != "--settings"
                && a.as_str() != "--open-url"
                && a.as_str() != "--open-doc"
                && a.as_str() != "--open-terminal"
                && !args.get(i.saturating_sub(1)).map(|p| p == "--open-url" || p == "--open-doc").unwrap_or(false)
        })
        .map(|(_, a)| a)
        .cloned()
        .collect();
    app.connect_activate(move |app| {
        build_ui(app, open_url.clone(), open_doc.clone(), open_terminal);
        if open_settings {
            if let Some(Ok(window)) = app.active_window().map(|w| w.downcast::<ApplicationWindow>()) {
                settings::show(app, &window);
            }
        }
    });
    app.run_with_args(&gtk_args)
}

#[derive(Debug, Clone, Copy)]
struct ScrollSnapshot {
    value: f64,
    at_bottom: bool,
}

fn scroll_snapshot(scrolled: &ScrolledWindow) -> ScrollSnapshot {
    let adjustment = scrolled.vadjustment();
    let maximum = (adjustment.upper() - adjustment.page_size()).max(0.0);
    ScrollSnapshot {
        value: adjustment.value(),
        at_bottom: maximum - adjustment.value() < 2.0,
    }
}

fn restore_scroll(scrolled: &ScrolledWindow, snapshot: ScrollSnapshot) {
    for delay in [0, 100, 300] {
        let scrolled = scrolled.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(delay), move || {
            let adjustment = scrolled.vadjustment();
            let maximum = (adjustment.upper() - adjustment.page_size()).max(0.0);
            let value = if snapshot.at_bottom { maximum } else { snapshot.value.min(maximum) };
            adjustment.set_value(value);
        });
    }
}

fn restored_scroll_after_prepend(old_value: f64, old_upper: f64, new_upper: f64) -> f64 {
    old_value + (new_upper - old_upper).max(0.0)
}

fn update_composer_height(entry: &gtk::TextView, scroll: &gtk::Viewport) {
    let buffer = entry.buffer();
    let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
    if text.is_empty() {
        scroll.set_size_request(-1, 32);
        return;
    }
    let width = (entry.width().max(120) - entry.left_margin() - entry.right_margin()).max(80);
    let layout = entry.create_pango_layout(Some(&text));
    layout.set_width(width * gtk::pango::SCALE);
    layout.set_wrap(gtk::pango::WrapMode::WordChar);
    let (_, logical) = layout.pixel_extents();
    scroll.set_size_request(-1, (logical.height() + 8).clamp(32, 180));
}

fn build_ui(app: &Application, open_url: Option<String>, open_doc: Option<String>, open_terminal: bool) {
    install_css();
    let config = Config::load();
    let window = ApplicationWindow::builder()
        .application(app)
        .title("Walter")
        .default_width(1180)
        .default_height(760)
        .build();

    // Заголовок: слева только настройки, справа — терминал и браузер.
    let header = gtk::HeaderBar::new();
    header.add_css_class("walter-header");
    header.set_show_title_buttons(false);
    header.set_margin_end(0);
    let settings_button = Button::new();
    let settings_icon = gtk::Image::from_icon_name("emblem-system-symbolic");
    settings_icon.set_pixel_size(16);
    settings_icon.set_halign(gtk::Align::Center);
    settings_icon.set_valign(gtk::Align::Center);
    settings_button.set_child(Some(&settings_icon));
    settings_button.set_size_request(32, 32);
    settings_button.set_tooltip_text(Some("Настройки"));
    settings_button.add_css_class("walter-icon-control");
    let home_button = Button::new();
    header.pack_start(&home_button);
    home_button.add_css_class("walter-conversation-home");
    home_button.set_tooltip_text(Some("Выйти из беседы в Home"));
    home_button.set_icon_name("user-home-symbolic");
    let conversation_label = gtk::Label::new(Some("Home"));
    conversation_label.add_css_class("walter-conversation-title");
    chat_links::set_line_height(&conversation_label, 24);
    conversation_label.set_height_request(24);
    conversation_label.set_overflow(gtk::Overflow::Visible);
    window.set_title(Some("Walter — Home"));

    let terminal_button = tool_button("utilities-terminal-symbolic", "Терминал");
    let browser_button = tool_button("web-browser-symbolic", "Браузер");
    header.pack_start(&terminal_button);
    header.pack_start(&browser_button);
    let close_button = tool_button("window-close-symbolic", "Закрыть Walter");
    header.pack_end(&close_button);
    close_button.connect_clicked({
        let window = window.clone();
        move |_| window.close()
    });
    let conversation_controls = GtkBox::new(Orientation::Horizontal, 6);
    conversation_controls.set_overflow(gtk::Overflow::Visible);
    conversation_controls.set_halign(gtk::Align::Center);
    conversation_controls.set_valign(gtk::Align::Center);
    conversation_controls.append(&conversation_label);
    header.set_title_widget(Some(&conversation_controls));
    window.set_titlebar(Some(&header));

    // --- Лента сообщений: баблы + шаги модели ---
    let chat_box = GtkBox::new(Orientation::Vertical, 10);
    chat_box.set_overflow(gtk::Overflow::Hidden);
    chat_box.add_css_class("walter-transcript");
    chat_box.set_vexpand(false);
    chat_box.set_hexpand(true);
    chat_box.set_size_request(0, -1);
    let scrolled = ScrolledWindow::builder().child(&chat_box).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build();
    scrolled.set_overflow(gtk::Overflow::Hidden);
    scrolled.set_propagate_natural_width(false);
    scrolled.set_min_content_width(0);

    // --- Композер: многострочный TextView растёт по мере переноса текста ---
    let entry = gtk::TextView::new();
    entry.set_wrap_mode(gtk::WrapMode::WordChar);
    entry.set_accepts_tab(false);
    entry.add_css_class("walter-entry");
    entry.set_top_margin(4);
    entry.set_bottom_margin(4);
    entry.set_left_margin(8);
    entry.set_right_margin(8);
    entry.set_size_request(-1, 24);
    let entry_scroll = gtk::Viewport::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
    entry_scroll.set_child(Some(&entry));
    entry_scroll.set_hexpand(true);
    entry_scroll.set_valign(gtk::Align::Center);
    entry_scroll.add_css_class("walter-entry-scroll");
    entry_scroll.set_size_request(-1, 32);
    let entry_wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    {
        let viewport = entry_scroll.clone();
        entry_wheel.connect_scroll(move |_, _, delta_y| {
            if let Some(adjustment) = viewport.vadjustment() {
                let max = (adjustment.upper() - adjustment.page_size()).max(0.0);
                adjustment.set_value((adjustment.value() + delta_y * 40.0).clamp(0.0, max));
            }
            glib::Propagation::Stop
        });
    }
    entry_scroll.add_controller(entry_wheel);
    {
        let entry_view = entry.clone();
        let entry_scroll = entry_scroll.clone();
        entry.buffer().connect_changed(move |_| {
            update_composer_height(&entry_view, &entry_scroll);
        });
    }
    let send_button = Button::new();
    send_button.set_tooltip_text(Some("Отправить"));
    send_button.add_css_class("walter-send");
    send_button.set_size_request(32, 32);
    send_button.set_valign(gtk::Align::End);
    send_button.set_child(Some(&send_arrow_icon()));
    let stop_button = Button::new();
    stop_button.set_tooltip_text(Some("Остановить текущий запуск"));
    stop_button.add_css_class("walter-stop");
    stop_button.set_size_request(32, 32);
    stop_button.set_valign(gtk::Align::End);
    stop_button.set_child(Some(&stop_square_icon()));
    stop_button.set_visible(false);

    let input_row = GtkBox::new(Orientation::Horizontal, 8);
    input_row.add_css_class("walter-composer");
    input_row.set_margin_top(6);
    input_row.set_margin_bottom(8);
    input_row.set_margin_start(16);
    input_row.set_margin_end(16);
    input_row.append(&entry_scroll);
    input_row.append(&send_button);
    settings_button.set_valign(gtk::Align::End);
    input_row.append(&settings_button);
    input_row.append(&stop_button);

    let chat_root = GtkBox::new(Orientation::Vertical, 0);
    chat_root.set_overflow(gtk::Overflow::Hidden);
    chat_root.set_hexpand(true);
    // Paned должен уметь сжимать чат при открытии правой панели; естественная
    // ширина длинного кода/таблиц не должна раздвигать окно или уводить текст.
    chat_root.set_size_request(0, -1);
    chat_root.append(&scrolled);
    chat_root.append(&input_row);

    // --- Визуальные инструменты справа (выезжают анимированно, делят окно пополам) ---
    let terminal_panel = TerminalPanel::new(config.terminal_command.clone());
    let browser_panel = BrowserPanel::new(config.browser_executable.clone());
    let document_panel = DocumentPanel::new();
    let tool_stack = gtk::Stack::new();
    tool_stack.set_size_request(0, -1);
    tool_stack.add_named(&terminal_panel.root, Some("terminal"));
    tool_stack.add_named(&browser_panel.root, Some("browser"));
    tool_stack.add_named(&document_panel.root, Some("document"));

    let tool_root = GtkBox::new(Orientation::Vertical, 0);
    tool_root.add_css_class("walter-tool-panel");
    tool_root.set_size_request(0, -1);
    tool_root.append(&tool_stack);

    let revealer = gtk::Revealer::new();
    revealer.set_transition_type(gtk::RevealerTransitionType::None);
    // По умолчанию правая панель закрыта; открывается кнопками/файлами/browser_open.
    revealer.set_reveal_child(false);
    revealer.set_child(Some(&tool_root));

    let paned = gtk::Paned::new(Orientation::Horizontal);
    paned.set_wide_handle(false);
    paned.set_shrink_start_child(true);
    paned.set_shrink_end_child(true);
    paned.set_resize_start_child(true);
    paned.set_resize_end_child(true);
    paned.set_start_child(Some(&chat_root));
    // По умолчанию правой панели нет в дереве Paned: чат занимает всю ширину.
    // Revealer присоединяется только при явном открытии инструмента.
    window.set_child(Some(&paned));

    let current_tool: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
    let panel_scroll: Rc<RefCell<Option<ScrollSnapshot>>> = Rc::new(RefCell::new(None));
    let tool_root_for_hide = tool_root.clone();
    let show_tool = {
        let revealer = revealer.clone();
        let tool_stack = tool_stack.clone();
        let paned = paned.clone();
        let current_tool = current_tool.clone();
        let panel_scroll = panel_scroll.clone();
        let scrolled = scrolled.clone();
        Rc::new(move |kind: &str| {
            let snapshot = scroll_snapshot(&scrolled);
            *panel_scroll.borrow_mut() = Some(snapshot);
            restore_scroll(&scrolled, snapshot);
            tool_stack.set_visible_child_name(kind);
            *current_tool.borrow_mut() = kind.to_string();
            if paned.end_child().is_none() {
                paned.set_end_child(Some(&revealer));
            }
            let paned_for_layout = paned.clone();
            glib::idle_add_local_once(move || {
                let width = paned_for_layout.width();
                if width > 0 {
                    paned_for_layout.set_position(width / 2);
                }
            });
            revealer.set_reveal_child(true);
        })
    };
    let hide_tool = {
        let revealer = revealer.clone();
        let panel_scroll = panel_scroll.clone();
        let scrolled = scrolled.clone();
        let tool_root = tool_root_for_hide.clone();
        let current_tool = current_tool.clone();
        Rc::new(move || {
            let snapshot = scroll_snapshot(&scrolled);
            *panel_scroll.borrow_mut() = Some(snapshot);
            revealer.set_reveal_child(false);
            restore_scroll(&scrolled, snapshot);
        })
    };
    // Крестик в шапке документ-панели закрывает правую панель тем же путём,
    // что и повторный клик по иконке инструмента в шапке окна.
    document_panel.set_close_handler(hide_tool.clone());
    browser_panel.set_close_handler(hide_tool.clone());
    revealer.connect_child_revealed_notify({
        let paned = paned.clone();
        let panel_scroll = panel_scroll.clone();
        let scrolled = scrolled.clone();
        move |revealer| {
            // После анимации закрытия удаляем панель, чтобы она не могла
            // появиться при следующем ресайзе или старте.
            if !revealer.reveals_child() {
                paned.set_end_child(None::<&gtk::Widget>);
                if let Some(snapshot) = *panel_scroll.borrow() {
                    restore_scroll(&scrolled, snapshot);
                }
            }
        }
    });

    let terminal_panel_toggle = terminal_panel.clone();
    let current_tool_terminal = current_tool.clone();
    terminal_button.connect_clicked({
        let show_tool = show_tool.clone();
        let hide_tool = hide_tool.clone();
        let revealer = revealer.clone();
        move |_| {
            if current_tool_terminal.borrow().as_str() == "terminal" && revealer.reveals_child() {
                hide_tool();
                return;
            }
            terminal_panel_toggle.ensure_alive();
            show_tool("terminal");
        }
    });
    let browser_launch = browser_panel.clone();
    let current_tool_browser = current_tool.clone();
    let revealer_browser = revealer.clone();
    browser_button.connect_clicked({
        let show_tool = show_tool.clone();
        let hide_tool = hide_tool.clone();
        move |_| {
            if current_tool_browser.borrow().as_str() == "browser" && revealer_browser.reveals_child() {
                hide_tool();
                return;
            }
            browser_launch.open_new();
            show_tool("browser");
        }
    });

    // PDF — во встроенном браузере (правая панель).
    {
        let browser_for_pdf = browser_panel.clone();
        let show_pdf = show_tool.clone();
        document_panel.set_pdf_handler(Rc::new(move |path| {
            show_pdf("browser");
            browser_for_pdf.open_url(&format!("file://{path}"));
        }));
    }

    // Клики по ссылкам/файлам в чате: файл открывается в правой панели,
    // страница — во встроенном браузере, conversation link — прямое переключение.
    let conversation_sender: Rc<RefCell<Option<std::sync::mpsc::Sender<UiEvent>>>> = Rc::new(RefCell::new(None));
    let current_conversation: Rc<RefCell<String>> = Rc::new(RefCell::new("Home".to_string()));
    let show_full_history = Rc::new(Cell::new(false));
    let startup_home_pending = Rc::new(Cell::new(true));
    let open_link: LinkHandler = {
        let browser_panel = browser_panel.clone();
        let document_panel = document_panel.clone();
        let show_tool = show_tool.clone();
        let conversation_sender = conversation_sender.clone();
        let current_conversation = current_conversation.clone();
        let show_full_history = show_full_history.clone();
        let startup_home_pending = startup_home_pending.clone();
        Rc::new(move |uri: &str| {
            if uri == "walter://history-all" {
                show_full_history.set(true);
                let name = current_conversation.borrow().clone();
                if let Some(sender) = conversation_sender.borrow().clone() {
                    std::thread::spawn(move || {
                        let _ = backend::load_conversation(name, sender);
                    });
                }
                return;
            }
            if let Some(encoded) = uri.strip_prefix("walter://conversation/") {
                show_full_history.set(false);
                startup_home_pending.set(false);
                let name = urlencoding::decode(encoded).map(|name| name.into_owned()).unwrap_or_else(|_| encoded.to_string());
                if let Some(sender) = conversation_sender.borrow().clone() {
                    std::thread::spawn(move || {
                        let _ = backend::load_conversation(name, sender);
                    });
                }
                return;
            }
            if let Some(path) = uri.strip_prefix("file://") {
                show_tool("document");
                document_panel.open_path(path);
            } else {
                show_tool("browser");
                browser_panel.open_url(uri);
            }
        })
    };

    // Быстрый локальный tail уже готов до первого present. Повторный идентичный
    // backend snapshot будет пропущен, поэтому видимой перемотки нет.
    let startup_history = history::History::load().entries;
    let startup_rendered_start = startup_history.len().saturating_sub(INITIAL_HISTORY_LIMIT);
    let transcript = Transcript::new(chat_box.clone());
    transcript.set_link_handler(open_link.clone());
    render_history(&transcript, &startup_history[startup_rendered_start..], false);
    let current_full_history: Rc<RefCell<Vec<history::Entry>>> = Rc::new(RefCell::new(startup_history));
    let rendered_history_start = Rc::new(Cell::new(startup_rendered_start));
    let history_initialized = Rc::new(Cell::new(true));

    let (sender, receiver) = std::sync::mpsc::channel::<UiEvent>();
    *conversation_sender.borrow_mut() = Some(sender.clone());
    let busy_conversations: Rc<RefCell<std::collections::HashSet<String>>> = Rc::new(RefCell::new(Default::default()));
    let stream_raw = Rc::new(RefCell::new(String::new()));
    let follow_tail = Rc::new(Cell::new(true));
    let history_transition = Rc::new(Cell::new(false));
    let load_older_handler: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    {
        let follow_tail = follow_tail.clone();
        let load_older_handler = load_older_handler.clone();
        let show_full_history = show_full_history.clone();
        let history_transition = history_transition.clone();
        scrolled.vadjustment().connect_value_changed(move |adjustment| {
            follow_tail.set(adjustment.value() + adjustment.page_size() >= adjustment.upper() - 24.0);
            if adjustment.value() <= 24.0 && !show_full_history.get() && !history_transition.get() {
                if let Some(load) = load_older_handler.borrow().clone() {
                    load();
                }
            }
        });
    }

    let chat_ui = transcript.clone();
    let scrolled_ui = scrolled.clone();
    let send_ui = send_button.clone();
    let stop_ui = stop_button.clone();
    let busy_ui = busy_conversations.clone();
    let current_conversation_ui = current_conversation.clone();
    let conversation_label_ui = conversation_label.clone();
    let window_ui = window.clone();
    let stream_raw_ui = stream_raw.clone();
    let browser_panel_ui = browser_panel.clone();
    let show_tool_ui = show_tool.clone();
    let follow_tail_drain = follow_tail.clone();
    let startup_home_ui = startup_home_pending.clone();
    let present_conversation = {
        let chat_ui = chat_ui.clone();
        let current_conversation_ui = current_conversation_ui.clone();
        let conversation_label_ui = conversation_label_ui.clone();
        let window_ui = window_ui.clone();
        let busy_ui = busy_ui.clone();
        let send_ui = send_ui.clone();
        let stop_ui = stop_ui.clone();
        let scrolled_ui = scrolled_ui.clone();
        let stream_raw_ui = stream_raw_ui.clone();
        let entry_ui = entry.clone();
        let show_full_history = show_full_history.clone();
        let current_full_history = current_full_history.clone();
        let rendered_history_start = rendered_history_start.clone();
        let history_initialized = history_initialized.clone();
        let history_transition = history_transition.clone();
        Rc::new(move |name: String, history: Vec<history::Entry>, busy: Option<bool>| {
            let same_snapshot = history_initialized.get()
                && current_conversation_ui.borrow().as_str() == name
                && same_history_snapshot(&current_full_history.borrow(), &history);
            if current_conversation_ui.borrow().as_str() != name {
                show_full_history.set(false);
            }
            *current_conversation_ui.borrow_mut() = name.clone();
            *current_full_history.borrow_mut() = history.clone();
            conversation_label_ui.set_text(&name);
            conversation_label_ui.queue_resize();
            conversation_label_ui.queue_draw();
            window_ui.set_title(Some(&format!("Walter — {name}")));
            if let Some(busy) = busy {
                if busy {
                    busy_ui.borrow_mut().insert(name.clone());
                } else {
                    busy_ui.borrow_mut().remove(&name);
                }
            }
            let running = busy_ui.borrow().contains(&name);
            send_ui.set_visible(!running);
            stop_ui.set_visible(running);
            stop_ui.set_sensitive(running);
            if same_snapshot && !running {
                stream_raw_ui.borrow_mut().clear();
                entry_ui.grab_focus();
                return;
            }
            stream_raw_ui.borrow_mut().clear();
            let chat_fade = chat_ui.clone();
            let scrolled_fade = scrolled_ui.clone();
            history_transition.set(true);
            chat_fade.clear();
            chat_fade.set_visible(false);
            let visible_history = initial_history_slice(&history, show_full_history.get());
            rendered_history_start.set(history.len() - visible_history.len());
            render_history(&chat_fade, visible_history, running);
            if name == "Новая беседа" {
                chat_fade.status_bubble("Новая беседа. Именованная история поднимается по команде.");
            }
            scroll_to_bottom(&scrolled_fade.vadjustment());
            let history_transition = history_transition.clone();
            let history_initialized = history_initialized.clone();
            glib::idle_add_local_once(move || {
                scroll_to_bottom(&scrolled_fade.vadjustment());
                chat_fade.set_visible(true);
                history_transition.set(false);
                history_initialized.set(true);
            });
            entry_ui.grab_focus();
        })
    };
    {
        let current_full_history = current_full_history.clone();
        let rendered_history_start = rendered_history_start.clone();
        let show_full_history = show_full_history.clone();
        let chat = chat_ui.clone();
        let scrolled = scrolled_ui.clone();
        let history_transition = history_transition.clone();
        let open_link = open_link.clone();
        *load_older_handler.borrow_mut() = Some(Rc::new(move || {
            let end = rendered_history_start.get();
            if end == 0 {
                show_full_history.set(true);
                return;
            }
            let start = end.saturating_sub(INITIAL_HISTORY_LIMIT);
            let history = current_full_history.borrow();
            if start >= end || end > history.len() {
                return;
            }
            history_transition.set(true);
            let adjustment = scrolled.vadjustment();
            let old_upper = adjustment.upper();
            let old_value = adjustment.value();
            let older_box = GtkBox::new(Orientation::Vertical, 10);
            let older = Transcript::new(older_box.clone());
            older.set_link_handler(open_link.clone());
            render_history(&older, &history[start..end], false);
            chat.prepend_container(&older_box);
            rendered_history_start.set(start);
            show_full_history.set(start == 0);
            let history_transition = history_transition.clone();
            glib::idle_add_local_once(move || {
                let restored_value = restored_scroll_after_prepend(old_value, old_upper, adjustment.upper());
                adjustment.set_value(restored_value);
                history_transition.set(false);
            });
        }));
    }
    let drain_events = move || -> glib::ControlFlow {
        let mut scroll = false;
        while let Ok(event) = receiver.try_recv() {
            let event = match event {
                UiEvent::Scoped { conversation, event } => {
                    if matches!(event.as_ref(), UiEvent::Status(text) if text == "Готов") {
                        busy_ui.borrow_mut().remove(&conversation);
                    }
                    if *current_conversation_ui.borrow() != conversation {
                        continue;
                    }
                    *event
                }
                other => other,
            };
            match event {
                UiEvent::Status(text) => {
                    if text == "Готов" {
                        busy_ui.borrow_mut().remove(current_conversation_ui.borrow().as_str());
                        chat_ui.finish();
                        send_ui.set_visible(true);
                        stop_ui.set_visible(false);
                        stop_ui.set_sensitive(true);
                    } else if let Some(action) = text.strip_prefix("tool:") {
                        stream_raw_ui.borrow_mut().clear();
                        chat_ui.step_tool(tools::tool_label(action));
                        scroll = true;
                    } else if text == "step" {
                        stream_raw_ui.borrow_mut().clear();
                    } else if text.starts_with("Ответ модели не завершён") || text.starts_with("Исправляю JSON-формат") {
                        chat_ui.status_bubble(&text);
                        chat_ui.step_wait("Восстановление ответа");
                        scroll = true;
                    } else if !text.is_empty() {
                        chat_ui.status_bubble(&text);
                        scroll = true;
                    }
                }
                UiEvent::Delta(delta) => {
                    stream_raw_ui.borrow_mut().push_str(&delta);
                    let raw = stream_raw_ui.borrow();
                    // Поток показываем только для chat и только текст reply, без JSON.
                    if raw.contains("\"action\"") && raw.contains("\"chat\"") {
                        if let Some(text) = stream_preview(&raw) {
                            chat_ui.step_stream(&text);
                            scroll = true;
                        }
                    }
                }
                UiEvent::Reasoning(delta) => {
                    chat_ui.step_reasoning(&delta);
                    scroll = true;
                }
                UiEvent::Reply { query, reply } => {
                    stream_raw_ui.borrow_mut().clear();
                    chat_ui.step_reply(&reply, &query);
                    scroll = true;
                }
                UiEvent::StartupHome { history, busy } => {
                    // Поздний стартовый ответ не должен затирать действия пользователя.
                    if startup_home_ui.replace(false) {
                        present_conversation("Home".to_string(), history, Some(busy));
                    }
                }
                UiEvent::ConversationSwitched { name, history } => {
                    present_conversation(name, history, None);
                }
                UiEvent::BusyState { conversation, busy } => {
                    if busy {
                        busy_ui.borrow_mut().insert(conversation.clone());
                    } else {
                        busy_ui.borrow_mut().remove(&conversation);
                    }
                    if *current_conversation_ui.borrow() == conversation {
                        send_ui.set_visible(!busy);
                        stop_ui.set_visible(busy);
                        stop_ui.set_sensitive(busy);
                    }
                }
                UiEvent::Error(message) => {
                    stream_raw_ui.borrow_mut().clear();
                    chat_ui.status_bubble(&format!("Ошибка: {message}"));
                    scroll = true;
                }
                UiEvent::Incoming(text) => {
                    chat_ui.status_bubble(&format!("Событие: {text}"));
                    scroll = true;
                }
                UiEvent::BackgroundEvent { event } => {
                    chat_ui.background_event_at(&event, &event.at);
                    scroll = true;
                }
                UiEvent::OpenUrl(url) => {
                    show_tool_ui("browser");
                    browser_panel_ui.open_url(&url);
                }
                UiEvent::MailCards { items } => {
                    chat_ui.mail_cards_at(&items, &chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string());
                    scroll = true;
                }
                UiEvent::CalendarCards { items } => {
                    chat_ui.calendar_cards_at(&items, &chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string());
                    scroll = true;
                }
                UiEvent::Scoped { .. } => unreachable!("scoped event уже обработан выше"),
            }
        }
        // Запросы из инструментов (например, browser_open) выполняем в главном потоке.
        for request in ui_event::drain() {
            match request {
                ui_event::UiRequest::OpenUrl(url) => {
                    show_tool_ui("browser");
                    browser_panel_ui.open_url(&url);
                }
                ui_event::UiRequest::MailCards(items) => {
                    chat_ui.mail_cards_at(&items, &chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string());
                    scroll = true;
                }
                ui_event::UiRequest::CalendarCards(items) => {
                    chat_ui.calendar_cards_at(&items, &chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string());
                    scroll = true;
                }
            }
        }
        if scroll && follow_tail_drain.get() {
            scroll_to_bottom(&scrolled_ui.vadjustment());
        }
        glib::ControlFlow::Continue
    };
    glib::timeout_add_local(std::time::Duration::from_millis(80), drain_events);

    let run = {
        let sender = sender.clone();
        move |(conversation, query): (String, String)| {
            let sender = sender.clone();
            std::thread::spawn(move || {
                if let Err(message) = backend::run_query_in(conversation, query, sender.clone()) {
                    let _ = sender.send(UiEvent::Error(message));
                    let _ = sender.send(UiEvent::Status("Готов".to_string()));
                }
            });
        }
    };

    // «Повторить» привязан к конкретному запросу: run_query получает текст запроса.
    let startup_home_for_query = startup_home_pending.clone();
    let startup_home_for_button = startup_home_pending.clone();
    let run_query = {
        let run = run.clone();
        let transcript = transcript.clone();
        let send_button = send_button.clone();
        let stop_button = stop_button.clone();
        let scrolled = scrolled.clone();
        let stream_raw = stream_raw.clone();
        let busy = busy_conversations.clone();
        let current_conversation = current_conversation.clone();
        let sender = sender.clone();
        let follow_tail = follow_tail.clone();
        let startup_home_pending = startup_home_for_query.clone();
        Rc::new(move |text: String| {
            let text = text.trim().to_string();
            if text.is_empty() {
                return;
            }
            startup_home_pending.set(false);
            if text == "/home" {
                let sender = sender.clone();
                std::thread::spawn(move || {
                    let _ = backend::load_conversation("Home".to_string(), sender);
                });
                return;
            }
            let conversation = current_conversation.borrow().clone();
            if busy.borrow().contains(&conversation) {
                return;
            }
            busy.borrow_mut().insert(conversation.clone());
            stream_raw.borrow_mut().clear();
            transcript.user_bubble(&text);
            transcript.step_wait("Соединяюсь с моделью…");
            follow_tail.set(true);
            scroll_to_bottom(&scrolled.vadjustment());
            send_button.set_visible(false);
            stop_button.set_visible(true);
            stop_button.set_sensitive(true);
            run((conversation, text));
        })
    };
    transcript.set_repeat_handler(run_query.clone());

    let send_clicked = {
        let entry = entry.clone();
        let run_query = run_query.clone();
        Rc::new(move || {
            let buffer = entry.buffer();
            let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).trim().to_string();
            if text.is_empty() {
                return;
            }
            buffer.set_text("");
            run_query(text);
        })
    };
    send_button.connect_clicked(glib::clone!(#[strong] send_clicked, move |_| send_clicked()));
    let entry_keys = gtk::EventControllerKey::new();
    entry_keys.connect_key_pressed(glib::clone!(#[strong] send_clicked, move |_, key, _, state| {
        if matches!(key, gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter)
            && !state.contains(gtk::gdk::ModifierType::SHIFT_MASK)
        {
            send_clicked();
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    }));
    entry.add_controller(entry_keys);

    stop_button.connect_clicked({
        let stop_button = stop_button.clone();
        let current_conversation = current_conversation.clone();
        let sender = sender.clone();
        move |_| {
            let conversation = current_conversation.borrow().clone();
            if let Err(message) = backend::cancel_conversation(conversation.clone()) {
                let _ = sender.send(UiEvent::Error(format!("Не удалось остановить: {message}")));
                let _ = sender.send(UiEvent::BusyState { conversation, busy: true });
            }
            stop_button.set_sensitive(false);
        }
    });

    home_button.connect_clicked({
        let sender = sender.clone();
        let startup_home_pending = startup_home_for_button.clone();
        let show_full_history = show_full_history.clone();
        move |_| {
            show_full_history.set(false);
            startup_home_pending.set(false);
            let sender = sender.clone();
            std::thread::spawn(move || {
                let _ = backend::load_conversation("Home".to_string(), sender);
            });
        }
    });

    let settings_slot: Rc<RefCell<Option<ApplicationWindow>>> = Rc::new(RefCell::new(None));
    let app_for_settings = app.clone();
    let window_for_settings = window.clone();
    let slot_for_click = settings_slot.clone();
    settings_button.connect_clicked(move |_| {
        if let Some(existing) = slot_for_click.borrow().as_ref() {
            existing.present();
            return;
        }
        let settings_window = settings::show(&app_for_settings, &window_for_settings);
        *slot_for_click.borrow_mut() = Some(settings_window.clone());
        let slot = slot_for_click.clone();
        settings_window.connect_close_request(move |_| {
            *slot.borrow_mut() = None;
            glib::Propagation::Proceed
        });
    });

    backend::subscribe(sender.clone());
    window.present();
    // Каждый новый GUI стартует в Home; фоновые задачи других бесед продолжаются.
    {
        let sender = sender.clone();
        std::thread::spawn(move || {
            let _ = backend::open_initial_home(sender);
        });
    }
    entry.grab_focus();
    if let Some(url) = open_url {
        show_tool("browser");
        browser_panel.open_url(&url);
    }
    if let Some(path) = open_doc {
        show_tool("document");
        document_panel.open_path(&path);
    }
    if open_terminal {
        show_tool("terminal");
    }
    // История должна открываться на последнем сообщении после первого layout.
    restore_scroll(&scrolled, ScrollSnapshot { value: 0.0, at_bottom: true });
}

fn send_arrow_icon() -> gtk::DrawingArea {
    let icon = gtk::DrawingArea::new();
    icon.set_size_request(24, 24);
    icon.set_halign(gtk::Align::Center);
    icon.set_valign(gtk::Align::Center);
    icon.set_can_target(false);
    icon.set_draw_func(|_, cr, width, height| {
        let x = width as f64 / 2.0;
        let y = height as f64 / 2.0;
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.set_line_width(3.0);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        // Короткий толстый штрих вместо длинной Unicode-стрелки.
        cr.move_to(x, y + 6.0);
        cr.line_to(x, y - 5.0);
        cr.move_to(x - 5.0, y);
        cr.line_to(x, y - 5.0);
        cr.line_to(x + 5.0, y);
        let _ = cr.stroke();
    });
    icon
}

fn stop_square_icon() -> gtk::DrawingArea {
    let icon = gtk::DrawingArea::new();
    icon.set_size_request(18, 18);
    icon.set_halign(gtk::Align::Center);
    icon.set_valign(gtk::Align::Center);
    icon.set_can_target(false);
    icon.set_draw_func(|_, cr, width, height| {
        let size = 10.0;
        let x = (width as f64 - size) / 2.0;
        let y = (height as f64 - size) / 2.0;
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.rectangle(x, y, size, size);
        let _ = cr.fill();
    });
    icon
}

fn tool_button(icon: &str, tooltip: &str) -> Button {
    let button = Button::new();
    button.set_icon_name(icon);
    button.set_tooltip_text(Some(tooltip));
    button.add_css_class("walter-tool-icon");
    button
}

fn history_step_is_active(entries: &[history::Entry], index: usize, running: bool) -> bool {
    running
        && entries.iter().rposition(|entry| entry.role == "step") == Some(index)
        && !entries.iter().skip(index + 1).any(|entry| entry.role == "assistant")
}

const INITIAL_HISTORY_LIMIT: usize = 60;

fn initial_history_slice(entries: &[history::Entry], show_all: bool) -> &[history::Entry] {
    if show_all || entries.len() <= INITIAL_HISTORY_LIMIT {
        entries
    } else {
        &entries[entries.len() - INITIAL_HISTORY_LIMIT..]
    }
}

fn same_history_snapshot(current: &[history::Entry], incoming: &[history::Entry]) -> bool {
    current.len() == incoming.len()
        && match (current.last(), incoming.last()) {
            (Some(a), Some(b)) => a.role == b.role && a.at == b.at && a.content == b.content,
            (None, None) => true,
            _ => false,
        }
}

/// Рендерит всю историю в ленту без ограничений: разделитель на смену дня
/// (из `Entry.at` формата `DD.MM.YYYY HH:MM:SS`) и баблы с реальным временем.
fn render_history(transcript: &Transcript, entries: &[history::Entry], running: bool) {
    let mut last_day: Option<String> = None;
    let mut index = 0usize;
    while index < entries.len() {
        let entry = &entries[index];
        let day = entry.at.split(' ').next().unwrap_or("").to_string();
        if last_day.as_deref() != Some(day.as_str()) {
            if !day.is_empty() {
                transcript.date_section(&day);
            }
            last_day = Some(day);
        }
        if entry.role == "step" {
            let reasoning = entries.get(index + 1).filter(|next| next.role == "reasoning");
            let reasoning_text = reasoning.map(|entry| entry.content.as_str()).unwrap_or("");
            if history_step_is_active(entries, index, running) {
                transcript.history_step_active_at(&entry.content, reasoning_text, &entry.at);
            } else {
                transcript.history_step_at(&entry.content, reasoning_text, &entry.at);
            }
            index += if reasoning.is_some() { 2 } else { 1 };
            continue;
        }
        if entry.role == "reasoning" {
            if running && index + 1 == entries.len() {
                transcript.history_step_active_at("Думаю", &entry.content, &entry.at);
            } else {
                transcript.history_step_at("Думаю", &entry.content, &entry.at);
            }
        } else if entry.role == "mail_cards" {
            if let Ok(items) = serde_json::from_str::<Vec<crate::ui_event::MailCardData>>(&entry.content) {
                transcript.mail_cards_at(&items, &entry.at);
            }
        } else if entry.role == "calendar_cards" {
            if let Ok(items) = serde_json::from_str::<Vec<crate::ui_event::CalendarCardData>>(&entry.content) {
                transcript.calendar_cards_at(&items, &entry.at);
            }
        } else if entry.role == "background_event" {
            if let Ok(event) = serde_json::from_str::<crate::ui_event::BackgroundEventData>(&entry.content) {
                transcript.background_event_at(&event, &entry.at);
            }
        } else if entry.role == "user" {
            transcript.user_bubble_at(&entry.content, &entry.at);
        } else {
            transcript.reply_bubble_at(&entry.content, &entry.at);
        }
        index += 1;
    }
}

/// Извлекает только текст reply из частичного JSON текущего шага.
/// До закрывающей кавычки или до конца потока; JSON и последующие поля не показываются.
fn stream_preview(raw: &str) -> Option<String> {
    let start = raw.find("\"reply\"")? + 7;
    let rest = raw[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut escaped = false;
    for ch in rest.chars() {
        if escaped {
            out.push(match ch {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                other => other,
            });
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            break;
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

fn install_css() {
    let provider = gtk::CssProvider::new();
    provider.load_from_data(
        r#"
        /* ===== Токены DeepSeek Harness (light) =====
           base #fff · ink #0F1115 · secondary #61666B · tertiary #81858C
           caption #ADB2B8 · business blue #4176E6 / hover #7AAAFF
           bubble #EDF3FE · hairline rgba(0,0,0,.1) · radius 4/8/12/16/20/28 */

        window, .background {
          background-color: #ffffff;
          color: #0F1115;
          font-family: 'Inter', 'Noto Sans', 'Cantarell', 'DejaVu Sans', sans-serif;
          font-size: 14px;
        }

        headerbar.walter-header {
          background: #ffffff;
          border-bottom: 1px solid rgba(0, 0, 0, 0.1);
          box-shadow: none;
          min-height: 48px;
        }

        popover.menu {
          background: transparent;
          border: none;
          box-shadow: none;
        }
        popover.menu > arrow {
          background: transparent;
          border: none;
          box-shadow: none;
        }
        popover.menu > contents {
          background: #16181D;
          color: #F3F4F6;
          border: none;
          border-radius: 8px;
        }
        popover.menu modelbutton {
          color: #F3F4F6;
          border-radius: 6px;
        }
        popover.menu modelbutton:hover,
        popover.menu modelbutton:focus {
          background: #2A2E35;
          color: #FFFFFF;
        }

        .walter-icon-control {
          color: #0F1115;
          background: #f5f6f7;
          border-radius: 999px;
          min-width: 32px;
          min-height: 32px;
          padding: 0;
          border: none;
          margin: 0;
        }
        .walter-icon-control:hover { background: #eceff2; }

        .walter-tool-icon {
          color: #0F1115;
          background: transparent;
          border-radius: 8px;
          min-width: 32px;
          min-height: 32px;
        }
        .walter-tool-icon:hover { background: rgba(38, 49, 72, 0.06); }

        .walter-transcript {
          padding: 16px 24px;
          font-family: 'Inter', 'Noto Sans', 'Cantarell', 'DejaVu Sans', sans-serif;
          font-weight: 400;
        }
        .walter-transcript label,
        .walter-transcript button {
          font-family: 'Inter', 'Noto Sans', 'Cantarell', 'DejaVu Sans', sans-serif;
          font-weight: 400;
        }

        .chat-date-section {
          color: #81858C;
          font-size: 12px;
          font-weight: 500;
          margin-top: 12px;
          margin-bottom: 12px;
        }

        .chat-bubble-user {
          background: #EDF3FE;
          color: #0F1115;
          border-radius: 20px;
          padding: 10px 16px;
          font-size: 14px;
        }

        .chat-bubble-agent {
          background: transparent;
          color: #0F1115;
          padding: 4px 0px;
          font-size: 14px;
        }

        .chat-bubble-status {
          background: transparent;
          color: #81858C;
          padding: 2px 0px;
          font-size: 13px;
        }

        .chat-code-block {
          background: #F5F6F7;
          color: #0F1115;
          border: 1px solid rgba(0, 0, 0, 0.1);
          border-radius: 12px;
          padding: 12px 14px;
          font-family: 'SF Mono', 'JetBrains Mono', 'Fira Code', Consolas,
            'Liberation Mono', Menlo, Courier, monospace;
          font-size: 12px;
          margin-top: 8px;
          margin-bottom: 8px;
        }
        .chat-ascii-table {
          font-family: 'JetBrains Mono', 'Liberation Mono', monospace;
          letter-spacing: 0;
        }

        .walter-data-card {
          background: #F8F9FB;
          border: 1px solid rgba(0, 0, 0, 0.09);
          border-radius: 12px;
          margin-top: 4px;
          margin-bottom: 4px;
        }
        .walter-data-card button {
          background: transparent;
          border: none;
          box-shadow: none;
          padding: 10px 12px;
        }
        .walter-data-card-title { font-size: 14px; font-weight: 600; color: #0F1115; }
        .walter-data-card-subtitle { font-size: 12px; color: #61666B; }
        .walter-data-card-body {
          font-size: 13px;
          color: #374151;
          padding-left: 12px;
          padding-right: 12px;
          padding-bottom: 10px;
        }
        .walter-data-card-unread { color: #4176E6; }
        .walter-data-card-chevron { color: #81858C; }

        .step-expander {
          background: transparent;
          border: none;
          padding: 0;
          min-height: 24px;
        }
        .step-expander:hover { background: transparent; }
        .step-title {
          font-size: 13px;
          color: #61666B;
        }
        .step-reasoning {
          color: #61666B;
          font-size: 13px;
          border-left: 2px solid rgba(0, 0, 0, 0.12);
          padding-left: 10px;
          padding-top: 4px;
          padding-bottom: 8px;
        }
        .step-stream {
          color: #0F1115;
          font-size: 14px;
        }
        .step-time {
          color: #ADB2B8;
          font-size: 11px;
        }
        button.step-action {
          background: transparent;
          color: #0F1115;
          border: none;
          border-radius: 8px;
          padding: 0;
          min-width: 28px;
          min-height: 28px;
          font-size: 16px;
        }
        button.step-action:hover { background: rgba(38, 49, 72, 0.06); }

        paned > separator {
          background-color: rgba(0, 0, 0, 0.08);
          min-width: 1px;
          background-size: 1px 1px;
        }
        paned > separator:hover {
          background-color: rgba(0, 0, 0, 0.16);
        }

        .walter-composer {
          background: #ffffff;
          border: 1px solid rgba(0, 0, 0, 0.1);
          border-radius: 28px;
          padding: 4px 8px;
          box-shadow: 0 4px 16px rgba(0, 0, 0, 0.06);
        }
        entry.walter-entry,
        textview.walter-entry {
          background: transparent;
          border: none;
          box-shadow: none;
          outline: none;
          min-height: 0;
          padding: 0 8px;
          color: #0F1115;
          caret-color: #4176E6;
          font-size: 14px;
        }
        .walter-entry-scroll {
          background: transparent;
          border: none;
          box-shadow: none;
          min-height: 0;
        }
        button.walter-send {
          background: #4176E6;
          color: #ffffff;
          border-radius: 999px;
          min-width: 32px;
          min-height: 32px;
          padding: 0;
          font-size: 25px;
          font-weight: 900;
        }
        button.walter-send:hover { background: #7AAAFF; }
        button.walter-send:disabled { opacity: 0.4; }
        button.walter-stop {
          background: #0F1115;
          color: #ffffff;
          border-radius: 999px;
          min-width: 32px;
          min-height: 32px;
          padding: 0;
          font-size: 14px;
        }
        button.walter-stop:disabled { opacity: 0.4; }

        .walter-tool-panel {
          background: #F9FAFB;
          border-left: 1px solid rgba(0, 0, 0, 0.1);
          padding: 8px;
        }

        vte-terminal.walter-terminal {
          background-color: #FFFFFF;
          color: #0F1115;
          border-radius: 12px;
          padding: 6px;
          font-family: 'SF Mono', 'JetBrains Mono', 'Fira Code', Consolas,
            'Liberation Mono', Menlo, Courier, monospace;
          font-size: 13px;
        }

        .settings-section {
          background: #FAFAFA;
          border: 1px solid rgba(0, 0, 0, 0.1);
          border-radius: 16px;
          padding: 10px 12px;
        }
        .settings-title { font-size: 15px; font-weight: 700; color: #0F1115; }
        .settings-field-label { font-size: 11.5px; color: #81858C; margin-top: 2px; }
        .settings-section entry {
          background: #ffffff;
          border: 1px solid rgba(0, 0, 0, 0.1);
          border-radius: 12px;
          min-height: 36px;
          padding: 0 10px;
          color: #0F1115;
        }
        .settings-section entry:focus { border-color: #4176E6; box-shadow: none; }
        .settings-section textview, .json-editor {
          background: #ffffff;
          color: #0F1115;
          border: 1px solid rgba(0, 0, 0, 0.1);
          border-radius: 12px;
          font-family: 'SF Mono', 'JetBrains Mono', 'Fira Code', Consolas,
            'Liberation Mono', Menlo, Courier, monospace;
        }
        button.walter-save { border-radius: 12px; min-height: 34px; padding: 0 16px; font-weight: 600; }
        headerbar.walter-header button.walter-save {
          background-color: #4176E6;
          background-image: none;
          color: #ffffff;
          border: none;
          box-shadow: none;
          opacity: 1;
        }
        headerbar.walter-header button.walter-save:hover { background-color: #7AAAFF; background-image: none; color: #ffffff; }
        headerbar.walter-header button.walter-save:backdrop { opacity: 1; background-color: #4176E6; }
        headerbar.walter-header button.walter-close,
        headerbar.walter-header button.walter-save {
          min-height: 34px;
          margin: 6px;
        }
        button.walter-conversation-home {
          background: transparent;
          color: #0F1115;
          border: none;
          border-radius: 8px;
          padding: 0;
          min-width: 28px;
          min-height: 28px;
        }
        .walter-conversation-title { font-weight: 500; color: #0F1115; }
        button.walter-conversation-home:hover { background: rgba(38, 49, 72, 0.06); }
        .walter-settings-title { font-weight: 700; color: #0F1115; }
        window.walter-settings,
        window.walter-settings:backdrop {
          background-color: transparent;
          border: none;
          box-shadow: none;
          opacity: 1;
        }
        /* Рамку рисует сам root: теперь HeaderBar находится внутри него. */
        frame.walter-settings-frame,
        frame.walter-settings-frame > border {
          background-color: transparent;
          border: none;
        }
        .walter-settings-root {
          background-color: #ffffff;
          border: none;
          border-radius: 14px;
          margin: 0;
        }
        window.walter-settings:backdrop .walter-settings-root {
          background-color: #ffffff;
          border: none;
          border-radius: 14px;
          margin: 0;
          opacity: 1;
        }
        .walter-settings-inner {
          background-color: transparent;
          border-radius: 13px;
        }
        .walter-settings-frame headerbar.walter-header {
          background: transparent;
          border: none;
          border-bottom: 1px solid rgba(0, 0, 0, 0.10);
          border-radius: 13px 13px 0 0;
        }
        window.walter-settings:backdrop .walter-settings-frame headerbar.walter-header {
          background: transparent;
          border: none;
          border-bottom: 1px solid rgba(0, 0, 0, 0.10);
          border-radius: 13px 13px 0 0;
          opacity: 1;
        }
        .walter-settings-frame scrolledwindow {
          background-color: transparent;
          border-radius: 0 0 13px 13px;
        }
        window.walter-settings:backdrop .walter-settings-frame scrolledwindow {
          background-color: transparent;
          border-radius: 0 0 13px 13px;
          opacity: 1;
        }
        .document-panel { background: #FFFFFF; }
        .document-panel textview.document-text-view {
          background: #FFFFFF;
          color: #0F1115;
          border: 1px solid rgba(0, 0, 0, 0.1);
          border-radius: 12px;
        }
        button.walter-close {
          min-width: 34px;
          min-height: 34px;
          border-radius: 8px;
          color: #0F1115;
          font-size: 20px;
          padding: 0;
        }
        button.walter-close:hover { background: rgba(38, 49, 72, 0.06); }
        .document-panel > box > button {
          min-width: 28px;
          min-height: 28px;
          padding: 0;
          border-radius: 8px;
          background: transparent;
          border: none;
          color: #0F1115;
          font-size: 16px;
        }
        .settings-section entry { min-height: 32px; }
        label.error { color: #EC1313; }
        label.success { color: #22C55E; }

        scrolledwindow undershoot.top, scrolledwindow undershoot.bottom,
        scrolledwindow undershoot.left, scrolledwindow undershoot.right {
          background: transparent;
        }
        "#,
    );
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
}

#[cfg(test)]
mod tests {
    use super::{history, history_step_is_active, initial_history_slice, restored_scroll_after_prepend, same_history_snapshot, stream_preview, INITIAL_HISTORY_LIMIT};

    #[test]
    fn history_restore_marks_only_unfinished_last_step_active() {
        let entry = |role: &str| history::Entry { role: role.to_string(), content: String::new(), at: String::new() };
        let entries = vec![entry("user"), entry("step"), entry("reasoning")];
        assert!(history_step_is_active(&entries, 1, true));
        assert!(!history_step_is_active(&entries, 1, false));
        let mut completed = entries.clone();
        completed.push(entry("assistant"));
        assert!(!history_step_is_active(&completed, 1, true));
        let mut two_steps = entries;
        two_steps.push(entry("step"));
        assert!(!history_step_is_active(&two_steps, 1, true));
        assert!(history_step_is_active(&two_steps, 3, true));
    }

    #[test]
    fn stream_shows_partial_reply_not_json() {
        let raw = r#"{"action":"chat","reply":"Первая строка\nвторая"#;
        assert_eq!(stream_preview(raw), Some("Первая строка\nвторая".to_string()));
    }

    #[test]
    fn stream_stops_before_following_json_fields() {
        let raw = r#"{"action":"chat","reply":"Текст","query":null}"#;
        assert_eq!(stream_preview(raw), Some("Текст".to_string()));
    }

    #[test]
    fn stream_ignores_action_without_reply() {
        let raw = r#"{"action":"shell_run","query":"cat script.sh"}"#;
        assert_eq!(stream_preview(raw), None);
    }

    #[test]
    fn stream_unescapes_common_json_sequences() {
        let raw = r#"{"action":"chat","reply":"a\tb\\c\"d"}"#;
        assert_eq!(stream_preview(raw), Some("a\tb\\c\"d".to_string()));
    }

    #[test]
    fn initial_history_is_tail_and_full_history_remains_available() {
        let entry = |index: usize| history::Entry { role: "user".to_string(), content: index.to_string(), at: String::new() };
        let entries: Vec<_> = (0..INITIAL_HISTORY_LIMIT + 20).map(entry).collect();
        let tail = initial_history_slice(&entries, false);
        assert_eq!(tail.len(), INITIAL_HISTORY_LIMIT);
        assert_eq!(tail[0].content, "20");
        assert_eq!(initial_history_slice(&entries, true).len(), entries.len());
        assert_eq!(restored_scroll_after_prepend(12.0, 1000.0, 2400.0), 1412.0);
        assert!(same_history_snapshot(&entries, &entries));
        let mut changed = entries.clone();
        changed.push(entry(999));
        assert!(!same_history_snapshot(&entries, &changed));
    }
}
