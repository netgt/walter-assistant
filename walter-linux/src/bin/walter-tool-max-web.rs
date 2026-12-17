//! Внешний JSON stdio-инструмент Walter «max-web» (протокол версии 1).
//!
//! Браузерный доступ к web.max.ru через Chromium/CDP (chromiumoxide). В отличие
//! от `walter-tool-messengers` (Bot API), здесь работа идёт с реальным DOM.
//!
//! Lifecycle:
//! - `max_login` — только видимый Chromium (CDP 9223) с persistent profile для
//!   ручного QR-входа;
//! - persistent hidden Chromium (CDP 9224) на loopback с тем же profile,
//!   запускается как detached `std::process::Command` (`--headless=new`) и
//!   никогда не убивается после действий;
//! - `max_status`/`max_list`/`max_read`/`max_send`/`max_poll` всегда работают с
//!   hidden-сессией 9224, подключаясь к уже запущенному процессу (attach), а при
//!   его отсутствии запуская его один раз и дожидаясь CDP.
//!
//! Privacy: cookies/QR/session/tokens никогда не читаются и не выводятся.
//! Снимок в `state.json` хранит только названия чатов и короткие превью, без
//! cookies. В stdout/stderr не печатается содержимое страницы целиком и секреты.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use walter_linux::config::Config;
use walter_linux::tool_runtime;

use chromiumoxide::{Browser, Page};
use chromiumoxide::cdp::browser_protocol::target::TargetId;
use futures_util::StreamExt;

/// CDP-адрес видимого браузера (loopback, только QR-вход).
const CDP_URL: &str = "http://127.0.0.1:9223";
/// CDP-адрес persistent hidden браузера (loopback).
const HIDDEN_CDP_URL: &str = "http://127.0.0.1:9224";
/// Целевой адрес мессенджера.
const MAX_URL: &str = "https://web.max.ru";
/// Порт отладки видимого браузера, который открывает `max_login`.
const CDP_PORT: u16 = 9223;
/// Порт отладки persistent hidden браузера.
const HIDDEN_CDP_PORT: u16 = 9224;

/// Максимум чатов в `max_list`.
const MAX_LIST_CAP: usize = 60;
/// Максимум чатов в снимке `max_poll`.
const POLL_CAP: usize = 100;
/// Максимум сообщений в `max_read`.
const MSG_CAP: usize = 50;
/// Максимум символов одного сообщения в `max_read`.
const MSG_CHAR_CAP: usize = 300;
/// Предел длины названия чата.
const TITLE_CAP: usize = 120;
/// Предел длины превью чата.
const PREVIEW_CAP: usize = 200;

/// Стабильные chat cells текущего MAX Web (Svelte `div.item > button.cell`).
const CHAT_SELECTORS: &str = "div.item button.cell";

/// Generic-селекторы поля ввода сообщения.
const INPUT_SELECTORS: &str = concat!(
    "textarea,",
    "[contenteditable=\"true\"],",
    "[contenteditable=\"plaintext-only\"],",
    "div[role=\"textbox\"]"
);

/// Generic-селекторы видимых сообщений в правой панели.
const MESSAGE_SELECTORS: &str = concat!(
    "[class*=\"message\"],",
    "[class*=\"Message\"],",
    "[class*=\"msg\"],",
    "[class*=\"Msg\"],",
    "[class*=\"bubble\"],",
    "[class*=\"Bubble\"],",
    "[role=\"listitem\"]"
);

fn main() {
    tool_runtime::run(handle);
}

fn handle(action: &str, args: &Value) -> Result<Value, String> {
    match action {
        "max_login" => max_login(),
        "max_status" => max_status(),
        "max_list" => max_list(args),
        "max_read" => max_read(args),
        "max_send" => max_send(args),
        "max_poll" => max_poll(),
        other => Err(format!("неизвестное действие «{other}»")),
    }
}

// ---------------------------------------------------------------------------
// Действия
// ---------------------------------------------------------------------------

/// Открывает видимый Chromium для QR-входа (CDP 9223). Если persistent hidden
/// уже в состоянии `ready` — окно не открывается и возвращается `ready`.
fn max_login() -> Result<Value, String> {
    let base = base_dir();
    create_dir_mode700(&base)?;
    let profile = profile_dir();
    create_dir_mode700(&profile)?;

    run_sync(async {
        // hidden уже готов — окно не открываем.
        if let Ok(hidden) = BrowserSession::connect_hidden().await {
            let page = resolve_page(&hidden).await?;
            ensure_navigated(&page, true).await?;
            let ready = classify_status(&scan_status(&page).await?) == "ready";
            if ready {
                hidden.detach();
                return Ok(tool_runtime::text(
                    "MAX Web: ready (вход выполнен).".to_string(),
                ));
            }
            // hidden работает, но не залогинен — закрываем его, чтобы
            // освободить profile lock для видимого QR-входа.
            close_browser_process(hidden).await;
            tokio::time::sleep(Duration::from_millis(800)).await;
        }

        // Нужен QR: видимый уже открыт — оставляем его.
        if BrowserSession::connect_visible().await.is_ok() {
            return Ok(tool_runtime::text(
                "MAX Web: браузер уже запущен. Выполни вход по QR-коду и \
                 дождись списка чатов."
                    .to_string(),
            ));
        }

        launch_visible(&profile)?;
        Ok(tool_runtime::text(
            "MAX Web: браузер запущен. Выполни вход по QR-коду и дождись \
             списка чатов. После входа вызови max_status или max_list."
                .to_string(),
        ))
    })
}

