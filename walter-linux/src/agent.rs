use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{json, Value};

use crate::conversations::ConversationStore;
use crate::deepseek;
use crate::history::{Entry, History};
use crate::memory::Memory;
use crate::schema::{IntendedAction, action_to_json, parse_action, schema_failure_reason};
use crate::tools::{combined_tools_help, execute_with_workspace};

const MAX_STEPS: usize = 100;
/// Бюджет символов контекста, отправляемого модели. Полная история остаётся на диске.
const MODEL_CONTEXT_CHAR_BUDGET: usize = 200_000;
/// Верхний предел одного сообщения в запросе (защита от гигантского tool-output).
const MODEL_MESSAGE_CHAR_CAP: usize = 32_000;
const CONTEXT_TRIM_NOTE: &str = "\n\nСОКРАЩЕНИЕ КОНТЕКСТА: слишком ранние сообщения не включены в запрос. Полная история сохранена; опирайся на последние сообщения и при необходимости перечитай данные инструментами.";

/// Итог шага цикла для UI.
pub enum Outcome {
    /// Финальный ответ модели.
    Reply(String),
    /// Переключение именованной беседы: UI поднимает историю без дерева чатов.
    ConversationSwitched { name: String, history: Vec<Entry> },
}

pub struct Agent {
    /// История цикла модели (system + прошлые сообщения + tool-данные).
    pub msgs: Vec<Value>,
    pub history: History,
    pub memory: Memory,
    pub cancel: Arc<AtomicBool>,
    pub active_conversation: Option<String>,
    pub workspace: String,
    pub workspace_explicit: bool,
    pub fresh_history: bool,
    pub creation_only_switch: bool,
    /// Внутри email remote task нельзя рекурсивно пересылать то же задание.
    pub remote_execution: bool,
}

impl Agent {
    pub fn new(history: History) -> Self {
        let memory = Memory::load();
        let system = build_system_prompt(&memory, &ConversationStore::default_workspace("Home"));
        Self {
            msgs: vec![
                json!({"role": "system", "content": system}),
            ],
            history,
            memory,
            cancel: Arc::new(AtomicBool::new(false)),
            active_conversation: None,
            workspace: ConversationStore::default_workspace("Home"),
            workspace_explicit: false,
            fresh_history: false,
            creation_only_switch: false,
            remote_execution: false,
        }
    }

    pub fn snapshot_for_resume(&self) -> Vec<Value> {
        self.msgs.clone()
    }

    pub fn restore(&mut self, msgs: Vec<Value>) {
        self.msgs = msgs;
        self.memory = Memory::load();
    }

    fn save_active_conversation(&self) {
        let Some(name) = self.active_conversation.as_ref() else { return };
        let _ = ConversationStore::new().save_with_workspace(
            name,
            self.msgs.clone(),
            self.history.entries.clone(),
            &self.workspace,
            self.workspace_explicit,
        );
    }

    fn reset_conversation(&mut self) {
        let memory = Memory::load();
        self.msgs = vec![json!({"role": "system", "content": build_system_prompt(&memory, &ConversationStore::default_workspace("Новая беседа"))})];
        self.history.entries.clear();
        self.active_conversation = None;
        self.workspace = ConversationStore::default_workspace("Новая беседа");
        self.workspace_explicit = false;
    }

    /// Начало нового запроса пользователя.
    pub async fn start(
        &mut self,
        query: &str,
        key: &str,
        base_url: &str,
        status: impl Fn(String) + Send + Sync + 'static,
        delta: impl Fn(String) + Send + Sync + 'static,
        reasoning: impl Fn(String) + Send + Sync + 'static,
    ) -> Result<Outcome, String> {
        self.cancel.store(false, Ordering::SeqCst);
        self.history.push("user", query);
        self.history.save().map_err(|e| e.to_string())?;
        self.msgs.push(json!({"role": "user", "content": query}));
        self.loop_model(key, base_url, Arc::new(status), Arc::new(delta), Arc::new(reasoning)).await
    }

