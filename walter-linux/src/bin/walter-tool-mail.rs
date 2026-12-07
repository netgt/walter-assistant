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
use walter_linux::ui_event::MailCardData;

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

/// Выбор учётной записи в query "account|folder|limit".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AccountSelection {
    All,
    One(usize),
}

/// Разбор поля account: пусто / all / * → All; число → One(index); иначе ошибка.
fn parse_account_selection(token: &str) -> Result<AccountSelection, String> {
    let trimmed = token.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") || trimmed == "*" {
        return Ok(AccountSelection::All);
    }
    trimmed
        .parse::<usize>()
        .map(AccountSelection::One)
        .map_err(|_| format!("mail_list: неверный номер учётки «{trimmed}» — ожидается число или all/*"))
}

/// Разбор query "account|folder|limit": (выбор, папка, лимит). Лимит не больше 100.
fn parse_list_query(query: &str) -> Result<(AccountSelection, String, u32), String> {
    let parts: Vec<&str> = query.split('|').map(str::trim).collect();
    let selection = parse_account_selection(parts.first().copied().unwrap_or(""))?;
    let folder = parts
        .get(1)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(mail::default_folder);
    let limit = parts
        .get(2)
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(20)
        .min(100);
    Ok((selection, folder, limit))
}

/// Короткая метка учётной записи (label или user).
fn account_label(account: &walter_linux::config::MailAccount) -> String {
    if account.label.is_empty() {
        account.user.clone()
    } else {
        account.label.clone()
    }
}

/// Последние письма. query — "account|folder|limit" (пусто/all/* — все учётки, число — одна).
/// Один ошибочный аккаунт не блокирует остальные. Результат — текст + карточки для UI.
fn mail_list(args: &Value) -> Result<Value, String> {
    let query = tool_runtime::string_arg(args, "query");
    let config = Config::load();
    if config.mail_accounts.is_empty() {
        return Err("Почта не настроена: добавь mail_accounts в ~/.config/walter/config.json.".to_string());
    }
    let (selection, folder, limit) = parse_list_query(query)?;

    let targets: Vec<(usize, &walter_linux::config::MailAccount)> = match selection {
        AccountSelection::All => config.mail_accounts.iter().enumerate().collect(),
        AccountSelection::One(index) => {
            let account = config
                .mail_accounts
                .get(index)
                .ok_or_else(|| format!("mail_list: учётка {index} не найдена"))?;
            vec![(index, account)]
        }
    };

    let mut cards: Vec<MailCardData> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut empty: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    for (_, account) in targets {
        let label = account_label(account);
        match mail::list(account, &folder, limit) {
            Ok(heads) => {
                if heads.is_empty() {
                    empty.push(format!("{label}: писем нет."));
                    continue;
                }
                for head in heads {
                    lines.push(format!(
                        "UID {} | {} | {} | {} | {}",
                        head.uid,
                        head.date,
                        if head.seen { "✓" } else { "новое" },
                        head.from,
                        head.subject
                    ));
                    cards.push(MailCardData {
                        account: label.clone(),
                        folder: folder.clone(),
                        uid: head.uid,
                        date: head.date,
                        from: head.from,
                        subject: head.subject,
                        seen: head.seen,
                        preview: head.preview,
                    });
                }
            }
            Err(e) => errors.push(format!("{label}: {e}")),
        }
    }

    // Одиночная учётка: её ошибка фатальна.
    if let AccountSelection::One(_) = selection {
        if let Some(e) = errors.first() {
            return Err(e.clone());
        }
    }
    if cards.is_empty() {
        if !errors.is_empty() {
            return Err(format!("Не удалось прочитать почту: {}", errors.join("; ")));
        }
        let note = if empty.is_empty() {
            format!("В папке {folder} писем нет.")
        } else {
            empty.join("\n")
        };
        return Ok(serde_json::json!({
            "text": note,
            "ui": { "kind": "mail_cards", "items": [] }
        }));
    }

    let mut text = format!("ПОЧТА (папка {folder}):\n");
    text.push_str(&lines.join("\n"));
    if !empty.is_empty() {
        text.push('\n');
        text.push_str(&empty.join("\n"));
    }
    if !errors.is_empty() {
        text.push_str("\n\nНе прочитаны: ");
        text.push_str(&errors.join("; "));
    }
    text.push_str(
        "\n\nПисьма уже показаны карточками в интерфейсе — в ответе не перечисляй их повторно, только кратко резюмируй.",
    );

    let items: Vec<Value> = cards
        .iter()
        .map(|c| serde_json::to_value(c).unwrap_or(Value::Null))
        .collect();
    Ok(serde_json::json!({
        "text": text,
        "ui": { "kind": "mail_cards", "items": items }
    }))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_empty_all_and_wildcard() {
        assert_eq!(parse_account_selection("").unwrap(), AccountSelection::All);
        assert_eq!(parse_account_selection("all").unwrap(), AccountSelection::All);
        assert_eq!(parse_account_selection("ALL").unwrap(), AccountSelection::All);
        assert_eq!(parse_account_selection("*").unwrap(), AccountSelection::All);
    }

    #[test]
    fn selection_index() {
        assert_eq!(parse_account_selection("0").unwrap(), AccountSelection::One(0));
        assert_eq!(parse_account_selection(" 3 ").unwrap(), AccountSelection::One(3));
    }

    #[test]
    fn selection_invalid_is_error() {
        assert!(parse_account_selection("abc").is_err());
        assert!(parse_account_selection("1.5").is_err());
        assert!(parse_account_selection("один").is_err());
    }

    #[test]
    fn query_parses_folder_and_limit() {
        let (sel, folder, limit) = parse_list_query("|Отправленные|50").unwrap();
        assert_eq!(sel, AccountSelection::All);
        assert_eq!(folder, "Отправленные");
        assert_eq!(limit, 50);
    }

    #[test]
    fn query_limit_capped_at_100() {
        let (_, _, limit) = parse_list_query("all|INBOX|9999").unwrap();
        assert_eq!(limit, 100);
        let (_, _, limit) = parse_list_query("0|INBOX|100").unwrap();
        assert_eq!(limit, 100);
    }

    #[test]
    fn query_defaults_folder_and_limit() {
        let (sel, folder, limit) = parse_list_query("2").unwrap();
        assert_eq!(sel, AccountSelection::One(2));
        assert_eq!(folder, "INBOX");
        assert_eq!(limit, 20);
    }
}
