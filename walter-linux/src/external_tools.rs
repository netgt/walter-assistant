//! Динамический реестр внешних инструментов Walter.
//!
//! Ищет манифесты `*.json` в системном каталоге `/usr/lib/walter/tools.d`
//! и пользовательском `~/.local/share/walter/tools.d`. Пользовательский
//! манифест имеет приоритет над системным с тем же именем. Состояние
//! enabled/disabled хранится в `~/.local/share/walter/tools-state.json`.
//!
//! Внешний инструмент не может перекрыть базовые core-действия (их список
//! передаётся в [`ExternalTools::scan`]), а дубликат действия среди активных
//! инструментов считается ошибкой.
//!
//! Запуск: JSON [`ToolRequest`] пишется на stdin процесса, один
//! [`ToolResponse`] читается из stdout. stderr ограничен 20 КиБ, stdout — 2 МиБ,
//! таймаут — из действия или 60 с по умолчанию; по таймауту процесс убивается.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::tool_protocol::{BackgroundSpec, ToolAction, ToolManifest, ToolRequest, ToolResponse, PROTOCOL_VERSION};

/// Системный каталог манифестов внешних инструментов.
pub const SYSTEM_TOOLS_DIR: &str = "/usr/lib/walter/tools.d";

/// Предел stdout процесса (2 МиБ).
const MAX_STDOUT_BYTES: usize = 2 * 1024 * 1024;
/// Предел stderr процесса (20 КиБ).
const MAX_STDERR_BYTES: usize = 20 * 1024;

/// Счётчик для уникальных request_id в рамках процесса.
static REQUEST_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolSource {
    System,
    User,
}

#[derive(Debug, Clone)]
struct ResolvedTool {
    manifest: ToolManifest,
    source: ToolSource,
    /// Каталог манифеста (для разрешения относительного executable).
    dir: PathBuf,
    /// Полный путь к файлу манифеста.
    file: PathBuf,
    enabled: bool,
}

#[derive(Debug, Clone)]
struct ResolvedAction {
    tool: String,
    executable: PathBuf,
    action: ToolAction,
}

/// Сериализуемое состояние enabled/disabled (в `tools-state.json`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct ToolsState {
    /// Имена отключённых инструментов; отсутствующие считаются включёнными.
    disabled: Vec<String>,
}

impl ToolsState {
    fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }
}

/// Реестр внешних инструментов.
#[derive(Debug)]
pub struct ExternalTools {
    system_dir: PathBuf,
    user_dir: PathBuf,
    state_path: PathBuf,
    core_actions: HashSet<String>,
    tools: Vec<ResolvedTool>,
    /// action -> исполняемое действие (только активные инструменты).
    index: HashMap<String, ResolvedAction>,
    /// Имена отключённых инструментов (в нижнем регистре).
    disabled: HashSet<String>,
    /// Предупреждения о пропущенных/невалидных манифестах.
    warnings: Vec<String>,
}

/// Активный фоновый процесс, разрешённый манифестом.
#[derive(Debug, Clone)]
pub struct BackgroundTool {
    pub name: String,
    pub executable: PathBuf,
    pub spec: BackgroundSpec,
}

impl ExternalTools {
    /// Просканировать каталоги по умолчанию (system + user) и построить реестр.
    pub fn scan(core_actions: &[String]) -> Result<Self, String> {
        Self::scan_at(
            PathBuf::from(SYSTEM_TOOLS_DIR),
            user_tools_dir(),
            state_path(),
            core_actions,
        )
    }

    /// Просканировать указанные каталоги (нужно для тестов и кастомных путей).
    pub fn scan_at(
        system_dir: PathBuf,
        user_dir: PathBuf,
        state_path: PathBuf,
        core_actions: &[String],
    ) -> Result<Self, String> {
        let mut this = ExternalTools {
            system_dir,
            user_dir,
            state_path,
            core_actions: core_actions.iter().cloned().collect(),
            tools: Vec::new(),
            index: HashMap::new(),
            disabled: HashSet::new(),
            warnings: Vec::new(),
        };
        this.reload()?;
        Ok(this)
    }