    async fn loop_model(
        &mut self,
        key: &str,
        base_url: &str,
        status: Arc<dyn Fn(String) + Send + Sync>,
        delta: Arc<dyn Fn(String) + Send + Sync>,
        reasoning: Arc<dyn Fn(String) + Send + Sync>,
    ) -> Result<Outcome, String> {
        let mut schema_repairs = 0u8;
        let mut network_retries = 0u8;
        let mut provider_repairs = 0u8;
        let mut last_search_report: Option<String> = None;
        'steps: for _ in 0..MAX_STEPS {
            if self.cancel.load(Ordering::SeqCst) {
                return Err("Остановлено пользователем.".to_string());
            }
            // Системный промпт пересобирается каждый шаг: свежие навыки и память без перезапуска.
            self.memory = Memory::load();
            if let Some(first) = self.msgs.first_mut() {
                first["content"] = json!(build_system_prompt(&self.memory, &self.workspace));
            }
            // Граница нового шага: UI сбрасывает накопленный JSON предыдущего хода.
            status("step".to_string());
            let delta_clone = delta.clone();
            let reasoning_clone = reasoning.clone();
            let config = crate::config::Config::load();
            let model = config.model_name.clone();
            let messages = trim_messages_for_model(&self.msgs);
            if messages.len() < self.msgs.len() {
                eprintln!(
                    "walterd: {}: context compacted for model: {} -> {} messages",
                    self.active_conversation.as_deref().unwrap_or("unknown"),
                    self.msgs.len(),
                    messages.len()
                );
            }
            let request = deepseek::stream_chat_with_effort(
                &messages,
                key,
                base_url,
                &model,
                &config.reasoning_effort,
                move |d| delta_clone(d),
                move |r| reasoning_clone(r),
            );
            tokio::pin!(request);
            let content = loop {
                tokio::select! {
                    result = &mut request => break result,
                    _ = tokio::time::sleep(Duration::from_millis(250)) => {
                        if self.cancel.load(Ordering::SeqCst) {
                            return Err("Остановлено пользователем.".to_string());
                        }
                    }
                }
            };
            let content = match content {
                Ok(content) => {
                    network_retries = 0;
                    content
                }
                Err(message) if retryable_model_transport_error(&message) && network_retries < 2 => {
                    network_retries += 1;
                    status(transport_retry_status(
                        &transport_error_reason(&message),
                        network_retries,
                    ));
                    tokio::time::sleep(Duration::from_millis(500 * network_retries as u64)).await;
                    continue 'steps;
                }
                Err(message) => return Err(message),
            };
            let Some(action) = parse_action(&content) else {
                schema_repairs += 1;
                if schema_repairs > 2 {
                    return Err("модель несколько раз нарушила JSON-схему; выполненные действия и прочитанные данные сохранены. Можно продолжить запрос.".to_string());
                }
                let reason = schema_failure_reason(&content);
                eprintln!(
                    "walterd: {}: JSON schema retry {schema_repairs}/2: {reason}",
                    self.active_conversation.as_deref().unwrap_or("unknown")
                );
                self.msgs.push(json!({"role":"user","content":format!("Ошибка схемы ответа (автоматическое восстановление {schema_repairs}/2): {reason}. Промежуточные комментарии запрещены. Верни СЕЙЧАС ровно один валидный JSON IntendedAction вида {{\"action\":\"...\",\"reply\":null,\"query\":null}}. Продолжи текущую задачу с последнего результата инструмента; не повторяй уже выполненные действия. Для финального ответа используй {{\"action\":\"chat\",\"reply\":\"...\"}}.")}));
                status(format!(
                    "Исправляю JSON-формат ответа модели (попытка {schema_repairs}/2)."
                ));
                continue;
            };
            // В контекст попадает только канонический JSON успешного действия.
            // Сырой DSML/XML не сохраняем: иначе модель копирует собственную
            // нестандартную разметку в следующих шагах.
            self.msgs.push(json!({"role": "assistant", "content": action_to_json(&action)}));
            schema_repairs = 0;
            match action.action.as_str() {
                "conversation_home" | "conversation_new" | "conversation_load" if self.remote_execution => {
                    self.msgs.push(json!({"role":"user","content":"Переключение беседы запрещено во время удалённого задания. Продолжай выполнение в текущей remote-беседе и верни результат через chat."}));
                    continue;
                }
                "remote_send" if self.remote_execution => {
                    self.msgs.push(json!({"role":"user","content":"remote_send запрещён внутри удалённого задания: не пересылай его повторно. Выполни запрос ЛОКАЛЬНО на текущем устройстве и верни результат через chat."}));
                    status("Выполняю удалённое задание локально".to_string());
                    continue;
                }
                "chat" => {
                    let reply = action.reply.trim().to_string();
                    if reply.is_empty() {
                        self.msgs.push(json!({"role": "user", "content": "reply пустой — верни финальный JSON {\"action\":\"chat\",\"reply\":\"...\"} с текстом"}));
                        continue;
                    }
                    if let Some(report) = &last_search_report {
                        let unexpected = unexpected_provider_sections(&reply, report);
                        if !unexpected.is_empty() && provider_repairs < 1 {
                            provider_repairs += 1;
                            self.msgs.push(json!({"role":"user","content":format!("Отчёт содержит разделы провайдеров, которых нет в фактических ДАННЫХ текущего поиска: {}. Не добавляй провайдеры из старой истории. Верни JSON chat с отчётом ТОЛЬКО по фактическим источникам текущего ДАННЫЕ.", unexpected.join(", "))}));
                            status("Проверяю соответствие ответа фактическим источникам".to_string());
                            continue;
                        }
                    }
                    self.history.push("assistant", &reply);
                    self.history.save().map_err(|e| e.to_string())?;
                    return Ok(Outcome::Reply(reply));
                }
                "conversation_save" => {
                    let name = action.query.trim();
                    match ConversationStore::new().save_with_workspace(name, self.msgs.clone(), self.history.entries.clone(), &self.workspace, self.workspace_explicit) {
                        Ok(saved) => {
                            self.active_conversation = Some(saved.name.clone());
                            self.msgs.push(json!({"role": "user", "content": format!("ДАННЫЕ: беседа «{}» сохранена. История и контекст модели включены.", saved.name)}));
                        }
                        Err(message) => self.msgs.push(json!({"role": "user", "content": format!("Ошибка conversation_save: {message}")})),
                    }
                }
                "conversation_list" => {
                    let items: Vec<_> = ConversationStore::new()
                        .list()
                        .into_iter()
                        .filter(|item| item.name != "Home" && item.name != "home")
                        .collect();
                    let text = if items.is_empty() {
                        "Сохранённых бесед нет.".to_string()
                    } else {
                        items.iter().map(|item| {
                            let target = urlencoding::encode(&item.name);
                            format!("- [{}](walter://conversation/{target}) — обновлена {}", item.name, format_updated_at(&item.updated_at))
                        }).collect::<Vec<_>>().join("\n")
                    };
                    self.msgs.push(json!({"role": "user", "content": format!("ДАННЫЕ (беседы). Верни пользователю список, СОХРАНИВ markdown-ссылки walter://conversation как есть. Нажатие на ссылку переключает беседу без модели:\n{text}")}));
                }
                "conversation_load" => {
                    self.save_active_conversation();
                    match ConversationStore::new().load(action.query.trim()) {
                        Ok(conversation) => {
                            self.msgs = conversation.msgs.clone();
                            self.history.entries = conversation.history.clone();
                            self.active_conversation = Some(conversation.name.clone());
                            self.workspace = conversation.workspace.clone();
                            self.workspace_explicit = conversation.workspace_explicit;
                            return Ok(Outcome::ConversationSwitched { name: conversation.name, history: conversation.history });
                        }
                        Err(message) => self.msgs.push(json!({"role": "user", "content": format!("Ошибка conversation_load: {message}. Вызови conversation_list.")})),
                    }
                }
                "conversation_home" => {
                    let latest = self.history.entries.last().map(|entry| entry.content.as_str()).unwrap_or("");
                    if !home_intent(latest) {
                        self.msgs.push(json!({"role":"user","content":"Действие conversation_home отклонено: последний запрос пользователя не является выходом в Home. Верни conversation_list/текущую задачу."}));
                        continue;
                    }
                    self.save_active_conversation();
                    match ConversationStore::new().load("Home") {
                        Ok(conversation) => {
                            self.msgs = conversation.msgs.clone();
                            self.history.entries = conversation.history.clone();
                            self.active_conversation = Some("Home".to_string());
                            self.workspace = conversation.workspace.clone();
                            self.workspace_explicit = conversation.workspace_explicit;
                            return Ok(Outcome::ConversationSwitched { name: "Home".to_string(), history: conversation.history });
                        }
                        Err(message) => self.msgs.push(json!({"role":"user","content":format!("Ошибка conversation_home: {message}")})),
                    }
                }
                "conversation_delete_all" => {
                    let latest = self.history.entries.last().map(|entry| entry.content.as_str()).unwrap_or("");
                    if !delete_all_intent(latest) {
                        self.msgs.push(json!({"role":"user","content":"Действие conversation_delete_all отклонено: последний запрос не является явным удалением всех бесед. Верни conversation_list/текущую задачу."}));
                        continue;
                    }
                    let store = ConversationStore::new();
                    store.delete_all_except_home()?;
                    if self.active_conversation.as_deref() == Some("Home") {
                        // Не переключаем view: текущий вопрос и ответ не должны исчезнуть.
                        if store.load("Home").is_err() {
                            store.save("Home", self.msgs.clone(), self.history.entries.clone())?;
                        }
                        self.msgs.push(json!({"role":"user","content":"ДАННЫЕ: пользовательские беседы удалены, Home и текущий разговор сохранены."}));
                        continue;
                    }
                    match store.load("Home") {
                        Ok(conversation) => {
                            self.msgs = conversation.msgs.clone();
                            self.history.entries = conversation.history.clone();
                            self.active_conversation = Some("Home".to_string());
                            self.workspace = conversation.workspace.clone();
                            self.workspace_explicit = conversation.workspace_explicit;
                            return Ok(Outcome::ConversationSwitched { name: "Home".to_string(), history: conversation.history });
                        }
                        Err(_) => {
                            self.reset_conversation();
                            self.active_conversation = Some("Home".to_string());
                            self.workspace = ConversationStore::default_workspace("Home");
                            self.workspace_explicit = false;
                            let _ = store.save_with_workspace("Home", self.msgs.clone(), self.history.entries.clone(), &self.workspace, false);
                            return Ok(Outcome::ConversationSwitched { name: "Home".to_string(), history: Vec::new() });
                        }
                    }
                }
                "conversation_new" => {
                    let original_request = self.history.entries.last().map(|entry| entry.content.clone()).unwrap_or_default();
                    let creation_only = creation_request_is_only(&original_request);
                    let raw = action.query.trim();
                    let name = if raw.is_empty() {
                        "Новая беседа".to_string()
                    } else if let Ok(value) = serde_json::from_str::<Value>(raw) {
                        value.get("name").and_then(Value::as_str).unwrap_or(raw).trim().to_string()
                    } else {
                        raw.to_string()
                    };
                    let store = ConversationStore::new();
                    let spec = serde_json::from_str::<Value>(raw).unwrap_or(json!({}));
                    if store.load(&name).is_ok() {
                        self.msgs.push(json!({"role":"user","content":format!("Ошибка conversation_new: беседа «{name}» уже существует. Выбери другое имя или conversation_load.")}));
                        continue;
                    }
                    // Сначала сохраняем текущую беседу, затем создаём независимую новую.
                    self.save_active_conversation();
                    self.reset_conversation();
                    self.fresh_history = true;
                    self.active_conversation = Some(name.clone());
                    self.msgs.push(json!({"role":"user","content":original_request.clone()}));
                    self.history.entries.push(Entry { role: "user".to_string(), content: original_request.clone(), at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string() });
                    self.workspace = spec.get("workspace").and_then(Value::as_str).map(|path| {
                        ConversationStore::resolve_workspace(path).unwrap_or_else(|_| ConversationStore::default_workspace(&name))
                    }).unwrap_or_else(|| ConversationStore::default_workspace(&name));
                    self.workspace_explicit = spec.get("workspace").and_then(Value::as_str).is_some();
                    match store.save_with_workspace(&name, self.msgs.clone(), self.history.entries.clone(), &self.workspace, self.workspace_explicit) {
                        Ok(saved) => {
                            if creation_only {
                                self.creation_only_switch = true;
                                let reply = format!("Беседа «{}» создана и активна. Рабочая папка: `{}`.", saved.name, saved.workspace);
                                self.msgs.push(json!({"role":"assistant","content":serde_json::to_string(&json!({"action":"chat","reply":reply.clone()})).unwrap_or_default()}));
                                return Ok(Outcome::Reply(reply));
                            }
                            self.msgs.push(json!({"role":"user","content":format!("ДАННЫЕ: беседа «{}» создана и сохранена. Продолжай ИСХОДНЫЙ запрос пользователя уже в ней; если дополнительных действий нет, сразу верни chat. Не исследуй пустую workspace без необходимости.", saved.name)}));
                        }
                        Err(message) => self.msgs.push(json!({"role":"user","content":format!("Ошибка conversation_new при сохранении: {message}")})),
                    }
                }
                "conversation_rename" => {
                    let (old, new) = parse_rename_query(&action.query)?;
                    if self.active_conversation.as_deref() == Some(ConversationStore::sanitize(&old).as_str()) {
                        self.save_active_conversation();
                    }
                    match ConversationStore::new().rename(&old, &new) {
                        Ok(conversation) => {
                            if self.active_conversation.as_deref() == Some(ConversationStore::sanitize(&old).as_str()) {
                                self.active_conversation = Some(conversation.name.clone());
                                self.workspace = conversation.workspace.clone();
                                self.workspace_explicit = conversation.workspace_explicit;
                            }
                            self.msgs.push(json!({"role":"user","content":format!("ДАННЫЕ: беседа «{}» переименована в «{}» без создания копии.", old, conversation.name)}));
                        }
                        Err(message) => self.msgs.push(json!({"role":"user","content":format!("Ошибка conversation_rename: {message}")})),
                    }
                }
                "conversation_delete" => {
                    let name = ConversationStore::sanitize(action.query.trim());
                    match ConversationStore::new().delete(&name) {
                        Ok(deleted) => {
                            if self.active_conversation.as_deref() == Some(deleted.as_str()) {
                                self.active_conversation = None;
                            }
                            self.msgs.push(json!({"role":"user","content":format!("ДАННЫЕ: беседа «{deleted}» удалена. Если она была активной, текущий текст остался на экране как несохранённый.")}));
                        }
                        Err(message) => self.msgs.push(json!({"role":"user","content":format!("Ошибка conversation_delete: {message}")})),
                    }
                }
                "conversation_workspace" => {
                    let name = self.active_conversation.clone().unwrap_or_else(|| "Home".to_string());
                    if action.query.trim().is_empty() {
                        self.msgs.push(json!({"role":"user","content":format!("ДАННЫЕ (workspace активной беседы): {}\nЯвный путь: {}", self.workspace, self.workspace_explicit)}));
                    } else {
                        let raw = action.query.trim();
                        let path = serde_json::from_str::<Value>(raw).ok()
                            .and_then(|v| v.get("path").and_then(Value::as_str).map(str::to_string))
                            .unwrap_or_else(|| raw.to_string());
                        match ConversationStore::new().set_workspace(&name, &path, true) {
                            Ok(saved) => {
                                self.workspace = saved.workspace.clone();
                                self.workspace_explicit = true;
                                self.msgs.push(json!({"role":"user","content":format!("ДАННЫЕ: workspace беседы «{name}» установлен в {}. Новые артефакты сохраняются там.", saved.workspace)}));
                            }
                            Err(message) => self.msgs.push(json!({"role":"user","content":format!("Ошибка conversation_workspace: {message}")})),
                        }
                    }
                }
                "dsh_import" => {
                    let spec: Value = serde_json::from_str(&action.query)
                        .map_err(|_| "dsh_import: нужен JSON {session,name,workspace,subagents,replace}".to_string())?;
                    let selector = spec.get("session").and_then(Value::as_str).unwrap_or("").trim().to_string();
                    let name = spec.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
                    if selector.is_empty() || name.is_empty() {
                        self.msgs.push(json!({"role":"user","content":"Ошибка dsh_import: session и name обязательны."}));
                        continue;
                    }
                    let replace = spec.get("replace").and_then(Value::as_bool).unwrap_or(false);
                    let store = ConversationStore::new();
                    if !replace && store.load(&name).is_ok() {
                        self.msgs.push(json!({"role":"user","content":format!("Ошибка dsh_import: беседа «{name}» уже существует. Выбери другое имя или явно укажи replace:true.")}));
                        continue;
                    }
                    self.save_active_conversation();
                    status("tool:dsh_import".to_string());
                    let include_workspace = spec.get("workspace").and_then(Value::as_bool).unwrap_or(true);
                    let include_subagents = spec.get("subagents").and_then(Value::as_bool).unwrap_or(false);
                    let system_prompt = build_system_prompt(&self.memory, &self.workspace);
                    match import_off_runtime(selector, name, include_workspace, include_subagents, system_prompt, self.cancel.clone()) {
                        Ok(mut imported) => {
                            imported.history.push(Entry {
                                role: "assistant".to_string(),
                                content: format!("Безопасный импорт DSH завершён. Содержимое не выполнялось.\n\n{}", imported.report),
                                at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
                            });
                            self.workspace = imported.workspace.clone().unwrap_or_else(|| ConversationStore::default_workspace(&imported.name));
                            self.workspace_explicit = imported.workspace.is_some();
                            match store.save_with_workspace(&imported.name, imported.msgs.clone(), imported.history.clone(), &self.workspace, self.workspace_explicit) {
                                Ok(saved) => {
                                    self.msgs = imported.msgs;
                                    self.history.entries = saved.history.clone();
                                    self.active_conversation = Some(saved.name.clone());
                                    let _ = self.history.save();
                                    return Ok(Outcome::ConversationSwitched { name: saved.name, history: saved.history });
                                }
                                Err(message) => self.msgs.push(json!({"role":"user","content":format!("Ошибка сохранения DSH import: {message}")})),
                            }
                        }
                        Err(message) => self.msgs.push(json!({"role":"user","content":format!("Ошибка безопасного DSH import: {message}")})),
                    }
                }
                other => {
                    status(format!("tool:{other}"));
                    match execute_off_runtime(&action, self.cancel.clone(), &self.workspace) {
                        Ok(data) => {
                            if other == "web_search" {
                                last_search_report = Some(data.clone());
                            }
                            self.msgs.push(json!({"role": "user", "content": format!("ДАННЫЕ (результат инструмента {other}):\n{data}")}));
                        }
                        Err(message) => {
                            self.msgs.push(json!({"role": "user", "content": format!("Ошибка инструмента {other}: {message}")}));
                        }
                    }
                }
            }
        }
        Err(format!("Превышено {MAX_STEPS} шагов — задача не завершена."))
    }
}

