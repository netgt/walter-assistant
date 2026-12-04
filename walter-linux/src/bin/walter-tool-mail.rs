//! Внешний JSON stdio-инструмент Walter для работы с почтой.
//!
//! Реализует те же действия и форматы query/результатов, что и core-инструменты
//! `mail_list` / `mail_read` / `mail_send` (см. `src/tools.rs`), плюс `mail_poll`
//! — разовый опрос новых писем без фильтров и оповещений (это делает core daemon).
//!
//! Секреты (пароли, токены) на stdout/stderr не выводятся.

use serde_json::Value;

use walter_linux::config::Config;
use walter_linux::mail;
use walter_linux::tool_runtime;

fn main() {
    tool_runtime::run(handle);
}

fn handle(action: &str, args: &Value) -> Result<Value, String> {
    match action {
        "mail_list" => mail_list(args),
        "mail_read" => mail_read(args),
        "mail_send" => mail_send(args),
        "mail_poll" => mail_poll(),
        other => Err(format!("неизвестное действие: {other}")),
    }
}

/// Последние письма. query — "номер учётки|папка|лимит" (пусто — первая учётка, INBOX, 20).
fn mail_list(args: &Value) -> Result<Value, String> {
    let query = tool_runtime::string_arg(args, "query");
    let config = Config::load();
    let Some(account) = config.mail_accounts.first() else {
        return Err("Почта не настроена: добавь mail_accounts в ~/.config/walter/config.json.".to_string());
    };
    let parts: Vec<&str> = query.split('|').map(str::trim).collect();
    let folder = parts
        .get(1)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(mail::default_folder);
    let limit = parts.get(2).and_then(|s| s.parse::<u32>().ok()).unwrap_or(20);
    let heads = mail::list(account, &folder, limit)?;
    if heads.is_empty() {
        Ok(tool_runtime::text(format!("В папке {folder} писем нет.")))
    } else {
        let text = heads
            .iter()
            .map(|h| {
                format!(
                    "UID {} | {} | {} | {} | {}",
                    h.uid,
                    h.date,
                    if h.seen { "✓" } else { "новое" },
                    h.from,
                    h.subject
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let label = if account.label.is_empty() { account.user.as_str() } else { account.label.as_str() };
        Ok(tool_runtime::text(format!("ПОЧТА ({folder}, учётка {label}):\n{text}")))
    }
}

/// Полное письмо. query — JSON {"account":0,"folder":"INBOX","uid":123}.
fn mail_read(args: &Value) -> Result<Value, String> {
    let query = tool_runtime::string_arg(args, "query");
    let config = Config::load();
    let spec: Value = serde_json::from_str(query)
        .map_err(|_| "mail_read: query должен быть JSON {\"account\":0,\"folder\":\"INBOX\",\"uid\":123}".to_string())?;
    let index = spec["account"].as_u64().unwrap_or(0) as usize;
    let account = config.mail_accounts.get(index).ok_or("mail_read: учётка не найдена")?;
    let folder = spec["folder"].as_str().unwrap_or("INBOX").to_string();
    let uid = spec["uid"].as_u64().ok_or("mail_read: нет uid")? as u32;
    Ok(tool_runtime::text(mail::read_by_uid(account, &folder, uid)?))
}

/// Отправка письма. query — JSON {"account":0,"to":"...","subject":"...","body":"..."}.
fn mail_send(args: &Value) -> Result<Value, String> {
    let query = tool_runtime::string_arg(args, "query");
    let spec: Value = serde_json::from_str(query)
        .map_err(|_| "mail_send: query должен быть JSON {\"account\":0,\"to\":\"...\",\"subject\":\"...\",\"body\":\"...\"}".to_string())?;
    let config = Config::load();
    let index = spec["account"].as_u64().unwrap_or(0) as usize;
    let account = config.mail_accounts.get(index).ok_or("mail_send: учётка не найдена")?;
    let to = spec["to"].as_str().ok_or("mail_send: нет to")?.to_string();
    let subject = spec["subject"].as_str().unwrap_or("").to_string();
    let body = spec["body"].as_str().unwrap_or("").to_string();
    if to.is_empty() || subject.is_empty() || body.is_empty() {
        return Err("mail_send: to, subject и body обязательны.".to_string());
    }
    mail::send(account, &to, &subject, &body)?;
    Ok(tool_runtime::text(format!("Письмо отправлено: {} «{subject}».", to)))
}

/// Разовый опрос новых писем по всем учёткам: для каждой ищет UID > last_uid,
/// обновляет last_uid и сохраняет конфиг. Возвращает JSON-массив событий.
/// Фильтры и оповещения не применяются — этим занимается core daemon.
fn mail_poll() -> Result<Value, String> {
    let mut config = Config::load();
    if config.mail_accounts.is_empty() || config.watch_mail_minutes == 0 {
        return Ok(Value::Array(Vec::new()));
    }
    let mut changed = false;
    let mut accounts = config.mail_accounts.clone();
    let mut events: Vec<Value> = Vec::new();
    for account in accounts.iter_mut() {
        let heads = match mail::list(account, &mail::default_folder(), 20) {
            Ok(heads) => heads,
            Err(_) => continue,
        };
        let mut new_heads: Vec<mail::MailHead> =
            heads.into_iter().filter(|h| h.uid > account.last_uid).collect();
        new_heads.sort_by_key(|h| h.uid);
        if new_heads.is_empty() {
            continue;
        }
        if let Some(last) = new_heads.last() {
            account.last_uid = last.uid;
            changed = true;
        }
        let label = if account.label.is_empty() {
            account.user.clone()
        } else {
            account.label.clone()
        };
        for head in new_heads {
            let text = format!("Почта «{label}»: {} — {}", head.from, head.subject);
            events.push(serde_json::json!({ "source": label.clone(), "text": text }));
        }
    }
    if changed {
        config.mail_accounts = accounts;
        config.save().map_err(|e| e.to_string())?;
    }
    Ok(Value::Array(events))
}