    /// Выполнить внешнее действие. `None` — действие не принадлежит внешним
    /// инструментам (значит, его должен обработать базовый диспетчер).
    pub fn execute(&self, action: &str, args: Value) -> Option<Result<String, String>> {
        let resolved = self.index.get(action)?;
        let cwd = args
            .get("cwd")
            .and_then(|value| value.as_str())
            .filter(|value| !value.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                std::env::current_dir()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|_| ".".to_string())
            });
        let request = ToolRequest {
            protocol: PROTOCOL_VERSION.to_string(),
            request_id: next_request_id(),
            action: action.to_string(),
            args,
            cwd: cwd.clone(),
        };
        let request_json = match serde_json::to_string(&request) {
            Ok(s) => s,
            Err(e) => return Some(Err(format!("внешний инструмент: сериализация запроса: {e}"))),
        };
        let timeout = Duration::from_secs(resolved.action.timeout_secs.max(1));
        Some(run_tool(&resolved.executable, &cwd, &request_json, timeout))
    }

    /// Фоновые poll/stream действия активных инструментов.
    pub fn background_tools(&self) -> Vec<BackgroundTool> {
        self.tools
            .iter()
            .filter(|tool| tool.enabled)
            .filter_map(|tool| {
                let spec = tool.manifest.background.clone()?;
                if !spec.enabled || spec.action.trim().is_empty() {
                    return None;
                }
                Some(BackgroundTool {
                    name: tool.manifest.name.clone(),
                    executable: resolve_executable(&tool.dir, &tool.manifest.executable),
                    spec,
                })
            })
            .collect()
    }

    /// Описания/usage активных инструментов для системного промпта модели.
    pub fn help_text(&self) -> String {
        let active: Vec<&ResolvedTool> = self.tools.iter().filter(|t| t.enabled).collect();
        if active.is_empty() {
            return "Внешние инструменты не найдены.".to_string();
        }
        let mut out = String::from("Внешние инструменты (действие — в \"action\"):\n");
        for tool in active {
            let header = if tool.manifest.description.trim().is_empty() {
                format!("## {}", tool.manifest.name)
            } else {
                format!("## {} — {}", tool.manifest.name, tool.manifest.description)
            };
            out.push_str(&header);
            out.push('\n');
            for a in &tool.manifest.actions {
                if a.hidden {
                    continue;
                }
                let mut line = format!("- {}: {}", a.name, a.description);
                if !a.usage.trim().is_empty() {
                    line.push_str(&format!("; usage: {}", a.usage));
                }
                out.push_str(&line);
                out.push('\n');
            }
        }
        out
    }

    /// Список инструментов без секретов и без args.
    pub fn list_text(&self) -> String {
        if self.tools.is_empty() {
            return "Внешние инструменты не найдены.".to_string();
        }
        let mut lines = Vec::new();
        for tool in &self.tools {
            let state = if tool.enabled { "включён" } else { "отключён" };
            let source = match tool.source {
                ToolSource::System => "system",
                ToolSource::User => "user",
            };
            lines.push(format!(
                "{} [{}] — {state} — {} действие(й)",
                tool.manifest.name,
                source,
                tool.manifest.actions.len()
            ));
        }
        lines.join("\n")
    }

    /// Предупреждения о пропущенных/невалидных манифестах после scan.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Скопировать файл манифеста в пользовательский каталог. Код инструмента
    /// при регистрации НЕ исполняется (проверяется только структура манифеста).
    pub fn add_manifest(&mut self, path: &str) -> Result<String, String> {
        let src = Path::new(path);
        if !src.is_file() {
            return Err(format!("файл манифеста не найден: {}", src.display()));
        }
        let raw = fs::read_to_string(src)
            .map_err(|e| format!("читать {}: {e}", src.display()))?;
        let manifest: ToolManifest = serde_json::from_str(&raw)
            .map_err(|e| format!("{}: неверный JSON: {e}", src.display()))?;
        manifest.validate()?;
        for a in &manifest.actions {
            if self.core_actions.contains(&a.name) {
                return Err(format!(
                    "действие «{}» перекрывает core-действие — регистрация отклонена",
                    a.name
                ));
            }
            if let Some(existing) = self.index.get(&a.name) {
                return Err(format!(
                    "действие «{}» уже определено в инструменте «{}»",
                    a.name, existing.tool
                ));
            }
        }
        let file_name = sanitize_file_name(&manifest.name);
        let dest = self.user_dir.join(format!("{file_name}.json"));
        fs::create_dir_all(&self.user_dir)
            .map_err(|e| format!("создать {}: {e}", self.user_dir.display()))?;
        fs::write(&dest, &raw)
            .map_err(|e| format!("записать {}: {e}", dest.display()))?;
        self.reload()?;
        Ok(format!(
            "инструмент «{}» зарегистрирован: {}",
            manifest.name,
            dest.display()
        ))
    }

    /// Удалить инструмент. User-манифест удаляется с диска; system-манифест —
    /// только отключается (root-файлы не трогаются).
    pub fn remove(&mut self, name: &str) -> Result<String, String> {
        let Some(tool) = self
            .tools
            .iter()
            .find(|t| t.manifest.name.eq_ignore_ascii_case(name))
            .cloned()
        else {
            return Err(format!("инструмент «{name}» не найден"));
        };
        let canonical = tool.manifest.name.clone();
        match tool.source {
            ToolSource::User => {
                fs::remove_file(&tool.file)
                    .map_err(|e| format!("удалить {}: {e}", tool.file.display()))?;
                self.disabled.remove(&canonical.to_lowercase());
                let _ = self.save_state();
                self.reload()?;
                Ok(format!("инструмент «{canonical}» удалён (user)"))
            }
            ToolSource::System => {
                self.disabled.insert(canonical.to_lowercase());
                self.save_state()
                    .map_err(|e| format!("не удалось сохранить состояние: {e}"))?;
                self.reload()?;
                Ok(format!(
                    "инструмент «{canonical}» отключён (system; файл не удалялся)"
                ))
            }
        }
    }

    /// Включить/отключить инструмент по имени.
    pub fn set_enabled(&mut self, name: &str, enabled: bool) -> Result<(), String> {
        let Some(canonical) = self
            .tools
            .iter()
            .find(|t| t.manifest.name.eq_ignore_ascii_case(name))
            .map(|t| t.manifest.name.clone())
        else {
            return Err(format!("инструмент «{name}» не найден"));
        };
        let key = canonical.to_lowercase();
        if enabled {
            self.disabled.remove(&key);
        } else {
            self.disabled.insert(key.clone());
        }
        self.save_state()
            .map_err(|e| format!("не удалось сохранить состояние: {e}"))?;
        if let Err(e) = self.reload() {
            // откат при конфликте действий, возникшем после изменения
            if enabled {
                self.disabled.insert(key);
            } else {
                self.disabled.remove(&key);
            }
            let _ = self.save_state();
            return Err(e);
        }
        Ok(())
    }

    /// Диагностика одного инструмента: манифест/executable/protocol/действия.
    /// Произвольный код инструмента НЕ выполняется.
    pub fn doctor(&self, name: &str) -> Result<String, String> {
        let (file, dir, source) = self
            .find_manifest(name)
            .ok_or_else(|| format!("манифест «{name}» не найден (ни по имени, ни по файлу)"))?;
        let raw = fs::read_to_string(&file)
            .map_err(|e| format!("читать {}: {e}", file.display()))?;
        let mut lines = vec![
            format!("Файл: {}", file.display()),
            format!(
                "Источник: {}",
                match source {
                    ToolSource::System => "system",
                    ToolSource::User => "user",
                }
            ),
        ];
        let manifest: ToolManifest = match serde_json::from_str(&raw) {
            Ok(m) => m,
            Err(e) => {
                lines.push(format!("JSON: ОШИБКА — {e}"));
                return Err(lines.join("\n"));
            }
        };
        lines.push(format!("Имя: {}", manifest.name));
        lines.push(format!("Версия: {}", manifest.version));
        lines.push(format!("Протокол: {}", manifest.protocol));
        if let Err(e) = manifest.validate() {
            return Err(format!("Валидация: ОШИБКА — {e}\n{}", lines.join("\n")));
        }
        lines.push("Валидация: OK".to_string());
        let exe = resolve_executable(&dir, &manifest.executable);
        lines.push(format!(
            "Executable: {} — {}",
            exe.display(),
            if exe.is_file() { "найден" } else { "НЕ найден" }
        ));
        lines.push(format!("Действий: {}", manifest.actions.len()));
        for a in &manifest.actions {
            lines.push(format!("  - {} (timeout {} с)", a.name, a.timeout_secs));
        }
        for a in &manifest.actions {
            if self.core_actions.contains(&a.name) {
                lines.push(format!("Конфликт: действие «{}» перекрывает core-действие", a.name));
            }
        }
        for (aname, resolved) in &self.index {
            if resolved.tool.eq_ignore_ascii_case(&manifest.name) {
                continue;
            }
            if manifest.actions.iter().any(|a| &a.name == aname) {
                lines.push(format!(
                    "Конфликт: действие «{aname}» уже определено в инструменте «{}»",
                    resolved.tool
                ));
            }
        }
        let enabled = self
            .tools
            .iter()
            .any(|t| t.manifest.name.eq_ignore_ascii_case(&manifest.name) && t.enabled);
        lines.push(format!("Состояние: {}", if enabled { "включён" } else { "отключён/неактивен" }));
        Ok(lines.join("\n"))
    }

    // --- внутренняя логика ---

    fn reload(&mut self) -> Result<(), String> {
        let state = ToolsState::load(&self.state_path);
        self.disabled = state
            .disabled
            .iter()
            .map(|d| d.to_lowercase())
            .collect::<HashSet<_>>();

        // Сначала system, затем user: user перекрывает system с тем же именем.
        let mut by_name: HashMap<String, ResolvedTool> = HashMap::new();
        let mut warnings = Vec::new();
        for (dir, source) in [
            (self.system_dir.clone(), ToolSource::System),
            (self.user_dir.clone(), ToolSource::User),
        ] {
            for (file, d) in manifest_files(&dir) {
                match ToolManifest::load(&file) {
                    Ok(m) => {
                        if let Err(e) = m.validate() {
                            warnings.push(format!("{}: {e}", file.display()));
                            continue;
                        }
                        let enabled = !self.disabled.contains(&m.name.to_lowercase());
                        by_name.insert(
                            m.name.clone(),
                            ResolvedTool {
                                manifest: m,
                                source,
                                dir: d,
                                file,
                                enabled,
                            },
                        );
                    }
                    Err(e) => warnings.push(format!("{}: {e}", file.display())),
                }
            }
        }

        let mut tools: Vec<ResolvedTool> = by_name.into_values().collect();
        tools.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));

        let mut index: HashMap<String, ResolvedAction> = HashMap::new();
        for tool in &tools {
            if !tool.enabled {
                continue;
            }
            for action in &tool.manifest.actions {
                if self.core_actions.contains(&action.name) {
                    return Err(format!(
                        "внешний инструмент «{}»: действие «{}» перекрывает core-действие",
                        tool.manifest.name, action.name
                    ));
                }
                if let Some(existing) = index.get(&action.name) {
                    return Err(format!(
                        "конфликт действий: «{}» определён и в «{}», и в «{}» — переименуйте одно из них",
                        action.name, existing.tool, tool.manifest.name
                    ));
                }
                index.insert(
                    action.name.clone(),
                    ResolvedAction {
                        tool: tool.manifest.name.clone(),
                        executable: resolve_executable(&tool.dir, &tool.manifest.executable),
                        action: action.clone(),
                    },
                );
            }
        }

        self.tools = tools;
        self.index = index;
        self.warnings = warnings;
        Ok(())
    }

    fn save_state(&self) -> Result<(), String> {
        let mut list: Vec<String> = self.disabled.iter().cloned().collect();
        list.sort();
        let state = ToolsState { disabled: list };
        if let Some(parent) = self.state_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let json = serde_json::to_string_pretty(&state)
            .map_err(|e| format!("сериализация состояния: {e}"))?;
        fs::write(&self.state_path, json)
            .map_err(|e| format!("записать {}: {e}", self.state_path.display()))
    }

    fn find_manifest(&self, name: &str) -> Option<(PathBuf, PathBuf, ToolSource)> {
        // 1) по имени манифеста (user приоритетнее)
        for (dir, source) in [
            (self.user_dir.clone(), ToolSource::User),
            (self.system_dir.clone(), ToolSource::System),
        ] {
            for (file, d) in manifest_files(&dir) {
                if let Ok(raw) = fs::read_to_string(&file) {
                    if let Ok(m) = serde_json::from_str::<ToolManifest>(&raw) {
                        if m.name.eq_ignore_ascii_case(name) {
                            return Some((file, d, source));
                        }
                    }
                }
            }
        }
        // 2) по имени файла (без расширения .json)
        let stem = Path::new(name)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| name.to_string());
        for (dir, source) in [
            (self.user_dir.clone(), ToolSource::User),
            (self.system_dir.clone(), ToolSource::System),
        ] {
            let candidate = dir.join(format!("{stem}.json"));
            if candidate.is_file() {
                return Some((candidate, dir, source));
            }
        }
        None
    }
}

