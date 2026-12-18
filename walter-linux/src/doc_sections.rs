use std::cmp::max;

#[derive(Debug, Clone)]
pub struct DocSection {
    pub id: String,
    pub title: String,
    pub text: String,
    pub page_start: Option<u32>,
    pub page_end: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DiffKind {
    Changed,
    Added,
    Removed,
    Moved,
    Unchanged,
}

#[derive(Debug, Clone)]
pub struct SectionDiff {
    pub kind: DiffKind,
    pub title: String,
    pub old_section: Option<DocSection>,
    pub new_section: Option<DocSection>,
    pub lines: Vec<(bool, String)>,
}

pub fn split_sections(text: &str, max_section_chars: usize) -> Vec<DocSection> {
    let mut sections: Vec<(String, Vec<String>, Option<u32>, Option<u32>)> = Vec::new();
    let mut current: (String, Vec<String>, Option<u32>, Option<u32>) = (String::from("Начало документа"), Vec::new(), None, None);
    let mut page: Option<u32> = None;

    fn is_heading(line: &str) -> bool {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return false;
        }
        if trimmed.starts_with('#') && trimmed[1..].starts_with(char::is_whitespace) {
            return true;
        }
        let lower = trimmed.to_lowercase();
        let named = ["глава", "раздел", "статья", "часть", "приложение"];
        for prefix in named {
            if lower.starts_with(&format!("{prefix} ")) {
                return true;
            }
        }
        let chars: Vec<char> = trimmed.chars().collect();
        if chars.first().map(|c| c.is_ascii_digit()).unwrap_or(false) {
            let mut i = 0;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            if i < chars.len() && (chars[i] == ')' || chars[i] == '.' || chars[i].is_whitespace()) && i < 140 {
                return true;
            }
        }
        false
    }

    let flush = |current: &mut (String, Vec<String>, Option<u32>, Option<u32>), sections: &mut Vec<_>| {
        if !current.1.iter().all(|l| l.trim().is_empty()) {
            sections.push(current.clone());
        }
        *current = (String::from("Начало документа"), Vec::new(), None, None);
    };

    for line in text.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        let trimmed = line.trim();
        if let Some(cap) = page_marker(trimmed) {
            page = Some(cap);
            continue;
        }
        if is_heading(trimmed) {
            flush(&mut current, &mut sections);
            current = (clean_heading(trimmed), vec![line.to_string()], page, page);
        } else {
            if current.1.is_empty() && !trimmed.is_empty() {
                current.2 = current.2.or(page);
            }
            current.1.push(line.to_string());
            if !trimmed.is_empty() {
                current.3 = page;
            }
        }
    }
    flush(&mut current, &mut sections);

    let mut out = Vec::new();
    for (title, lines, start, end) in sections {
        let full = lines.join("\n").trim().to_string();
        let chunks = chunk_text(&full, max_section_chars);
        for (i, chunk) in chunks.into_iter().enumerate() {
            let title = if i == 0 { title.clone() } else { format!("{title} · часть {}", i + 1) };
            out.push(DocSection { id: String::new(), title, text: chunk, page_start: start, page_end: end });
        }
    }
    for (i, section) in out.iter_mut().enumerate() {
        section.id = format!("S{}", i + 1);
    }
    out
}

fn page_marker(line: &str) -> Option<u32> {
    let lower = line.to_lowercase();
    let rest = lower.strip_prefix("## ").or_else(|| lower.strip_prefix("# "))?;
    let number = rest.strip_prefix("страница ")?.trim();
    number.parse::<u32>().ok()
}

fn clean_heading(line: &str) -> String {
    let mut out = line.trim().to_string();
    while out.starts_with('#') {
        out.remove(0);
    }
    out.trim().trim_end_matches('#').trim().chars().take(140).collect()
}

