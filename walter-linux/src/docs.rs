use std::io::Read;
use std::path::Path;

use quick_xml::events::Event;
use quick_xml::Reader;

/// Извлечение текста из офисных форматов и PDF.
pub fn extract_text(path: &str) -> Result<String, String> {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "docx" => Ok(docx_text(path)?),
        "xlsx" => Ok(xlsx_text(path)?),
        "pptx" => Ok(pptx_text(path)?),
        "pdf" => pdf_text(path),
        "txt" | "md" | "rs" | "toml" | "py" | "json" | "yaml" | "yml" | "sh" | "log" | "csv" | "html" | "xml" | "conf" | "ini" => {
            let mut raw = std::fs::read(path).map_err(|e| e.to_string())?;
            if ext == "html" || ext == "xml" {
                let text = String::from_utf8_lossy(&raw).to_string();
                return Ok(strip_tags(&text));
            }
            if ext != "csv" {
                if raw.len() >= 2 && (raw[0] == 0xFF && raw[1] == 0xFE) {
                    raw = raw.chunks_exact(2).map(|p| p[0]).collect();
                }
            }
            Ok(String::from_utf8_lossy(&raw).to_string())
        }
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "heic" => {
            crate::ocr::recognize(path, &crate::ocr::default_langs())
        }
        other => Err(format!("Неподдерживаемый формат: {other}")),
    }
}

