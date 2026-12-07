use std::path::Path;

use crate::config::MailAccount;
use mailparse::MailHeaderMap;

/// Заголовки, UID и безопасный превью одного письма в списке.
#[derive(Debug, Clone)]
pub struct MailHead {
    pub uid: u32,
    pub from: String,
    pub subject: String,
    pub date: String,
    pub seen: bool,
    /// Первые ~2000 байт тела письма без HTML-разметки, схлопнутые в одну строку, ≤500 символов.
    pub preview: String,
}

fn decode_header(raw: &str) -> String {
    // RFC 2047: =?UTF-8?B?...?= и =?UTF-8?Q?...?=
    let mut out = raw.to_string();
    let mut changed = true;
    while changed {
        changed = false;
        let Some(start) = out.find("=?") else { break };
        let Some(end_rel) = out[start + 2..].find("?=") else { break };
        let end = start + 2 + end_rel + 2;
        let token = &out[start..end];
        let parts: Vec<&str> = token.trim_start_matches("=?").trim_end_matches("?=").split('?').collect();
        if parts.len() == 3 {
            if let Ok(bytes) = base64_decode(parts[2]) {
                if let Ok(text) = String::from_utf8(bytes) {
                    out.replace_range(start..end, &text);
                    changed = true;
                }
            }
        } else {
            break;
        }
    }
    out
}

fn base64_decode(raw: &str) -> Result<Vec<u8>, ()> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(raw).map_err(|_| ())
}

/// Список писем папки: UID, от кого, тема, дата, прочитано, безопасное превью.
pub fn list(account: &MailAccount, folder: &str, limit: u32) -> Result<Vec<MailHead>, String> {
    let client = connect(account)?;
    let mut session = client
        .login(&account.user, &account.pass)
        .map_err(|(e, _)| format!("IMAP login: {e}"))?;
    let mailbox = session.select(folder).map_err(|e| format!("IMAP select {folder}: {e}"))?;
    let count = mailbox.exists;
    if count == 0 {
        return Ok(Vec::new());
    }
    let from_seq = count.saturating_sub(limit) + 1;
    // Берём начало RFC822 целиком: так mailparse получает MIME headers и может
    // корректно разобрать multipart/alternative и quoted-printable/base64.
    let fetched = session
        .fetch(format!("{from_seq}:{count}"), "(UID FLAGS ENVELOPE BODY.PEEK[]<0.12000>)")
        .map_err(|e| format!("IMAP fetch: {e}"))?;
    let mut heads = Vec::new();
    for message in fetched.iter() {
        let uid = message.uid.unwrap_or(0);
        let envelope = message.envelope();
        let from = envelope
            .and_then(|e| e.from.as_ref())
            .and_then(|list| list.first())
            .map(|addr| {
                let name = String::from_utf8_lossy(addr.name.as_deref().unwrap_or(b""));
                let mailbox = String::from_utf8_lossy(addr.mailbox.as_deref().unwrap_or(b""));
                format!("{name} <{mailbox}>").trim().to_string()
            })
            .unwrap_or_default();
        let subject = decode_header(&String::from_utf8_lossy(envelope.and_then(|e| e.subject.as_deref()).unwrap_or(b"")));
        let date = envelope
            .and_then(|e| e.date.as_deref())
            .map(|d| String::from_utf8_lossy(d).to_string())
            .unwrap_or_default();
        let seen = message.flags().iter().any(|f| f.to_string() == "\\Seen");
        let preview = message.body().map(preview_from_raw_message).unwrap_or_default();
        heads.push(MailHead { uid, from, subject, date, seen, preview });
    }
    session.logout().ok();
    Ok(heads)
}

/// Полное письмо по UID: заголовки + текст.
pub fn read_by_uid(account: &MailAccount, folder: &str, uid: u32) -> Result<String, String> {
    let client = connect(account)?;
    let mut session = client
        .login(&account.user, &account.pass)
        .map_err(|(e, _)| format!("IMAP login: {e}"))?;
    session.select(folder).map_err(|e| format!("IMAP select {folder}: {e}"))?;
    let fetched = session
        .uid_fetch(format!("{uid}"), "(RFC822)")
        .map_err(|e| format!("IMAP uid_fetch: {e}"))?;
    let Some(message) = fetched.iter().find(|m| m.uid == Some(uid)) else {
        return Err(format!("Письмо UID {uid} не найдено в {folder}."));
    };
    let raw = message.body().ok_or("пустое тело письма")?;
    let parsed = mailparse::parse_mail(raw).map_err(|e| e.to_string())?;
    let headers = parsed.get_headers();
    let subject = headers
        .get_first_value("Subject")
        .map(|s| decode_header(&s))
        .unwrap_or_default();
    let from = headers
        .get_first_value("From")
        .map(|s| decode_header(&s))
        .unwrap_or_default();
    let to = headers
        .get_first_value("To")
        .map(|s| decode_header(&s))
        .unwrap_or_default();
    let date = headers.get_first_value("Date").unwrap_or_default();
    let body = body_text(&parsed);
    session.logout().ok();
    Ok(format!(
        "ПИСЬМО UID={uid} (папка {folder})\nОт: {from}\nКому: {to}\nТема: {subject}\nДата: {date}\n\n{}",
        cap(&body, 60_000)
    ))
}