/// Синхронные инструменты содержат собственные runtime: их нельзя вызывать на async-worker.
/// Отдельный обычный thread убирает вложенный block_on и оставляет UI свободным.
fn execute_off_runtime(action: &IntendedAction, cancel: Arc<AtomicBool>, workspace: &str) -> Result<String, String> {
    let action = action.clone();
    let workspace = workspace.to_string();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| execute_with_workspace(&action, &workspace)))
            .unwrap_or_else(|_| Err("Внутренняя ошибка инструмента (panic перехвачен).".to_string()));
        let _ = sender.send(result);
    });
    wait_with_cancel(receiver, cancel)
}

fn wait_with_cancel<T>(
    receiver: std::sync::mpsc::Receiver<Result<T, String>>,
    cancel: Arc<AtomicBool>,
) -> Result<T, String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(180);
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err("Инструмент остановлен пользователем.".to_string());
        }
        if std::time::Instant::now() >= deadline {
            return Err("Инструмент превысил внешний таймаут 180 с; backend разблокирован.".to_string());
        }
        match receiver.recv_timeout(Duration::from_millis(250)) {
            Ok(result) => return result,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Err("Поток инструмента завершился без результата.".to_string());
            }
        }
    }
}

fn import_off_runtime(
    selector: String,
    name: String,
    include_workspace: bool,
    include_subagents: bool,
    system_prompt: String,
    cancel: Arc<AtomicBool>,
) -> Result<crate::dsh_import::ImportResult, String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            crate::dsh_import::import_session(
                &selector,
                &name,
                include_workspace,
                include_subagents,
                system_prompt,
            )
        }))
        .unwrap_or_else(|_| Err("Внутренняя ошибка DSH importer (panic перехвачен).".to_string()));
        let _ = sender.send(result);
    });
    wait_with_cancel(receiver, cancel)
}

