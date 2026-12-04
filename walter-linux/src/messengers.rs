use std::time::Duration;

fn http_json(method: &str, url: &str, bearer: &str, body: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let client = reqwest::Client::builder().timeout(Duration::from_secs(45)).build().map_err(|e| e.to_string())?;
        let mut request = match method {
            "GET" => client.get(url),
            "POST" => client.post(url),
            _ => return Err("метод не поддерживается".to_string()),
        };
        if !bearer.is_empty() {
            request = request.header("Authorization", bearer);
        }
        if let Some(json) = body {
            request = request.json(&json);
        }
        let resp = request.send().await.map_err(|e| format!("сеть: {e:?}"))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("HTTP {status}: {}", text.chars().take(300).collect::<String>()));
        }
        serde_json::from_str(&text).map_err(|e| format!("JSON: {e}"))
    })
}

// ---------- Loop (Mattermost-совместимый REST v4) ----------

fn loop_url(base: &str, path: &str) -> String {
    format!("{}/api/v4{path}", base.trim_end_matches('/'))
}

pub fn loop_me(base: &str, token: &str) -> Result<String, String> {
    let me = http_json("GET", &loop_url(base, "/users/me"), &format!("Bearer {token}"), None)?;
    Ok(format!("Loop: {} (@{})", me["username"].as_str().unwrap_or("?"), me["id"].as_str().unwrap_or("")))
}

/// Каналы всех команд пользователя: {id|name|team}.
pub fn loop_channels(base: &str, token: &str) -> Result<Vec<(String, String, String)>, String> {
    let teams = http_json("GET", &loop_url(base, "/users/me/teams"), &format!("Bearer {token}"), None)?;
    let mut out = Vec::new();
    for team in teams.as_array().cloned().unwrap_or_default() {
        let team_id = team["id"].as_str().unwrap_or("").to_string();
        let team_name = team["display_name"].as_str().unwrap_or("").to_string();
        let channels = http_json("GET", &loop_url(base, &format!("/teams/{team_id}/channels")), &format!("Bearer {token}"), None)?;
        for channel in channels.as_array().cloned().unwrap_or_default() {
            out.push((
                channel["id"].as_str().unwrap_or("").to_string(),
                channel["display_name"].as_str().or(channel["name"].as_str()).unwrap_or("").to_string(),
                team_name.clone(),
            ));
        }
    }
    Ok(out)
}

/// Посты канала: (create_at_ms, user_id, message).
pub fn loop_posts(base: &str, token: &str, channel_id: &str, limit: usize) -> Result<Vec<(i64, String, String)>, String> {
    let url = loop_url(base, &format!("/channels/{channel_id}/posts?page=0&per_page={limit}"));
    let root = http_json("GET", &url, &format!("Bearer {token}"), None)?;
    let order = root["order"].as_array().cloned().unwrap_or_default();
    let posts = root["posts"].as_object().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for id in order {
        let id = id.as_str().unwrap_or("");
        if let Some(post) = posts.get(id) {
            out.push((
                post["create_at"].as_i64().unwrap_or(0),
                post["user_id"].as_str().unwrap_or("?").to_string(),
                post["message"].as_str().unwrap_or("").to_string(),
            ));
        }
    }
    Ok(out)
}

/// Последние сообщения канала: автор, время, текст.
pub fn loop_read(base: &str, token: &str, channel_id: &str, limit: usize) -> Result<String, String> {
    let posts = loop_posts(base, token, channel_id, limit)?;
    let mut out = Vec::new();
    for (created, user, message) in posts {
        let time = chrono::DateTime::<chrono::Utc>::from_timestamp(created / 1000, 0)
            .map(|d| d.with_timezone(&chrono::Local).format("%d.%m %H:%M").to_string())
            .unwrap_or_default();
        out.push(format!("[{time}] {user}: {}", message.chars().take(2000).collect::<String>()));
    }
    if out.is_empty() {
        return Ok("Сообщений нет.".to_string());
    }
    Ok(out.join("\n"))
}

