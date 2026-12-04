//! Внешний инструмент Walter «telegram» (протокол версии 1).
//!
//! Режимы запуска:
//! - протокольный (по умолчанию): на stdin один [`ToolRequest`], на stdout один
//!   [`ToolResponse`]. Действия `tg_list` / `tg_read` / `tg_send` повторяют
//!   форматы одноимённых core-инструментов (`query` из `args`).
//! - `--login [phone]`: интерактивный вход через [`telegram::login_interactive`].
//! - `--watch`: долгоживущий приём входящих сообщений; на каждое новое
//!   входящее сообщение печатает одну JSON-строку [`ToolEvent`].

use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

use walter_linux::config::Config;
use walter_linux::telegram;
use walter_linux::tool_protocol::{ToolEvent, PROTOCOL_VERSION};
use walter_linux::tool_runtime;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if let Some(pos) = args.iter().position(|a| a == "--login") {
        let phone = args.get(pos + 1).map(String::as_str).unwrap_or("");
        if let Err(error) = run_login(phone) {
            eprintln!("walter-tool-telegram: {error}");
            std::process::exit(1);
        }
        return;
    }

    if args.iter().any(|a| a == "--watch") {
        if let Err(error) = run_watch() {
            eprintln!("walter-tool-telegram: {error}");
            std::process::exit(1);
        }
        return;
    }

    tool_runtime::run(|action, args| handle(action, args));
}

/// `--login [phone]`: вход; печатает только статус, секреты не выводит.
fn run_login(phone: &str) -> Result<(), String> {
    let config = Config::load();
    if config.tg_api_id == 0 || config.tg_api_hash.is_empty() {
        return Err(
            "Telegram не настроен: tg_api_id/tg_api_hash в ~/.config/walter/config.json (my.telegram.org)."
                .to_string(),
        );
    }
    telegram::login_interactive(config.tg_api_id, &config.tg_api_hash, phone)
}

/// Протокольный обработчик действий `tg_list` / `tg_read` / `tg_send`.
fn handle(action: &str, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    match action {
        "tg_list" => {
            let config = Config::load();
            if config.tg_api_id == 0 || config.tg_api_hash.is_empty() {
                return Err(
                    "Telegram не настроен: tg_api_id/tg_api_hash в ~/.config/walter/config.json (my.telegram.org)."
                        .to_string(),
                );
            }
            let query = query_str(args);
            let limit = query.trim().parse::<usize>().unwrap_or(50).min(200);
            let dialogs = telegram::list_dialogs(config.tg_api_id, limit)?;
            let text = if dialogs.is_empty() {
                "Диалогов нет.".to_string()
            } else {
                let list = dialogs
                    .iter()
                    .map(|d| format!("{} | {}", d.id, d.name))
                    .collect::<Vec<_>>()
                    .join("\n");
                format!("TELEGRAM (диалоги, {limit}):\n{list}")
            };
            Ok(tool_runtime::text(text))
        }
        "tg_read" => {
            let config = Config::load();
            if config.tg_api_id == 0 {
                return Err("tg_api_id не задан.".to_string());
            }
            let query = query_str(args);
            let parts: Vec<&str> = query.splitn(2, '|').map(str::trim).collect();
            let target = parts.first().copied().unwrap_or("").trim().to_string();
            if target.is_empty() {
                return Err("tg_read: укажи id или имя диалога (tg_list).".to_string());
            }
            let limit = parts
                .get(1)
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(30)
                .min(100);
            Ok(tool_runtime::text(telegram::read_messages(
                config.tg_api_id,
                &target,
                limit,
            )?))
        }
        "tg_send" => {
            let query = query_str(args);
            let spec: serde_json::Value = serde_json::from_str(&query)
                .map_err(|_| "tg_send: query JSON {\"target\":\"...\",\"text\":\"...\"}".to_string())?;
            let target = spec["target"].as_str().unwrap_or("").to_string();
            let text = spec["text"].as_str().unwrap_or("").to_string();
            if target.is_empty() || text.is_empty() {
                return Err("tg_send: target и text обязательны.".to_string());
            }
            let config = Config::load();
            if config.tg_api_id == 0 {
                return Err("tg_api_id не задан.".to_string());
            }
            let result = telegram::send_message(config.tg_api_id, &target, &text)?;
            Ok(tool_runtime::text(format!("Telegram: {result} ({target})")))
        }
        other => Err(format!("неизвестное действие «{other}»")),
    }
}

/// Значение `query` из `args`: строка напрямую, ключ `query` в объекте, иначе пусто.
fn query_str(args: &serde_json::Value) -> String {
    match args {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Object(map) => {
            map.get("query").and_then(|v| v.as_str()).unwrap_or("").to_string()
        }
        _ => String::new(),
    }
}

/// `--watch`: долгоживущий watcher входящих сообщений. На каждое новое входящее
/// сообщение печатает одну JSON-строку [`ToolEvent`]; фильтры и оповещения не
/// применяются. Рестарт при ошибке выполняет core/systemd.
fn run_watch() -> Result<(), String> {
    let config = Config::load();
    if config.tg_api_id == 0 || config.tg_api_hash.is_empty() {
        return Err(
            "Telegram не настроен: tg_api_id/tg_api_hash в ~/.config/walter/config.json (my.telegram.org)."
                .to_string(),
        );
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    runtime.block_on(watch_loop(config))
}

async fn watch_loop(config: Config) -> Result<(), String> {
    use std::sync::Arc;

    let path = telegram::session_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let session = Arc::new(
        grammers_session::storages::SqliteSession::open(&path)
            .await
            .map_err(|e| format!("сессия: {e}"))?,
    );
    let grammers_mtsender::SenderPool { runner, updates, handle } =
        grammers_mtsender::SenderPool::new(session, config.tg_api_id);
    let client = grammers_client::Client::new(handle);
    let pool_task = tokio::spawn(runner.run());

    if !client.is_authorized().await.map_err(|e| e.to_string())? {
        pool_task.abort();
        return Err("Telegram не авторизован. Запусти: walter-tool-telegram --login".to_string());
    }

    let mut stream = client
        .stream_updates(updates, grammers_mtsender::UpdatesConfiguration { catch_up: true })
        .await
        .map_err(|e| format!("поток обновлений: {e}"))?;

    loop {
        let update = match stream.next().await {
            Ok(update) => update,
            Err(_) => continue,
        };
        if let grammers_client::update::Update::NewMessage(message) = update {
            if message.outgoing() {
                continue;
            }
            let Some(peer) = message.peer() else { continue };
            let chat = peer.name().unwrap_or("чат").to_string();
            let text = if message.text().is_empty() {
                "(не текст)".to_string()
            } else {
                message.text().to_string()
            };
            let full = format!("Telegram «{chat}»: {}", text.chars().take(500).collect::<String>());
            let event = ToolEvent {
                protocol: PROTOCOL_VERSION.to_string(),
                tool: "telegram".to_string(),
                source: chat,
                text: full,
                at: now_millis(),
            };
            let json = serde_json::to_string(&event).map_err(|e| e.to_string())?;
            println!("{json}");
            std::io::stdout().flush().map_err(|e| e.to_string())?;
        }
    }
}

/// Текущее время в миллисекундах Unix-эпохи.
fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