/// Определяет login_required/ready через persistent hidden-сессию (9224).
fn max_status() -> Result<Value, String> {
    run_sync(async {
        let session = match ensure_hidden().await? {
            HiddenSetup::Session(session) => session,
            HiddenSetup::LoginRequired => {
                return Ok(tool_runtime::text(
                    "MAX Web: login required. Запусти max_login и отсканируй QR-код."
                        .to_string(),
                ));
            }
        };
        let page = resolve_page(&session).await?;
        ensure_navigated(&page, true).await?;
        let status = classify_status(&scan_status(&page).await?);
        session.detach();

        let text = if status == "ready" {
            "MAX Web: ready (вход выполнен).".to_string()
        } else {
            "MAX Web: login required. Запусти max_login и отсканируй QR-код.".to_string()
        };
        Ok(tool_runtime::text(text))
    })
}

/// Список видимых чатов левой колонки (generic DOM, dedup/cap).
fn max_list(args: &Value) -> Result<Value, String> {
    let cap = list_cap(args);
    run_sync(async {
        let session = hidden_or_login_required().await?;
        let page = resolve_page(&session).await?;
        ensure_navigated(&page, true).await?;
        ensure_ready(&page).await?;
        let summaries = dedup_cap(extract_chats(&page).await?, cap);
        session.detach();
        let text = if summaries.is_empty() {
            "MAX Web: видимых чатов нет.".to_string()
        } else {
            format_chat_list(&summaries)
        };
        Ok(tool_runtime::text(text))
    })
}

/// Сообщения выбранного чата: клик по элементу чата + чтение правой панели.
fn max_read(args: &Value) -> Result<Value, String> {
    let query = tool_runtime::string_arg(args, "query").trim().to_string();
    if query.is_empty() {
        return Err("max_read: укажи название чата (max_list).".to_string());
    }
    run_sync(async move {
        let session = hidden_or_login_required().await?;
        let page = resolve_page(&session).await?;
        ensure_navigated(&page, true).await?;
        ensure_ready(&page).await?;
        click_chat(&page, &query).await?;
        tokio::time::sleep(Duration::from_millis(800)).await;
        let messages = extract_messages(&page).await?;
        session.detach();
        Ok(tool_runtime::text(format_messages(&messages, &query)))
    })
}

/// Отправка сообщения. Без `confirm:true` отказывается. Не повторяет текст.
fn max_send(args: &Value) -> Result<Value, String> {
    let query = tool_runtime::string_arg(args, "query");
    let (chat, text) = parse_send_spec(&query)?;
    run_sync(async move {
        let session = hidden_or_login_required().await?;
        let page = resolve_page(&session).await?;
        ensure_navigated(&page, true).await?;
        ensure_ready(&page).await?;
        click_chat(&page, &chat).await?;
        tokio::time::sleep(Duration::from_millis(600)).await;
        let input = page
            .find_element(INPUT_SELECTORS)
            .await
            .map_err(|_| "поле ввода не найдено.".to_string())?;
        input.click().await.map_err(|_| "клик поля ввода не удался.".to_string())?;
        input.type_str(&text).await.map_err(|_| "ввод текста не удался.".to_string())?;
        input.press_key("Enter").await.map_err(|_| "отправка не удалась.".to_string())?;
        session.detach();
        Ok(tool_runtime::text(format!("MAX Web: отправлено в чат «{chat}».")))
    })
}

/// Baseline/diff снимка видимых чатов. Первый запуск — без событий, далее —
/// только новые/изменённые сводки. Cookies в state не хранятся.
fn max_poll() -> Result<Value, String> {
    if !profile_dir().is_dir() {
        return Ok(Value::Array(Vec::new()));
    }
    run_sync(async {
        let session = match ensure_hidden().await {
            Ok(HiddenSetup::Session(session)) => session,
            // Нет входа или не удалось подготовить hidden — событий нет.
            Ok(HiddenSetup::LoginRequired) | Err(_) => return Ok(Value::Array(Vec::new())),
        };
        let page = resolve_page(&session).await?;
        ensure_navigated(&page, true).await?;
        // Не залогинены — новых событий нет, baseline не портим.
        if classify_status(&scan_status(&page).await?) == "login_required" {
            session.detach();
            return Ok(Value::Array(Vec::new()));
        }
        let current = dedup_cap(extract_chats(&page).await?, POLL_CAP);
        let new_snapshot = Snapshot { version: 1, chats: current };
        let path = state_path();
        let events: Vec<Value> = match load_snapshot(&path) {
            None => Vec::new(), // первый запуск: только baseline
            Some(previous) => diff_snapshots(&previous, &new_snapshot)
                .iter()
                .map(|c| serde_json::json!({ "source": "MAX Web", "text": summary_text(c) }))
                .collect(),
        };
        save_snapshot(&path, &new_snapshot)?;
        session.detach();
        Ok(Value::Array(events))
    })
}

