use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct DiskItem {
    pub name: String,
    pub path: String,
    pub kind: String, // dir | file
    pub size: u64,
    pub modified: String,
}

fn http_get(url: &str, bearer: Option<&str>) -> Result<String, String> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let client = reqwest::Client::builder().timeout(Duration::from_secs(60)).build().map_err(|e| e.to_string())?;
        let mut request = client.get(url);
        if let Some(token) = bearer {
            request = request.bearer_auth(token);
        }
        let resp = request.send().await.map_err(|e| format!("сеть: {e:?}"))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("HTTP {status}: {}", text.chars().take(300).collect::<String>()));
        }
        Ok(text)
    })
}

/// Yandex Disk: список папки (пусто — корень).
pub fn yandex_list(token: &str, path: &str) -> Result<Vec<DiskItem>, String> {
    let base = if path.trim().is_empty() || path == "/" {
        "https://cloud-api.yandex.net/v1/disk/resources".to_string()
    } else {
        format!("https://cloud-api.yandex.net/v1/disk/resources?path={}", urlencoding::encode(path))
    };
    let raw = http_get(&base, Some(token))?;
    let root: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let items = root["_embedded"]["items"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for item in items {
        out.push(DiskItem {
            name: item["name"].as_str().unwrap_or("").to_string(),
            path: item["path"].as_str().unwrap_or("").to_string(),
            kind: item["type"].as_str().unwrap_or("file").to_string(),
            size: item["size"].as_u64().unwrap_or(0),
            modified: item["modified"].as_str().unwrap_or("").to_string(),
        });
    }
    Ok(out)
}

/// Yandex Disk: скачать файл в data/walter/downloads, вернуть путь и превью текста.
pub fn yandex_download(token: &str, remote_path: &str) -> Result<String, String> {
    let url = format!("https://cloud-api.yandex.net/v1/disk/resources/download?path={}", urlencoding::encode(remote_path));
    let raw = http_get(&url, Some(token))?;
    let root: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let href = root["href"].as_str().ok_or("нет ссылки на скачивание")?.to_string();
    let bytes = http_bytes(&href, Some(token))?;
    let name = Path::new(remote_path).file_name().and_then(|n| n.to_str()).unwrap_or("download.bin").to_string();
    let target = save_download(&name, &bytes)?;
    Ok(format!(
        "СКАЧАНО: {remote_path} → {}\n{} байт\n\n{}",
        target,
        bytes.len(),
        text_preview(&bytes)
    ))
}

/// Yandex Disk: загрузка локального файла (требует подтверждения на уровне инструмента).
pub fn yandex_upload(token: &str, local_path: &str, remote_path: &str) -> Result<String, String> {
    let bytes = std::fs::read(local_path).map_err(|e| e.to_string())?;
    let url = format!(
        "https://cloud-api.yandex.net/v1/disk/resources/upload?path={}&overwrite=true",
        urlencoding::encode(remote_path)
    );
    let raw = http_get(&url, Some(token))?;
    let root: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let href = root["href"].as_str().ok_or("нет ссылки на загрузку")?.to_string();
    put_bytes(&href, Some(token), &bytes)?;
    Ok(format!("ЗАГРУЖЕНО: {local_path} → {remote_path} ({} байт)", bytes.len()))
}

/// Yandex Disk: публичная ссылка (public_key).
pub fn yandex_public(token: &str, public_key: &str) -> Result<String, String> {
    let url = format!("https://cloud-api.yandex.net/v1/disk/public/resources?public_key={}", urlencoding::encode(public_key));
    let raw = http_get(&url, Some(token))?;
    let root: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let items = root["_embedded"]["items"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for item in items.iter().take(50) {
        out.push(format!(
            "{} ({}) — {} {}",
            item["name"].as_str().unwrap_or(""),
            item["type"].as_str().unwrap_or(""),
            item["size"].as_u64().unwrap_or(0),
            item["modified"].as_str().unwrap_or("")
        ));
    }
    if out.is_empty() {
        let name = root["name"].as_str().unwrap_or("");
        out.push(format!("{name} ({}) — {}", root["type"].as_str().unwrap_or(""), root["size"].as_u64().unwrap_or(0)));
    }
    Ok(format!("ПУБЛИЧНЫЙ РЕСУРС {public_key}:\n{}", out.join("\n")))
}

/// Google Drive: список последних файлов (поиск по имени через query).
pub fn google_list(token: &str, query: &str) -> Result<Vec<DiskItem>, String> {
    let q = if query.trim().is_empty() {
        "".to_string()
    } else {
        format!("&q=name contains '{}'", query.replace('\'', "\\'"))
    };
    let url = format!(
        "https://www.googleapis.com/drive/v3/files?pageSize=20&orderBy=modifiedTime desc&fields=files(id,name,mimeType,size,modifiedTime){q}"
    );
    let raw = http_get(&url, Some(token))?;
    let root: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let items = root["files"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for item in items {
        out.push(DiskItem {
            name: item["name"].as_str().unwrap_or("").to_string(),
            path: item["id"].as_str().unwrap_or("").to_string(),
            kind: if item["mimeType"].as_str().unwrap_or("").contains("folder") { "dir".to_string() } else { "file".to_string() },
            size: item["size"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0),
            modified: item["modifiedTime"].as_str().unwrap_or("").to_string(),
        });
    }
    Ok(out)
}

/// Google Drive: скачать по id (alt=media; google-документы — text/plain экспорт).
pub fn google_download(token: &str, id: &str, mime: &str) -> Result<String, String> {
    let (url, plain) = if mime.starts_with("application/vnd.google-apps.") {
        (format!("https://www.googleapis.com/drive/v3/files/{id}/export?mimeType=text/plain"), true)
    } else {
        (format!("https://www.googleapis.com/drive/v3/files/{id}?alt=media"), false)
    };
    let bytes = http_bytes(&url, Some(token))?;
    let name = if plain { format!("{id}.txt") } else { id.to_string() };
    let target = save_download(&name, &bytes)?;
    Ok(format!(
        "СКАЧАНО (Drive id={id}): {target}\n{} байт\n\n{}",
        bytes.len(),
        text_preview(&bytes)
    ))
}

/// Google Drive: простая загрузка (multipart metadata+content).
pub fn google_upload(token: &str, local_path: &str, remote_name: &str) -> Result<String, String> {
    let bytes = std::fs::read(local_path).map_err(|e| e.to_string())?;
    let boundary = "walter-upload-boundary";
    let meta = serde_json::json!({"name": remote_name});
    let mut body = Vec::new();
    body.extend_from_slice(format!("--{boundary}\r\nContent-Type: application/json\r\n\r\n{}\r\n", meta.to_string()).as_bytes());
    body.extend_from_slice(format!("--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
    body.extend_from_slice(&bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let result: String = runtime.block_on(async {
        let client = reqwest::Client::builder().timeout(Duration::from_secs(120)).build().map_err(|e| e.to_string())?;
        let resp = client
            .post("https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart")
            .bearer_auth(token)
            .header("Content-Type", format!("multipart/related; boundary={boundary}"))
            .body(body)
            .send()
            .await
            .map_err(|e| format!("сеть: {e:?}"))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("HTTP {status}: {}", text.chars().take(300).collect::<String>()));
        }
        Ok(text)
    })?;
    let root: serde_json::Value = serde_json::from_str(&result).unwrap_or_default();
    Ok(format!("ЗАГРУЖЕНО (Drive): {} → id={}", remote_name, root["id"].as_str().unwrap_or("?")))
}

fn http_bytes(url: &str, bearer: Option<&str>) -> Result<Vec<u8>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let client = reqwest::Client::builder().timeout(Duration::from_secs(120)).build().map_err(|e| e.to_string())?;
        let mut request = client.get(url);
        if let Some(token) = bearer {
            request = request.bearer_auth(token);
        }
        let resp = request.send().await.map_err(|e| format!("сеть: {e:?}"))?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("HTTP {status}"));
        }
        Ok(bytes.to_vec())
    })
}