fn parse_rename_query(query: &str) -> Result<(String, String), String> {
    if let Ok(value) = serde_json::from_str::<Value>(query) {
        let old = value.get("old").and_then(Value::as_str).unwrap_or("").trim();
        let new = value.get("new").and_then(Value::as_str).unwrap_or("").trim();
        if !old.is_empty() && !new.is_empty() {
            return Ok((old.to_string(), new.to_string()));
        }
    }
    let Some((old, new)) = query.split_once('|') else {
        return Err("conversation_rename: нужен JSON {old,new} или 'старое|новое'".to_string());
    };
    if old.trim().is_empty() || new.trim().is_empty() {
        return Err("conversation_rename: пустое имя".to_string());
    }
    Ok((old.trim().to_string(), new.trim().to_string()))
}

fn transport_retry_status(reason: &str, attempt: u8) -> String {
    format!(
        "Ответ модели не завершён ({reason}). Повторяю запрос {attempt}/2; контекст и выполненные шаги сохранены, незавершённый фрагмент отброшен."
    )
}

fn transport_error_reason(message: &str) -> &'static str {
    let text = message.to_lowercase();
    if text.contains("error decoding response body") {
        "соединение оборвалось при чтении ответа"
    } else if text.contains("timed out") || text.contains("timeout") {
        "таймаут ответа"
    } else if text.contains("connection reset") || text.contains("connection closed") {
        "соединение сброшено"
    } else if text.contains("http 429") {
        "лимит запросов HTTP 429"
    } else if text.contains("http 500") || text.contains("http 502") || text.contains("http 503") || text.contains("http 504") {
        "сервер временно недоступен"
    } else if text.contains("пустой поток") {
        "модель завершила пустой поток"
    } else {
        "сбой сети"
    }
}