// ---------------------------------------------------------------------------
// Браузерная сессия
// ---------------------------------------------------------------------------

/// Одна сессия Chromium через CDP. Браузерный процесс НЕ принадлежит сессии:
/// persistent hidden переживает завершение инструмента, а `close`/`detach`
/// только отключают локальный CDP-handler.
struct BrowserSession {
    browser: Browser,
    handler_task: tokio::task::JoinHandle<()>,
}

/// Результат подготовки persistent hidden-сессии.
enum HiddenSetup {
    Session(BrowserSession),
    LoginRequired,
}

impl BrowserSession {
    /// Подключение к уже запущенному persistent hidden Chromium (CDP 9224).
    async fn connect_hidden() -> Result<Self, String> {
        let pair = tokio::time::timeout(Duration::from_secs(6), Browser::connect(HIDDEN_CDP_URL))
            .await
            .map_err(|_| cdp_hidden_unavailable())?
            .map_err(|_| cdp_hidden_unavailable())?;
        Ok(Self::from_pair(pair))
    }

    /// Подключение к видимому Chromium (CDP 9223).
    async fn connect_visible() -> Result<Self, String> {
        let pair = tokio::time::timeout(Duration::from_secs(6), Browser::connect(CDP_URL))
            .await
            .map_err(|_| cdp_visible_unavailable())?
            .map_err(|_| cdp_visible_unavailable())?;
        Ok(Self::from_pair(pair))
    }

    fn from_pair((browser, mut handler): (Browser, chromiumoxide::Handler)) -> Self {
        let handler_task = tokio::spawn(async move {
            while handler.next().await.is_some() {}
        });
        Self { browser, handler_task }
    }

    /// Отключение от CDP без завершения браузера: только abort handler.
    fn detach(self) {
        self.handler_task.abort();
    }
}

/// Подключается к persistent hidden Chromium (9224). Если его нет — запускает
/// один раз; повторные вызовы подключаются к уже запущенному процессу (attach),
/// не плодя новые процессы. Если видимый 9223 с готовой сессией удерживает
/// profile lock — корректно закрывает его через `Browser.close`; если QR ещё не
/// пройден — оставляет окно и возвращает `LoginRequired`.
async fn ensure_hidden() -> Result<HiddenSetup, String> {
    if let Ok(session) = BrowserSession::connect_hidden().await {
        return Ok(HiddenSetup::Session(session));
    }

    let profile = profile_dir();
    if !profile.is_dir() {
        return Ok(HiddenSetup::LoginRequired);
    }

    // Видимый 9223 может удерживать profile lock.
    if let Ok(visible) = BrowserSession::connect_visible().await {
        let page = resolve_page(&visible).await?;
        ensure_navigated(&page, false).await?;
        let ready = classify_status(&scan_status(&page).await?) == "ready";
        if !ready {
            // QR ещё не пройден — оставляем окно и не запускаем hidden.
            visible.detach();
            return Ok(HiddenSetup::LoginRequired);
        }
        // Готовая сессия мешает profile lock — закрываем видимый.
        close_browser_process(visible).await;
        tokio::time::sleep(Duration::from_millis(1000)).await;
    }

    launch_hidden_detached(&profile)?;
    Ok(HiddenSetup::Session(connect_hidden_wait().await?))
}

/// Для действий, которым нужна hidden-сессия: преобразует `LoginRequired` в
/// понятную ошибку входа.
async fn hidden_or_login_required() -> Result<BrowserSession, String> {
    match ensure_hidden().await? {
        HiddenSetup::Session(session) => Ok(session),
        HiddenSetup::LoginRequired => {
            Err("MAX Web требует входа. Запусти max_login и отсканируй QR-код.".to_string())
        }
    }
}