fn put_bytes(url: &str, bearer: Option<&str>, bytes: &[u8]) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let client = reqwest::Client::builder().timeout(Duration::from_secs(120)).build().map_err(|e| e.to_string())?;
        let mut request = client.put(url);
        if let Some(token) = bearer {
            request = request.bearer_auth(token);
        }
        let resp = request.body(bytes.to_vec()).send().await.map_err(|e| format!("сеть: {e:?}"))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("HTTP {status}: {}", text.chars().take(300).collect::<String>()));
        }
        Ok(())
    })
}

fn save_download(name: &str, bytes: &[u8]) -> Result<String, String> {
    let dir = dirs::data_dir().unwrap_or_else(|| Path::new(".").to_path_buf()).join("walter").join("downloads");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let target = dir.join(name);
    std::fs::write(&target, bytes).map_err(|e| e.to_string())?;
    Ok(target.to_string_lossy().to_string())
}

fn text_preview(bytes: &[u8]) -> String {
    let sample = &bytes[..bytes.len().min(20_000)];
    let text = String::from_utf8_lossy(sample);
    if text.chars().any(|c| c.is_control() && c != '\n' && c != '\t' && c != '\r') {
        return "(бинарный файл — превью недоступно, полный путь выше)".to_string();
    }
    format!("ПРЕВЬЮ (до 20000 байт):\n{}", text.chars().take(6000).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yandex_listing() {
        let raw = r#"{"_embedded":{"items":[{"name":"a.txt","path":"disk:/a.txt","type":"file","size":12,"modified":"2026-11-30T10:00:00Z"},{"name":"Папка","path":"disk:/Папка","type":"dir","size":0,"modified":"2026-11-30T09:00:00Z"}]}}"#;
        let root: serde_json::Value = serde_json::from_str(raw).unwrap();
        let items = root["_embedded"]["items"].as_array().cloned().unwrap_or_default();
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn parses_google_files() {
        let raw = r#"{"files":[{"id":"abc","name":"doc.pdf","mimeType":"application/pdf","size":"123","modifiedTime":"2026-11-30T10:00:00Z"}]}"#;
        let root: serde_json::Value = serde_json::from_str(raw).unwrap();
        let files = root["files"].as_array().cloned().unwrap_or_default();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0]["id"], "abc");
    }

    #[test]
    fn text_preview_flags_binary() {
        assert!(text_preview(&[0u8, 1, 2, 3]).contains("бинарный"));
        assert!(text_preview(b"hello world").contains("hello world"));
    }
}
