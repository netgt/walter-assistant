use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::agent::{Agent, Outcome};
use crate::history::History;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data")]
pub enum UiEvent {
    Status(String),
    Delta(String),
    Reasoning(String),
    Reply { query: String, reply: String },
    ConversationSwitched { name: String, history: Vec<crate::history::Entry> },
    Incoming(String),
    BackgroundEvent { event: crate::ui_event::BackgroundEventData },
    Error(String),
    OpenUrl(String),
    MailCards { items: Vec<crate::ui_event::MailCardData> },
    CalendarCards { items: Vec<crate::ui_event::CalendarCardData> },
    Scoped { conversation: String, event: Box<UiEvent> },
    BusyState { conversation: String, busy: bool },
    StartupHome { history: Vec<crate::history::Entry>, busy: bool },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data")]
enum Request {
    Run { query: String, conversation: Option<String>, #[serde(default)] shared: bool },
    LoadConversation { name: String },
    OpenInitialHome,
    Cancel { conversation: Option<String> },
    Subscribe,
    Ping,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data")]
enum Response {
    Event(UiEvent),
    Pong,
    Error(String),
}

pub fn socket_path() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("walter").join("backend.sock")
}

fn queue_path() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("walter")
        .join("event-queue.json")
}

/// Верхний предел одного IPC-кадра. Полная история длинной беседы может весить
/// несколько мегабайт; слишком низкий лимит делает её недоступной для GUI.
const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;

fn read_line(reader: &mut BufReader<UnixStream>) -> Result<Option<String>, String> {
    let mut line = String::new();
    let count = reader.read_line(&mut line).map_err(|e| e.to_string())?;
    if count == 0 {
        return Ok(None);
    }
    if line.len() > MAX_FRAME_BYTES {
        return Err("backend: слишком большой кадр".to_string());
    }
    Ok(Some(line))
}

fn write_json(stream: &Arc<Mutex<UnixStream>>, value: &impl Serialize) -> Result<(), String> {
    let mut data = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    data.push(b'\n');
    let mut guard = stream.lock().unwrap_or_else(|e| e.into_inner());
    guard.write_all(&data).map_err(|e| e.to_string())
}

fn send_event(stream: &Arc<Mutex<UnixStream>>, event: UiEvent) -> Result<(), String> {
    write_json(stream, &Response::Event(event))
}

#[derive(Default)]
pub struct EventQueue {
    items: VecDeque<UiEvent>,
}

impl EventQueue {
    fn load() -> Self {
        let items = fs::read_to_string(queue_path())
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<UiEvent>>(&raw).ok())
            .unwrap_or_default()
            .into_iter()
            .collect();
        Self { items }
    }

    fn save(&self) {
        let path = queue_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(raw) = serde_json::to_string_pretty(&self.items.iter().collect::<Vec<_>>()) {
            let tmp = path.with_extension("tmp");
            if fs::write(&tmp, raw).is_ok() {
                let _ = fs::rename(tmp, path);
            }
        }
    }

    fn push(&mut self, event: UiEvent) {
        self.items.push_back(event);
        self.save();
    }

    fn drain(&mut self) -> Vec<UiEvent> {
        let items = self.items.drain(..).collect();
        self.save();
        items
    }
}

pub type Clients = Arc<Mutex<Vec<Arc<Mutex<UnixStream>>>>>;

fn is_home_background_event(event: &UiEvent) -> bool {
    matches!(event, UiEvent::Scoped { conversation, event }
        if conversation == "Home" && matches!(event.as_ref(), UiEvent::BackgroundEvent { .. }))
}

fn is_walter_task_event(text: &str) -> bool {
    text.starts_with("[Задача «")
}

fn canonical_conversation_name(name: &str) -> String {
    let slug = crate::conversations::ConversationStore::sanitize(name.trim());
    if slug == "home" { "Home".to_string() } else { slug }
}

pub struct ConversationPool {
    agents: std::collections::HashMap<String, Arc<Mutex<Agent>>>,
    cancels: std::collections::HashMap<String, Arc<std::sync::atomic::AtomicBool>>,
    live_histories: std::collections::HashMap<String, Arc<Mutex<History>>>,
    active_view: String,
}

impl ConversationPool {
    fn new() -> Self {
        let mut pool = Self {
            agents: Default::default(),
            cancels: Default::default(),
            live_histories: Default::default(),
            active_view: "Home".to_string(),
        };
        let home = pool.create_agent("Home", true);
        if crate::conversations::ConversationStore::new().load("Home").is_err() {
            let agent = home.lock().unwrap_or_else(|e| e.into_inner());
            let _ = crate::conversations::ConversationStore::new().save_with_workspace(
                "Home",
                agent.snapshot_for_resume(),
                agent.history.entries.clone(),
                &agent.workspace,
                agent.workspace_explicit,
            );
        }
        pool
    }