/// Ждёт появления CDP 9224 и подключается (запуск hidden уже выполнен).
async fn connect_hidden_wait() -> Result<BrowserSession, String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match BrowserSession::connect_hidden().await {
            Ok(session) => return Ok(session),
            Err(_) => {
                if Instant::now() >= deadline {
                    return Err("MAX Web: hidden-браузер не запустился.".to_string());
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
    }
}

/// Принудительное завершение браузера через `Browser.close` + abort handler.
/// Используется только для видимого 9223, когда нужно освободить profile lock.
async fn close_browser_process(session: BrowserSession) {
    let BrowserSession { mut browser, handler_task } = session;
    let _ = browser.close().await;
    handler_task.abort();
}

/// Аргументы командной строки видимого Chromium (CDP 9223, QR-вход).
fn visible_args(profile: &Path) -> Vec<String> {
    vec![
        format!("--user-data-dir={}", profile.display()),
        format!("--remote-debugging-port={CDP_PORT}"),
        "--remote-debugging-address=127.0.0.1".to_string(),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        MAX_URL.to_string(),
    ]
}

/// Аргументы командной строки persistent hidden Chromium (CDP 9224).
fn hidden_args(profile: &Path) -> Vec<String> {
    vec![
        format!("--user-data-dir={}", profile.display()),
        format!("--remote-debugging-port={HIDDEN_CDP_PORT}"),
        "--remote-debugging-address=127.0.0.1".to_string(),
        "--headless=new".to_string(),
        "--disable-notifications".to_string(),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        MAX_URL.to_string(),
    ]
}

/// Запуск detached-процесса Chromium с заданными аргументами (stdout/stderr null).
/// Возвращает управление сразу; процесс живёт независимо от инструмента.
fn spawn_browser(args: &[String]) -> Result<(), String> {
    let exe = browser_executable()?;
    std::process::Command::new(&exe)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| "не удалось запустить браузер.".to_string())?;
    Ok(())
}

/// Запуск видимого Chromium для QR-входа (CDP 9223).
fn launch_visible(profile: &Path) -> Result<(), String> {
    spawn_browser(&visible_args(profile))
}

/// Запуск persistent hidden Chromium (CDP 9224).
fn launch_hidden_detached(profile: &Path) -> Result<(), String> {
    spawn_browser(&hidden_args(profile))
}

fn cdp_hidden_unavailable() -> String {
    "MAX Web: hidden-браузер недоступен.".to_string()
}

fn cdp_visible_unavailable() -> String {
    "MAX Web: браузер недоступен.".to_string()
}

/// Выбирает вкладку web.max.ru, иначе любую http-вкладку, иначе открывает новую.
/// Дубликаты MAX закрываются, чтобы polling не накапливал страницы и workers.
async fn resolve_page(session: &BrowserSession) -> Result<Page, String> {
    let client = reqwest::Client::new();
    let targets: Vec<Value> = client
        .get(format!("{HIDDEN_CDP_URL}/json/list"))
        .send()
        .await
        .map_err(|_| "CDP /json/list недоступен.".to_string())?
        .json()
        .await
        .unwrap_or_default();
    let mut selected: Option<String> = None;
    for target in &targets {
        if target.get("type").and_then(Value::as_str) != Some("page") {
            continue;
        }
        let url = target.get("url").and_then(Value::as_str).unwrap_or("");
        if url.starts_with("http") && url.contains("max.ru") {
            selected = target.get("id").and_then(Value::as_str).map(str::to_string);
            break;
        }
    }
    if selected.is_none() {
        for target in &targets {
            if target.get("type").and_then(Value::as_str) != Some("page") {
                continue;
            }
            let url = target.get("url").and_then(Value::as_str).unwrap_or("");
            if url.starts_with("http") && !url.starts_with("devtools://") {
                selected = target.get("id").and_then(Value::as_str).map(str::to_string);
                break;
            }
        }
    }
    if let Some(selected_id) = selected {
        for target in &targets {
            let id = target.get("id").and_then(Value::as_str).unwrap_or("");
            let url = target.get("url").and_then(Value::as_str).unwrap_or("");
            if !id.is_empty() && id != selected_id && url.contains("max.ru") {
                let _ = client.get(format!("{HIDDEN_CDP_URL}/json/close/{id}")).send().await;
            }
        }
        return session.browser.get_page(TargetId::new(selected_id)).await.map_err(|_| "не удалось подключиться к MAX-странице.".to_string());
    }
    if let Some(page) = session.browser.pages().await.ok().and_then(|pages| pages.into_iter().next()) {
        return Ok(page);
    }
    session
        .browser
        .new_page("about:blank")
        .await
        .map_err(|_| "новая вкладка недоступна.".to_string())
}

/// Навигация на web.max.ru, если вкладка пустая или это принудительно.
async fn ensure_navigated(page: &Page, force: bool) -> Result<(), String> {
    let current = page.url().await.ok().flatten().unwrap_or_default();
    if current.starts_with(MAX_URL) {
        return Ok(());
    }
    if force || current.is_empty() || current == "about:blank" || !current.starts_with("http") {
        page.goto(MAX_URL)
            .await
            .map_err(|_| "навигация не удалась.".to_string())?;
        tokio::time::sleep(Duration::from_millis(1500)).await;
    }
    Ok(())
}

