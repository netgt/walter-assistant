//! Внешний инструмент Walter для мессенджеров Loop (Mattermost v4) и MAX.
//!
//! Форматы list/read/send повторяют базовые инструменты tools.rs, а
//! loop_poll/max_poll повторяют логику фонового опроса background.rs
//! (first_run не возвращает событий, обновляет loop_last_ts/max_offset
//! и сохраняет Config), но возвращают JSON-массив `[{source, text}]`
//! без фильтров и оповещений.
//!
//! Токены (loop_token/max_token) никогда не попадают в stdout/stderr.

use walter_linux::{config::Config, messengers, tool_runtime};

fn main() {
    tool_runtime::run(|action, args| {
        let query = args.get("query").and_then(|value| value.as_str()).unwrap_or("");
        match action {
            "loop_list" => loop_list(),
            "loop_read" => loop_read(query),
            "loop_send" => loop_send(query),
            "loop_poll" => loop_poll(),
            "max_list" => max_list(),
            "max_read" => max_read(query),
            "max_send" => max_send(query),
            "max_poll" => max_poll(),
            other => Err(format!("Неизвестное действие: {other}")),
        }
    });
}

fn loop_list() -> Result<serde_json::Value, String> {
    let config = Config::load();
    if config.loop_server_url.is_empty() || config.loop_token.is_empty() {
        return Err("Loop не настроен: loop_server_url/loop_token в ~/.config/walter/config.json.".to_string());
    }
    let channels = messengers::loop_channels(&config.loop_server_url, &config.loop_token)?;
    if channels.is_empty() {
        Ok(tool_runtime::text("Каналов нет."))
    } else {
        let text = channels
            .iter()
            .map(|(id, name, team)| format!("{id} | {team} / {name}"))
            .collect::<Vec<_>>()
            .join("\n");
        Ok(tool_runtime::text(format!("LOOP (каналы):\n{text}")))
    }
}

fn loop_read(query: &str) -> Result<serde_json::Value, String> {
    let config = Config::load();
    let parts: Vec<&str> = query.splitn(2, '|').map(str::trim).collect();
    let channel_id = parts.first().copied().unwrap_or("").to_string();
    if channel_id.is_empty() {
        return Err("loop_read: укажи channel_id (loop_list).".to_string());
    }
    let limit = parts.get(1).and_then(|s| s.parse::<usize>().ok()).unwrap_or(30).min(100);
    Ok(tool_runtime::text(messengers::loop_read(
        &config.loop_server_url,
        &config.loop_token,
        &channel_id,
        limit,
    )?))
}

fn loop_send(query: &str) -> Result<serde_json::Value, String> {
    let spec: serde_json::Value = serde_json::from_str(query)
        .map_err(|_| "loop_send: query JSON {\"channel_id\":\"...\",\"text\":\"...\"}".to_string())?;
    let channel_id = spec["channel_id"].as_str().unwrap_or("").to_string();
    let text = spec["text"].as_str().unwrap_or("").to_string();
    if channel_id.is_empty() || text.is_empty() {
        return Err("loop_send: channel_id и text обязательны.".to_string());
    }
    let config = Config::load();
    Ok(tool_runtime::text(messengers::loop_send(
        &config.loop_server_url,
        &config.loop_token,
        &channel_id,
        &text,
    )?))
}

fn loop_poll() -> Result<serde_json::Value, String> {
    let mut config = Config::load();
    if config.loop_server_url.is_empty() || config.loop_token.is_empty() {
        return Err("Loop не настроен: loop_server_url/loop_token в ~/.config/walter/config.json.".to_string());
    }
    let channels = messengers::loop_channels(&config.loop_server_url, &config.loop_token)?;
    let first_run = config.loop_last_ts == 0;
    let previous_ts = config.loop_last_ts;
    let mut last = previous_ts;
    let mut events = Vec::new();
    for (channel_id, name, team) in channels {
        let posts = match messengers::loop_posts(&config.loop_server_url, &config.loop_token, &channel_id, 5) {
            Ok(posts) => posts,
            Err(_) => continue,
        };
        for (ts, user, message) in posts {
            if ts > last {
                last = ts;
            }
            if first_run || ts <= previous_ts {
                continue;
            }
            let text = format!(
                "Loop «{team}/{name}»: {user}: {}",
                message.chars().take(500).collect::<String>()
            );
            events.push(serde_json::json!({ "source": name, "text": text }));
        }
    }
    config.loop_last_ts = last;
    config.save().map_err(|error| format!("сохранить конфиг: {error}"))?;
    Ok(serde_json::Value::Array(events))
}

fn max_list() -> Result<serde_json::Value, String> {
    let config = Config::load();
    if config.max_token.is_empty() {
        return Err("MAX не настроен: max_token в ~/.config/walter/config.json (бот в кабинете MAX).".to_string());
    }
    let chats = messengers::max_chats(&config.max_token)?;
    if chats.is_empty() {
        Ok(tool_runtime::text("Чатов нет (добавьте бота в чат/канал)."))
    } else {
        let text = chats
            .iter()
            .map(|(id, title)| format!("{id} | {title}"))
            .collect::<Vec<_>>()
            .join("\n");
        Ok(tool_runtime::text(format!("MAX (чаты):\n{text}")))
    }
}

fn max_read(query: &str) -> Result<serde_json::Value, String> {
    let config = Config::load();
    let parts: Vec<&str> = query.splitn(2, '|').map(str::trim).collect();
    let chat_id = parts.first().copied().unwrap_or("").to_string();
    if chat_id.is_empty() {
        return Err("max_read: укажи chat_id (max_list).".to_string());
    }
    let limit = parts.get(1).and_then(|s| s.parse::<usize>().ok()).unwrap_or(30).min(100);
    Ok(tool_runtime::text(messengers::max_read(
        &config.max_token,
        &chat_id,
        limit,
    )?))
}

fn max_send(query: &str) -> Result<serde_json::Value, String> {
    let spec: serde_json::Value = serde_json::from_str(query)
        .map_err(|_| "max_send: query JSON {\"chat_id\":\"...\",\"text\":\"...\"}".to_string())?;
    let chat_id = spec["chat_id"].as_str().unwrap_or("").to_string();
    let text = spec["text"].as_str().unwrap_or("").to_string();
    if chat_id.is_empty() || text.is_empty() {
        return Err("max_send: chat_id и text обязательны.".to_string());
    }
    let config = Config::load();
    Ok(tool_runtime::text(messengers::max_send(
        &config.max_token,
        &chat_id,
        &text,
    )?))
}

fn max_poll() -> Result<serde_json::Value, String> {
    let mut config = Config::load();
    if config.max_token.is_empty() {
        return Err("MAX не настроен: max_token в ~/.config/walter/config.json (бот в кабинете MAX).".to_string());
    }
    let first_run = config.max_offset == 0;
    let (new_offset, texts) = messengers::max_poll(&config.max_token, config.max_offset)?;
    config.max_offset = new_offset;
    config.save().map_err(|error| format!("сохранить конфиг: {error}"))?;
    if first_run {
        return Ok(serde_json::Value::Array(Vec::new()));
    }
    let events = texts
        .into_iter()
        .map(|text| serde_json::json!({ "source": "MAX", "text": text }))
        .collect::<Vec<_>>();
    Ok(serde_json::Value::Array(events))
}