fn chunk_text(text: &str, max_chars: usize) -> Vec<String> {
    if text.chars().count() <= max_chars {
        return vec![text.to_string()];
    }
    let mut out = Vec::new();
    for paragraph in text.split("\n\n") {
        if paragraph.chars().count() > max_chars {
            let mut rest = paragraph;
            while rest.chars().count() > max_chars {
                let mut cut = max_chars;
                if let Some(pos) = rest[..cut].rfind('\n') {
                    if pos > max_chars / 2 {
                        cut = pos;
                    }
                }
                out.push(rest[..cut].trim().to_string());
                rest = &rest[cut..];
                rest = rest.trim_start();
            }
            if !rest.is_empty() {
                out.push(rest.trim().to_string());
            }
        } else {
            if let Some(last) = out.last_mut() {
                if last.chars().count() + 2 + paragraph.chars().count() <= max_chars {
                    last.push_str("\n\n");
                    last.push_str(paragraph);
                    continue;
                }
            }
            out.push(paragraph.to_string());
        }
    }
    if out.is_empty() {
        out.push(text.chars().take(max_chars).collect());
    }
    out
}

pub fn locate(sections: &[DocSection], query: &str) -> Vec<DocSection> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    if let Some(rest) = q.strip_prefix('S').or_else(|| q.strip_prefix('s')) {
        if let Ok(index) = rest.parse::<usize>() {
            return sections.get(index.saturating_sub(1)).cloned().into_iter().collect();
        }
    }
    if let Ok(number) = q.parse::<usize>() {
        return sections.get(number.saturating_sub(1)).cloned().into_iter().collect();
    }
    sections.iter().filter(|s| s.title.to_lowercase().contains(&q.to_lowercase())).cloned().collect()
}

pub fn index_text(path: &str, sections: &[DocSection], total_chars: usize) -> String {
    let mut out = format!("СЕКЦИИ ДОКУМЕНТА {path}\nСекций: {}, символов: {total_chars}\n", sections.len());
    for s in sections {
        out.push_str(&format!("{} | {}", s.id, s.title));
        if let Some(start) = s.page_start {
            out.push_str(&format!(" | стр. {start}"));
            if let Some(end) = s.page_end {
                if end != start {
                    out.push_str(&format!("–{end}"));
                }
            }
        }
        out.push_str(&format!(" | {} знаков", s.text.chars().count()));
        let preview: String = s.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(180).collect();
        if !preview.is_empty() {
            out.push_str(&format!(" | {preview}"));
        }
        out.push('\n');
    }
    out.push_str("Для содержимого секции вызови doc_sections с query=S1, S2 и т.д.");
    out
}

pub fn compare_documents(old_text: &str, new_text: &str) -> (Vec<SectionDiff>, usize, usize, usize) {
    let old_sections = split_sections(old_text, 12_000);
    let new_sections = split_sections(new_text, 12_000);
    let mut pairs: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    let mut old_by_title: std::collections::HashMap<String, Vec<usize>> = std::collections::HashMap::new();
    for (i, s) in old_sections.iter().enumerate() {
        old_by_title.entry(title_key(&s.title)).or_default().push(i);
    }
    let mut used_new = std::collections::HashSet::new();
    for (ni, s) in new_sections.iter().enumerate() {
        if let Some(list) = old_by_title.get_mut(&title_key(&s.title)) {
            if let Some(oi) = list.pop() {
                pairs.insert(oi, ni);
                used_new.insert(ni);
            }
        }
    }
    let mut candidates = Vec::new();
    for (oi, s_old) in old_sections.iter().enumerate() {
        if pairs.contains_key(&oi) {
            continue;
        }
        for (ni, s_new) in new_sections.iter().enumerate() {
            if used_new.contains(&ni) {
                continue;
            }
            let score = similarity(&s_old.text, &s_new.text);
            if score >= 0.45 {
                candidates.push((score, oi, ni));
            }
        }
    }
    candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    for (_, oi, ni) in candidates {
        if !pairs.contains_key(&oi) && !used_new.contains(&ni) {
            pairs.insert(oi, ni);
            used_new.insert(ni);
        }
    }

    let mut changes = Vec::new();
    let mut unchanged = 0;
    for (oi, s_old) in old_sections.iter().enumerate() {
        match pairs.get(&oi) {
            None => changes.push(SectionDiff {
                kind: DiffKind::Removed,
                title: s_old.title.clone(),
                old_section: Some(s_old.clone()),
                new_section: None,
                lines: Vec::new(),
            }),
            Some(&ni) => {
                let s_new = &new_sections[ni];
                let same = normalize(&s_old.text) == normalize(&s_new.text);
                if same {
                    if oi == ni {
                        unchanged += 1;
                    } else {
                        changes.push(SectionDiff {
                            kind: DiffKind::Moved,
                            title: s_new.title.clone(),
                            old_section: Some(s_old.clone()),
                            new_section: Some(s_new.clone()),
                            lines: Vec::new(),
                        });
                    }
                } else {
                    changes.push(SectionDiff {
                        kind: DiffKind::Changed,
                        title: s_new.title.clone(),
                        old_section: Some(s_old.clone()),
                        new_section: Some(s_new.clone()),
                        lines: line_diff(&s_old.text, &s_new.text),
                    });
                }
            }
        }
    }
    for (ni, s_new) in new_sections.iter().enumerate() {
        if !used_new.contains(&ni) {
            changes.push(SectionDiff {
                kind: DiffKind::Added,
                title: s_new.title.clone(),
                old_section: None,
                new_section: Some(s_new.clone()),
                lines: Vec::new(),
            });
        }
    }
    (changes, unchanged, old_sections.len(), new_sections.len())
}