/// Проверка, что вход выполнен; иначе понятная ошибка.
async fn ensure_ready(page: &Page) -> Result<(), String> {
    if classify_status(&scan_status(page).await?) == "login_required" {
        return Err("MAX Web требует входа. Запусти max_login и отсканируй QR-код.".to_string());
    }
    Ok(())
}

/// Клик по элементу чата, чей видимый текст содержит `query`.
async fn click_chat(page: &Page, query: &str) -> Result<(), String> {
    let elements = page
        .find_elements(CHAT_SELECTORS)
        .await
        .map_err(|_| "DOM чатов недоступен.".to_string())?;
    if elements.is_empty() {
        return Err("чаты не найдены. Проверь вход (max_status).".to_string());
    }
    let mut chosen = None;
    for element in elements.iter().take(200) {
        let text = element
            .inner_text()
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
        if matches_title(&text, query) {
            chosen = Some(element);
            break;
        }
    }
    let element = chosen.ok_or_else(|| format!("чат «{query}» не найден в списке (max_list)."))?;
    element.click().await.map_err(|_| "клик по чату не удался.".to_string())?;
    Ok(())
}

// ---------------------------------------------------------------------------
// DOM-извлечение (generic JS)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
struct RawChat {
    title: String,
    preview: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
struct StatusSignals {
    qr: bool,
    login_words: bool,
    chats: usize,
}

/// JS: извлекает видимые сводки чатов как массив `{title, preview}`.
fn chat_scan_js() -> String {
    let sels = serde_json::to_string(CHAT_SELECTORS).unwrap();
    r#"(() => {
  const SELS = __SELECTORS__;
  const seen = new Set();
  const out = [];
  const els = document.querySelectorAll(SELS);
  for (const el of els) {
    let r;
    try { r = el.getBoundingClientRect(); } catch (e) { continue; }
    if (r.width < 40 || r.height < 16) continue;
    const raw = ((el.innerText || el.textContent) || '').replace(/\u00a0/g, ' ').replace(/[ \t]+/g, ' ').trim();
    if (!raw || raw.length > 400) continue;
    const lines = raw.split('\n').map(function(s){return s.trim();}).filter(Boolean);
    const titleNode = el.querySelector('h3.title');
    const title = (((titleNode && titleNode.innerText) || lines[0] || raw).trim()).slice(0, 120);
    const preview = lines.filter(function(s){return s !== title;}).join(' ').slice(0, 200);
    if (!title) continue;
    const key = title + '\u0001' + preview;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ title: title, preview: preview });
    if (out.length >= 200) break;
  }
  return out;
})()"#
        .replace("__SELECTORS__", &sels)
}

/// JS: признаки экрана входа (QR/формы) и число элементов чатов.
fn status_scan_js() -> String {
    let sels = serde_json::to_string(CHAT_SELECTORS).unwrap();
    r#"(() => {
  const SELS = __SELECTORS__;
  const b = document.body;
  const text = b ? (b.innerText || b.textContent || '') : '';
  const lower = text.toLowerCase();
  const qr = Array.from(document.querySelectorAll('canvas, [class*="qr"], [class*="QR"], [class*="qrcode"], [class*="qr-code"]')).some(function(e){const r=e.getBoundingClientRect();const s=getComputedStyle(e);return r.width>40&&r.height>40&&s.visibility!=='hidden'&&s.display!=='none'&&Number(s.opacity||1)>0.05;});
  const login_words = /(войти|авториз|вход|логин|войдите|log in|sign in|отсканиру|сканиру|scan qr|qr[- ]?код|qr code)/i.test(lower);
  const chats = Array.from(document.querySelectorAll(SELS)).filter(function(e){const r=e.getBoundingClientRect();return r.width>=40&&r.height>=16;}).length;
  return { qr: qr, login_words: login_words, chats: chats };
})()"#
        .replace("__SELECTORS__", &sels)
}

/// JS: видимые тексты сообщений правой панели (массив строк, bounded).
fn messages_scan_js() -> String {
    let sels = serde_json::to_string(MESSAGE_SELECTORS).unwrap();
    r#"(() => {
  const SELS = __SELECTORS__;
  const els = document.querySelectorAll(SELS);
  const out = [];
  for (const el of els) {
    let r;
    try { r = el.getBoundingClientRect(); } catch (e) { continue; }
    if (r.width < 10 || r.height < 10) continue;
    const t = ((el.innerText || el.textContent) || '').replace(/\u00a0/g, ' ').replace(/[ \t]+/g, ' ').trim();
    if (!t || t.length > 600) continue;
    if (out.indexOf(t) >= 0) continue;
    out.push(t);
    if (out.length >= 60) break;
  }
  return out;
})()"#
        .replace("__SELECTORS__", &sels)
}