fn preview_from_raw_message(raw: &[u8]) -> String {
    mailparse::parse_mail(raw)
        .ok()
        .map(|parsed| clean_preview(&body_text(&parsed)))
        .unwrap_or_default()
}

fn body_text(parsed: &mailparse::ParsedMail) -> String {
    let mut text = String::new();
    let mut html = String::new();
    collect_parts(parsed, &mut text, &mut html);
    if !text.trim().is_empty() {
        text.trim().to_string()
    } else if !html.is_empty() {
        strip_tags(&html)
    } else {
        "(письмо без текстовой части)".to_string()
    }
}

fn collect_parts(part: &mailparse::ParsedMail, text: &mut String, html: &mut String) {
    if part.subparts.is_empty() {
        let ctype = part.ctype.mimetype.to_lowercase();
        let Ok(body) = part.get_body() else { return };
        match ctype.as_str() {
            "text/plain" => text.push_str(&body),
            "text/html" => html.push_str(&body),
            _ => {}
        }
        return;
    }
    for sub in &part.subparts {
        collect_parts(sub, text, html);
    }
}

/// Отправка письма (STARTTLS). Требует подтверждения на уровне инструмента.
pub fn send(account: &MailAccount, to: &str, subject: &str, body: &str) -> Result<(), String> {
    use lettre::message::header::ContentType;
    use lettre::transport::smtp::authentication::Credentials;
    use lettre::{Message, SmtpTransport, Transport};
    let from = if account.user.contains('@') {
        account.user.clone()
    } else {
        format!("{}@{}", account.user, account.imap_host.trim_start_matches("imap."))
    };
    let email = Message::builder()
        .from(from.parse::<lettre::message::Mailbox>().map_err(|e| e.to_string())?)
        .to(to.parse::<lettre::message::Mailbox>().map_err(|e| e.to_string())?)
        .subject(subject)
        .header(ContentType::TEXT_PLAIN)
        .body(body.to_string())
        .map_err(|e| e.to_string())?;
    let smtp_host = account.smtp_host.clone();
    let creds = Credentials::new(account.user.clone(), account.pass.clone());
    let transport = SmtpTransport::relay(&smtp_host)
        .map_err(|e| e.to_string())?
        .port(account.smtp_port)
        .credentials(creds)
        .build();
    transport.send(&email).map_err(|e| e.to_string())?;
    Ok(())
}

fn connect(account: &MailAccount) -> Result<imap::Client<Box<dyn imap::ImapConnection>>, String> {
    let client = imap::ClientBuilder::new(&account.imap_host, account.imap_port)
        .mode(imap::ConnectionMode::AutoTls)
        .tls_kind(imap::TlsKind::Rust)
        .connect()
        .map_err(|e| format!("IMAP connect {}:{}: {}", account.imap_host, account.imap_port, e))?;
    Ok(client)
}

pub fn strip_tags(html: &str) -> String {
    let script = regex::Regex::new(r"(?is)<script[^>]*>.*?</script>").unwrap();
    let style = regex::Regex::new(r"(?is)<style[^>]*>.*?</style>").unwrap();
    let without_script = script.replace_all(html, " ");
    let cleaned = style.replace_all(&without_script, " ");
    let mut out = String::with_capacity(cleaned.len());
    let mut in_tag = false;
    for ch in cleaned.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&amp;", "&").replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn cap(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.push_str("\n…сокращено по лимиту.");
    }
    out
}

/// Безопасное превью тела письма: снимает HTML-разметку, схлопывает пробелы и
/// обрезает до `max` символов. Исходник уже ограничен BODY.PEEK[TEXT]<0.2000>.
fn clean_preview(raw: &str) -> String {
    let lower = raw.to_lowercase();
    let looks_html = lower.contains("<html")
        || lower.contains("<body")
        || lower.contains("<div")
        || lower.contains("<p")
        || lower.contains("<br");
    let text = if looks_html { strip_tags(raw) } else { raw.to_string() };
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(500).collect()
}