    fn create_agent(&mut self, name: &str, allow_new: bool) -> Arc<Mutex<Agent>> {
        let canonical = canonical_conversation_name(name);
        let name = canonical.as_str();
        if let Some(agent) = self.agents.get(name) {
            return agent.clone();
        }
        let store = crate::conversations::ConversationStore::new();
        let saved = store.load(name).ok();
        if saved.is_none() && !allow_new && name != "Home" {
            // Возвращаем новый контекст только для явного /run или Home;
            // load_existing отдельно сообщит об отсутствии беседы.
        }
        let (history, msgs, workspace, workspace_explicit) = if let Some(conversation) = saved {
            (History { entries: conversation.history }, Some(conversation.msgs), conversation.workspace, conversation.workspace_explicit)
        } else if name == "Home" {
            (History::load(), None, crate::conversations::ConversationStore::default_workspace("Home"), false)
        } else {
            (History::default(), None, crate::conversations::ConversationStore::default_workspace(name), false)
        };
        let mut agent = Agent::new(history.clone());
        let live_history = Arc::new(Mutex::new(history));
        agent.workspace = workspace;
        agent.workspace_explicit = workspace_explicit;
        if let Some(msgs) = msgs {
            agent.restore(msgs);
        }
        agent.active_conversation = Some(name.to_string());
        let cancel = agent.cancel.clone();
        let agent = Arc::new(Mutex::new(agent));
        self.cancels.insert(name.to_string(), cancel);
        self.live_histories.insert(name.to_string(), live_history);
        self.agents.insert(name.to_string(), agent.clone());
        agent
    }

    fn agent(&mut self, name: &str) -> Arc<Mutex<Agent>> {
        let canonical = canonical_conversation_name(name);
        self.create_agent(&canonical, true)
    }

    fn cancel(&self, name: &str) -> Option<Arc<std::sync::atomic::AtomicBool>> {
        self.cancels.get(&canonical_conversation_name(name)).cloned()
    }

    fn live_history(&mut self, name: &str) -> Arc<Mutex<History>> {
        let name = canonical_conversation_name(name);
        self.live_histories
            .entry(name.clone())
            .or_insert_with(|| Arc::new(Mutex::new(History::default())))
            .clone()
    }

    fn load(&mut self, name: &str) -> Result<(Vec<crate::history::Entry>, bool), String> {
        let canonical = canonical_conversation_name(name);
        let name = canonical.as_str();
        let known_live = self.agents.contains_key(name) || self.live_histories.contains_key(name);
        if crate::conversations::ConversationStore::new().load(name).is_err() && name != "Home" && !known_live {
            return Err(format!("беседа «{name}» не найдена"));
        }
        let agent = self.agent(name);
        let (history, busy) = match agent.try_lock() {
            Ok(guard) => (guard.history.entries.clone(), false),
            Err(_) => {
                let live = self.live_history(name);
                (live.lock().unwrap_or_else(|e| e.into_inner()).entries.clone(), true)
            }
        };
        self.active_view = name.to_string();
        Ok((history, busy))
    }

    fn note_creation_in_home(&mut self, created: &str) {
        let entry = crate::history::Entry {
            role: "assistant".to_string(),
            content: format!("Создана беседа «{created}»."),
            at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
        };
        let store = crate::conversations::ConversationStore::new();
        let home = self.agent("Home");
        let history = if let Ok(mut guard) = home.try_lock() {
            guard.history.entries.push(entry.clone());
            let history = guard.history.entries.clone();
            let _ = store.save_with_workspace("Home", guard.snapshot_for_resume(), history.clone(), &guard.workspace, guard.workspace_explicit);
            history
        } else if let Ok(saved) = store.load("Home") {
            let live = self.live_history("Home");
            let mut history = live.lock().unwrap_or_else(|e| e.into_inner()).entries.clone();
            if history.is_empty() {
                history = saved.history;
            }
            history.push(entry);
            let _ = store.save_with_workspace("Home", saved.msgs, history.clone(), &saved.workspace, saved.workspace_explicit);
            history
        } else {
            vec![entry]
        };
        let live = self.live_history("Home");
        live.lock().unwrap_or_else(|e| e.into_inner()).entries = history;
    }

    fn note_background_in_home(&mut self, event: &crate::ui_event::BackgroundEventData) {
        let entry = crate::history::Entry {
            role: "background_event".to_string(),
            content: serde_json::to_string(event).unwrap_or_else(|_| "{}".to_string()),
            at: event.at.clone(),
        };
        let store = crate::conversations::ConversationStore::new();
        let home = self.agent("Home");
        let history = if let Ok(mut guard) = home.try_lock() {
            guard.history.entries.push(entry.clone());
            let history = guard.history.entries.clone();
            let _ = store.save_with_workspace("Home", guard.snapshot_for_resume(), history.clone(), &guard.workspace, guard.workspace_explicit);
            history
        } else if let Ok(saved) = store.load("Home") {
            let live = self.live_history("Home");
            let mut history = live.lock().unwrap_or_else(|e| e.into_inner()).entries.clone();
            if history.is_empty() {
                history = saved.history;
            }
            history.push(entry);
            let _ = store.save_with_workspace("Home", saved.msgs, history.clone(), &saved.workspace, saved.workspace_explicit);
            history
        } else {
            vec![entry]
        };
        let live = self.live_history("Home");
        live.lock().unwrap_or_else(|e| e.into_inner()).entries = history;
    }

    fn complete_creation_in_source(&mut self, source: &str, reply: &str, live: &Arc<Mutex<History>>) {
        let store = crate::conversations::ConversationStore::new();
        let Ok(saved) = store.load(source) else { return };
        let mut history = live.lock().unwrap_or_else(|e| e.into_inner());
        let query = history.entries.iter().rev()
            .find(|entry| entry.role == "user")
            .map(|entry| entry.content.clone())
            .unwrap_or_default();
        history.entries.push(crate::history::Entry {
            role: "assistant".to_string(),
            content: reply.to_string(),
            at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
        });
        let mut msgs = saved.msgs;
        msgs.push(serde_json::json!({"role":"user","content":query}));
        msgs.push(serde_json::json!({"role":"assistant","content":serde_json::to_string(&serde_json::json!({"action":"chat","reply":reply})).unwrap_or_default()}));
        let _ = store.save_with_workspace(source, msgs, history.entries.clone(), &saved.workspace, saved.workspace_explicit);
    }