async fn extract_chats(page: &Page) -> Result<Vec<ChatSummary>, String> {
    let result = page
        .evaluate_expression(chat_scan_js())
        .await
        .map_err(|_| "DOM недоступен.".to_string())?;
    let raws: Vec<RawChat> = result.into_value().map_err(|_| "DOM parse не удался.".to_string())?;
    let mut out = Vec::with_capacity(raws.len());
    for raw in raws {
        let title = normalize_title(&raw.title);
        if title.is_empty() {
            continue;
        }
        out.push(ChatSummary { title, preview: normalize_preview(&raw.preview) });
    }
    Ok(out)
}

async fn scan_status(page: &Page) -> Result<StatusSignals, String> {
    let result = page
        .evaluate_expression(status_scan_js())
        .await
        .map_err(|_| "DOM недоступен.".to_string())?;
    result
        .into_value::<StatusSignals>()
        .map_err(|_| "DOM parse не удался.".to_string())
}

async fn extract_messages(page: &Page) -> Result<Vec<String>, String> {
    let result = page
        .evaluate_expression(messages_scan_js())
        .await
        .map_err(|_| "DOM недоступен.".to_string())?;
    result
        .into_value::<Vec<String>>()
        .map_err(|_| "DOM parse не удался.".to_string())
}

// ---------------------------------------------------------------------------
// Чистые helpers (без браузера; unit-testable)
// ---------------------------------------------------------------------------

/// Сводка одного чата для списка и снимка.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct ChatSummary {
    title: String,
    preview: String,
}

/// Снимок видимых чатов для `max_poll`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Snapshot {
    version: u32,
    chats: Vec<ChatSummary>,
}

/// Классификация состояния входа по сигналам DOM.
fn classify_status(s: &StatusSignals) -> &'static str {
    if s.chats > 0 {
        "ready"
    } else {
        "login_required"
    }
}

/// Схлопывание пробелов и ограничение длины названия чата.
fn normalize_title(raw: &str) -> String {
    collapse(raw, TITLE_CAP)
}

/// Схлопывание пробелов и ограничение длины превью.
fn normalize_preview(raw: &str) -> String {
    collapse(raw, PREVIEW_CAP)
}

fn collapse(raw: &str, cap: usize) -> String {
    let joined = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(cap).collect()
}

/// Дедупликация по названию с сохранением порядка и ограничением размера.
fn dedup_cap(items: Vec<ChatSummary>, cap: usize) -> Vec<ChatSummary> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for item in items {
        if out.len() >= cap {
            break;
        }
        if seen.insert(item.title.clone()) {
            out.push(item);
        }
    }
    out
}

/// Поиск чата по подстроке видимого текста (регистронезависимо).
fn matches_title(text: &str, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return false;
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text.to_lowercase().contains(&q.to_lowercase())
}

/// Новые/изменённые сводки относительно предыдущего снимка.
fn diff_snapshots(old: &Snapshot, new: &Snapshot) -> Vec<ChatSummary> {
    let mut old_map: std::collections::HashMap<&str, &ChatSummary> =
        std::collections::HashMap::new();
    for c in &old.chats {
        old_map.insert(c.title.as_str(), c);
    }
    let mut changed = Vec::new();
    for c in &new.chats {
        match old_map.get(c.title.as_str()) {
            None => changed.push(c.clone()),
            Some(prev) if prev.preview != c.preview => changed.push(c.clone()),
            _ => {}
        }
    }
    changed
}

/// Текст события/строки списка для чата.
fn summary_text(c: &ChatSummary) -> String {
    if c.preview.is_empty() {
        format!("«{}»", c.title)
    } else {
        format!("«{}»: {}", c.title, c.preview)
    }
}

/// Форматирование списка чатов.
fn format_chat_list(items: &[ChatSummary]) -> String {
    let mut out = String::from("MAX WEB (чаты):\n");
    for (i, c) in items.iter().enumerate() {
        out.push_str(&format!("{}. {}\n", i + 1, summary_text(c)));
    }
    out
}

/// Форматирование сообщений (bounded).
fn format_messages(messages: &[String], chat: &str) -> String {
    let mut out = format!("MAX WEB «{chat}» (сообщения):\n");
    let mut shown = 0usize;
    for m in messages {
        if shown >= MSG_CAP {
            break;
        }
        let line: String = m.chars().take(MSG_CHAR_CAP).collect();
        out.push_str(&line);
        out.push('\n');
        shown += 1;
    }
    if shown == 0 {
        out.push_str("(видимых сообщений нет)");
    }
    out
}

/// Разбор `max_send` query: обязателен `confirm:true`.
fn parse_send_spec(query: &str) -> Result<(String, String), String> {
    let spec: Value = serde_json::from_str(query)
        .map_err(|_| "max_send: query должен быть JSON {\"chat\":\"...\",\"text\":\"...\",\"confirm\":true}".to_string())?;
    if !spec.get("confirm").and_then(|v| v.as_bool()).unwrap_or(false) {
        return Err("max_send: для отправки требуется confirm:true.".to_string());
    }
    let chat = spec.get("chat").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let text = spec.get("text").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if chat.is_empty() || text.is_empty() {
        return Err("max_send: chat и text обязательны.".to_string());
    }
    Ok((chat, text))
}