/// Чтение почты из стандартных файлов (mbox-подобные не поддерживаются; заглушка для тестов конфигурации).
pub fn accounts_from_config(raw: &str) -> Vec<MailAccount> {
    serde_json::from_str(raw).unwrap_or_default()
}

pub fn default_folder() -> String {
    "INBOX".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base64_subject() {
        let encoded = "=?UTF-8?B?0J/RgNC40LLQtdGC?=";
        assert_eq!(decode_header(encoded), "Привет");
    }

    #[test]
    fn decodes_plain_and_encoded_mixed() {
        let raw = "Письмо =?UTF-8?B?0J/RgNC40LLQtdGC?=";
        assert_eq!(decode_header(raw), "Письмо Привет");
    }

    #[test]
    fn strips_html_body() {
        let html = "<p>Привет&nbsp;<b>мир</b>!</p><script>bad()</script>";
        let text = strip_tags(html);
        assert!(text.contains("Привет мир"));
        assert!(!text.contains("bad()"));
    }

    #[test]
    fn accounts_parse_json() {
        let raw = r#"[{"label":"y","imap_host":"imap.yandex.ru","imap_port":993,"smtp_host":"smtp.yandex.ru","smtp_port":465,"user":"u","pass":"p"}]"#;
        let accounts = accounts_from_config(raw);
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].imap_host, "imap.yandex.ru");
        assert_eq!(accounts[0].smtp_port, 465);
    }

    #[test]
    fn default_folder_is_inbox() {
        assert_eq!(default_folder(), "INBOX");
    }

    #[test]
    fn extracts_text_plain_from_mime() {
        let raw = "From: a@b.ru\r\nSubject: t\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nПривет мир\r\n".as_bytes();
        let parsed = mailparse::parse_mail(raw).unwrap();
        assert_eq!(body_text(&parsed), "Привет мир");
    }

    #[test]
    fn prefers_text_over_html() {
        let raw = b"Content-Type: multipart/alternative; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nplain body\r\n--x\r\nContent-Type: text/html\r\n\r\n<b>html</b>\r\n--x--\r\n";
        let parsed = mailparse::parse_mail(raw).unwrap();
        assert_eq!(body_text(&parsed), "plain body");
    }

    #[test]
    fn preview_decodes_multipart_quoted_printable_without_mime_noise() {
        let raw = b"From: test@example.com\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=fixture\r\n\r\n--fixture\r\nContent-Type: text/html; charset=UTF-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n<html><style>bad{color:red}</style><p>=D0=9F=D1=80=D0=B8=D0=B2=D0=B5=D1=82</p></html>\r\n--fixture--\r\n";
        let preview = preview_from_raw_message(raw);
        assert!(preview.contains("Привет"), "{preview}");
        assert!(!preview.contains("Content-Type"));
        assert!(!preview.contains("=D0"));
        assert!(!preview.contains("fixture"));
        assert!(!preview.contains("bad{"));
    }

    #[test]
    fn mailhead_has_preview_field() {
        let head = MailHead {
            uid: 42,
            from: "test@example.com".to_string(),
            subject: "Тема".to_string(),
            date: "1 Jan 2026".to_string(),
            seen: false,
            preview: "короткий текст письма".to_string(),
        };
        assert_eq!(head.uid, 42);
        assert_eq!(head.preview, "короткий текст письма");
    }

    #[test]
    fn preview_strips_html_and_collapses_whitespace() {
        let raw = "<html><body><p>Привет&nbsp; <b>мир</b>!</p><script>bad()</script></body></html>";
        let preview = clean_preview(raw);
        assert!(preview.contains("Привет мир"));
        assert!(!preview.contains("script"));
        assert!(!preview.contains("bad()"));
        assert!(!preview.contains('<'));
    }

    #[test]
    fn preview_caps_to_500_chars() {
        let long = "a".repeat(2000);
        let preview = clean_preview(&long);
        assert_eq!(preview.chars().count(), 500);
    }

    #[test]
    fn preview_keeps_plain_text() {
        let raw = "Обычный текст без разметки с  переносами\nи лишними пробелами.";
        let preview = clean_preview(raw);
        assert!(preview.contains("Обычный текст"));
        assert!(!preview.contains('\n'));
    }
}
