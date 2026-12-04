use std::path::PathBuf;
use std::sync::Arc;

use grammers_client::Client;
use grammers_session::types::PeerRef;
use grammers_mtsender::SenderPool;
use grammers_session::storages::SqliteSession;

pub fn session_path() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("walter").join("telegram.session")
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e| e.to_string())
}

/// Подключение + авторизация; переданная функция работает с клиентом.
fn with_client<T>(
    api_id: i32,
    func: impl FnOnce(Client) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, String>> + Send>>,
) -> Result<T, String> {
    let rt = runtime()?;
    rt.block_on(async move {
        let path = session_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let session = Arc::new(SqliteSession::open(&path).await.map_err(|e| e.to_string())?);
        let SenderPool { runner, updates: _updates, handle } = SenderPool::new(session, api_id);
        let client = Client::new(handle);
        let pool_task = tokio::spawn(runner.run());
        let authorized = client.is_authorized().await.map_err(|e| e.to_string())?;
        let result = if !authorized {
            Err("Telegram не авторизован. Запусти: walter-linux --tg-login".to_string())
        } else {
            func(client).await
        };
        pool_task.abort();
        result
    })
}

#[derive(Debug, Clone)]
pub struct TgDialog {
    pub id: i64,
    pub name: String,
}

pub fn list_dialogs(api_id: i32, limit: usize) -> Result<Vec<TgDialog>, String> {
    with_client(api_id, |client| {
        Box::pin(async move {
            let mut dialogs = client.iter_dialogs();
            let mut out = Vec::new();
            while let Ok(Some(dialog)) = dialogs.next().await {
                let peer = dialog.peer();
                out.push(TgDialog {
                    id: peer.id().bot_api_dialog_id_unchecked(),
                    name: peer.name().unwrap_or("(без имени)").to_string(),
                });
                if out.len() >= limit {
                    break;
                }
            }
            Ok(out)
        })
    })
}

/// Чтение последних сообщений диалога по id или точному имени.
pub fn read_messages(api_id: i32, target: &str, limit: usize) -> Result<String, String> {
    with_client(api_id, |client| {
        let target = target.to_string();
        Box::pin(async move {
            let Some(peer_ref) = resolve_peer(&client, &target, 300).await? else {
                return Err(format!("Диалог «{target}» не найден (tg_list покажет id и имена)."));
            };
            let mut messages = client.iter_messages(peer_ref);
            let mut out = Vec::new();
            while let Ok(Some(message)) = messages.next().await {
                let from = if message.outgoing() { "я" } else { "входящее" };
                let date = message.date().to_string();
                let text = message.text().chars().take(2000).collect::<String>();
                out.push(format!("[{date}] {from}: {text}"));
                if out.len() >= limit {
                    break;
                }
            }
            if out.is_empty() {
                return Ok("Сообщений нет.".to_string());
            }
            out.reverse();
            Ok(out.join("\n"))
        })
    })
}

/// Отправка сообщения (подтверждение — на уровне инструмента).
pub fn send_message(api_id: i32, target: &str, text: &str) -> Result<String, String> {
    with_client(api_id, |client| {
        let target = target.to_string();
        let text = text.to_string();
        Box::pin(async move {
            let Some(peer_ref) = resolve_peer(&client, &target, 300).await? else {
                return Err(format!("Диалог «{target}» не найден."));
            };
            client.send_message(peer_ref, text).await.map_err(|e| e.to_string())?;
            Ok("Отправлено.".to_string())
        })
    })
}

async fn resolve_peer(client: &Client, target: &str, scan_limit: usize) -> Result<Option<PeerRef>, String> {
    if let Ok(id) = target.parse::<i64>() {
        let mut dialogs = client.iter_dialogs();
        let mut scanned = 0;
        while let Ok(Some(dialog)) = dialogs.next().await {
            let peer = dialog.peer();
            if peer.id().bot_api_dialog_id_unchecked() == id {
                return peer.to_ref().await.map_err(|e| e.to_string());
            }
            scanned += 1;
            if scanned >= scan_limit {
                break;
            }
        }
    }
    let mut dialogs = client.iter_dialogs();
    let mut scanned = 0;
    while let Ok(Some(dialog)) = dialogs.next().await {
        let peer = dialog.peer();
        if peer.name().map(|n| n.eq_ignore_ascii_case(target)).unwrap_or(false) {
            return peer.to_ref().await.map_err(|e| e.to_string());
        }
        scanned += 1;
        if scanned >= scan_limit {
            break;
        }
    }
    Ok(None)
}

/// Интерактивный вход (только CLI): phone → code → при необходимости 2FA.
pub fn login_interactive(api_id: i32, api_hash: &str, phone: &str) -> Result<(), String> {
    let rt = runtime()?;
    rt.block_on(async move {
        let path = session_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let session = Arc::new(SqliteSession::open(&path).await.map_err(|e| e.to_string())?);
        let SenderPool { runner, updates: _updates, handle } = SenderPool::new(session, api_id);
        let client = Client::new(handle);
        let pool_task = tokio::spawn(runner.run());
        if client.is_authorized().await.map_err(|e| e.to_string())? {
            println!("Telegram уже авторизован.");
            pool_task.abort();
            return Ok(());
        }
        let phone = if phone.is_empty() { prompt("Телефон (международный формат +7...): ")? } else { phone.to_string() };
        let token = client.request_login_code(&phone, api_hash).await.map_err(|e| e.to_string())?;
        let code = prompt("Код из Telegram: ")?;
        match client.sign_in(&token, &code).await {
            Ok(_) => println!("Вход выполнен."),
            Err(grammers_client::SignInError::PasswordRequired(password_token)) => {
                let hint = password_token.hint().unwrap_or("нет подсказки");
                let password = prompt(&format!("Пароль 2FA (подсказка: {hint}): "))?;
                client.check_password(password_token, password.trim()).await.map_err(|e| e.to_string())?;
                println!("Вход выполнен (2FA).");
            }
            Err(e) => {
                pool_task.abort();
                return Err(format!("sign_in: {e}"));
            }
        }
        pool_task.abort();
        Ok(())
    })
}

fn prompt(message: &str) -> Result<String, String> {
    use std::io::{BufRead, Write};
    print!("{message}");
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).map_err(|e| e.to_string())?;
    Ok(line.trim().to_string())
}