/// Лимит `max_list` из query (число, cap 200; иначе MAX_LIST_CAP).
fn list_cap(args: &Value) -> usize {
    tool_runtime::string_arg(args, "query")
        .trim()
        .parse::<usize>()
        .ok()
        .map(|n| n.min(200))
        .unwrap_or(MAX_LIST_CAP)
}

// ---------------------------------------------------------------------------
// Пути, файлы, права
// ---------------------------------------------------------------------------

fn base_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("walter")
        .join("max-web")
}

fn profile_dir() -> PathBuf {
    base_dir().join("profile")
}

fn state_path() -> PathBuf {
    base_dir().join("state.json")
}

/// Исполняемый файл браузера: Config.browser_executable (если существует),
/// иначе стандартные пути Chromium.
fn browser_executable() -> Result<PathBuf, String> {
    let cfg = Config::load();
    let configured = cfg.browser_executable.trim().to_string();
    if !configured.is_empty() {
        let path = PathBuf::from(&configured);
        if path.is_file() {
            return Ok(path);
        }
    }
    for candidate in [
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/usr/bin/google-chrome",
        "/usr/bin/google-chrome-stable",
    ] {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return Ok(path);
        }
    }
    Err("Chromium не найден.".to_string())
}

/// Создание каталога с правами 0700 (idempotent).
fn create_dir_mode700(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|_| "не удалось создать каталог.".to_string())?;
    set_mode(path, 0o700)
}

/// Запись снимка с правами 0600 (cookies не хранятся).
fn save_snapshot(path: &Path, snapshot: &Snapshot) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        create_dir_mode700(parent)?;
    }
    let json = serde_json::to_string(snapshot).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|_| "запись снимка не удалась.".to_string())?;
    set_mode(path, 0o600)
}

/// Чтение снимка; `None`, если файла нет или он повреждён.
fn load_snapshot(path: &Path) -> Option<Snapshot> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|_| "не удалось задать права.".to_string())
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<(), String> {
    Ok(())
}

// ---------------------------------------------------------------------------
// Runtime-обёртка
// ---------------------------------------------------------------------------

/// Синхронный запуск асинхронного действия в current_thread runtime.
fn run_sync<F, T>(fut: F) -> Result<T, String>
where
    F: Future<Output = Result<T, String>>,
{
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "runtime не запустился.".to_string())?;
    runtime.block_on(fut)
}