fn retryable_model_transport_error(message: &str) -> bool {
    let text = message.to_lowercase();
    text.starts_with("поток:")
        || text.starts_with("сеть:")
        || text.contains("error decoding response body")
        || text.contains("http 429")
        || text.contains("http 500")
        || text.contains("http 502")
        || text.contains("http 503")
        || text.contains("http 504")
        || text.contains("модель вернула пустой поток")
}

fn creation_request_is_only(text: &str) -> bool {
    let text = text.to_lowercase();
    ![
        "затем", "потом", "после создания", "после этого", "после чего",
        " и создай", " и сделай", " и напиши", " и скопируй", " и перенеси",
        " и найди", " и запусти", " и установи", " и открой", " и прочитай",
        " и разбери", " и проанализируй", " и начни",
    ].iter().any(|marker| text.contains(marker))
}

fn format_updated_at(raw: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(raw)
        .map(|date| date.with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M:%S").to_string())
        .unwrap_or_else(|_| raw.to_string())
}

fn delete_all_intent(text: &str) -> bool {
    let text = text.to_lowercase();
    text.contains("conversation_delete_all")
        || (text.contains("удали") && (text.contains("все беседы") || text.contains("все диалоги")))
        || text.contains("delete all conversations")
}

fn home_intent(text: &str) -> bool {
    let text = text.trim().to_lowercase();
    text == "/home"
        || text.contains("conversation_home")
        || text.contains("домой")
        || text.contains("в home")
        || text.contains("выйди")
        || text.contains("выйти")
}

/// Системный промпт: окружение, project instructions, инструменты, навыки и память.
fn build_system_prompt(memory: &Memory, workspace: &str) -> String {
    let skills = crate::skills::help_text(&crate::skills::load());
    crate::prompt::build_with_workspace(&memory.text(), &skills, &combined_tools_help(), workspace)
}

/// Находит markdown-разделы провайдеров, отсутствующих в фактическом search report.
/// Общие заголовки разрешены; проверка не зависит от конкретного списка провайдеров.
fn unexpected_provider_sections(reply: &str, report: &str) -> Vec<String> {
    let report = report.to_lowercase();
    reply
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim_start();
            if !trimmed.starts_with("###") {
                return None;
            }
            let title = trimmed
                .trim_start_matches('#')
                .trim_start_matches(|ch: char| ch.is_ascii_digit() || ch == '.' || ch == ')' || ch == ' ')
                .trim()
                .to_lowercase();
            if title.is_empty()
                || ["результат", "итог", "вывод", "сводка", "основное", "дополнительно", "источник", "провайдер", "заключение"]
                    .iter()
                    .any(|word| title.contains(word))
            {
                return None;
            }
            let providers = [
                "yandex",
                "deepseek basic",
                "deepseek advanced",
                "deepseek",
                "duckduckgo",
                "ddg",
                "bing",
                "google",
                "wikipedia",
            ];
            if let Some(provider) = providers.iter().find(|provider| title.starts_with(*provider)) {
                if !report.contains(provider) {
                    return Some(title);
                }
            }
            None
        })
        .collect()
}

