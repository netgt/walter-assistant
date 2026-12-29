use futures_util::StreamExt;

/// Нестрим-запрос: история целиком, возвращается content ответа.
pub async fn raw_chat(
    messages: &[serde_json::Value],
    key: &str,
    base_url: &str,
    model: &str,
) -> Result<String, String> {
    let client = reqwest::Client::builder()
        .build()
        .map_err(|e| e.to_string())?;
    let body = serde_json::json!({
        "model": model,
        "messages": messages,
        "stream": false
    });
    let resp = client
        .post(base_url)
        .bearer_auth(key)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("сеть: {e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("HTTP {status}: {}", text.chars().take(300).collect::<String>()));
    }
    let root: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    root["choices"][0]["message"]["content"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "пустой ответ модели".to_string())
}

/// Стриминг: токены отдаются в on_delta, возвращается полный текст.
pub async fn stream_chat(
    messages: &[serde_json::Value],
    key: &str,
    base_url: &str,
    model: &str,
    on_delta: impl Fn(String) + Send + Sync + 'static,
    on_reasoning: impl Fn(String) + Send + Sync + 'static,
) -> Result<String, String> {
    stream_chat_with_effort(messages, key, base_url, model, "", on_delta, on_reasoning).await
}

/// Стриминг с необязательным `reasoning_effort`; пустое значение не меняет API-запрос.
pub async fn stream_chat_with_effort(
    messages: &[serde_json::Value],
    key: &str,
    base_url: &str,
    model: &str,
    reasoning_effort: &str,
    on_delta: impl Fn(String) + Send + Sync + 'static,
    on_reasoning: impl Fn(String) + Send + Sync + 'static,
) -> Result<String, String> {
    let client = reqwest::Client::builder()
        // SSE через proxy/VPN стабильнее по HTTP/1.1; таймауты раздельные:
        // connect + ожидание каждого chunk, а не общий лимит на длинный ответ.
        .http1_only()
        .connect_timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let mut body = serde_json::json!({
        "model": model,
        "messages": messages,
        "stream": true
    });
    apply_reasoning_effort(&mut body, reasoning_effort);
    let resp = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        client.post(base_url).bearer_auth(key).json(&body).send(),
    )
    .await
    .map_err(|_| "сеть: таймаут ожидания HTTP-ответа 60 с".to_string())?
    .map_err(|e| format!("сеть: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.map_err(|e| e.to_string())?;
        return Err(format!("HTTP {status}: {}", text.chars().take(300).collect::<String>()));
    }
    let mut full = String::new();
    let mut reasoning_full = String::new();
    let mut finish_reason: Option<String> = None;
    let mut saw_tool_calls = false;
    let mut stream = resp.bytes_stream();
    // SSE разбираем по байтам: UTF-8 символ может быть разрезан между чанками.
    let mut buffer = Vec::<u8>::new();
    while let Some(chunk) = tokio::time::timeout(std::time::Duration::from_secs(120), stream.next())
        .await
        .map_err(|_| "поток: таймаут ожидания данных 120 с".to_string())?
    {
        let chunk = chunk.map_err(|e| format!("поток: {e}"))?;
        buffer.extend_from_slice(&chunk);
        while let Some(pos) = buffer.iter().position(|b| *b == b'\n') {
            let line = String::from_utf8_lossy(&buffer[..pos]).trim().to_string();
            buffer.drain(..=pos);
            if let Some(payload) = line.strip_prefix("data:") {
                let payload = payload.trim();
                if payload == "[DONE]" {
                    continue;
                }
                if let Ok(obj) = serde_json::from_str::<serde_json::Value>(payload) {
                    if let Some(reasoning) = obj["choices"][0]["delta"]["reasoning_content"].as_str() {
                        if !reasoning.is_empty() {
                            reasoning_full.push_str(reasoning);
                            on_reasoning(reasoning.to_string());
                        }
                    }
                    if let Some(delta) = obj["choices"][0]["delta"]["content"].as_str() {
                        full.push_str(delta);
                        on_delta(delta.to_string());
                    }
                    if obj["choices"][0]["delta"]["tool_calls"].is_array() {
                        saw_tool_calls = true;
                    }
                    if let Some(reason) = obj["choices"][0]["finish_reason"].as_str() {
                        finish_reason = Some(reason.to_string());
                    }
                }
            }
        }
    }
    if full.is_empty() {
        if let Some(recovered) = recover_action_from_reasoning(&reasoning_full) {
            eprintln!("walterd: Flash вернул действие в reasoning при пустом content; действие восстановлено без повтора запроса");
            return Ok(recovered);
        }
        let finish = finish_reason.as_deref().unwrap_or("не указан");
        let tools = if saw_tool_calls { ", tool_calls были" } else { "" };
        return Err(format!(
            "модель вернула пустой поток (reasoning {} символов, finish={finish}{tools})",
            reasoning_full.chars().count()
        ));
    }
    Ok(full)
}