// --- вспомогательные функции ---

fn user_tools_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("walter")
        .join("tools.d")
}

fn state_path() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("walter")
        .join("tools-state.json")
}

/// Список `*.json`-файлов каталога, отсортированный по имени файла.
fn manifest_files(dir: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("json") {
            out.push((path, dir.to_path_buf()));
        }
    }
    out.sort_by(|a, b| a.0.file_name().cmp(&b.0.file_name()));
    out
}

fn sanitize_file_name(name: &str) -> String {
    let filtered: String = name
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_' || *c == '-')
        .collect();
    if filtered.is_empty() {
        "tool".to_string()
    } else {
        filtered
    }
}

fn resolve_executable(dir: &Path, executable: &str) -> PathBuf {
    let p = Path::new(executable);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        dir.join(p)
    }
}

fn next_request_id() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let pid = std::process::id();
    let counter = REQUEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{millis}-{pid}-{counter}")
}

/// Читает поток до EOF, сохраняя не более `cap` байт (остальное отбрасывается,
/// но читается до конца, чтобы не заблокировать процесс на заполненном пайпе).
fn read_capped<R: Read>(mut reader: R, cap: usize) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if buf.len() < cap {
                    let room = cap - buf.len();
                    buf.extend_from_slice(&chunk[..n.min(room)]);
                }
            }
        }
    }
    buf
}