pub fn loop_send(base: &str, token: &str, channel_id: &str, message: &str) -> Result<String, String> {
    let url = loop_url(base, "/posts");
    let body = serde_json::json!({"channel_id": channel_id, "message": message});
    let root = http_json("POST", &url, &format!("Bearer {token}"), Some(body))?;
    Ok(format!("Отправлено в Loop: post {}", root["id"].as_str().unwrap_or("?")))
}

// ---------- MAX (Bot API, platform-api2) ----------

fn max_url(path: &str) -> String {
    format!("https://platform-api2.max.ru{path}")
}

pub fn max_me(token: &str) -> Result<String, String> {
    let me = http_json("GET", &max_url("/me"), token, None)?;
    Ok(format!("MAX: {} (user_id {})", me["name"].as_str().unwrap_or("?"), me["user_id"].as_u64().unwrap_or(0)))
}

/// Список чатов/каналов бота: POST /subscriptions.
pub fn max_chats(token: &str) -> Result<Vec<(String, String)>, String> {
    let root = http_json("POST", &max_url("/subscriptions"), token, Some(serde_json::json!({})))?;
    let mut out = Vec::new();
    for field in ["subscriptions", "chats", "items"] {
        if let Some(list) = root[field].as_array() {
            for chat in list {
                let id = chat["chat_id"].as_str()
                    .or(chat["chatId"].as_str())
                    .or(chat["id"].as_str())
                    .unwrap_or("").to_string();
                let title = chat["title"].as_str().or(chat["name"].as_str()).unwrap_or("").to_string();
                if !id.is_empty() {
                    out.push((id, title));
                }
            }
            return Ok(out);
        }
    }
    Ok(out)
}

pub fn max_read(token: &str, chat_id: &str, limit: usize) -> Result<String, String> {
    let url = format!("{}?chat_id={chat_id}&count={limit}", max_url("/messages"));
    let root = http_json("GET", &url, token, None)?;
    let list = root["messages"].as_array()
        .or(root["items"].as_array())
        .or(root.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for message in list.iter().rev() {
        let text = message["text"].as_str().or(message["body"]["text"].as_str()).unwrap_or("");
        let author = message["from"]["name"].as_str().or(message["sender"]["name"].as_str()).unwrap_or("");
        out.push(format!("{author}: {}", text.chars().take(2000).collect::<String>()));
    }
    if out.is_empty() {
        return Ok("Сообщений нет.".to_string());
    }
    Ok(out.join("\n"))
}

pub fn max_send(token: &str, chat_id: &str, message: &str) -> Result<String, String> {
    let url = format!("{}?chat_id={chat_id}", max_url("/messages"));
    let body = serde_json::json!({"text": message, "format": "markdown"});
    let root = http_json("POST", &url, token, Some(body))?;
    let success = root["success"].as_bool().unwrap_or(true);
    if !success {
        return Err(format!("MAX: {}", root["message"].as_str().unwrap_or("ошибка")));
    }
    Ok("Отправлено в MAX.".to_string())
}

/// Long-poll обновлений: вернуть (новый_offset, входящие тексты).
pub fn max_poll(token: &str, offset: i64) -> Result<(i64, Vec<String>), String> {
    let url = format!("{}?offset={offset}", max_url("/updates"));
    let root = http_json("GET", &url, token, None)?;
    let new_offset = root["offset"].as_i64().or(root["last_event_id"].as_i64()).unwrap_or(offset);
    let mut texts = Vec::new();
    if let Some(updates) = root["updates"].as_array() {
        for update in updates {
            let text = update["payload"]["text"].as_str()
                .or(update["text"].as_str())
                .or(update["message"]["text"].as_str())
                .unwrap_or("");
            if text.is_empty() {
                continue;
            }
            let chat = update["payload"]["chat"]["chat_id"].as_str()
                .or(update["payload"]["chat_id"].as_str())
                .or(update["chat_id"].as_str())
                .unwrap_or("?");
            texts.push(format!("MAX «{chat}»: {text}"));
        }
    }
    Ok((new_offset, texts))
}
