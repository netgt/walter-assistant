use std::rc::Rc;
use std::sync::LazyLock;

use gtk4 as gtk;
use gtk::prelude::*;

pub type LinkHandler = Rc<dyn Fn(&str)>;

#[derive(Debug, Clone, Copy)]
pub enum BubbleKind {
    User,
    Agent,
    Status,
    Step,
}

/// Автоссылки: http(s)/walter по схеме и локальные пути по известному расширению.
static LINK_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"(?i)(?:https?|walter)://[^\s<>\"']+|/(?:[^\s<>\"']+/)*[^\s<>\"']+\.(?:pdf|docx?|pptx|xlsx|txt|md|log|json|toml|yaml|yml|xml|html?|rs|py|sh|ics|png|jpe?g|webp|gif|bmp|mp4|mkv|webm|mov|apk)"#).unwrap()
});

/// Markdown-ссылки `[Label](url)`: label без вложенных скобок, url без пробелов и `)`.
/// URL берётся как есть (включая percent-encoded кириллицу и схему `walter://`).
static MARKDOWN_LINK_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"\[([^\]\[]+)\]\(([^)\s]+)\)").unwrap()
});

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn inline_format(escaped: &str) -> String {
    let inline_code = regex::Regex::new(r"`([^`]+)`").unwrap();
    let bold = regex::Regex::new(r"\*\*(.+?)\*\*").unwrap();
    let italic = regex::Regex::new(r"\*([^*]+)\*").unwrap();
    let rendered = inline_code.replace_all(escaped, "<tt>$1</tt>").to_string();
    let rendered = bold.replace_all(&rendered, "<b>$1</b>").to_string();
    italic.replace_all(&rendered, "<i>$1</i>").to_string()
}