/// Запускает процесс инструмента: JSON-запрос на stdin, JSON-ответ из stdout.
fn run_tool(executable: &Path, cwd: &str, request_json: &str, timeout: Duration) -> Result<String, String> {
    let mut child = Command::new(executable)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("не удалось запустить {}: {e}", executable.display()))?;

    // Пишем запрос и закрываем stdin (EOF). Отдельный поток: если процесс не
    // читает stdin и пайп переполнится, поток зависнет и завершится по kill.
    if let Some(mut stdin) = child.stdin.take() {
        let data = request_json.to_string();
        std::thread::spawn(move || {
            let _ = std::io::Write::write_all(&mut stdin, data.as_bytes());
            // stdin дропнется здесь — flush + закрытие
        });
    }

    let stdout = child.stdout.take().ok_or("stdout процесса недоступен")?;
    let stderr = child.stderr.take().ok_or("stderr процесса недоступен")?;
    let out_handle = std::thread::spawn(move || read_capped(stdout, MAX_STDOUT_BYTES));
    let err_handle = std::thread::spawn(move || read_capped(stderr, MAX_STDERR_BYTES));

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    // Потоки чтения отсоединяем: потомки процесса могут держать
                    // пайпы открытыми, поэтому join() здесь завис бы до их смерти.
                    return Err(format!("таймаут {} с: процесс завершён", timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("ошибка ожидания процесса: {e}"));
            }
        }
    };

    let stdout_bytes = out_handle.join().unwrap_or_default();
    let stderr_bytes = err_handle.join().unwrap_or_default();

    if !status.success() {
        return Err(format!(
            "процесс завершился с кодом {}{}",
            status
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "?".to_string()),
            stderr_suffix(&stderr_bytes)
        ));
    }

    let stdout = String::from_utf8_lossy(&stdout_bytes);
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Err("пустой stdout: инструмент не вернул JSON-ответ".to_string());
    }
    match serde_json::from_str::<ToolResponse>(trimmed) {
        Ok(resp) if resp.ok => {
            if let Some(request) = response_ui_request(&resp.data) {
                crate::ui_event::push(request);
            }
            Ok(response_data_to_string(&resp.data))
        }
        Ok(resp) => {
            let err = resp.error.as_deref().unwrap_or("ok=false без error");
            Err(format!("инструмент вернул ошибку: {err}{}", stderr_suffix(&stderr_bytes)))
        }
        Err(_) => Err(format!(
            "stdout не является JSON ToolResponse{}",
            stderr_suffix(&stderr_bytes)
        )),
    }
}

