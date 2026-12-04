use std::cell::{Cell, RefCell};
use std::process::Command;
use std::rc::Rc;

use gtk4 as gtk;
use gtk::{Box as GtkBox, Button, Label, Orientation};
use webkit6::prelude::*;
use webkit6::WebView;

/// Вкладка «браузер»: настоящий браузерный движок (WebKitGTK) внутри панели.
/// Голый вьюпорт: без тулбара и адресной строки — навигация кликами по странице,
/// ссылками из чата и запросами модели (browser_open). Только для file:// URL
/// сверху показывается документный header (путь + «открыть снаружи» + «закрыть»).
#[derive(Clone)]
pub struct BrowserPanel {
    pub root: GtkBox,
    view: WebView,
    header: GtkBox,
    path_label: Label,
    open_button: Button,
    close_button: Button,
    current_path: Rc<RefCell<Option<String>>>,
    close_handler: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
    #[allow(dead_code)]
    executable: String,
}

impl BrowserPanel {
    pub fn new(executable: String) -> Self {
        let root = GtkBox::new(Orientation::Vertical, 0);

        // Документный header: имя/путь слева, справа — «открыть снаружи» и «закрыть».
        // Виден только для file:// URL; для http/https полностью скрыт.
        let path_label = Label::new(Some(""));
        path_label.set_xalign(0.0);
        path_label.set_hexpand(true);
        path_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        path_label.add_css_class("heading");

        let open_button = Button::new();
        set_icon_or_fallback(&open_button, "document-open-symbolic", "↗");
        open_button.set_tooltip_text(Some("Открыть в назначенной программе"));
        open_button.add_css_class("walter-tool-icon");

        let close_button = Button::new();
        set_icon_or_fallback(&close_button, "window-close-symbolic", "✕");
        close_button.set_tooltip_text(Some("Закрыть панель"));
        close_button.add_css_class("walter-close");

        let header = GtkBox::new(Orientation::Horizontal, 4);
        header.set_margin_top(6);
        header.set_margin_bottom(6);
        header.set_margin_start(12);
        header.set_margin_end(12);
        header.append(&path_label);
        header.append(&open_button);
        header.append(&close_button);
        header.set_visible(false);

        let view = WebView::new();
        view.set_hexpand(true);
        view.set_vexpand(true);

        root.append(&header);
        root.append(&view);

        let panel = Self {
            root,
            view: view.clone(),
            header,
            path_label,
            open_button,
            close_button,
            current_path: Rc::new(RefCell::new(None)),
            close_handler: Rc::new(RefCell::new(None)),
            executable,
        };

        view.connect_load_changed(move |view, event| {
            if event == webkit6::LoadEvent::Finished {
                view.evaluate_javascript(
                    "document.documentElement.style.colorScheme='light';",
                    None,
                    None,
                    None::<&gtk::gio::Cancellable>,
                    |_| {},
                );
            }
        });

        {
            let panel_for_open = panel.clone();
            panel.open_button.connect_clicked(move |_| panel_for_open.open_current_externally());
        }
        {
            let close_handler = panel.close_handler.clone();
            panel.close_button.connect_clicked(move |_| {
                if let Some(handler) = close_handler.borrow().clone() {
                    handler();
                }
            });
        }

        panel
    }

    pub fn open_url(&self, url: &str) {
        let url = normalize_url(url);
        if url.starts_with("file://") {
            self.show_document_header(&url);
        } else {
            // http/https и прочие — чистый вьюпорт без документного header.
            self.header.set_visible(false);
            *self.current_path.borrow_mut() = None;
        }
        self.view.load_uri(&url);
    }

    pub fn open_new(&self) {
        let uri = self.view.uri();
        let document_mode = self.current_path.borrow().is_some()
            || uri.as_deref().map(|url| url.starts_with("file://")).unwrap_or(false);
        if needs_home_page(uri.as_deref(), document_mode) {
            // Выходим из PDF/file-preview в настоящий browser mode: open_url
            // скрывает документный header и очищает current_path.
            self.open_url("https://www.google.com");
        } else {
            let url = uri.as_deref().unwrap_or("https://www.google.com").to_string();
            // Повторный attach WebKit требует новой отрисовки; URL не меняется.
            self.open_url(&url);
        }
        self.view.set_visible(true);
        self.view.queue_draw();
    }

    /// Кнопка «закрыть панель»; в main.rs сюда передаётся hide_tool.
    pub fn set_close_handler(&self, handler: Rc<dyn Fn()>) {
        *self.close_handler.borrow_mut() = Some(handler);
    }

    /// События клавиатуры GTK не должны проглатываться до WebView.
    pub fn ensure_focus(&self) {
        self.view.grab_focus();
    }

    /// Показывает документный header для file:// URL и запоминает путь для
    /// внешнего открытия. «file://» отбрасывается, остаётся обычный путь файла.
    fn show_document_header(&self, url: &str) {
        let path = url.strip_prefix("file://").unwrap_or(url);
        self.path_label.set_text(path);
        self.path_label.set_tooltip_text(Some(path));
        *self.current_path.borrow_mut() = Some(path.to_string());
        self.header.set_visible(true);
    }

    /// Внешнее открытие текущего файла: ассоциация по расширению или текстовый
    /// редактор по умолчанию. Ошибки не фатальны — диагностика в stderr.
    fn open_current_externally(&self) {
        let Some(path) = self.current_path.borrow().clone() else {
            return;
        };
        let command = crate::config::Config::load().open_command_for(&path);
        if command.is_empty() {
            eprintln!("walter: нет команды для открытия «{path}» — задай ассоциацию в настройках или редактор по умолчанию");
            return;
        }
        match Command::new(&command[0]).args(&command[1..]).spawn() {
            Ok(_) => {}
            Err(error) => eprintln!("walter: не удалось открыть «{path}»: {}: {error}", command.join(" ")),
        }
    }
}