/// Оборачивает автоссылки (http/walter/локальный путь) в `<a>`. Принимает уже
/// экранированный текст, в котором markdown-якоря спрятаны за placeholder'ами.
fn autolink(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 48);
    let mut cursor = 0usize;
    for capture in LINK_RE.find_iter(text) {
        if capture.start() > cursor {
            out.push_str(&text[cursor..capture.start()]);
        }
        let raw = capture.as_str();
        let trimmed = raw.trim_end_matches(|c| matches!(c, '.' | ',' | ';' | ':' | ')' | ']' | '}' | '…'));
        let lower = trimmed.to_ascii_lowercase();
        let href = if lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("walter://")
        {
            trimmed.to_string()
        } else {
            format!("file://{trimmed}")
        };
        // href собирается после escape_html: отменяем entity перед финальным экранированием.
        let href = href.replace("&amp;", "&");
        out.push_str(&format!(r#"<a href="{}">{}</a>"#, escape_html(&href), trimmed));
        cursor = capture.start() + trimmed.len();
        if cursor < capture.end() {
            out.push_str(&text[cursor..capture.end()]);
            cursor = capture.end();
        }
    }
    if cursor < text.len() {
        out.push_str(&text[cursor..]);
    }
    out
}

/// Ссылки собираются на сыром тексте (href без &amp;), форматирование — на экранированном.
fn render_line(line: &str) -> String {
    // Сначала форматируем всю строку: **жирный** не должен разрываться вокруг ссылки.
    let formatted = inline_format(&escape_html(line));

    // Markdown-ссылки `[Label](url)` превращаем в якоря раньше автоссылок и прячем их
    // за placeholder'ами, чтобы href не был повторно обёрнут (никаких вложенных <a>).
    let mut anchors: Vec<String> = Vec::new();
    let guarded = MARKDOWN_LINK_RE
        .replace_all(&formatted, |caps: &regex::Captures| {
            let label = &caps[1];
            let href = caps[2].replace("&amp;", "&");
            anchors.push(format!(r#"<a href="{}">{}</a>"#, escape_html(&href), label));
            // `<` исключён из символьных классов LINK_RE, поэтому placeholder не может
            // быть поглощён соседней автоссылкой.
            format!("<\u{E000}{}\u{E001}>", anchors.len() - 1)
        })
        .into_owned();

    let mut out = autolink(&guarded);
    for (i, anchor) in anchors.iter().enumerate() {
        out = out.replace(&format!("<\u{E000}{i}\u{E001}>"), anchor);
    }
    out
}

/// Лёгкий Markdown → Pango: заголовки, списки, **жирный**, *курсив*, `код`, ```блоки```.
fn markdown_to_pango(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    let mut in_fence = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            out.push_str(if in_fence { "<tt>" } else { "</tt>" });
            out.push('\n');
            continue;
        }
        if in_fence {
            out.push_str(&escape_html(line));
            out.push('\n');
            continue;
        }
        let (content, class) = if let Some(rest) = trimmed.strip_prefix("### ") {
            (rest.to_string(), "h3")
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            (rest.to_string(), "h2")
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            (rest.to_string(), "h1")
        } else if let Some(rest) = trimmed.strip_prefix("> ") {
            (format!("▍ {rest}"), "quote")
        } else if matches!(trimmed, "---" | "***" | "___") {
            ("────────────────────────".to_string(), "rule")
        } else if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            (format!("• {rest}"), "")
        } else {
            (line.to_string(), "")
        };
        let rendered = render_line(&content);
        if matches!(class, "h1" | "h2" | "h3") && !out.is_empty() {
            out.push('\n');
        }
        match class {
            "h1" => out.push_str(&format!("<span size=\"x-large\" weight=\"bold\">{rendered}</span>\n\n")),
            "h2" => out.push_str(&format!("<span size=\"large\" weight=\"bold\">{rendered}</span>\n\n")),
            "h3" => out.push_str(&format!("<span weight=\"bold\">{rendered}</span>\n\n")),
            "quote" => out.push_str(&format!("<span foreground=\"#61666B\">{rendered}</span>\n")),
            "rule" => out.push_str(&format!("<span foreground=\"#C5C9CE\">{rendered}</span>\n")),
            _ => {
                out.push_str(&rendered);
                out.push('\n');
            }
        }
    }
    out.trim_end().to_string()
}

/// Фиксированная межстрочная высота как в DSH: предотвращает наложение глифов.
pub fn set_line_height(label: &gtk::Label, pixels: i32) {
    let attributes = gtk::pango::AttrList::new();
    attributes.insert(
        gtk::pango::AttrInt::new_line_height_absolute(pixels * gtk::pango::SCALE).upcast(),
    );
    label.set_attributes(Some(&attributes));
}

/// Бабл как лейбл GTK (без добавления в контейнер): у пользователя заливка #EDF3FE
/// с радиусом 20px, у агента — чистый текст без фона, у статуса — вторичный текст.
pub fn bubble_label(kind: BubbleKind, text: &str, on_link: &LinkHandler) -> gtk::Label {
    let display: String = if text.chars().count() > 60_000 {
        let mut truncated: String = text.chars().take(60_000).collect();
        truncated.push_str("\n…сообщение сокращено по лимиту интерфейса.");
        truncated
    } else {
        text.to_string()
    };
    let label = gtk::Label::new(None);
    label.set_markup(&markdown_to_pango(&display));
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_max_width_chars(76);
    label.set_selectable(true);
    label.connect_map(|label| label.select_region(0, 0));
    set_line_height(&label, if matches!(kind, BubbleKind::Status | BubbleKind::Step) { 21 } else { 23 });
    match kind {
        BubbleKind::User => {
            label.add_css_class("chat-bubble-user");
            label.set_halign(gtk::Align::End);
            label.set_xalign(0.0);
        }
        BubbleKind::Agent => {
            label.add_css_class("chat-bubble-agent");
            label.set_halign(gtk::Align::Start);
            label.set_xalign(0.0);
        }
        BubbleKind::Status => {
            label.add_css_class("chat-bubble-status");
            label.set_halign(gtk::Align::Start);
            label.set_xalign(0.0);
            label.set_max_width_chars(90);
        }
        BubbleKind::Step => {
            label.add_css_class("chat-bubble-step");
            label.set_halign(gtk::Align::Start);
            label.set_xalign(0.0);
            label.set_max_width_chars(90);
        }
    }
    let handler = on_link.clone();
    label.connect_activate_link(move |_, uri| {
        handler(uri);
        glib::Propagation::Stop
    });
    label
}