fn is_schema_repair_user(message: &Value) -> bool {
    message.get("role").and_then(Value::as_str) == Some("user")
        && message
            .get("content")
            .and_then(Value::as_str)
            .map(|text| text.starts_with("Ошибка схемы ответа"))
            .unwrap_or(false)
}

fn looks_like_structured_call(content: &str) -> bool {
    let text = content.trim_start();
    let strict_json = text.starts_with('{')
        && serde_json::from_str::<Value>(text).is_ok();
    strict_json
        || text.contains("DSML")
        || text.starts_with("<tool_calls")
        || text.starts_with("<tool_call>")
        || text.starts_with("<function_call")
        || text.starts_with("<invoke")
}

/// Очищает историю только для запроса к модели:
/// - убирает пары «сбойный ответ + просьба исправить», чтобы модель не копировала
///   собственный DSML/JSON-мусор;
/// - переводит принятые DSML/XML/native вызовы в канонический JSON.
/// Исходные сообщения на диске не изменяются.
fn sanitize_model_context(messages: &[Value]) -> Vec<Value> {
    let mut result = Vec::with_capacity(messages.len());
    let mut index = 0;
    while index < messages.len() {
        let message = &messages[index];
        if is_schema_repair_user(message) {
            index += 1;
            continue;
        }
        let role = message.get("role").and_then(Value::as_str);
        if role == Some("assistant")
            && messages.get(index + 1).map(is_schema_repair_user).unwrap_or(false)
        {
            index += 2;
            continue;
        }
        if role == Some("assistant") {
            if let Some(content) = message.get("content").and_then(Value::as_str) {
                if looks_like_structured_call(content) {
                    if let Some(action) = parse_action(content) {
                        let mut canonical = message.clone();
                        canonical["content"] = json!(action_to_json(&action));
                        result.push(canonical);
                        index += 1;
                        continue;
                    }
                }
            }
        }
        result.push(message.clone());
        index += 1;
    }
    result
}