/// Ставит символическую иконку, а при её отсутствии в теме — надёжный Unicode-знак.
fn set_icon_or_fallback(button: &gtk::Button, icon_name: &str, fallback: &str) {
    if icon_available(icon_name) {
        button.set_icon_name(icon_name);
    } else {
        button.set_label(fallback);
    }
}

fn icon_available(name: &str) -> bool {
    gtk::gdk::Display::default()
        .map(|display| gtk::IconTheme::for_display(&display).has_icon(name))
        .unwrap_or(false)
}

fn needs_home_page(uri: Option<&str>, document_mode: bool) -> bool {
    uri.is_none()
        || document_mode
        || uri
            .map(|url| url.starts_with("file://") || url == "about:blank" || url.trim().is_empty())
            .unwrap_or(false)
}

fn normalize_url(raw: &str) -> String {
    let raw = raw.trim();
    if raw.starts_with("http://") || raw.starts_with("https://") || raw.starts_with("file://") {
        raw.to_string()
    } else {
        format!("https://{raw}")
    }
}

#[cfg(test)]
mod tests {
    use super::needs_home_page;

    #[test]
    fn empty_browser_needs_home_page() {
        assert!(needs_home_page(None, false));
    }

    #[test]
    fn pdf_preview_needs_browser_home_page() {
        assert!(needs_home_page(Some("file:///tmp/test.pdf"), true));
    }

    #[test]
    fn blank_webview_needs_home_page() {
        assert!(needs_home_page(Some("about:blank"), false));
    }

    #[test]
    fn existing_web_page_is_not_overwritten() {
        assert!(!needs_home_page(Some("https://example.com"), false));
    }
}

/// Одноразовый рендер для CLI/проверки: тот же Chromium через CDP.
pub fn render_once(executable: String, url: &str) -> Result<(Vec<u8>, String), String> {
    use std::sync::mpsc;
    use std::time::Duration;

    enum BrowserEvent {
        Status(String),
        Page { png: Vec<u8>, title: String },
    }
    enum BrowserCommand {
        Navigate(String),
    }

    fn run_browser(executable: String, commands: mpsc::Receiver<BrowserCommand>, events: mpsc::Sender<BrowserEvent>) {
        use futures_util::StreamExt;
        let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
            Ok(runtime) => runtime,
            Err(e) => {
                let _ = events.send(BrowserEvent::Status(format!("runtime: {e}")));
                return;
            }
        };
        runtime.block_on(async move {
            let _ = std::fs::remove_dir_all("/tmp/chromiumoxide-runner");
            let viewport = chromiumoxide::handler::viewport::Viewport { width: 1100, height: 900, ..Default::default() };
            let config = match chromiumoxide::browser::BrowserConfig::builder()
                .chrome_executable(&executable)
                .no_sandbox()
                .viewport(viewport)
                .build()
            {
                Ok(config) => config,
                Err(e) => {
                    let _ = events.send(BrowserEvent::Status(format!("config: {e}")));
                    return;
                }
            };
            let (mut browser, mut handler) = match chromiumoxide::browser::Browser::launch(config).await {
                Ok(pair) => pair,
                Err(e) => {
                    let _ = events.send(BrowserEvent::Status(format!("запуск: {e}")));
                    return;
                }
            };
            let handler_task = tokio::spawn(async move {
                while StreamExt::next(&mut handler).await.is_some() {}
            });
            let page = match browser.new_page("about:blank").await {
                Ok(page) => page,
                Err(e) => {
                    let _ = events.send(BrowserEvent::Status(format!("page: {e}")));
                    handler_task.abort();
                    return;
                }
            };
            while let Ok(command) = commands.recv() {
                match command {
                    BrowserCommand::Navigate(url) => {
                        if let Err(e) = page.goto(&url).await {
                            let _ = events.send(BrowserEvent::Status(format!("навигация: {e}")));
                            continue;
                        }
                        tokio::time::sleep(Duration::from_millis(600)).await;
                        match page.screenshot(chromiumoxide::page::ScreenshotParams::builder().full_page(false).build()).await {
                            Ok(png) => {
                                let title = page.get_title().await.ok().flatten().unwrap_or_default();
                                let _ = events.send(BrowserEvent::Page { png, title });
                            }
                            Err(e) => {
                                let _ = events.send(BrowserEvent::Status(format!("Скриншот: {e}")));
                            }
                        }
                    }
                }
            }
            let _ = browser.close().await;
            handler_task.abort();
        });
    }

    let (command_tx, command_rx) = mpsc::channel::<BrowserCommand>();
    let (events_tx, events_rx) = mpsc::channel::<BrowserEvent>();
    std::thread::spawn(move || run_browser(executable, command_rx, events_tx));
    let url = if url.starts_with("http://") || url.starts_with("https://") { url.to_string() } else { format!("https://{url}") };
    command_tx.send(BrowserCommand::Navigate(url)).map_err(|e| e.to_string())?;
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        let remaining = deadline.checked_duration_since(std::time::Instant::now()).unwrap_or_default();
        match events_rx.recv_timeout(remaining) {
            Ok(BrowserEvent::Page { png, title }) => break Ok((png, title)),
            Ok(BrowserEvent::Status(text)) => {
                if text.contains("запуск:") || text.contains("config:") || text.contains("page:") || text.contains("Скриншот:") {
                    break Err(text);
                }
            }
            Err(_) => break Err("Chromium: таймаут рендера 60 секунд".to_string()),
        }
    }
}

#[allow(dead_code)]
struct KeepTypeCell { _cell: Rc<Cell<usize>> }