/// Бабл как настоящий виджет GTK (лейбл добавляется в контейнер).
pub fn append_bubble(parent: &gtk::Box, kind: BubbleKind, text: &str, on_link: &LinkHandler) {
    parent.append(&bubble_label(kind, text, on_link));
}

pub fn clear(parent: &gtk::Box) {
    while let Some(child) = parent.first_child() {
        parent.remove(&child);
    }
}

fn looks_like_table_line(line: &str) -> bool {
    let trimmed = line.trim();
    !trimmed.is_empty()
        && ((trimmed.contains('|') && trimmed.chars().filter(|ch| *ch == '|').count() >= 2)
            || (trimmed.starts_with('+') && trimmed.contains('-') && trimmed.ends_with('+')))
}

pub fn is_ascii_table(block: &str) -> bool {
    let lines: Vec<_> = block.lines().filter(|line| !line.trim().is_empty()).collect();
    let borders = lines.iter().filter(|line| {
        let line = line.trim();
        line.starts_with('+') && line.contains('-') && line.ends_with('+')
    }).count();
    let pipes = lines.iter().filter(|line| line.contains('|')).count();
    (borders >= 2 && pipes >= 1) || (pipes >= 3 && lines.iter().any(|line| line.contains("---")))
}

/// Разбивает markdown на блоки: обычный текст, fenced code и ASCII tables.
/// Возвращает пары (is_code, содержимое).
pub fn markdown_blocks(text: &str) -> Vec<(bool, String)> {
    let mut blocks = Vec::new();
    let mut prose = String::new();
    let mut code = String::new();
    let mut table = String::new();
    let mut in_fence = false;

    fn flush_prose(blocks: &mut Vec<(bool, String)>, prose: &mut String) {
        if !prose.trim().is_empty() {
            blocks.push((false, std::mem::take(prose)));
        } else {
            prose.clear();
        }
    }
    fn flush_table(blocks: &mut Vec<(bool, String)>, table: &mut String, prose: &mut String) {
        if table.trim().is_empty() {
            table.clear();
            return;
        }
        if is_ascii_table(table) {
            blocks.push((true, std::mem::take(table)));
        } else {
            prose.push_str(table);
            table.clear();
        }
    }

    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            if in_fence {
                if !code.trim().is_empty() {
                    blocks.push((true, std::mem::take(&mut code)));
                }
                in_fence = false;
            } else {
                flush_prose(&mut blocks, &mut prose);
                flush_table(&mut blocks, &mut table, &mut prose);
                flush_prose(&mut blocks, &mut prose);
                in_fence = true;
            }
            continue;
        }
        if in_fence {
            code.push_str(line);
            code.push('\n');
        } else if looks_like_table_line(line) {
            flush_prose(&mut blocks, &mut prose);
            table.push_str(line);
            table.push('\n');
        } else {
            flush_table(&mut blocks, &mut table, &mut prose);
            prose.push_str(line);
            prose.push('\n');
        }
    }
    if in_fence && !code.trim().is_empty() {
        blocks.push((true, code));
    } else {
        flush_table(&mut blocks, &mut table, &mut prose);
        flush_prose(&mut blocks, &mut prose);
    }
    blocks
}

