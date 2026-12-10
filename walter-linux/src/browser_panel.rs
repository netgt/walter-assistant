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
            if matches!(event, webkit6::LoadEvent::Committed | webkit6::LoadEvent::Finished) {
                view.evaluate_javascript(
                    BROWSER_CHROME_SCRIPT,
                    None,
                    None,
                    None::<&gtk::gio::Cancellable>,
                    |_| {},
                );
            }
            if event == webkit6::LoadEvent::Finished {
                let url = view.uri().map(|uri| uri.to_string()).unwrap_or_default();
                let script = format!(
                    "document.documentElement.style.colorScheme='light';if(window.__walterSyncAddress)window.__walterSyncAddress({});",
                    serde_json::to_string(&url).unwrap_or_else(|_| "\"\"".to_string())
                );
                view.evaluate_javascript(&script, None, None, None::<&gtk::gio::Cancellable>, |_| {});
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
            // Первый открытый браузер пуст: никаких внешних запросов.
            self.open_url(BROWSER_HOME_URL);
        } else {
            let url = uri.as_deref().unwrap_or(BROWSER_HOME_URL).to_string();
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

const BROWSER_HOME_URL: &str = "about:blank";

/// Browser chrome живёт внутри WebKit DOM, а не в GTK. Скрипт идемпотентен и
/// переустанавливает toolbar после каждой навигации, не трогая file-preview.
const BROWSER_CHROME_SCRIPT: &str = r#"
(() => {
  if (!['http:', 'https:', 'about:'].includes(location.protocol)) return;
  window.__walterSyncAddress = (url) => {
    const input = document.getElementById('walter-address');
    if (input && document.activeElement !== input) input.value = url || '';
  };
  const install = () => {
    if (!document.body || document.getElementById('walter-browser-toolbar')) return;
    const toolbar = document.createElement('div');
    toolbar.id = 'walter-browser-toolbar';
    toolbar.innerHTML = `
      <button id="walter-back" type="button" title="Назад" aria-label="Назад">←</button>
      <button id="walter-forward" type="button" title="Вперёд" aria-label="Вперёд">→</button>
      <button id="walter-reload" type="button" title="Обновить" aria-label="Обновить">↻</button>
      <button id="walter-stop" type="button" title="Стоп" aria-label="Стоп">×</button>
      <button id="walter-home" type="button" title="Домой" aria-label="Домой">⌂</button>
      <form id="walter-address-form"><input id="walter-address" type="text" autocomplete="off" spellcheck="false" aria-label="Адрес страницы" /></form>`;
    const style = document.createElement('style');
    style.id = 'walter-browser-toolbar-style';
    style.textContent = `
      #walter-browser-toolbar{position:fixed;z-index:2147483647;top:0;left:0;right:0;width:100vw;max-width:100vw;height:44px;display:flex;align-items:center;gap:6px;padding:6px 10px;box-sizing:border-box;background:rgba(248,249,251,.98);border-bottom:1px solid #dfe2e7;font-family:system-ui,-apple-system,sans-serif;color:#20242a}
      #walter-browser-toolbar button{width:30px;height:30px;border:0;border-radius:8px;background:transparent;color:#30353b;font-size:19px;line-height:30px;padding:0;cursor:pointer}
      #walter-browser-toolbar button:hover{background:#e6eaf0}
      #walter-address-form{display:flex;flex:1;height:32px;margin:0}
      #walter-address{width:100%;height:32px;box-sizing:border-box;border:1px solid #d5dae2;border-radius:16px;background:#fff;color:#1f2328;padding:0 14px;font:13px system-ui,-apple-system,sans-serif;outline:none}
      #walter-address:focus{border-color:#7aa7e8;box-shadow:0 0 0 2px rgba(65,118,230,.12)}`;
    document.documentElement.appendChild(toolbar);
    document.documentElement.appendChild(style);
    document.documentElement.style.removeProperty('margin-top');
    document.body.style.setProperty('margin-top', '0', 'important');
    document.body.style.setProperty('transform', 'translateY(44px)', 'important');
    document.body.style.removeProperty('padding-top');
    document.getElementById('walter-back').addEventListener('click', () => history.back());
    document.getElementById('walter-forward').addEventListener('click', () => history.forward());
    document.getElementById('walter-reload').addEventListener('click', () => location.reload());
    document.getElementById('walter-stop').addEventListener('click', () => window.stop());
    document.getElementById('walter-home').addEventListener('click', () => { location.href = 'about:blank'; });
    document.getElementById('walter-address-form').addEventListener('submit', (event) => {
      event.preventDefault();
      const raw = document.getElementById('walter-address').value.trim();
      if (!raw) return;
      if (/^(https?|file):\/\//i.test(raw)) location.href = raw;
      else if (!/\s/.test(raw) && raw.includes('.')) location.href = 'https://' + raw;
      else location.href = 'https://www.google.com/search?q=' + encodeURIComponent(raw);
    });
    window.__walterSyncAddress(location.href);
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', install, {once:true});
  else install();
})();
"#;

fn needs_home_page(uri: Option<&str>, document_mode: bool) -> bool {
    uri.is_none()
        || document_mode
        || uri
            .map(|url| url.starts_with("file://") || url == "about:blank" || url.trim().is_empty())
            .unwrap_or(false)
}

fn normalize_url(raw: &str) -> String {
    let raw = raw.trim();
    if raw.starts_with("http://") || raw.starts_with("https://") || raw.starts_with("file://") || raw.starts_with("about:") {
        raw.to_string()
    } else {
        format!("https://{raw}")
    }
}

#[cfg(test)]
mod tests {
    use super::{needs_home_page, BROWSER_CHROME_SCRIPT, BROWSER_HOME_URL};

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

    #[test]
    fn webkit_toolbar_contains_navigation_and_address_controls() {
        for id in ["walter-back", "walter-forward", "walter-reload", "walter-stop", "walter-home", "walter-address"] {
            assert!(BROWSER_CHROME_SCRIPT.contains(id), "missing {id}");
        }
        assert!(BROWSER_CHROME_SCRIPT.contains("history.back()"));
        assert!(BROWSER_CHROME_SCRIPT.contains("history.forward()"));
        assert!(BROWSER_CHROME_SCRIPT.contains("window.stop()"));
        assert!(BROWSER_CHROME_SCRIPT.contains("location.reload()"));
    }

    #[test]
    fn browser_home_is_blank_and_toolbar_reserves_top_space() {
        assert_eq!(BROWSER_HOME_URL, "about:blank");
        assert!(BROWSER_CHROME_SCRIPT.contains("position:fixed"));
        assert!(BROWSER_CHROME_SCRIPT.contains("translateY(44px)"));
        assert!(!BROWSER_CHROME_SCRIPT.contains("setProperty('padding-top'"));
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