pub fn format_diff(changes: &[SectionDiff], unchanged: usize, old_count: usize, new_count: usize) -> String {
    let mut changed = 0;
    let mut added = 0;
    let mut removed = 0;
    let mut moved = 0;
    for c in changes {
        match c.kind {
            DiffKind::Changed => changed += 1,
            DiffKind::Added => added += 1,
            DiffKind::Removed => removed += 1,
            DiffKind::Moved => moved += 1,
            DiffKind::Unchanged => {}
        }
    }
    let mut out = format!(
        "СТРУКТУРНЫЙ DIFF ДОКУМЕНТОВ\nСекций: старого={old_count}, нового={new_count}; изменено={changed}, добавлено={added}, удалено={removed}, перемещено={moved}, без изменений={unchanged}\n"
    );
    if changes.is_empty() {
        out.push_str("Изменений не найдено.\n");
        return out;
    }
    for change in changes {
        match change.kind {
            DiffKind::Changed => {
                out.push_str(&format!("\n## ИЗМЕНЕНО | {} | {} → {}\n", change.title, change.old_section.as_ref().map(|s| s.id.as_str()).unwrap_or("—"), change.new_section.as_ref().map(|s| s.id.as_str()).unwrap_or("—")));
                if change.lines.is_empty() {
                    out.push_str(&format!("БЫЛО:\n{}\nСТАЛО:\n{}\n", truncate(&change.old_section.as_ref().map(|s| s.text.as_str()).unwrap_or(""), 2000), truncate(&change.new_section.as_ref().map(|s| s.text.as_str()).unwrap_or(""), 2000)));
                } else {
                    for (added_line, line) in change.lines.iter().take(120) {
                        out.push_str(if *added_line { "+ " } else { "- " });
                        out.push_str(line);
                        out.push('\n');
                    }
                    if change.lines.len() > 120 {
                        out.push_str(&format!("…ещё {} изменений строк\n", change.lines.len() - 120));
                    }
                }
            }
            DiffKind::Added => {
                out.push_str(&format!("\n## ДОБАВЛЕНО | {} | {}\n", change.title, truncate(&change.new_section.as_ref().map(|s| s.text.as_str()).unwrap_or(""), 4000)));
            }
            DiffKind::Removed => {
                out.push_str(&format!("\n## УДАЛЕНО | {} | {}\n", change.title, truncate(&change.old_section.as_ref().map(|s| s.text.as_str()).unwrap_or(""), 4000)));
            }
            DiffKind::Moved => {
                out.push_str(&format!("\n## ПЕРЕМЕЩЕНО | {}\nСодержимое совпадает; изменилось положение секции.\n", change.title));
            }
            DiffKind::Unchanged => {}
        }
    }
    out
}