    fn persist_and_rekey(&mut self, requested: &str, agent: &Arc<Mutex<Agent>>) -> String {
        let canonical = canonical_conversation_name(requested);
        let requested = canonical.as_str();
        let (name, snapshot, history, workspace, workspace_explicit) = {
            let guard = agent.lock().unwrap_or_else(|e| e.into_inner());
            let name = guard
                .active_conversation
                .clone()
                .map(|name| canonical_conversation_name(&name))
                .unwrap_or_else(|| requested.to_string());
            (name, guard.snapshot_for_resume(), guard.history.entries.clone(), guard.workspace.clone(), guard.workspace_explicit)
        };
        let _ = crate::conversations::ConversationStore::new().save_with_workspace(&name, snapshot, history.clone(), &workspace, workspace_explicit);
        let live = self.live_history(&name);
        live.lock().unwrap_or_else(|e| e.into_inner()).entries = history.clone();
        if name != requested {
            self.agents.remove(requested);
            self.cancels.remove(requested);
            self.live_histories.remove(requested);
        }
        self.agents.insert(name.clone(), agent.clone());
        if let Some(cancel) = agent.try_lock().ok().map(|guard| guard.cancel.clone()) {
            self.cancels.insert(name.clone(), cancel);
        }
        name
    }
}

fn broadcast(clients: &Clients, queue: &Arc<Mutex<EventQueue>>, event: UiEvent) {
    let mut guard = clients.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_empty() {
        queue.lock().unwrap_or_else(|e| e.into_inner()).push(event);
        return;
    }
    let mut failed = Vec::new();
    let mut delivered = 0usize;
    for (index, client) in guard.iter().enumerate() {
        if send_event(client, event.clone()).is_err() {
            failed.push(index);
        } else {
            delivered += 1;
        }
    }
    for index in failed.into_iter().rev() {
        guard.remove(index);
    }
    if delivered == 0 {
        queue.lock().unwrap_or_else(|e| e.into_inner()).push(event);
    }
}

fn deliver_walter_task_event(
    pool: &Arc<Mutex<ConversationPool>>,
    clients: &Clients,
    queue: &Arc<Mutex<EventQueue>>,
    text: String,
) {
    deliver_background_event(pool, clients, queue, text, "Фоновое задание Walter", None);
}

fn deliver_background_event(
    pool: &Arc<Mutex<ConversationPool>>,
    clients: &Clients,
    queue: &Arc<Mutex<EventQueue>>,
    text: String,
    kind: &str,
    link: Option<String>,
) {
    if text.trim().is_empty() {
        return;
    }
    let event = crate::ui_event::BackgroundEventData {
        source: "Walter".to_string(),
        text,
        at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
        link,
        kind: kind.to_string(),
    };
    pool.lock().unwrap_or_else(|e| e.into_inner()).note_background_in_home(&event);
    crate::background::notify("Walter", &event.text);
    broadcast(
        clients,
        queue,
        UiEvent::Scoped { conversation: "Home".to_string(), event: Box::new(UiEvent::BackgroundEvent { event }) },
    );
}

/// Карточка удалённого события сохраняет полный длинный текст, а не короткий preview.
fn remote_card_text(text: &str) -> String {
    text.trim().chars().take(12_000).collect()
}

/// Новое удалённое email-задание: notification + persistent Home card.
pub fn deliver_remote_task_event(
    pool: &Arc<Mutex<ConversationPool>>,
    clients: &Clients,
    queue: &Arc<Mutex<EventQueue>>,
    source_device: &str,
    query: &str,
    conversation: &str,
) {
    let preview = remote_card_text(query);
    let link = Some(format!("walter://conversation/{}", urlencoding::encode(conversation)));
    deliver_background_event(
        pool,
        clients,
        queue,
        format!("[Удалённое задание от {source_device}]\n{preview}"),
        "Новое удалённое задание",
        link,
    );
}

/// Отправленный результат удалённого задания: notification + persistent Home card.
pub fn deliver_remote_result_event(
    pool: &Arc<Mutex<ConversationPool>>,
    clients: &Clients,
    queue: &Arc<Mutex<EventQueue>>,
    task_id: &str,
    reply: &str,
    conversation: Option<&str>,
) {
    let preview = remote_card_text(reply);
    let link = conversation
        .filter(|name| !name.trim().is_empty())
        .map(|name| format!("walter://conversation/{}", urlencoding::encode(name)));
    deliver_background_event(
        pool,
        clients,
        queue,
        format!("[Результат удалённого задания {task_id}]\n{preview}"),
        "Результат удалённого задания",
        link,
    );
}

struct StreamHandle {
    child: Arc<Mutex<std::process::Child>>,
}

impl Drop for StreamHandle {
    fn drop(&mut self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn spawn_stream_tool(tool: &crate::external_tools::BackgroundTool) -> Option<StreamHandle> {
    use std::process::{Command, Stdio};
    let mut child = Command::new(&tool.executable)
        .arg("--watch")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let child = Arc::new(Mutex::new(child));
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                // Внешние сообщения потребляются, но не становятся событием Walter.
                Ok(_) => {}
            }
        }
    });
    Some(StreamHandle { child })
}