fn response_data_to_string(data: &Value) -> String {
    match data {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Object(object) => object
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| Value::Object(object.clone()).to_string()),
        other => other.to_string(),
    }
}

fn response_ui_request(data: &Value) -> Option<crate::ui_event::UiRequest> {
    let ui = data.get("ui")?;
    let kind = ui.get("kind")?.as_str()?;
    let items = ui.get("items").cloned().unwrap_or_else(|| Value::Array(Vec::new()));
    match kind {
        "mail_cards" => serde_json::from_value(items).ok().map(crate::ui_event::UiRequest::MailCards),
        "calendar_cards" => serde_json::from_value(items).ok().map(crate::ui_event::UiRequest::CalendarCards),
        _ => None,
    }
}

fn stderr_suffix(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("\n--- stderr ---\n{trimmed}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// Временный каталог с автоочисткой (аналог TestRoot из conversations.rs).
    struct TestRoot(PathBuf);

    impl TestRoot {
        fn new(test_name: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("системные часы после Unix-эпохи")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "walter-ext-tools-{test_name}-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Раскладывает system/user/state каталоги внутри корня.
    struct Fixture {
        _root: TestRoot,
        system_dir: PathBuf,
        user_dir: PathBuf,
        state_path: PathBuf,
    }

    impl Fixture {
        fn new(test_name: &str) -> Self {
            let root = TestRoot::new(test_name);
            let system_dir = root.path().join("system");
            let user_dir = root.path().join("user");
            let state_path = root.path().join("state.json");
            fs::create_dir_all(&system_dir).unwrap();
            fs::create_dir_all(&user_dir).unwrap();
            Fixture { _root: root, system_dir, user_dir, state_path }
        }

        fn scan(&self, core: &[String]) -> Result<ExternalTools, String> {
            ExternalTools::scan_at(
                self.system_dir.clone(),
                self.user_dir.clone(),
                self.state_path.clone(),
                core,
            )
        }

        /// Пишет исполняемый shell-скрипт и возвращает его имя (относительно каталога манифеста).
        fn write_script(&self, dir: &Path, name: &str, body: &str) -> String {
            let path = dir.join(name);
            fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            let mut perms = fs::metadata(&path).unwrap().permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&path, perms).unwrap();
            name.to_string()
        }
    }

    fn write_manifest(dir: &Path, file: &str, name: &str, executable: &str, action: &str) {
        let json = serde_json::json!({
            "name": name,
            "version": "1.0.0",
            "protocol": "1",
            "executable": executable,
            "description": "тестовый инструмент",
            "actions": [{
                "name": action,
                "description": "делает действие",
                "usage": r#"{"value":"..."}"#,
                "timeout_secs": 30
            }]
        });
        fs::write(dir.join(file), serde_json::to_string(&json).unwrap()).unwrap();
    }

    /// Скрипт, который читает request из stdin и возвращает ok-ответ с action/value.
    const ECHO_SCRIPT: &str = r#"line=$(cat)
rid=$(printf '%s' "$line" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
act=$(printf '%s' "$line" | sed -n 's/.*"action":"\([^"]*\)".*/\1/p')
val=$(printf '%s' "$line" | sed -n 's/.*"value":"\([^"]*\)".*/\1/p')
printf '{"request_id":"%s","ok":true,"data":"echo:%s:%s"}\n' "$rid" "$act" "$val"
"#;

    #[test]
    fn scan_empty_dirs() {
        let f = Fixture::new("empty");
        let tools = f.scan(&[]).unwrap();
        assert!(tools.tools.is_empty());
        assert!(tools.index.is_empty());
        assert!(tools.help_text().contains("не найдены"));
        assert!(tools.list_text().contains("не найдены"));
        assert!(tools.execute("anything", Value::Null).is_none());
    }

    #[test]
    fn execute_roundtrip_via_fake_script() {
        let f = Fixture::new("roundtrip");
        let script = f.write_script(&f.user_dir, "echo.sh", ECHO_SCRIPT);
        write_manifest(&f.user_dir, "echo.json", "echo_tool", &script, "echo");
        let tools = f.scan(&[]).unwrap();
        let out = tools
            .execute("echo", serde_json::json!({"value": "привет"}))
            .expect("действие должно принадлежать внешнему инструменту")
            .unwrap();
        assert_eq!(out, "echo:echo:привет");
        // неизвестное действие — None
        assert!(tools.execute("unknown", Value::Null).is_none());
    }

    #[test]
    fn user_manifest_overrides_system() {
        let f = Fixture::new("priority");
        let sys = f.write_script(
            &f.system_dir,
            "sys.sh",
            r#"printf '{"request_id":"x","ok":true,"data":"SYSTEM"}\n'"#,
        );
        write_manifest(&f.system_dir, "t.json", "dupe", &sys, "greet");
        let usr = f.write_script(
            &f.user_dir,
            "usr.sh",
            r#"printf '{"request_id":"x","ok":true,"data":"USER"}\n'"#,
        );
        write_manifest(&f.user_dir, "t.json", "dupe", &usr, "greet");
        let tools = f.scan(&[]).unwrap();
        assert_eq!(tools.tools.len(), 1, "user должен перекрыть system, а не задвоить");
        let out = tools.execute("greet", Value::Null).unwrap().unwrap();
        assert_eq!(out, "USER", "пользовательский манифест должен иметь приоритет");
    }

    #[test]
    fn invalid_manifest_is_skipped_with_warning() {
        let f = Fixture::new("invalid");
        fs::write(f.user_dir.join("bad.json"), "{не json}").unwrap();
        let script = f.write_script(&f.user_dir, "ok.sh", ECHO_SCRIPT);
        write_manifest(&f.user_dir, "ok.json", "ok_tool", &script, "ping");
        let tools = f.scan(&[]).unwrap();
        assert_eq!(tools.tools.len(), 1);
        assert_eq!(tools.warnings().len(), 1);
        assert!(tools.warnings()[0].contains("bad.json"));
        assert!(tools.execute("ping", Value::Null).is_some());
    }

    #[test]
    fn duplicate_action_is_an_error() {
        let f = Fixture::new("duplicate");
        let s1 = f.write_script(&f.user_dir, "a.sh", ECHO_SCRIPT);
        let s2 = f.write_script(&f.user_dir, "b.sh", ECHO_SCRIPT);
        write_manifest(&f.user_dir, "a.json", "tool_a", &s1, "greet");
        write_manifest(&f.user_dir, "b.json", "tool_b", &s2, "greet");
        let err = f.scan(&[]).unwrap_err();
        assert!(err.contains("greet"), "ошибка должна назвать действие: {err}");
        assert!(err.contains("tool_a") && err.contains("tool_b"), "{err}");
    }

    #[test]
    fn core_action_cannot_be_shadowed() {
        let f = Fixture::new("core");
        let script = f.write_script(&f.user_dir, "s.sh", ECHO_SCRIPT);
        write_manifest(&f.user_dir, "s.json", "bad_tool", &script, "shell_run");
        let core = vec!["shell_run".to_string()];
        let err = f.scan(&core).unwrap_err();
        assert!(err.contains("shell_run") && err.contains("core"), "{err}");
    }

    #[test]
    fn set_enabled_toggles_execution() {
        let f = Fixture::new("toggle");
        let script = f.write_script(&f.user_dir, "s.sh", ECHO_SCRIPT);
        write_manifest(&f.user_dir, "s.json", "tgl", &script, "go");
        let mut tools = f.scan(&[]).unwrap();
        assert!(tools.execute("go", Value::Null).is_some());

        tools.set_enabled("tgl", false).unwrap();
        assert!(tools.execute("go", Value::Null).is_none());
        assert!(tools.list_text().contains("отключён"));

        tools.set_enabled("tgl", true).unwrap();
        assert!(tools.execute("go", Value::Null).is_some());
    }

    #[test]
    fn add_and_remove_user_manifest() {
        let f = Fixture::new("addremove");
        // Манифест и скрипт лежат вне каталогов — регистрируем через add_manifest.
        let script_dir = TestRoot::new("script-src");
        let script_path = script_dir.path().join("s.sh");
        fs::write(&script_path, format!("#!/bin/sh\n{ECHO_SCRIPT}\n")).unwrap();
        let mut perms = fs::metadata(&script_path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script_path, perms).unwrap();
        write_manifest(
            script_dir.path(),
            "addme.json",
            "added",
            script_path.to_str().unwrap(),
            "hello",
        );

        let mut tools = f.scan(&[]).unwrap();
        assert!(tools.execute("hello", Value::Null).is_none());

        let src = script_dir.path().join("addme.json");
        let msg = tools.add_manifest(src.to_str().unwrap()).unwrap();
        assert!(msg.contains("added"), "{msg}");
        assert!(f.user_dir.join("added.json").is_file());
        let out = tools
            .execute("hello", serde_json::json!({"value": "мир"}))
            .unwrap()
            .unwrap();
        assert_eq!(out, "echo:hello:мир");

        tools.remove("added").unwrap();
        assert!(tools.execute("hello", Value::Null).is_none());
        assert!(!f.user_dir.join("added.json").exists());
    }

    #[test]
    fn remove_system_only_disables() {
        let f = Fixture::new("sysremove");
        let script = f.write_script(&f.system_dir, "s.sh", ECHO_SCRIPT);
        write_manifest(&f.system_dir, "s.json", "sys_tool", &script, "do");
        let mut tools = f.scan(&[]).unwrap();
        assert!(tools.execute("do", Value::Null).is_some());

        let msg = tools.remove("sys_tool").unwrap();
        assert!(msg.contains("отключён"), "{msg}");
        assert!(f.system_dir.join("s.json").is_file(), "system-файл не должен удаляться");
        assert!(tools.execute("do", Value::Null).is_none());
    }

    #[test]
    fn execute_timeout_kills_process() {
        let f = Fixture::new("timeout");
        let script = f.write_script(
            &f.user_dir,
            "slow.sh",
            r#"sleep 10
printf '{"request_id":"x","ok":true,"data":"never"}\n'
"#,
        );
        let json = format!(
            r#"{{"name":"slow","protocol":"1","executable":"{script}","actions":[
                 {{"name":"wait","description":"","usage":"","timeout_secs":1}}]}}"#
        );
        fs::write(f.user_dir.join("slow.json"), json).unwrap();
        let tools = f.scan(&[]).unwrap();
        let started = Instant::now();
        let err = tools.execute("wait", Value::Null).unwrap().unwrap_err();
        assert!(err.contains("таймаут"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(8), "timeout должен сработать быстро");
    }

    #[test]
    fn non_json_stdout_is_error_with_stderr() {
        let f = Fixture::new("badout");
        let script = f.write_script(
            &f.user_dir,
            "bad.sh",
            r#"printf 'plain text not json\n'
printf 'some stderr line\n' >&2
"#,
        );
        let json = format!(
            r#"{{"name":"bad","protocol":"1","executable":"{script}","actions":[
                 {{"name":"run","description":"","usage":""}}]}}"#
        );
        fs::write(f.user_dir.join("bad.json"), json).unwrap();
        let tools = f.scan(&[]).unwrap();
        let err = tools.execute("run", Value::Null).unwrap().unwrap_err();
        assert!(err.contains("не является JSON"), "{err}");
        assert!(err.contains("some stderr line"), "{err}");
    }

    #[test]
    fn doctor_reports_manifest_and_missing_executable() {
        let f = Fixture::new("doctor");
        let json = r#"{"name":"doc","protocol":"1","executable":"missing.sh",
                        "actions":[{"name":"check","description":"проверка"}]}"#;
        fs::write(f.user_dir.join("doc.json"), json).unwrap();
        let tools = f.scan(&[]).unwrap();
        let report = tools.doctor("doc").unwrap();
        assert!(report.contains("doc"), "{report}");
        assert!(report.contains("missing.sh"), "{report}");
        assert!(report.contains("НЕ найден"), "{report}");
        assert!(report.contains("check"), "{report}");
    }

    #[test]
    fn structured_response_separates_model_text_and_cards() {
        let data = serde_json::json!({
            "text":"Письма получены",
            "ui":{"kind":"mail_cards","items":[{
                "account":"test","folder":"INBOX","uid":1,"date":"today",
                "from":"sender@example.com","subject":"Fixture","seen":false,"preview":"Text"
            }]}
        });
        assert_eq!(response_data_to_string(&data), "Письма получены");
        match response_ui_request(&data).unwrap() {
            crate::ui_event::UiRequest::MailCards(items) => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].uid, 1);
            }
            _ => panic!("wrong UI request"),
        }
    }
}