fn read_zip_entry(path: &str, name: &str) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut entry = zip.by_name(name).map_err(|e| format!("нет {name}: {e}"))?;
    let mut out = Vec::new();
    entry.read_to_end(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

fn docx_text(path: &str) -> Result<String, String> {
    let xml = read_zip_entry(path, "word/document.xml")?;
    let xml = String::from_utf8_lossy(&xml).to_string();
    let mut out = String::new();
    let mut reader = Reader::from_str(&xml);
    let mut in_paragraph = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) if e.local_name().as_ref() == b"p" => in_paragraph = true,
            Ok(Event::End(e)) if e.local_name().as_ref() == b"p" => {
                in_paragraph = false;
                out.push('\n');
            }
            Ok(Event::Start(e)) if in_paragraph && e.local_name().as_ref() == b"t" => {
                let mut text = String::new();
                for _ in 0..100 {
                    match reader.read_event() {
                        Ok(Event::Text(t)) => {
                            text.push_str(&t.unescape().unwrap_or_default());
                        }
                        Ok(Event::End(_)) => break,
                        Ok(Event::Eof) | Err(_) => break,
                        _ => {}
                    }
                }
                out.push_str(&text);
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    Ok(out.trim().to_string())
}

fn xlsx_text(path: &str) -> Result<String, String> {
    let mut result = String::new();
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut names: Vec<String> = Vec::new();
    for i in 0..zip.len() {
        if let Ok(e) = zip.by_index(i) {
            let name = e.name().to_string();
            if name.starts_with("xl/worksheets/") && name.ends_with(".xml") {
                names.push(name);
            }
        }
    }
    names.sort();
    for name in names {
        let sheet = name.split('/').last().unwrap_or("").replace(".xml", "");
        let xml = read_zip_entry(path, &name)?;
        let xml = String::from_utf8_lossy(&xml).to_string();
        result.push_str(&format!("## Лист {sheet}\n"));
        let mut reader = Reader::from_str(&xml);
        let mut row_cells: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut shared = false;
        loop {
            match reader.read_event() {
                Ok(Event::Start(e)) => match e.local_name().as_ref() {
                    b"row" => row_cells.clear(),
                    b"c" => {
                        shared = e.attributes().flatten().any(|a| a.key.local_name().as_ref() == b"t" && a.value.as_ref() == b"s");
                        current = String::new();
                    }
                    b"v" | b"t" => {
                        let mut text = String::new();
                        for _ in 0..100 {
                            match reader.read_event() {
                                Ok(Event::Text(t)) => {
                                    text.push_str(&t.unescape().unwrap_or_default());
                                }
                                Ok(Event::End(_)) => break,
                                Ok(Event::Eof) | Err(_) => break,
                                _ => {}
                            }
                        }
                        if shared {
                            if let Ok(shared_text) = shared_strings(path, text.trim().parse::<usize>().unwrap_or(usize::MAX)) {
                                current.push_str(&shared_text);
                            }
                        } else {
                            current.push_str(&text);
                        }
                    }
                    _ => {}
                },
                Ok(Event::End(e)) => match e.local_name().as_ref() {
                    b"row" => {
                        if row_cells.iter().any(|c| !c.trim().is_empty()) {
                            result.push_str(&row_cells.join(" | "));
                            result.push('\n');
                        }
                    }
                    b"c" => {
                        row_cells.push(current.trim().to_string());
                        shared = false;
                        current = String::new();
                    }
                    _ => {}
                },
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
    }
    Ok(result.trim().to_string())
}

fn shared_strings(path: &str, index: usize) -> Result<String, String> {
    let xml = read_zip_entry(path, "xl/sharedStrings.xml").map_err(|e| e.to_string())?;
    let xml = String::from_utf8_lossy(&xml).to_string();
    let mut reader = Reader::from_str(&xml);
    let mut current = 0usize;
    let mut in_si = false;
    let mut capture = false;
    let mut text = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) if e.local_name().as_ref() == b"si" => in_si = true,
            Ok(Event::End(e)) if e.local_name().as_ref() == b"si" => {
                if current == index {
                    return Ok(text);
                }
                current += 1;
                text = String::new();
                in_si = false;
            }
            Ok(Event::Start(e)) if in_si && e.local_name().as_ref() == b"t" => capture = true,
            Ok(Event::End(e)) if in_si && e.local_name().as_ref() == b"t" => capture = false,
            Ok(Event::Text(t)) if in_si && capture => {
                text.push_str(&t.unescape().unwrap_or_default());
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    Ok(String::new())
}

fn pptx_text(path: &str) -> Result<String, String> {
    let mut result = String::new();
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut names: Vec<String> = Vec::new();
    for i in 0..zip.len() {
        if let Ok(e) = zip.by_index(i) {
            let name = e.name().to_string();
            if name.starts_with("ppt/slides/slide") && name.ends_with(".xml") {
                names.push(name);
            }
        }
    }
    names.sort_by_key(|n| n.split("slide").nth(1).and_then(|s| s.trim_start_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().ok()).unwrap_or(0));
    for (index, name) in names.iter().enumerate() {
        let xml = read_zip_entry(path, name)?;
        let xml = String::from_utf8_lossy(&xml).to_string();
        result.push_str(&format!("## Слайд {}\n", index + 1));
        let mut reader = Reader::from_str(&xml);
        let mut in_text = false;
        loop {
            match reader.read_event() {
                Ok(Event::Start(e)) if e.local_name().as_ref() == b"t" => in_text = true,
                Ok(Event::End(e)) if e.local_name().as_ref() == b"t" => {
                    in_text = false;
                    result.push('\n');
                }
                Ok(Event::Text(t)) if in_text => {
                    result.push_str(&t.unescape().unwrap_or_default());
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
    }
    Ok(result.trim().to_string())
}

fn pdf_text(path: &str) -> Result<String, String> {
    let output = std::process::Command::new("pdftotext")
        .arg("-layout")
        .arg(path)
        .arg("-")
        .output()
        .map_err(|e| format!("pdftotext: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).to_string();
        return Err(format!("pdftotext: {err}"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_zip(path: &str, entries: &[(&str, &str)]) {
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for (name, content) in entries {
            zip.start_file(*name, options).unwrap();
            std::io::Write::write_all(&mut zip, content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn extracts_docx_paragraphs() {
        let path = "/tmp/walter-test-doc.docx";
        write_zip(
            path,
            &[(
                "word/document.xml",
                r#"<w:document><w:body><w:p><w:t>Первый абзац.</w:t></w:p><w:p><w:t>Второй абзац.</w:t></w:p></w:body></w:document>"#,
            )],
        );
        let text = docx_text(path).unwrap();
        assert!(text.contains("Первый абзац."));
        assert!(text.contains("Второй абзац."));
    }

    #[test]
    fn extracts_xlsx_inline_values() {
        let path = "/tmp/walter-test-sheet.xlsx";
        write_zip(
            path,
            &[(
                "xl/worksheets/sheet1.xml",
                r#"<worksheet><sheetData><row><c r="A1" t="inlineStr"><is><t>Покупка</t></is></c><c r="B1"><v>1250</v></c></row></sheetData></worksheet>"#,
            )],
        );
        let text = xlsx_text(path).unwrap();
        assert!(text.contains("Покупка"));
        assert!(text.contains("1250"));
    }

    #[test]
    fn extracts_pptx_slides() {
        let path = "/tmp/walter-test-slides.pptx";
        write_zip(
            path,
            &[(
                "ppt/slides/slide1.xml",
                r#"<p:sld><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:t>Титульный слайд</a:t></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#,
            )],
        );
        let text = pptx_text(path).unwrap();
        assert!(text.contains("Слайд 1"));
        assert!(text.contains("Титульный слайд"));
    }

    #[test]
    fn plain_text_roundtrip() {
        let path = "/tmp/walter-test-note.txt";
        std::fs::write(path, "обычная заметка\nвторая строка").unwrap();
        let text = extract_text(path).unwrap();
        assert_eq!(text, "обычная заметка\nвторая строка");
    }
}