/// Рендерит сообщение в контейнер: текст — обычные баблы, код — блоки-карточки как в DSH.
pub fn append_markdown(parent: &gtk::Box, text: &str, on_link: &LinkHandler) {
    for (is_code, block) in markdown_blocks(text) {
        if is_code {
            let ascii_table = is_ascii_table(&block);
            let label = gtk::Label::new(Some(block.trim_end_matches('\n')));
            label.add_css_class("chat-code-block");
            if ascii_table {
                label.add_css_class("chat-ascii-table");
            }
            label.set_selectable(true);
            label.connect_map(|label| label.select_region(0, 0));
            set_line_height(&label, 19);
            label.set_wrap(!ascii_table);
            label.set_wrap_mode(gtk::pango::WrapMode::Char);
            label.set_xalign(0.0);
            label.set_halign(gtk::Align::Start);
            if ascii_table {
                // Широкая таблица прокручивается внутри сообщения и не задаёт
                // минимальную ширину всей ленты/панели чата.
                let scroll = gtk::ScrolledWindow::builder()
                    .child(&label)
                    .hscrollbar_policy(gtk::PolicyType::Automatic)
                    .vscrollbar_policy(gtk::PolicyType::Never)
                    .build();
                scroll.set_propagate_natural_width(false);
                scroll.set_min_content_width(0);
                scroll.set_size_request(0, -1);
                scroll.set_hexpand(true);
                scroll.add_css_class("chat-code-scroll");
                parent.append(&scroll);
            } else {
                parent.append(&label);
            }
        } else if !block.trim().is_empty() {
            append_bubble(parent, BubbleKind::Agent, block.trim_end(), on_link);
        }
    }
}

/// Маленькая подпись времени под сообщением/шагом.
pub fn append_time_caption(parent: &gtk::Box, text: &str) {
    let label = gtk::Label::new(Some(text));
    label.add_css_class("step-time");
    label.set_xalign(0.0);
    label.set_halign(gtk::Align::Start);
    parent.append(&label);
}

/// Есть ли иконка в теме текущего дисплея.
pub fn icon_available(name: &str) -> bool {
    gtk::gdk::Display::default()
        .map(|display| gtk::IconTheme::for_display(&display).has_icon(name))
        .unwrap_or(false)
}

/// Маленькая кнопка-действие (`button.step-action`) с symbolic-иконкой DSH;
/// если иконки нет в теме — текстовый fallback.
pub fn set_icon_or_fallback(button: &gtk::Button, icon_name: &str, fallback: &str) {
    button.add_css_class("step-action");
    if icon_available(icon_name) {
        let image = gtk::Image::from_icon_name(icon_name);
        image.set_pixel_size(16);
        button.set_child(Some(&image));
    } else {
        button.set_label(fallback);
    }
}