fn start_external_background() {
    std::thread::spawn(move || {
        let mut next_poll: std::collections::HashMap<String, std::time::Instant> = Default::default();
        let mut streams: std::collections::HashMap<String, StreamHandle> = Default::default();
        loop {
            let registry = crate::external_tools::ExternalTools::scan(&crate::tools::core_action_names());
            if let Ok(registry) = registry {
                let tools = registry.background_tools();
                let desired_streams: std::collections::HashSet<String> = tools
                    .iter()
                    .filter(|tool| tool.spec.mode == "stream")
                    .map(|tool| tool.name.clone())
                    .collect();
                let stale: Vec<String> = streams
                    .iter()
                    .filter(|(name, handle)| {
                        !desired_streams.contains(*name)
                            || handle.child.lock().unwrap_or_else(|e| e.into_inner()).try_wait().ok().flatten().is_some()
                    })
                    .map(|(name, _)| name.clone())
                    .collect();
                for name in stale {
                    if let Some(handle) = streams.remove(&name) {
                        let mut child = handle.child.lock().unwrap_or_else(|e| e.into_inner());
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                }
                for tool in tools.iter().filter(|tool| tool.spec.mode == "stream") {
                    if !streams.contains_key(&tool.name) {
                        if let Some(handle) = spawn_stream_tool(tool) {
                            streams.insert(tool.name.clone(), handle);
                        }
                    }
                }
                for tool in tools.iter().filter(|tool| tool.spec.mode != "stream") {
                    let due = next_poll.get(&tool.name).map(|at| *at <= std::time::Instant::now()).unwrap_or(true);
                    if !due {
                        continue;
                    }
                    next_poll.insert(
                        tool.name.clone(),
                        std::time::Instant::now() + Duration::from_secs(tool.spec.interval_secs.max(5)),
                    );
                    // Poll поддерживает cursor/state инструмента; письма и сообщения
                    // не становятся системными уведомлениями или картами Walter.
                    let _ = registry.execute(&tool.spec.action, serde_json::json!({}));
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

pub fn run_daemon() -> Result<(), String> {
    let path = socket_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if path.exists() {
        if UnixStream::connect(&path).is_ok() {
            return Err("walterd уже запущен".to_string());
        }
        fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    let listener = UnixListener::bind(&path).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }

    let pool = Arc::new(Mutex::new(ConversationPool::new()));
    let clients: Clients = Arc::new(Mutex::new(Vec::new()));
    let queue = Arc::new(Mutex::new(EventQueue::load()));

    let (background_sender, background_receiver) = std::sync::mpsc::channel::<UiEvent>();
    crate::background::run_worker(background_sender);
    start_external_background();
    crate::remote_mail::spawn_remote_mail_worker(pool.clone(), clients.clone(), queue.clone());
    {
        let pool = pool.clone();
        let clients = clients.clone();
        let queue = queue.clone();
        std::thread::spawn(move || {
            while let Ok(event) = background_receiver.recv() {
                match event {
                    UiEvent::Incoming(text) if is_walter_task_event(&text) => {
                        deliver_walter_task_event(&pool, &clients, &queue, text);
                    }
                    UiEvent::Incoming(_) => {}
                    other => broadcast(&clients, &queue, other),
                }
            }
        });
    }

    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(_) => continue,
        };
        let pool = pool.clone();
        let clients = clients.clone();
        let queue = queue.clone();
        std::thread::spawn(move || {
            let _ = handle_client(stream, pool, clients, queue);
        });
    }
    Ok(())
}

fn handle_client(
    stream: UnixStream,
    pool: Arc<Mutex<ConversationPool>>,
    clients: Clients,
    queue: Arc<Mutex<EventQueue>>,
) -> Result<(), String> {
    let writer = Arc::new(Mutex::new(stream.try_clone().map_err(|e| e.to_string())?));
    let mut reader = BufReader::new(stream);
    let Some(line) = read_line(&mut reader)? else { return Ok(()) };
    let request: Request = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    match request {
        Request::Ping => write_json(&writer, &Response::Pong),
        Request::Cancel { conversation } => {
            let name = conversation.map(|name| canonical_conversation_name(&name)).unwrap_or_else(|| pool.lock().unwrap_or_else(|e| e.into_inner()).active_view.clone());
            if let Some(cancel) = pool.lock().unwrap_or_else(|e| e.into_inner()).cancel(&name) {
                cancel.store(true, Ordering::SeqCst);
            }
            write_json(&writer, &Response::Pong)
        }
        Request::Subscribe => {
            let queued = queue.lock().unwrap_or_else(|e| e.into_inner()).drain();
            for event in queued {
                // Home history уже сохранила эту карточку; повторная доставка
                // из offline queue создала бы дубль после OpenInitialHome.
                if is_home_background_event(&event) {
                    continue;
                }
                send_event(&writer, event)?;
            }
            clients.lock().unwrap_or_else(|e| e.into_inner()).push(writer.clone());
            // Удерживаем подписку, пока GUI не закроет сокет.
            let mut raw = reader.into_inner();
            let mut byte = [0u8; 1];
            while raw.read(&mut byte).unwrap_or(0) == 1 {}
            let mut guard = clients.lock().unwrap_or_else(|e| e.into_inner());
            guard.retain(|client| !Arc::ptr_eq(client, &writer));
            Ok(())
        }
        Request::Run { query, conversation, shared } => {
            let name = conversation.map(|name| canonical_conversation_name(&name)).unwrap_or_else(|| pool.lock().unwrap_or_else(|e| e.into_inner()).active_view.clone());
            run_query_on_daemon(query, name, writer, pool, clients, shared)
        }
        Request::LoadConversation { name } => {
            let name = canonical_conversation_name(&name);
            let result = pool.lock().unwrap_or_else(|e| e.into_inner()).load(&name);
            match result {
                Ok((history, busy)) => {
                    send_event(&writer, UiEvent::ConversationSwitched { name: name.clone(), history })?;
                    send_event(&writer, UiEvent::BusyState { conversation: name, busy })?;
                    write_json(&writer, &Response::Pong)
                }
                Err(message) => write_json(&writer, &Response::Error(message)),
            }
        }
        Request::OpenInitialHome => {
            let result = pool.lock().unwrap_or_else(|e| e.into_inner()).load("Home");
            match result {
                Ok((history, busy)) => {
                    send_event(&writer, UiEvent::StartupHome { history, busy })?;
                    write_json(&writer, &Response::Pong)
                }
                Err(message) => write_json(&writer, &Response::Error(message)),
            }
        }
    }
}

fn send_scoped(
    writer: &Arc<Mutex<UnixStream>>,
    conversation: &str,
    event: UiEvent,
) -> Result<(), String> {
    send_event(writer, UiEvent::Scoped { conversation: conversation.to_string(), event: Box::new(event) })
}

fn broadcast_subscribers(clients: &Clients, event: UiEvent) {
    let mut guard = clients.lock().unwrap_or_else(|e| e.into_inner());
    let mut failed = Vec::new();
    for (index, client) in guard.iter().enumerate() {
        if send_event(client, event.clone()).is_err() {
            failed.push(index);
        }
    }
    for index in failed.into_iter().rev() {
        guard.remove(index);
    }
}

fn send_live_event(
    writer: &Arc<Mutex<UnixStream>>,
    clients: &Clients,
    shared: bool,
    event: UiEvent,
) -> Result<(), String> {
    let result = send_event(writer, event.clone());
    if shared {
        broadcast_subscribers(clients, event);
    }
    result
}

fn send_live_scoped(
    writer: &Arc<Mutex<UnixStream>>,
    clients: &Clients,
    shared: bool,
    conversation: &str,
    event: UiEvent,
) -> Result<(), String> {
    send_live_event(
        writer,
        clients,
        shared,
        UiEvent::Scoped { conversation: conversation.to_string(), event: Box::new(event) },
    )
}

fn run_query_on_daemon(
    query: String,
    conversation: String,
    writer: Arc<Mutex<UnixStream>>,
    pool: Arc<Mutex<ConversationPool>>,
    clients: Clients,
    shared: bool,
) -> Result<(), String> {
    let agent = pool.lock().unwrap_or_else(|e| e.into_inner()).agent(&conversation);
    let live_history = pool.lock().unwrap_or_else(|e| e.into_inner()).live_history(&conversation);
    let live_run_start = live_history.lock().unwrap_or_else(|e| e.into_inner()).entries.len();
    live_history.lock().unwrap_or_else(|e| e.into_inner()).entries.push(crate::history::Entry {
        role: "user".to_string(),
        content: query.clone(),
        at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
    });
    let config = crate::config::Config::load();
    if config.api_key.is_empty() {
        send_live_scoped(&writer, &clients, shared, &conversation, UiEvent::Error("Нет api_key в настройках.".to_string()))?;
        send_live_scoped(&writer, &clients, shared, &conversation, UiEvent::Status("Готов".to_string()))?;
        return Ok(());
    }
    let forward_ui = Arc::new(AtomicBool::new(true));
    {
        let writer = writer.clone();
        let clients = clients.clone();
        let running = forward_ui.clone();
        let conversation = conversation.clone();
        let live_history = live_history.clone();
        std::thread::spawn(move || {
            while running.load(Ordering::SeqCst) {
                for request in crate::ui_event::drain() {
                    let (role, payload, event) = match request {
                        crate::ui_event::UiRequest::OpenUrl(url) => {
                            let _ = send_live_scoped(&writer, &clients, shared, &conversation, UiEvent::OpenUrl(url));
                            continue;
                        }
                        crate::ui_event::UiRequest::MailCards(items) => {
                            let payload = serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_string());
                            ("mail_cards", payload, UiEvent::MailCards { items })
                        }
                        crate::ui_event::UiRequest::CalendarCards(items) => {
                            let payload = serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_string());
                            ("calendar_cards", payload, UiEvent::CalendarCards { items })
                        }
                    };
                    live_history.lock().unwrap_or_else(|e| e.into_inner()).entries.push(crate::history::Entry {
                        role: role.to_string(),
                        content: payload,
                        at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
                    });
                    let _ = send_live_scoped(&writer, &clients, shared, &conversation, event);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let snapshot_for_steps = agent.lock().unwrap_or_else(|e| e.into_inner()).snapshot_for_resume();
    let workspace_for_steps = agent.lock().unwrap_or_else(|e| e.into_inner()).workspace.clone();
    let workspace_explicit_for_steps = agent.lock().unwrap_or_else(|e| e.into_inner()).workspace_explicit;
    let result = runtime.block_on(async {
        let mut guard = agent.lock().unwrap_or_else(|e| e.into_inner());
        let status = {
            let writer = writer.clone();
            let clients = clients.clone();
            let conversation = conversation.clone();
            let live_history = live_history.clone();
            let snapshot_for_steps = snapshot_for_steps.clone();
            let workspace_for_steps = workspace_for_steps.clone();
            move |text: String| {
                let recovery_status = text.starts_with("Ответ модели не завершён") || text.starts_with("Исправляю JSON-формат");
                if text == "step" || text.starts_with("tool:") || recovery_status {
                    let title = if recovery_status {
                        "Восстановление ответа"
                    } else {
                        text.strip_prefix("tool:").map(|action| crate::tools::tool_label(action)).unwrap_or("Думаю")
                    };
                    live_history.lock().unwrap_or_else(|e| e.into_inner()).entries.push(crate::history::Entry {
                        role: "step".to_string(),
                        content: title.to_string(),
                        at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
                    });
                    let entries = live_history.lock().unwrap_or_else(|e| e.into_inner()).entries.clone();
                    let _ = crate::conversations::ConversationStore::new().save_with_workspace(
                        &conversation,
                        snapshot_for_steps.clone(),
                        entries,
                        &workspace_for_steps,
                        workspace_explicit_for_steps,
                    );
                }
                if recovery_status {
                    eprintln!("walterd: {conversation}: {text}");
                }
                let _ = send_live_scoped(&writer, &clients, shared, &conversation, UiEvent::Status(text));
            }
        };
        let delta = {
            let writer = writer.clone();
            let clients = clients.clone();
            let conversation = conversation.clone();
            move |text: String| { let _ = send_live_scoped(&writer, &clients, shared, &conversation, UiEvent::Delta(text)); }
        };
        let reasoning = {
            let writer = writer.clone();
            let clients = clients.clone();
            let conversation = conversation.clone();
            let live_history = live_history.clone();
            move |text: String| {
                let mut history = live_history.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(last) = history.entries.last_mut().filter(|entry| entry.role == "reasoning") {
                    last.content.push_str(&text);
                } else {
                    history.entries.push(crate::history::Entry {
                        role: "reasoning".to_string(),
                        content: text.clone(),
                        at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
                    });
                }
                drop(history);
                let _ = send_live_scoped(&writer, &clients, shared, &conversation, UiEvent::Reasoning(text));
            }
        };
        guard.start(&query, &config.api_key, &config.base_url, status, delta, reasoning).await
    });
    let creation_only_reply = match &result {
        Ok(Outcome::Reply(reply)) if agent.lock().unwrap_or_else(|e| e.into_inner()).creation_only_switch => Some(reply.clone()),
        _ => None,
    };
    if let Some(reply) = creation_only_reply {
        pool.lock().unwrap_or_else(|e| e.into_inner()).complete_creation_in_source(&conversation, &reply, &live_history);
        {
            let mut guard = agent.lock().unwrap_or_else(|e| e.into_inner());
            guard.history.entries.clear();
            guard.msgs.truncate(1);
            guard.fresh_history = false;
            guard.creation_only_switch = false;
        }
        let final_name = pool.lock().unwrap_or_else(|e| e.into_inner()).persist_and_rekey(&conversation, &agent);
        pool.lock().unwrap_or_else(|e| e.into_inner()).active_view = final_name.clone();
        send_live_event(&writer, &clients, shared, UiEvent::ConversationSwitched { name: final_name.clone(), history: Vec::new() })?;
        send_live_event(&writer, &clients, shared, UiEvent::BusyState { conversation: final_name.clone(), busy: false })?;
        send_live_scoped(&writer, &clients, shared, &final_name, UiEvent::Status("Готов".to_string()))?;
        forward_ui.store(false, Ordering::SeqCst);
        return Ok(());
    }
    if matches!(result, Ok(Outcome::Reply(_)) | Err(_)) {
        let mut live = live_history.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(Outcome::Reply(reply)) = &result {
            live.entries.push(crate::history::Entry {
                role: "assistant".to_string(),
                content: reply.clone(),
                at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
            });
        }
        let mut guard = agent.lock().unwrap_or_else(|e| e.into_inner());
        let fresh_new = guard.fresh_history;
        guard.fresh_history = false;
        guard.history.entries = if fresh_new {
            live.entries[live_run_start.min(live.entries.len())..].to_vec()
        } else {
            live.entries.clone()
        };
    }
    let final_name = pool.lock().unwrap_or_else(|e| e.into_inner()).persist_and_rekey(&conversation, &agent);
    match result {
        Ok(Outcome::Reply(reply)) => {
            if final_name != conversation {
                if conversation == "Home" {
                    pool.lock().unwrap_or_else(|e| e.into_inner()).note_creation_in_home(&final_name);
                }
                pool.lock().unwrap_or_else(|e| e.into_inner()).active_view = final_name.clone();
                let mut history = agent.lock().unwrap_or_else(|e| e.into_inner()).history.entries.clone();
                if history.last().is_some_and(|entry| entry.role == "assistant" && entry.content == reply) {
                    history.pop();
                }
                send_live_event(&writer, &clients, shared, UiEvent::ConversationSwitched { name: final_name.clone(), history })?;
                send_live_event(&writer, &clients, shared, UiEvent::BusyState { conversation: final_name.clone(), busy: false })?;
            }
            send_live_scoped(&writer, &clients, shared, &final_name, UiEvent::Reply { query, reply })?;
        }
        Ok(Outcome::ConversationSwitched { name, history }) => {
            pool.lock().unwrap_or_else(|e| e.into_inner()).active_view = name.clone();
            send_live_event(&writer, &clients, shared, UiEvent::ConversationSwitched { name: name.clone(), history })?;
            send_live_event(&writer, &clients, shared, UiEvent::BusyState { conversation: name, busy: false })?;
        }
        Err(message) => send_live_scoped(&writer, &clients, shared, &final_name, UiEvent::Error(message))?,
    }
    send_live_scoped(&writer, &clients, shared, &final_name, UiEvent::Status("Готов".to_string()))?;
    forward_ui.store(false, Ordering::SeqCst);
    Ok(())
}

pub fn ping() -> bool {
    let Ok(mut stream) = UnixStream::connect(socket_path()) else { return false };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let Ok(mut request) = serde_json::to_vec(&Request::Ping) else { return false };
    request.push(b'\n');
    if stream.write_all(&request).is_err() {
        return false;
    }
    let mut reader = BufReader::new(stream);
    read_line(&mut reader).ok().flatten().is_some()
}

pub fn ensure_daemon() -> Result<(), String> {
    if ping() {
        return Ok(());
    }
    let _ = std::process::Command::new("systemctl")
        .args(["--user", "start", "walterd.service"])
        .output();
    for _ in 0..30 {
        if ping() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("walterd недоступен: проверь systemctl --user status walterd".to_string())
}

fn is_ready_event(event: &UiEvent) -> bool {
    match event {
        UiEvent::Status(text) => text == "Готов",
        UiEvent::Scoped { event, .. } => is_ready_event(event),
        _ => false,
    }
}

pub fn run_query(query: String, sender: std::sync::mpsc::Sender<UiEvent>) -> Result<(), String> {
    run_query_in(String::new(), query, sender)
}

pub fn run_query_in(
    conversation: String,
    query: String,
    sender: std::sync::mpsc::Sender<UiEvent>,
) -> Result<(), String> {
    run_query_with_mode(conversation, query, sender, false)
}

/// Выполнение удалённого задания без GTK subscribers. Используется remote mail worker.
pub fn execute_remote_agent_query(
    pool: Arc<Mutex<ConversationPool>>,
    conversation: String,
    query: String,
    source_device: String,
    clients: Clients,
) -> Result<String, String> {
    let config = crate::config::Config::load();
    let local_device = config.device_id.clone();
    let agent = pool.lock().unwrap_or_else(|e| e.into_inner()).agent(&conversation);
    let workspace = agent.lock().unwrap_or_else(|e| e.into_inner()).workspace.clone();
    std::fs::create_dir_all(&workspace).map_err(|e| format!("remote workspace: {e}"))?;
    let live_history = pool.lock().unwrap_or_else(|e| e.into_inner()).live_history(&conversation);
    {
        let mut guard = agent.lock().unwrap_or_else(|e| e.into_inner());
        guard.remote_execution = true;
        let needs_marker = guard.history.entries.last().map(|entry| entry.role != "step" || entry.content != "Получено удалённое задание").unwrap_or(true);
        if needs_marker {
            guard.history.entries.push(crate::history::Entry {
                role: "step".to_string(),
                content: "Получено удалённое задание".to_string(),
                at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
            });
            live_history.lock().unwrap_or_else(|e| e.into_inner()).entries.push(crate::history::Entry {
                role: "step".to_string(),
                content: "Получено удалённое задание".to_string(),
                at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
            });
        }
        let entries = live_history.lock().unwrap_or_else(|e| e.into_inner()).entries.clone();
        let _ = crate::conversations::ConversationStore::new().save_with_workspace(
            &conversation,
            guard.snapshot_for_resume(),
            entries,
            &workspace,
            guard.workspace_explicit,
        );
    }
    broadcast_subscribers(&clients, UiEvent::BusyState { conversation: conversation.clone(), busy: true });
    let query = format!(
        "УДАЛЁННОЕ ЗАДАНИЕ от {source_device}. Выполняй ЛОКАЛЬНО на устройстве {local_device}. Не пересылай это задание через remote_send. После выполнения верни обычный chat с результатом.\n\nЗапрос:\n{query}"
    );
    let (writer_stream, reader_stream) = UnixStream::pair().map_err(|e| e.to_string())?;
    let writer = Arc::new(Mutex::new(writer_stream));
    let (sender, receiver) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut reader = BufReader::new(reader_stream);
        while let Ok(Some(line)) = read_line(&mut reader) {
            match serde_json::from_str::<Response>(&line) {
                Ok(Response::Event(UiEvent::Reply { reply, .. })) => {
                    let _ = sender.send(Ok(reply));
                    return;
                }
                Ok(Response::Event(UiEvent::Scoped { event, .. })) if matches!(event.as_ref(), UiEvent::Reply { .. }) => {
                    if let UiEvent::Reply { reply, .. } = *event {
                        let _ = sender.send(Ok(reply));
                        return;
                    }
                }
                Ok(Response::Error(message)) => {
                    let _ = sender.send(Err(message));
                    return;
                }
                _ => {}
            }
        }
        let _ = sender.send(Err("Agent loop завершился без финального ответа.".to_string()));
    });
    let result = run_query_on_daemon(query, conversation, writer, pool, clients, true);
    let result = match result {
        Err(message) => Err(message),
        Ok(()) => receiver.recv().unwrap_or_else(|_| Err("Не удалось получить ответ Agent loop.".to_string())),
    };
    let _ = reader.join();
    agent.lock().unwrap_or_else(|e| e.into_inner()).remote_execution = false;
    result
}

/// Запуск из Quick/CLI: stream дополнительно рассылается GTK subscribers.
pub fn run_query_shared(
    conversation: String,
    query: String,
    sender: std::sync::mpsc::Sender<UiEvent>,
) -> Result<(), String> {
    run_query_with_mode(conversation, query, sender, true)
}

fn run_query_with_mode(
    conversation: String,
    query: String,
    sender: std::sync::mpsc::Sender<UiEvent>,
    shared: bool,
) -> Result<(), String> {
    ensure_daemon()?;
    let mut stream = UnixStream::connect(socket_path()).map_err(|e| e.to_string())?;
    let conversation = if conversation.trim().is_empty() { None } else { Some(conversation) };
    let mut request = serde_json::to_vec(&Request::Run { query, conversation, shared }).map_err(|e| e.to_string())?;
    request.push(b'\n');
    stream.write_all(&request).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut completed = false;
    while let Some(line) = read_line(&mut reader)? {
        let response: Response = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        match response {
            Response::Event(event) => {
                let done = is_ready_event(&event);
                let _ = sender.send(event);
                if done {
                    completed = true;
                    break;
                }
            }
            Response::Error(message) => return Err(message),
            Response::Pong => {}
        }
    }
    if completed {
        Ok(())
    } else {
        Err("walterd закрыл соединение до завершения запроса".to_string())
    }
}

pub fn cancel() -> Result<(), String> {
    cancel_conversation(String::new())
}

pub fn cancel_conversation(conversation: String) -> Result<(), String> {
    let mut stream = UnixStream::connect(socket_path()).map_err(|e| e.to_string())?;
    let conversation = if conversation.trim().is_empty() { None } else { Some(conversation) };
    let mut request = serde_json::to_vec(&Request::Cancel { conversation }).map_err(|e| e.to_string())?;
    request.push(b'\n');
    stream.write_all(&request).map_err(|e| e.to_string())
}

pub fn load_conversation(
    name: String,
    sender: std::sync::mpsc::Sender<UiEvent>,
) -> Result<(), String> {
    load_request(Request::LoadConversation { name }, sender)
}

pub fn open_initial_home(sender: std::sync::mpsc::Sender<UiEvent>) -> Result<(), String> {
    load_request(Request::OpenInitialHome, sender)
}

fn load_request(request: Request, sender: std::sync::mpsc::Sender<UiEvent>) -> Result<(), String> {
    ensure_daemon()?;
    let mut stream = UnixStream::connect(socket_path()).map_err(|e| e.to_string())?;
    let mut request = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
    request.push(b'\n');
    stream.write_all(&request).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    while let Some(line) = read_line(&mut reader)? {
        match serde_json::from_str::<Response>(&line).map_err(|e| e.to_string())? {
            Response::Event(event) => {
                let _ = sender.send(event);
            }
            Response::Error(message) => return Err(message),
            Response::Pong => return Ok(()),
        }
    }
    Err("walterd закрыл соединение при переключении беседы".to_string())
}

pub fn subscribe(sender: std::sync::mpsc::Sender<UiEvent>) {
    std::thread::spawn(move || loop {
        if ensure_daemon().is_err() {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        let result = subscribe_once(sender.clone());
        if result.is_err() {
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

fn subscribe_once(sender: std::sync::mpsc::Sender<UiEvent>) -> Result<(), String> {
    let mut stream = UnixStream::connect(socket_path()).map_err(|e| e.to_string())?;
    let mut request = serde_json::to_vec(&Request::Subscribe).map_err(|e| e.to_string())?;
    request.push(b'\n');
    stream.write_all(&request).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    while let Some(line) = read_line(&mut reader)? {
        if let Ok(Response::Event(event)) = serde_json::from_str::<Response>(&line) {
            let _ = sender.send(event);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_event_detection_handles_scoped_status() {
        let event = UiEvent::Scoped {
            conversation: "Home".to_string(),
            event: Box::new(UiEvent::Status("Готов".to_string())),
        };
        assert!(is_ready_event(&event));
        assert!(!is_ready_event(&UiEvent::Status("Думаю".to_string())));
        assert!(is_walter_task_event("[Задача «test»]\nрезультат"));
        assert!(!is_walter_task_event("Telegram «test»: message"));
    }

    #[test]
    fn background_event_is_scoped_to_home_and_serializable() {
        let data = crate::ui_event::BackgroundEventData {
            source: "Walter Test".to_string(),
            text: "placeholder".to_string(),
            at: "07.12.2026 17:00:00".to_string(),
            link: None,
            kind: String::new(),
        };
        let event = UiEvent::Scoped {
            conversation: "Home".to_string(),
            event: Box::new(UiEvent::BackgroundEvent { event: data }),
        };
        let raw = serde_json::to_string(&event).unwrap();
        assert!(is_home_background_event(&event));
        let restored: UiEvent = serde_json::from_str(&raw).unwrap();
        match restored {
            UiEvent::Scoped { conversation, event } => {
                assert_eq!(conversation, "Home");
                assert!(matches!(*event, UiEvent::BackgroundEvent { .. }));
            }
            _ => panic!("background event lost scope"),
        }
    }

    #[test]
    fn shared_stream_reaches_origin_and_subscriber_without_normal_duplicates() {
        let (origin, mut origin_reader) = UnixStream::pair().unwrap();
        let (subscriber, mut subscriber_reader) = UnixStream::pair().unwrap();
        let mut origin_reader = BufReader::new(origin_reader);
        let mut subscriber_reader = BufReader::new(subscriber_reader);
        let writer = Arc::new(Mutex::new(origin));
        let clients: Clients = Arc::new(Mutex::new(vec![Arc::new(Mutex::new(subscriber))]));

        send_live_event(&writer, &clients, true, UiEvent::Status("shared".to_string())).unwrap();
        assert!(read_line(&mut origin_reader).unwrap().is_some());
        assert!(read_line(&mut subscriber_reader).unwrap().is_some());

        send_live_event(&writer, &clients, false, UiEvent::Status("normal".to_string())).unwrap();
        assert!(read_line(&mut origin_reader).unwrap().is_some());
        subscriber_reader.get_ref().set_nonblocking(true).unwrap();
        assert!(read_line(&mut subscriber_reader).is_err());
    }

    #[test]
    fn remote_cards_keep_long_text() {
        let text = "x".repeat(13_000);
        assert_eq!(remote_card_text(&text).chars().count(), 12_000);
    }
}