fn message_content_chars(message: &Value) -> usize {
    match message.get("content") {
        Some(Value::String(text)) => text.chars().count(),
        Some(other) => other.to_string().chars().count(),
        None => 0,
    }
}

fn truncate_context_message(text: &str, cap: usize) -> String {
    let count = text.chars().count();
    if count <= cap {
        return text.to_string();
    }
    let half = cap / 2;
    let head: String = text.chars().take(half).collect();
    let tail: String = text.chars().skip(count.saturating_sub(half)).collect();
    format!("{head}\n\n[... фрагмент сокращён для контекста ...]\n\n{tail}")
}

/// Оставляет системный промпт и самые свежие сообщения в пределах бюджета.
/// Исходный `self.msgs` не изменяется: полная история сохраняется на диске.
fn trim_messages_with_budget(messages: &[Value], budget: usize, per_message_cap: usize) -> Vec<Value> {
    if messages.is_empty() {
        return Vec::new();
    }
    let sanitized = sanitize_model_context(messages);
    let messages = sanitized.as_slice();
    let mut head = Vec::new();
    let mut start = 0;
    let mut remaining = budget;
    if messages[0].get("role").and_then(Value::as_str) == Some("system") {
        start = 1;
        remaining = remaining
            .saturating_sub(message_content_chars(&messages[0]))
            .saturating_sub(CONTEXT_TRIM_NOTE.chars().count());
        head.push(messages[0].clone());
    } else {
        remaining = remaining.saturating_sub(CONTEXT_TRIM_NOTE.chars().count());
    }
    let mut selected: Vec<Value> = Vec::new();
    let mut dropped = false;
    for message in messages[start..].iter().rev() {
        let mut trimmed = message.clone();
        if let Some(content) = message.get("content").and_then(Value::as_str) {
            let reduced = truncate_context_message(content, per_message_cap);
            if reduced != content {
                trimmed["content"] = json!(reduced);
            }
        }
        let cost = message_content_chars(&trimmed).saturating_add(32);
        if cost > remaining {
            dropped = true;
            if selected.is_empty() {
                selected.push(trimmed);
            }
            break;
        }
        remaining -= cost;
        selected.push(trimmed);
    }
    selected.reverse();
    if dropped {
        if let Some(system) = head.first_mut() {
            if let Some(content) = system.get("content").and_then(Value::as_str) {
                system["content"] = json!(format!("{content}{CONTEXT_TRIM_NOTE}"));
            }
        }
    }
    head.extend(selected);
    head
}