pub fn scroll_to_bottom(adjustment: &gtk::Adjustment) {
    glib::idle_add_local_once({
        let adjustment = adjustment.clone();
        move || {
            adjustment.set_value((adjustment.upper() - adjustment.page_size()).max(0.0));
            // GtkLabel/Pango может увеличить upper после первого layout.
            glib::timeout_add_local_once(std::time::Duration::from_millis(40), move || {
                adjustment.set_value((adjustment.upper() - adjustment.page_size()).max(0.0));
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{is_ascii_table, markdown_blocks, markdown_to_pango};

    #[test]
    fn markdown_headings_bold_and_lists() {
        let rendered = markdown_to_pango("## Заголовок\n- пункт\n**жирный** и *курсив*");
        assert!(rendered.contains("<span size=\"large\" weight=\"bold\">Заголовок</span>"));
        assert!(rendered.contains("• пункт"));
        assert!(rendered.contains("<b>жирный</b>"));
        assert!(rendered.contains("<i>курсив</i>"));
    }

    #[test]
    fn markdown_code_fences_and_inline_code() {
        let rendered = markdown_to_pango("```\necho ok\n```\nзапусти `ls`");
        assert!(rendered.contains("<tt>"));
        assert!(rendered.contains("echo ok"));
        assert!(rendered.contains("<tt>ls</tt>"));
    }

    #[test]
    fn links_keep_raw_href_and_format_text() {
        let rendered = markdown_to_pango("Файл /tmp/a&b.docx и **текст**");
        assert!(rendered.contains(r#"<a href="file:///tmp/a&amp;b.docx">/tmp/a&amp;b.docx</a>"#));
        assert!(rendered.contains("<b>текст</b>"));
    }

    #[test]
    fn bold_survives_link_wrapping() {
        let rendered = markdown_to_pango("Скрипт **/tmp/test.sh** создан");
        assert!(rendered.contains("<b><a href=\"file:///tmp/test.sh\">/tmp/test.sh</a></b>"));
    }

    #[test]
    fn markdown_link_renders_label_and_keeps_walter_href() {
        let rendered = markdown_to_pango("[System Management](walter://conversation/system-management)");
        assert!(rendered.contains(r#"<a href="walter://conversation/system-management">System Management</a>"#));
        assert!(!rendered.contains("file://"));
        assert!(!rendered.contains("http"));
    }

    #[test]
    fn markdown_link_cyrillic_percent_encoded_url() {
        let rendered = markdown_to_pango(
            "[Система](walter://conversation/%D0%A1%D0%B8%D1%81%D1%82%D0%B5%D0%BC%D0%B0)",
        );
        assert!(rendered
            .contains(r#"<a href="walter://conversation/%D0%A1%D0%B8%D1%81%D1%82%D0%B5%D0%BC%D0%B0">Система</a>"#));
        assert!(!rendered.contains("file://"));
        assert!(!rendered.contains("http://"));
    }

    #[test]
    fn markdown_link_in_list() {
        let rendered = markdown_to_pango("- [Home](walter://conversation/Home)");
        assert!(rendered.contains(r#"• <a href="walter://conversation/Home">Home</a>"#));
        assert!(!rendered.contains("file://"));
    }

    #[test]
    fn raw_walter_link_is_not_prefixed_with_file() {
        let rendered = markdown_to_pango("Открой walter://conversation/Home сейчас");
        assert!(rendered.contains(r#"<a href="walter://conversation/Home">walter://conversation/Home</a>"#));
        assert!(!rendered.contains("file://walter"));
    }

    #[test]
    fn markdown_blocks_split_code_from_text() {
        let blocks = markdown_blocks("Вступление\n```rust\nfn main() {}\n```\nИтог");
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0], (false, "Вступление\n".to_string()));
        assert_eq!(blocks[1], (true, "fn main() {}\n".to_string()));
        assert_eq!(blocks[2], (false, "Итог\n".to_string()));
    }

    #[test]
    fn markdown_blocks_code_only() {
        let blocks = markdown_blocks("```\necho ok\n```");
        assert_eq!(blocks, vec![(true, "echo ok\n".to_string())]);
    }

    #[test]
    fn markdown_blocks_strip_language_tag() {
        let blocks = markdown_blocks("```bash\necho ok\n```");
        assert_eq!(blocks, vec![(true, "echo ok\n".to_string())]);
    }

    #[test]
    fn markdown_blocks_unclosed_fence_is_code() {
        let blocks = markdown_blocks("```\nfn main() {}\n");
        assert_eq!(blocks, vec![(true, "fn main() {}\n".to_string())]);
    }

    #[test]
    fn ascii_table_becomes_monospace_code_block() {
        let text = "До\n+------+-----+\n| Name | Age |\n+------+-----+\n| Ann  | 42  |\n+------+-----+\nПосле";
        let blocks = markdown_blocks(text);
        assert_eq!(blocks.len(), 3);
        assert!(blocks[1].0);
        assert!(is_ascii_table(&blocks[1].1));
        assert_eq!(blocks[0].1, "До\n");
        assert_eq!(blocks[2].1, "После\n");
    }
}
