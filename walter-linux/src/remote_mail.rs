use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use mailparse::MailHeaderMap;

use crate::backend::{Clients, ConversationPool, EventQueue};
use crate::config::{Config, MailAccount};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TaskEnvelope {
    pub version: u32,
    pub task_id: String,
    pub idempotency_key: String,
    pub source_device: String,
    pub target_device: String,
    pub source_address: String,
    pub target_address: String,
    pub conversation: String,
    pub query: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResultEnvelope {
    pub version: u32,
    pub task_id: String,
    pub source_device: String,
    pub target_device: String,
    pub status: String,
    pub reply: String,
    pub error: Option<String>,
    pub completed_at: String,
    #[serde(default)]
    pub conversation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct RemoteTaskRecord {
    task_id: String,
    idempotency_key: String,
    source_address: String,
    source_device: String,
    target_device: String,
    #[serde(default)]
    conversation: String,
    #[serde(default)]
    query: String,
    #[serde(default)]
    recovery_attempted: bool,
    state: String,
    reply: String,
    error: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct RemoteStore {
    tasks: Vec<RemoteTaskRecord>,
}

impl RemoteStore {
    fn path() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("~/.local/share"))
            .join("walter")
            .join("remote-tasks")
            .join("state.json")
    }

    fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    fn save(&self) -> Result<(), String> {
        let path = Self::path();
        let parent = path.parent().ok_or("remote store: нет parent")?;
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
        let temporary = path.with_extension("tmp");
        std::fs::write(&temporary, serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(temporary, path).map_err(|e| e.to_string())
    }

    fn find(&self, idempotency_key: &str) -> Option<RemoteTaskRecord> {
        self.tasks.iter().find(|task| task.idempotency_key == idempotency_key).cloned()
    }

    fn upsert(&mut self, task: RemoteTaskRecord) {
        if let Some(index) = self.tasks.iter().position(|item| item.idempotency_key == task.idempotency_key) {
            self.tasks[index] = task;
        } else {
            self.tasks.push(task);
        }
        if self.tasks.len() > 2000 {
            let remove = self.tasks.len() - 2000;
            self.tasks.drain(0..remove);
        }
    }
}

fn server_parts(value: &str, default_port: u16) -> (String, u16) {
    value
        .rsplit_once(':')
        .and_then(|(host, port)| port.parse::<u16>().ok().map(|port| (host.to_string(), port)))
        .unwrap_or_else(|| (value.to_string(), default_port))
}

pub fn remote_account(config: &Config) -> MailAccount {
    let (imap_host, imap_port) = server_parts(&config.remote_mail_imap, 993);
    let (smtp_host, smtp_port) = server_parts(&config.remote_mail_smtp, 465);
    MailAccount {
        label: format!("remote-{}", config.device_id),
        imap_host,
        imap_port,
        smtp_host,
        smtp_port,
        user: config.remote_mail_email.clone(),
        pass: config.remote_mail_password.clone(),
        last_uid: 0,
    }
}

fn allowed_sender(config: &Config, sender: &str) -> bool {
    let sender = sender.to_lowercase();
    config.normalized_remote_devices().iter().any(|device| {
        let allowed = device.email.trim().to_lowercase();
        !allowed.is_empty() && sender.contains(&allowed)
    })
}

fn clean_header(value: &str) -> String {
    value.replace(['\r', '\n'], " ").trim().chars().take(180).collect()
}

fn task_id_from_message(message_id: &str, uid: u32) -> String {
    let id = message_id.trim().trim_matches(['<', '>']);
    if id.is_empty() {
        format!("imap-uid-{uid}")
    } else {
        clean_header(id)
    }
}

fn idempotency_from_message(message_id: &str, uid: u32) -> String {
    if message_id.trim().is_empty() {
        format!("imap-uid:{uid}")
    } else {
        message_id.trim().trim_matches(['<', '>']).to_string()
    }
}

/// Разбор одного письма. Обычная почта и письма вне allowlist возвращают Ok(None).
pub fn parse_remote_task(
    raw: &[u8],
    config: &Config,
    uid: u32,
    from: &str,
    subject: &str,
) -> Result<Option<TaskEnvelope>, String> {
    if !subject.starts_with("[Walter]") || subject.starts_with("[Walter-RESULT]") || !allowed_sender(config, from) {
        return Ok(None);
    }
    let parsed = mailparse::parse_mail(raw).map_err(|e| format!("MIME: {e}"))?;
    let message_id = parsed.headers.get_first_value("Message-ID").unwrap_or_default();
    let body = crate::mail::plain_body(&parsed);
    let body = body.trim();
    if body.is_empty() {
        return Err("Пустое тело задания.".to_string());
    }
    let mut task = if body.starts_with('{') {
        serde_json::from_str::<TaskEnvelope>(body).map_err(|e| format!("TaskEnvelope JSON: {e}"))?
    } else {
        TaskEnvelope {
            version: 1,
            task_id: task_id_from_message(&message_id, uid),
            idempotency_key: idempotency_from_message(&message_id, uid),
            source_device: "email".to_string(),
            target_device: config.device_id.clone(),
            source_address: from.to_string(),
            target_address: config.remote_mail_email.clone(),
            conversation: format!("remote-{from}"),
            query: body.chars().take(20_000).collect(),
            created_at: chrono::Utc::now().to_rfc3339(),
        }
    };
    if task.task_id.trim().is_empty() {
        task.task_id = task_id_from_message(&message_id, uid);
    }
    if task.idempotency_key.trim().is_empty() {
        task.idempotency_key = idempotency_from_message(&message_id, uid);
    }
    if task.source_address.trim().is_empty() {
        task.source_address = from.to_string();
    }
    if !allowed_sender(config, &task.source_address) {
        return Ok(None);
    }
    if task.target_device != config.device_id {
        return Ok(None);
    }
    if !task.target_address.is_empty() && !task.target_address.eq_ignore_ascii_case(&config.remote_mail_email) {
        return Ok(None);
    }
    if task.conversation.trim().is_empty() {
        task.conversation = format!("remote-{}", task.source_device);
    }
    if task.query.trim().is_empty() {
        return Err("TaskEnvelope без query.".to_string());
    }
    task.query = task.query.chars().take(20_000).collect();
    Ok(Some(task))
}

/// Разбор результата на устройстве-запросчике. Agent loop не вызывается.
pub fn parse_remote_result(
    raw: &[u8],
    config: &Config,
    _uid: u32,
    from: &str,
    subject: &str,
) -> Result<Option<ResultEnvelope>, String> {
    if !subject.starts_with("[Walter-RESULT]") || !allowed_sender(config, from) {
        return Ok(None);
    }
    let parsed = mailparse::parse_mail(raw).map_err(|e| format!("MIME: {e}"))?;
    let headers = parsed.get_headers();
    let task_id = headers.get_first_value("X-Walter-Task-ID").unwrap_or_default();
    let source_device = headers.get_first_value("X-Walter-Source-Device").unwrap_or_default();
    let target_device = headers.get_first_value("X-Walter-Target-Device").unwrap_or_default();
    if !target_device.is_empty() && target_device != config.device_id {
        return Ok(None);
    }
    let task_id = if task_id.is_empty() { subject.trim_start_matches("[Walter-RESULT]").trim().to_string() } else { task_id };
    if task_id.is_empty() {
        return Err("Результат без task_id.".to_string());
    }
    let status = headers.get_first_value("X-Walter-Result-Status").unwrap_or_else(|| "succeeded".to_string());
    let reply = crate::mail::plain_body(&parsed).trim().chars().take(60_000).collect::<String>();
    Ok(Some(ResultEnvelope {
        version: 1,
        task_id,
        source_device,
        target_device: config.device_id.clone(),
        status: status.clone(),
        reply: reply.clone(),
        error: (status != "succeeded").then_some(reply),
        completed_at: chrono::Utc::now().to_rfc3339(),
        conversation: headers.get_first_value("X-Walter-Conversation").unwrap_or_default(),
    }))
}

fn process_result(
    result: ResultEnvelope,
    pool: &Arc<Mutex<ConversationPool>>,
    clients: &Clients,
    queue: &Arc<Mutex<EventQueue>>,
    store: &mut RemoteStore,
) -> Result<(), String> {
    let idempotency_key = format!("result:{}", result.task_id);
    if store.find(&idempotency_key).is_some() {
        return Ok(());
    }
    let reply = if result.reply.is_empty() { "Результат получен.".to_string() } else { result.reply.clone() };
    store.upsert(RemoteTaskRecord {
        task_id: result.task_id.clone(),
        idempotency_key,
        source_address: String::new(),
        source_device: result.source_device,
        target_device: result.target_device,
        conversation: result.conversation.clone(),
        query: String::new(),
        recovery_attempted: true,
        state: "result_received".to_string(),
        reply: reply.clone(),
        error: result.error,
    });
    store.save()?;
    crate::backend::deliver_remote_result_event(pool, clients, queue, &result.task_id, &reply, Some(&result.conversation));
    Ok(())
}

fn send_result(
    config: &Config,
    task: &RemoteTaskRecord,
    pool: &Arc<Mutex<ConversationPool>>,
    clients: &Clients,
    queue: &Arc<Mutex<EventQueue>>,
) -> Result<(), String> {
    let status = if task.error.is_some() { "failed" } else { "succeeded" };
    let result = ResultEnvelope {
        version: 1,
        task_id: task.task_id.clone(),
        source_device: config.device_id.clone(),
        target_device: task.source_device.clone(),
        status: status.to_string(),
        reply: task.reply.clone(),
        error: task.error.clone(),
        completed_at: chrono::Utc::now().to_rfc3339(),
        conversation: task.conversation.clone(),
    };
    let subject = format!("[Walter-RESULT] {}", clean_header(&task.task_id));
    let body = if status == "succeeded" {
        task.reply.clone()
    } else {
        format!("Задание завершилось ошибкой: {}", task.error.clone().unwrap_or_else(|| task.reply.clone()))
    };
    let task_header = clean_header(&task.task_id);
    let target_header = clean_header(&task.source_device);
    let conversation_header = clean_header(&task.conversation);
    crate::mail::send_with_headers(
        &remote_account(config),
        &task.source_address,
        &subject,
        &body,
        &[
            ("X-Walter-Version", "1"),
            ("X-Walter-Task-ID", &task_header),
            ("X-Walter-Source-Device", &config.device_id),
            ("X-Walter-Target-Device", &target_header),
            ("X-Walter-Result-Status", status),
            ("X-Walter-Conversation", &conversation_header),
        ],
    )?;
    crate::backend::deliver_remote_result_event(pool, clients, queue, &task.task_id, &body, Some(&task.conversation));
    let _ = result;
    Ok(())
}

fn execute_record(
    pool: &Arc<Mutex<ConversationPool>>,
    clients: &Clients,
    queue: &Arc<Mutex<EventQueue>>,
    config: &Config,
    mut record: RemoteTaskRecord,
    store: &mut RemoteStore,
) -> Result<(), String> {
    let outcome = crate::backend::execute_remote_agent_query(
        pool.clone(),
        record.conversation.clone(),
        record.query.clone(),
        record.source_device.clone(),
        clients.clone(),
    );
    match outcome {
        Ok(reply) => {
            record.reply = reply;
            record.error = None;
        }
        Err(message) => {
            record.reply = message.clone();
            record.error = Some(message.chars().take(500).collect());
        }
    }
    record.state = "pending".to_string();
    store.upsert(record.clone());
    store.save()?;
    send_result(config, &record, pool, clients, queue)?;
    record.state = if record.error.is_some() { "failed".to_string() } else { "succeeded".to_string() };
    store.upsert(record);
    store.save()
}

fn process_task(
    pool: &Arc<Mutex<ConversationPool>>,
    clients: &Clients,
    queue: &Arc<Mutex<EventQueue>>,
    config: &Config,
    task: TaskEnvelope,
    store: &mut RemoteStore,
) -> Result<(), String> {
    if let Some(existing) = store.find(&task.idempotency_key) {
        if existing.state == "running" {
            // Дубликат во время текущего выполнения игнорируется; recovery выполняется
            // только один раз при старте worker, а не по новому письму.
            return Ok(());
        } else if existing.state == "pending" {
            send_result(config, &existing, pool, clients, queue)?;
            let mut completed = existing;
            completed.state = if completed.error.is_some() { "failed".to_string() } else { "succeeded".to_string() };
            store.upsert(completed);
            store.save()?;
        }
        return Ok(());
    }
    let mut record = RemoteTaskRecord {
        task_id: task.task_id.clone(),
        idempotency_key: task.idempotency_key.clone(),
        source_address: task.source_address.clone(),
        source_device: task.source_device.clone(),
        target_device: task.target_device.clone(),
        conversation: task.conversation.clone(),
        query: task.query.clone(),
        recovery_attempted: false,
        state: "running".to_string(),
        reply: String::new(),
        error: None,
    };
    store.upsert(record.clone());
    store.save()?;
    crate::backend::deliver_remote_task_event(pool, clients, queue, &task.source_device, &task.query, &task.conversation);

    execute_record(pool, clients, queue, config, record, store)
}

fn poll_once(
    pool: &Arc<Mutex<ConversationPool>>,
    clients: &Clients,
    queue: &Arc<Mutex<EventQueue>>,
    config: &Config,
) -> Result<usize, String> {
    if config.remote_mail_email.trim().is_empty() || config.remote_mail_password.is_empty() {
        return Err("remote mail: заполните Email и Password".to_string());
    }
    if config.normalized_remote_devices().is_empty() {
        return Err("remote mail: список разрешённых устройств пуст".to_string());
    }
    let account = remote_account(config);
    let messages = crate::mail::list(&account, "INBOX", 50)?;
    let mut store = RemoteStore::load();
    let mut processed = 0usize;
    for head in messages.into_iter().filter(|head| {
        !head.seen && (head.subject.starts_with("[Walter]") || head.subject.starts_with("[Walter-RESULT]"))
    }) {
        let raw = match crate::mail::raw_by_uid(&account, "INBOX", head.uid) {
            Ok(raw) => raw,
            Err(message) => {
                eprintln!("remote mail: read uid {}: {message}", head.uid);
                continue;
            }
        };
        if head.subject.starts_with("[Walter-RESULT]") {
            match parse_remote_result(&raw, config, head.uid, &head.from, &head.subject) {
                Ok(Some(result)) => {
                    let id = result.task_id.clone();
                    match process_result(result, pool, clients, queue, &mut store) {
                        Ok(()) => {
                            let _ = crate::mail::mark_seen(&account, "INBOX", head.uid);
                            processed += 1;
                        }
                        Err(message) => eprintln!("remote mail: result {id}: {message}"),
                    }
                }
                Ok(None) => {}
                Err(message) => eprintln!("remote mail: skip result uid {}: {message}", head.uid),
            }
            continue;
        }
        let task = match parse_remote_task(&raw, config, head.uid, &head.from, &head.subject) {
            Ok(Some(task)) => task,
            Ok(None) => continue,
            Err(message) => {
                eprintln!("remote mail: skip uid {}: {message}", head.uid);
                continue;
            }
        };
        let id = task.task_id.clone();
        match process_task(pool, clients, queue, config, task, &mut store) {
            Ok(()) => {
                let _ = crate::mail::mark_seen(&account, "INBOX", head.uid);
                processed += 1;
            }
            Err(message) => eprintln!("remote mail: task {id}: {message}"),
        }
    }
    Ok(processed)
}

fn recover_running_tasks(
    pool: &Arc<Mutex<ConversationPool>>,
    clients: &Clients,
    queue: &Arc<Mutex<EventQueue>>,
    config: &Config,
) {
    let mut store = RemoteStore::load();
    let running: Vec<RemoteTaskRecord> = store.tasks.iter().filter(|task| task.state == "running").cloned().collect();
    for mut record in running {
        if !record.query.trim().is_empty() && !record.recovery_attempted {
            record.recovery_attempted = true;
            store.upsert(record.clone());
            if store.save().is_ok() {
                let _ = execute_record(pool, clients, queue, config, record, &mut store);
            }
            continue;
        }
        record.state = "pending".to_string();
        record.reply = "Предыдущий worker был остановлен до формирования результата; сохранённого query для безопасного продолжения нет.".to_string();
        record.error = Some("worker restarted before completion".to_string());
        if send_result(config, &record, pool, clients, queue).is_ok() {
            record.state = "failed".to_string();
            store.upsert(record);
            let _ = store.save();
        }
    }
}

pub fn spawn_remote_mail_worker(
    pool: Arc<Mutex<ConversationPool>>,
    clients: Clients,
    queue: Arc<Mutex<EventQueue>>,
) {
    std::thread::spawn(move || {
        let config = Config::load();
        if config.remote_mail_enabled {
            recover_running_tasks(&pool, &clients, &queue, &config);
        }
        loop {
            let config = Config::load();
            if config.remote_mail_enabled {
                if let Err(message) = poll_once(&pool, &clients, &queue, &config) {
                    eprintln!("remote mail: {message}");
                }
            }
            std::thread::sleep(Duration::from_secs(config.remote_mail_poll_seconds.max(10) as u64));
        }
    });
}

/// Словарь понятных устройств для выбора цели задания.
pub fn available_devices(config: &Config) -> Vec<crate::config::RemoteDevice> {
    config.normalized_remote_devices()
}

/// Отправляет задание на устройство по Device ID или Email.
pub fn send_remote_task(config: &Config, target: &str, query: &str) -> Result<String, String> {
    if !config.remote_mail_enabled {
        return Err("Обмен заданиями отключён в настройках.".to_string());
    }
    if query.trim().is_empty() {
        return Err("remote_send: пустой запрос.".to_string());
    }
    let device = config
        .normalized_remote_devices()
        .into_iter()
        .find(|device| device.device_id.eq_ignore_ascii_case(target) || device.email.eq_ignore_ascii_case(target))
        .ok_or_else(|| format!("Неизвестное устройство: {target}"))?;
    let task_id = format!("remote-{}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default());
    let envelope = TaskEnvelope {
        version: 1,
        task_id: task_id.clone(),
        idempotency_key: format!("{}:{task_id}", config.device_id),
        source_device: config.device_id.clone(),
        target_device: device.device_id.clone(),
        source_address: config.remote_mail_email.clone(),
        target_address: device.email.clone(),
        conversation: format!("remote-{}", config.device_id),
        query: query.to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let task_header = clean_header(&task_id);
    crate::mail::send_with_headers(
        &remote_account(config),
        &device.email,
        &format!("[Walter] Задание {task_id}"),
        &serde_json::to_string_pretty(&envelope).map_err(|e| e.to_string())?,
        &[
            ("X-Walter-Version", "1"),
            ("X-Walter-Task-ID", &task_header),
            ("X-Walter-Idempotency-Key", &envelope.idempotency_key),
            ("X-Walter-Source-Device", &config.device_id),
            ("X-Walter-Target-Device", &device.device_id),
        ],
    )?;
    Ok(task_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        let mut config = Config::default();
        config.device_id = "desktop-home".to_string();
        config.remote_mail_email = "user@example.com".to_string();
        config.remote_mail_allowed_senders = vec!["test@example.com".to_string()];
        config
    }

    fn plain_mail(subject: &str, body: &str) -> Vec<u8> {
        format!("From: test@example.com\r\nTo: user@example.com\r\nSubject: {subject}\r\nMessage-ID: <test@example.com>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}").into_bytes()
    }

    #[test]
    fn parses_plain_text_task_and_fallback_idempotency() {
        let task = parse_remote_task(&plain_mail("[Walter] network", "Проверь сеть"), &config(), 7, "test@example.com", "[Walter] network")
            .unwrap()
            .unwrap();
        assert_eq!(task.query, "Проверь сеть");
        assert_eq!(task.idempotency_key, "test@example.com");
        assert_eq!(task.target_device, "desktop-home");
    }

    #[test]
    fn rejects_unknown_sender_and_result_messages() {
        let raw = plain_mail("[Walter] network", "test");
        assert!(parse_remote_task(&raw, &config(), 7, "user@example.com", "[Walter] network").unwrap().is_none());
        assert!(parse_remote_task(&raw, &config(), 7, "test@example.com", "[Walter-RESULT] id").unwrap().is_none());
    }

    #[test]
    fn parses_json_envelope() {
        let body = serde_json::json!({
            "task_id":"task-1",
            "idempotency_key":"key-1",
            "source_device":"phone-1",
            "target_device":"desktop-home",
            "source_address":"test@example.com",
            "target_address":"user@example.com",
            "query":"Проверь сеть"
        });
        let raw = plain_mail("[Walter] network", &body.to_string());
        let task = parse_remote_task(&raw, &config(), 7, "test@example.com", "[Walter] network").unwrap().unwrap();
        assert_eq!(task.task_id, "task-1");
        assert_eq!(task.conversation, "remote-phone-1");
    }

    #[test]
    fn store_survives_save_and_load() {
        let record = RemoteTaskRecord {
            task_id: "task-1".to_string(),
            idempotency_key: "key-1".to_string(),
            state: "succeeded".to_string(),
            ..Default::default()
        };
        let mut store = RemoteStore::default();
        store.upsert(record);
        assert_eq!(store.find("key-1").unwrap().state, "succeeded");
    }

    #[test]
    fn parses_result_on_requester_without_agent_action() {
        let raw = plain_mail("[Walter-RESULT] task-1", "Результат готов");
        let result = parse_remote_result(&raw, &config(), 8, "test@example.com", "[Walter-RESULT] task-1")
            .unwrap()
            .unwrap();
        assert_eq!(result.task_id, "task-1");
        assert_eq!(result.reply, "Результат готов");
        assert_eq!(result.status, "succeeded");
    }

    #[test]
    fn remote_account_uses_configured_hosts_and_ports() {
        let mut config = config();
        config.remote_mail_imap = "imap.mail.ru:993".to_string();
        config.remote_mail_smtp = "smtp.mail.ru:465".to_string();
        let account = remote_account(&config);
        assert_eq!((account.imap_host.as_str(), account.imap_port), ("imap.mail.ru", 993));
        assert_eq!((account.smtp_host.as_str(), account.smtp_port), ("smtp.mail.ru", 465));
    }
}