fn title_key(title: &str) -> String {
    let mut t = title.to_lowercase();
    if let Some(pos) = t.find(" · часть") {
        t.truncate(pos);
    }
    t.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ')' || c == '(' || c.is_whitespace())
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .trim()
        .to_string()
}

fn normalize(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn tokens(text: &str) -> std::collections::HashSet<String> {
    normalize(text)
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2)
        .map(str::to_string)
        .collect()
}

fn similarity(a: &str, b: &str) -> f64 {
    let ta = tokens(a);
    let tb = tokens(b);
    if ta.is_empty() && tb.is_empty() {
        return 1.0;
    }
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    let inter = ta.intersection(&tb).count();
    inter as f64 / max(ta.len(), tb.len()) as f64
}

fn line_diff(old_text: &str, new_text: &str) -> Vec<(bool, String)> {
    let a: Vec<&str> = old_text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let b: Vec<&str> = new_text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if a.len() > 220 || b.len() > 220 {
        return Vec::new();
    }
    let mut dp = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            dp[i][j] = if a[i] == b[j] { dp[i + 1][j + 1] + 1 } else { max(dp[i + 1][j], dp[i][j + 1]) };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            i += 1;
            j += 1;
        } else if j < b.len() && (i == a.len() || dp[i][j + 1] >= dp[i + 1][j]) {
            out.push((true, b[j].to_string()));
            j += 1;
        } else {
            out.push((false, a[i].to_string()));
            i += 1;
        }
    }
    out
}

fn truncate(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_by_headings_and_pages() {
        let text = "Вводная часть.\n## Страница 1\n1. Общие положения\nПервый пункт.\n## Страница 2\n2. Оплата\nСтоимость указана в договоре.";
        let sections = split_sections(text, 12_000);
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[1].title, "1. Общие положения");
        assert_eq!(sections[1].page_start, Some(1));
        assert_eq!(sections[2].page_start, Some(2));
    }

    #[test]
    fn long_section_splits_without_losing_text() {
        let text = format!("1. Большой раздел\n{}", "Абзац с текстом. ".repeat(100));
        let sections = split_sections(&text, 120);
        assert!(sections.len() > 1);
        assert!(sections[1].title.contains("часть 2"));
        let restored: String = sections.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ");
        assert!(restored.contains("Абзац с текстом."));
    }

    #[test]
    fn locate_by_id_number_and_title() {
        let sections = split_sections("1. Первая\nТекст\n2. Вторая\nДругой текст", 12_000);
        assert_eq!(locate(&sections, "S1")[0].id, "S1");
        assert_eq!(locate(&sections, "2")[0].id, "S2");
        assert_eq!(locate(&sections, "втор")[0].id, "S2");
    }

    #[test]
    fn diff_detects_changed_added_removed() {
        let old_text = "1. Общие\nОдинаковый текст.\n2. Оплата\nСтоимость указана в договоре.\n3. Удалённый\nЭтого больше нет.";
        let new_text = "1. Общие\nОдинаковый текст.\n2. Оплата\nСтоимость уточняется в договоре.\n4. Новый\nДобавленное условие.";
        let (changes, unchanged, _, _) = compare_documents(old_text, new_text);
        assert!(changes.iter().any(|c| c.kind == DiffKind::Changed));
        assert!(changes.iter().any(|c| c.kind == DiffKind::Added));
        assert!(changes.iter().any(|c| c.kind == DiffKind::Removed));
        assert_eq!(unchanged, 1);
    }

    #[test]
    fn diff_detects_moved_section() {
        let old_text = "1. Первая\nА\n2. Вторая\nБ";
        let new_text = "2. Вторая\nБ\n1. Первая\nА";
        let (changes, _, _, _) = compare_documents(old_text, new_text);
        assert!(changes.iter().any(|c| c.kind == DiffKind::Moved));
        assert!(!changes.iter().any(|c| c.kind == DiffKind::Changed));
    }
}