fn trim_messages_for_model(messages: &[Value]) -> Vec<Value> {
    trim_messages_with_budget(messages, MODEL_CONTEXT_CHAR_BUDGET, MODEL_MESSAGE_CHAR_CAP)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn shell_tool_works_inside_async_agent_runtime() {
        let action = IntendedAction {
            action: "shell_run".to_string(),
            query: "echo WALTER_NESTED_OK".to_string(),
            ..Default::default()
        };
        let result = execute_off_runtime(&action, Arc::new(AtomicBool::new(false)), "").expect("nested runtime tool should not panic");
        assert!(result.contains("WALTER_NESTED_OK"));
    }

    #[test]
    fn cancel_releases_agent_from_hung_synchronous_tool() {
        let action = IntendedAction {
            action: "shell_run".to_string(),
            query: "sleep 20".to_string(),
            ..Default::default()
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            flag.store(true, Ordering::SeqCst);
        });
        let started = std::time::Instant::now();
        let error = execute_off_runtime(&action, cancel, "").unwrap_err();
        assert!(error.contains("остановлен"));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[tokio::test]
    async fn cancel_interrupts_stalled_model_response() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Instant;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buffer = [0u8; 2048];
                let _ = stream.read(&mut buffer);
                std::thread::sleep(Duration::from_secs(5));
                let _ = stream.write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n");
            }
        });

        let mut agent = Agent::new(History::default());
        agent.msgs.push(json!({"role":"user","content":"test"}));
        let cancel = agent.cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            cancel.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();
        let result = agent
            .loop_model(
                "key",
                &format!("http://{address}/chat/completions"),
                Arc::new(|_| {}),
                Arc::new(|_| {}),
                Arc::new(|_| {}),
            )
            .await;
        assert!(result.is_err());
        assert!(started.elapsed() < Duration::from_secs(2), "cancel took too long: {:?}", started.elapsed());
    }

    #[test]
    fn destructive_and_home_actions_require_current_user_intent() {
        assert!(delete_all_intent("удали все беседы"));
        assert!(delete_all_intent("conversation_delete_all"));
        assert!(!delete_all_intent("покажи беседы"));
        assert!(home_intent("/home"));
        assert!(home_intent("выйди из беседы"));
        assert!(!home_intent("покажи беседы"));
    }

    #[test]
    fn conversation_updated_at_uses_local_date_time() {
        let formatted = format_updated_at("2026-12-04T13:11:35.802Z");
        assert!(!formatted.contains('T'));
        assert!(!formatted.contains('Z'));
        assert!(!formatted.contains(".802"));
        assert!(formatted.starts_with("04.12.2026 "));
    }

    #[test]
    fn creation_only_requests_skip_second_model_turn() {
        assert!(creation_request_is_only("создай новую беседу с названием plants"));
        assert!(creation_request_is_only("создай новую беседу и назови system-management"));
        assert!(!creation_request_is_only("создай беседу work, затем создай файл plan.md"));
        assert!(!creation_request_is_only("создай беседу work и напиши отчёт"));
    }

    #[test]
    fn provider_sections_are_validated_against_actual_search_report() {
        let report = "Фактические провайдеры текущего вызова: Yandex, DeepSeek Basic, DeepSeek Advanced";
        let bad = "## Результат\n### 1. Yandex — ответил\n### 3. DuckDuckGo — не ответил";
        assert_eq!(unexpected_provider_sections(bad, report), vec!["duckduckgo — не ответил"]);
        let good = "## Результат\n### 1. Yandex — ответил\n### 2. DeepSeek Basic — ответил\n### Вывод";
        assert!(unexpected_provider_sections(good, report).is_empty());
    }

    #[test]
    fn sanitized_context_drops_failed_attempts_and_canonicalizes_dsml() {
        let bad = "<｜｜DSML｜｜ calls>\n<｜｜DSML｜｜ invoke name=\"shell_run\">\n<｜｜DSML｜｜ parameter name=\"query\">echo bad";
        let good = "<｜｜DSML｜｜ calls>\n<｜｜DSML｜｜ invoke name=\"shell_run\">\n<｜｜DSML｜｜ parameter name=\"query\">uname -a</｜｜DSML｜｜ parameter>\n</｜｜DSML｜｜ invoke>\n</｜｜DSML｜｜ calls>";
        let messages = vec![
            json!({"role":"system","content":"SYSTEM"}),
            json!({"role":"assistant","content":bad}),
            json!({"role":"user","content":"Ошибка схемы ответа (автоматическое восстановление 1/2): нераспознанный DSML tool call."}),
            json!({"role":"assistant","content":good}),
            json!({"role":"user","content":"ДАННЫЕ (результат инструмента shell_run): Linux"}),
        ];
        let sanitized = sanitize_model_context(&messages);
        assert_eq!(sanitized.len(), 3);
        assert!(sanitized.iter().all(|message| {
            !message["content"].as_str().unwrap_or("").contains("Ошибка схемы ответа")
                && !message["content"].as_str().unwrap_or("").contains("DSML")
        }));
        let canonical = sanitized[1]["content"].as_str().unwrap();
        let action = parse_action(canonical).unwrap();
        assert_eq!(action.action, "shell_run");
        assert_eq!(action.query, "uname -a");
        assert!(canonical.trim_start().starts_with('{'));
    }

    #[test]
    fn context_trimming_keeps_system_and_latest_messages_within_budget() {
        let mut messages = vec![json!({"role":"system","content":"SYSTEM"})];
        for i in 0..20 {
            messages.push(json!({"role":"user","content":format!("message-{i}: {}", "x".repeat(1000))}));
        }
        let trimmed = trim_messages_with_budget(&messages, 5000, 4000);
        assert!(trimmed.len() < messages.len());
        assert_eq!(trimmed[0]["role"], "system");
        assert!(trimmed[0]["content"].as_str().unwrap().starts_with("SYSTEM"));
        assert!(trimmed[0]["content"].as_str().unwrap().contains("СОКРАЩЕНИЕ КОНТЕКСТА"));
        assert!(trimmed.last().unwrap()["content"].as_str().unwrap().starts_with("message-19:"));
        let total: usize = trimmed.iter().map(message_content_chars).sum();
        assert!(total <= 5000, "trimmed context exceeded budget: {total}");
        // Полная история в исходном векторе не изменяется.
        assert_eq!(messages.len(), 21);
        assert!(messages[1]["content"].as_str().unwrap().len() > 1000);
    }

    #[test]
    fn context_trimming_caps_single_giant_message_and_keeps_latest() {
        let big = "a".repeat(1000) + &"b".repeat(1000);
        let messages = vec![
            json!({"role":"system","content":"SYSTEM"}),
            json!({"role":"user","content":big}),
        ];
        let trimmed = trim_messages_with_budget(&messages, 500, 300);
        let content = trimmed.last().unwrap()["content"].as_str().unwrap();
        assert!(content.contains("фрагмент сокращён для контекста"));
        assert!(content.chars().count() < 500);
    }

    #[test]
    fn transport_retry_reason_is_safe_and_specific() {
        assert!(retryable_model_transport_error("поток: error decoding response body"));
        assert!(!retryable_model_transport_error("HTTP 401: unauthorized"));
        assert_eq!(transport_error_reason("поток: error decoding response body"), "соединение оборвалось при чтении ответа");
        assert_eq!(transport_error_reason("поток: connection reset"), "соединение сброшено");
        let status = transport_retry_status("модель завершила пустой поток", 1);
        assert!(status.contains("не завершён"));
        assert!(status.contains("1/2"));
        assert!(status.contains("контекст и выполненные шаги сохранены"));
        assert!(status.contains("фрагмент отброшен"));
    }
}
