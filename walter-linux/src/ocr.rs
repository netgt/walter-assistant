use std::path::{Path, PathBuf};
use std::time::Duration;

/// Каталог traineddata: ~/.local/share/walter/tessdata
pub fn tessdata_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("walter").join("tessdata")
}

/// Языки по умолчанию: rus+eng (нужны оба traineddata).
pub fn default_langs() -> String {
    "rus+eng".to_string()
}

/// Скачивает traineddata из tessdata_fast, если файла нет.
pub fn ensure_traineddata(lang: &str) -> Result<(), String> {
    let dir = tessdata_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for code in lang.split('+') {
        let code = code.trim();
        if code.is_empty() {
            continue;
        }
        let target = dir.join(format!("{code}.traineddata"));
        if target.exists() && target.metadata().map(|m| m.len() > 100_000).unwrap_or(false) {
            continue;
        }
        let url = format!("https://github.com/tesseract-ocr/tessdata_fast/raw/main/{code}.traineddata");
        let bytes = http_bytes(&url)?;
        std::fs::write(&target, &bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn http_bytes(url: &str) -> Result<Vec<u8>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let client = reqwest::Client::builder().timeout(Duration::from_secs(300)).build().map_err(|e| e.to_string())?;
        let resp = client.get(url).send().await.map_err(|e| format!("сеть: {e:?}"))?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("HTTP {status} при скачивании traineddata"));
        }
        Ok(bytes.to_vec())
    })
}

/// Распознавание текста изображения.
pub fn recognize(path: &str, lang: &str) -> Result<String, String> {
    if !Path::new(path).exists() {
        return Err(format!("Файл не найден: {path}"));
    }
    ensure_traineddata(lang)?;
    let data_dir = tessdata_dir();
    let data_dir_str = data_dir.to_string_lossy().to_string();
    let mut api = leptess::tesseract::TessApi::new(Some(&data_dir_str), lang)
        .map_err(|e| format!("tesseract init: {e}"))?;
    let img = leptess::leptonica::pix_read(Path::new(path)).map_err(|e| format!("pix_read: {e}"))?;
    api.set_image(&img);
    if api.recognize() != 0 {
        return Err("recognize: ошибка распознавания".to_string());
    }
    let text = api.get_utf8_text().map_err(|e| format!("get_utf8_text: {e}"))?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok("(текст не найден на изображении)".to_string());
    }
    Ok(trimmed.to_string())
}