/// Flash иногда завершает ответ, записав готовый IntendedAction в reasoning_content,
/// а content оставляя пустым. Используем его только если это валидный строгий JSON
/// в самом конце reasoning и действие входит в CORE_ACTIONS.
fn recover_action_from_reasoning(reasoning: &str) -> Option<String> {
    let text = reasoning.trim_end();
    let valid = |candidate: &str| -> bool {
        let Some(action) = crate::schema::parse_action(candidate) else {
            return false;
        };
        !action.action.is_empty()
            && crate::tools::core_action_names()
                .iter()
                .any(|name| name == &action.action)
    };
    if text.ends_with('}') {
        if let Some(position) = text.rfind('{') {
            let candidate = &text[position..];
            if serde_json::from_str::<serde_json::Value>(candidate).is_ok() && valid(candidate) {
                return Some(candidate.to_string());
            }
        }
        if let Some(position) = text.rfind("\"action\"") {
            let mut candidate = String::from("{");
            candidate.push_str(&text[position..]);
            if serde_json::from_str::<serde_json::Value>(&candidate).is_ok() && valid(&candidate) {
                return Some(candidate);
            }
        }
    }
    for (open, close) in [
        ("<｜｜DSML｜｜ calls>", "</｜｜DSML｜｜ calls>"),
        ("<tool_calls>", "</tool_calls>"),
        ("<tool_call>", "</tool_call>"),
    ] {
        if text.ends_with(close) {
            if let Some(position) = text.rfind(open) {
                let candidate = &text[position..];
                if valid(candidate) {
                    return Some(candidate.to_string());
                }
            }
        }
    }
    // Гибридный DSML без закрывающих тегов, но с валидной командой.
    for marker in [
        "<｜｜DSML｜｜ calls>",
        "<｜｜DSML｜｜calls>",
        "<｜DSML｜｜ calls>",
        "<||DSML|| calls>",
        "<|DSML| calls>",
    ] {
        if let Some(position) = text.rfind(marker) {
            let candidate = &text[position..];
            if valid(candidate) {
                return Some(candidate.to_string());
            }
            break;
        }
    }
    None
}

fn apply_reasoning_effort(body: &mut serde_json::Value, effort: &str) {
    if !effort.trim().is_empty() {
        body["reasoning_effort"] = serde_json::json!(effort.trim());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    #[tokio::test]
    async fn sse_stream_separates_reasoning_and_content() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 2048];
                let _ = stream.read(&mut request);
                let body = concat!(
                    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Сначала \"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"подумаю\"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"{\\\"action\\\":\"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"\\\"chat\\\"}\"}}]}\n\n",
                    "data: [DONE]\n\n"
                );
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });

        let deltas = Arc::new(Mutex::new(String::new()));
        let reasoning = Arc::new(Mutex::new(String::new()));
        let deltas_ui = deltas.clone();
        let reasoning_ui = reasoning.clone();
        let full = stream_chat(
            &[],
            "test-key",
            &format!("http://{address}/chat/completions"),
            "deepseek-chat",
            move |delta| deltas_ui.lock().unwrap().push_str(&delta),
            move |delta| reasoning_ui.lock().unwrap().push_str(&delta),
        )
        .await
        .expect("SSE should parse");
        assert_eq!(full, "{\"action\":\"chat\"}");
        assert_eq!(&*deltas.lock().unwrap(), "{\"action\":\"chat\"}");
        assert_eq!(&*reasoning.lock().unwrap(), "Сначала подумаю");
    }

    #[test]
    fn recovers_action_written_to_reasoning_when_content_is_empty() {
        let reasoning = "Все тесты прошли: 200 везде.\",\"action\":\"chat\",\"reply\":\"Готово\"}";
        let recovered = recover_action_from_reasoning(reasoning).expect("action should be recovered");
        let action = crate::schema::parse_action(&recovered).unwrap();
        assert_eq!(action.action, "chat");
        assert_eq!(action.reply, "Готово");
    }

    #[test]
    fn recovers_dsml_tool_call_from_end_of_reasoning() {
        let reasoning = "Нужно проверить систему.\n<｜｜DSML｜｜ calls>\n<｜｜DSML｜｜ invoke name=\"shell_run\">\n<｜｜DSML｜｜ parameter name=\"query\" string=\"true\">uname -a</｜｜DSML｜｜ parameter>\n</｜｜DSML｜｜ invoke>\n</｜｜DSML｜｜ calls>";
        let recovered = recover_action_from_reasoning(reasoning).expect("DSML should recover");
        let action = crate::schema::parse_action(&recovered).unwrap();
        assert_eq!(action.action, "shell_run");
        assert_eq!(action.query, "uname -a");
    }

    #[test]
    fn recovers_hybrid_dsml_from_reasoning() {
        let reasoning = "Проверю ещё раз.\n<｜｜DSML｜｜ calls>\n<｜｜DSML｜｜ invoke name=\"shell_run\">\n<｜｜DSML｜｜ parameter name=\"query\" string=\"true\">uname -a\",\"path\":null,\"new\":null}";
        let recovered = recover_action_from_reasoning(reasoning).expect("hybrid DSML should recover");
        let action = crate::schema::parse_action(&recovered).unwrap();
        assert_eq!(action.action, "shell_run");
        assert_eq!(action.query, "uname -a");
    }

    #[test]
    fn does_not_execute_action_examples_from_middle_of_reasoning() {
        let reasoning = "Пример {\"action\":\"chat\",\"reply\":\"x\"} разобран. Осталось подумать";
        assert!(recover_action_from_reasoning(reasoning).is_none());
        let unknown = "Итог: {\"action\":\"unknown_tool\",\"reply\":\"x\"}";
        assert!(recover_action_from_reasoning(unknown).is_none());
    }

    #[test]
    fn reasoning_effort_is_optional_in_request_body() {
        let mut body = serde_json::json!({"model":"deepseek-chat"});
        apply_reasoning_effort(&mut body, "");
        assert!(body.get("reasoning_effort").is_none());
        apply_reasoning_effort(&mut body, "max");
        assert_eq!(body["reasoning_effort"], "max");
    }
}