// ---------------------------------------------------------------------------
// Тесты чистых helpers (без браузера)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(title: &str, preview: &str) -> ChatSummary {
        ChatSummary { title: title.to_string(), preview: preview.to_string() }
    }

    #[test]
    fn collapse_whitespace_and_bounds() {
        assert_eq!(collapse("  привет   мир  ", 100), "привет мир");
        assert_eq!(collapse("длинная строка", 7), "длинная");
        assert_eq!(normalize_title(""), "");
    }

    #[test]
    fn dedup_by_title_and_cap() {
        let items = vec![
            chat("А", "p1"),
            chat("Б", "p2"),
            chat("А", "p3"), // дубль названия — отбрасывается
            chat("В", "p4"),
        ];
        let out = dedup_cap(items, 2);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].title, "А");
        assert_eq!(out[1].title, "Б");
    }

    #[test]
    fn dedup_keeps_first_occurrence() {
        let items = vec![chat("А", "первый"), chat("А", "второй")];
        let out = dedup_cap(items, 10);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].preview, "первый");
    }

    #[test]
    fn classify_status_rules() {
        assert_eq!(classify_status(&StatusSignals { qr: true, login_words: false, chats: 0 }), "login_required");
        assert_eq!(classify_status(&StatusSignals { qr: false, login_words: true, chats: 0 }), "login_required");
        assert_eq!(classify_status(&StatusSignals { qr: false, login_words: false, chats: 5 }), "ready");
        assert_eq!(classify_status(&StatusSignals { qr: true, login_words: true, chats: 3 }), "ready");
        assert_eq!(classify_status(&StatusSignals { qr: false, login_words: false, chats: 0 }), "login_required");
    }

    #[test]
    fn matches_title_case_insensitive_contains() {
        assert!(matches_title("Иван Петров\nПривет", "иван"));
        assert!(matches_title("Рабочий чат", "рабочий"));
        assert!(!matches_title("Иван", ""));
        assert!(!matches_title("Иван", "пётр"));
    }

    #[test]
    fn send_spec_requires_confirm() {
        assert!(parse_send_spec(r#"{"chat":"a","text":"b","confirm":true}"#).is_ok());
        assert!(parse_send_spec(r#"{"chat":"a","text":"b","confirm":false}"#).is_err());
        assert!(parse_send_spec(r#"{"chat":"a","text":"b"}"#).is_err());
        assert!(parse_send_spec(r#"{"chat":"a","confirm":true}"#).is_err());
        assert!(parse_send_spec(r#"{"text":"b","confirm":true}"#).is_err());
        assert!(parse_send_spec("not json").is_err());
    }

    #[test]
    fn send_spec_trims() {
        let (chat, text) = parse_send_spec(r#"{"chat":"  Иван  ","text":"  привет  ","confirm":true}"#).unwrap();
        assert_eq!(chat, "Иван");
        assert_eq!(text, "привет");
    }

    #[test]
    fn diff_first_run_empty() {
        let old = Snapshot { version: 1, chats: Vec::new() };
        let new = Snapshot { version: 1, chats: vec![chat("А", "p1")] };
        // Пустой старый снимок трактуется как baseline: diff отдельно не вызывается,
        // но сам diff над пустым списком обязан вернуть всё как «новое».
        assert_eq!(diff_snapshots(&old, &new).len(), 1);
    }

    #[test]
    fn diff_detects_new_and_changed() {
        let old = Snapshot { version: 1, chats: vec![chat("А", "p1"), chat("Б", "p2")] };
        let new = Snapshot {
            version: 1,
            chats: vec![
                chat("А", "p1"), // без изменений
                chat("Б", "p2-new"), // изменённое превью
                chat("В", "p3"), // новый чат
            ],
        };
        let changed = diff_snapshots(&old, &new);
        assert_eq!(changed.len(), 2);
        assert!(changed.iter().any(|c| c.title == "Б" && c.preview == "p2-new"));
        assert!(changed.iter().any(|c| c.title == "В"));
    }

    #[test]
    fn diff_ignores_removed() {
        let old = Snapshot { version: 1, chats: vec![chat("А", "p1"), chat("Б", "p2")] };
        let new = Snapshot { version: 1, chats: vec![chat("А", "p1")] };
        assert!(diff_snapshots(&old, &new).is_empty());
    }

    #[test]
    fn summary_text_formats() {
        assert_eq!(summary_text(&chat("Иван", "")), "«Иван»");
        assert_eq!(summary_text(&chat("Иван", "привет")), "«Иван»: привет");
    }

    #[test]
    fn selectors_are_nonempty_and_valid_json() {
        assert!(!CHAT_SELECTORS.is_empty());
        assert!(!INPUT_SELECTORS.is_empty());
        assert!(!MESSAGE_SELECTORS.is_empty());
        // Селекторы должны кодироваться как валидный JSON-строковый литерал (для JS).
        assert!(serde_json::from_str::<Value>(&serde_json::to_string(CHAT_SELECTORS).unwrap()).is_ok());
        assert!(CHAT_SELECTORS.contains("button.cell"));
        assert!(CHAT_SELECTORS.contains("div.item"));
        assert!(INPUT_SELECTORS.contains("textarea"));
        assert!(INPUT_SELECTORS.contains("contenteditable"));
    }

    #[test]
    fn list_cap_defaults_and_caps() {
        assert_eq!(list_cap(&Value::Null), MAX_LIST_CAP);
        assert_eq!(list_cap(&serde_json::json!({"query": "10"})), 10);
        assert_eq!(list_cap(&serde_json::json!({"query": "9999"})), 200);
        assert_eq!(list_cap(&serde_json::json!({"query": "abc"})), MAX_LIST_CAP);
    }

    #[test]
    fn hidden_args_headless_and_port() {
        let args = hidden_args(std::path::Path::new("/tmp/profile"));
        assert!(args.iter().any(|a| a == "--headless=new"));
        assert!(args.iter().any(|a| a == "--headless=new" && a.contains("headless") && a.contains("new")));
        assert!(args.iter().any(|a| a.contains("9224")));
        assert!(!args.iter().any(|a| a.contains("9223")));
        assert!(args.iter().any(|a| a == "--disable-notifications"));
        assert!(args.iter().any(|a| a == MAX_URL));
        assert!(args.iter().any(|a| a == "--remote-debugging-address=127.0.0.1"));
        assert!(args.iter().any(|a| a.starts_with("--user-data-dir=")));
    }

    #[test]
    fn hidden_args_no_sandbox_flags() {
        let args = hidden_args(std::path::Path::new("/tmp/profile"));
        assert!(!args.iter().any(|a| a.contains("sandbox")));
        assert!(!args.iter().any(|a| a == "--no-sandbox"));
        assert!(!args.iter().any(|a| a == "--disable-setuid-sandbox"));
    }

    #[test]
    fn visible_args_visible_port_no_headless() {
        let args = visible_args(std::path::Path::new("/tmp/profile"));
        assert!(args.iter().any(|a| a.contains("9223")));
        assert!(!args.iter().any(|a| a.contains("9224")));
        assert!(!args.iter().any(|a| a.contains("headless")));
        assert!(!args.iter().any(|a| a.contains("sandbox")));
        assert!(args.iter().any(|a| a == MAX_URL));
    }
}
