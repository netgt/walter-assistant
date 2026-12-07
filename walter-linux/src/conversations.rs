use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

use crate::history::Entry;

/// A complete, serializable snapshot of a named conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Conversation {
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    pub msgs: Vec<Value>,
    pub history: Vec<Entry>,
    /// Filesystem directory the conversation works in. Defaults to
    /// [`ConversationStore::default_workspace`] of the name when empty.
    #[serde(default)]
    pub workspace: String,
    /// Whether `workspace` was chosen explicitly by the user rather than
    /// derived from the conversation name.
    #[serde(default)]
    pub workspace_explicit: bool,
}

impl Conversation {
    /// Creates a new in-memory snapshot with identical creation and update
    /// times and a default workspace derived from the conversation name.
    pub fn new(name: impl Into<String>, msgs: Vec<Value>, history: Vec<Entry>) -> Self {
        let now = timestamp();
        let name = name.into();
        let workspace = ConversationStore::default_workspace(&name);
        Self {
            name,
            created_at: now.clone(),
            updated_at: now,
            msgs,
            history,
            workspace,
            workspace_explicit: false,
        }
    }
}

/// Metadata returned by [`ConversationStore::list`], without message payloads.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationSummary {
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Filesystem-backed storage for named conversation snapshots.
///
/// By default files are stored in `~/.local/share/walter/conversations` on
/// Linux. Use [`ConversationStore::with_root`] to select another directory.
#[derive(Debug, Clone)]
pub struct ConversationStore {
    root: PathBuf,
}

impl ConversationStore {
    /// Creates a store using Walter's default data directory.
    pub fn new() -> Self {
        let root = dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("walter")
            .join("conversations");
        Self { root }
    }

    /// Creates a store rooted at `root`; useful for embedding and isolated tests.
    pub fn with_root(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Saves a snapshot and returns exactly what was written.
    ///
    /// Names are normalized with [`ConversationStore::sanitize`]. Saving an
    /// existing conversation preserves its `created_at` timestamp, `workspace`
    /// and `workspace_explicit` flag. This compatibility API never creates the
    /// workspace directory itself.
    pub fn save(
        &self,
        name: &str,
        msgs: Vec<Value>,
        history: Vec<Entry>,
    ) -> Result<Conversation, String> {
        let name = Self::checked_slug(name)?;
        let display_name = if name == "home" { "Home".to_string() } else { name.clone() };
        let path = self.path_for(&name);
        let existing = if path.exists() {
            Some(self.load(&name)?)
        } else {
            None
        };

        let mut conversation = Conversation::new(display_name, msgs, history);
        if let Some(existing) = existing {
            conversation.created_at = existing.created_at;
            conversation.workspace = existing.workspace;
            conversation.workspace_explicit = existing.workspace_explicit;
        }

        fs::create_dir_all(&self.root)
            .map_err(|error| format!("cannot create {}: {error}", self.root.display()))?;
        let json = serde_json::to_string_pretty(&conversation)
            .map_err(|error| format!("cannot serialize conversation: {error}"))?;
        fs::write(&path, json)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;

        Ok(conversation)
    }

    /// Saves a snapshot with an explicit workspace and returns what was written.
    ///
    /// `workspace` is normalized with [`ConversationStore::resolve_workspace`]
    /// and its directory is created. Names are normalized with
    /// [`ConversationStore::sanitize`]; saving an existing conversation
    /// preserves its `created_at` timestamp.
    pub fn save_with_workspace(
        &self,
        name: &str,
        msgs: Vec<Value>,
        history: Vec<Entry>,
        workspace: &str,
        explicit: bool,
    ) -> Result<Conversation, String> {
        let name = Self::checked_slug(name)?;
        let display_name = if name == "home" { "Home".to_string() } else { name.clone() };
        let path = self.path_for(&name);
        let workspace = Self::resolve_workspace(workspace)?;
        fs::create_dir_all(&workspace)
            .map_err(|error| format!("cannot create workspace {}: {error}", workspace))?;

        let created_at = if path.exists() {
            Some(self.load(&name)?.created_at)
        } else {
            None
        };

        let mut conversation = Conversation::new(display_name, msgs, history);
        if let Some(created_at) = created_at {
            conversation.created_at = created_at;
        }
        conversation.workspace = workspace;
        conversation.workspace_explicit = explicit;

        fs::create_dir_all(&self.root)
            .map_err(|error| format!("cannot create {}: {error}", self.root.display()))?;
        let json = serde_json::to_string_pretty(&conversation)
            .map_err(|error| format!("cannot serialize conversation: {error}"))?;
        fs::write(&path, json)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;

        Ok(conversation)
    }

    /// Loads a conversation by its name or by any name with the same slug.
    ///
    /// Snapshots missing the `workspace` field (written by older versions) are
    /// filled with [`ConversationStore::default_workspace`] of their name.
    pub fn load(&self, name: &str) -> Result<Conversation, String> {
        let name = Self::checked_slug(name)?;
        let path = self.path_for(&name);
        let json = fs::read_to_string(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let mut conversation: Conversation = serde_json::from_str(&json)
            .map_err(|error| format!("cannot parse {}: {error}", path.display()))?;
        if conversation.name == "home" {
            conversation.name = "Home".to_string();
        }
        if conversation.workspace.trim().is_empty() {
            conversation.workspace = Self::default_workspace(&conversation.name);
        }
        Ok(conversation)
    }

    /// Renames a conversation from `old_name` to `new_name`.
    ///
    /// Both names are normalized with [`ConversationStore::sanitize`]. The
    /// source must already exist and the target must not; nothing is ever
    /// overwritten. `msgs`, `history` and `created_at` are preserved while
    /// `name` and `updated_at` are refreshed. An explicitly chosen workspace
    /// survives the rename unchanged; otherwise the workspace is re-derived
    /// from the new name. The target is written to a temporary sibling file and
    /// atomically moved into place, and the source is removed only after the
    /// target has been written successfully.
    pub fn rename(&self, old_name: &str, new_name: &str) -> Result<Conversation, String> {
        let old_slug = Self::checked_slug(old_name)?;
        let new_slug = Self::checked_slug(new_name)?;

        if old_slug == new_slug {
            return self.load(&old_slug);
        }

        let old_path = self.path_for(&old_slug);
        let new_path = self.path_for(&new_slug);

        if !old_path.is_file() {
            return Err(format!("conversation not found: {old_slug}"));
        }
        if new_path.exists() {
            return Err(format!("conversation already exists: {new_slug}"));
        }

        let mut conversation = self.load(&old_slug)?;
        conversation.name = if new_slug == "home" { "Home".to_string() } else { new_slug.clone() };
        conversation.updated_at = timestamp();
        if !conversation.workspace_explicit {
            conversation.workspace = Self::default_workspace(&conversation.name);
        }

        fs::create_dir_all(&self.root)
            .map_err(|error| format!("cannot create {}: {error}", self.root.display()))?;
        let json = serde_json::to_string_pretty(&conversation)
            .map_err(|error| format!("cannot serialize conversation: {error}"))?;

        let temp_path = self.temp_path_for(&new_slug);
        fs::write(&temp_path, json)
            .map_err(|error| format!("cannot write {}: {error}", temp_path.display()))?;
        if let Err(error) = fs::rename(&temp_path, &new_path) {
            let _ = fs::remove_file(&temp_path);
            return Err(format!("cannot write {}: {error}", new_path.display()));
        }

        fs::remove_file(&old_path)
            .map_err(|error| format!("cannot remove {}: {error}", old_path.display()))?;

        Ok(conversation)
    }

    /// Sets the workspace of an existing conversation and saves it.
    ///
    /// `path` is normalized with [`ConversationStore::resolve_workspace`] and
    /// its directory is created. `created_at`, `name`, `msgs` and `history` are
    /// preserved while `workspace`, `workspace_explicit` and `updated_at` are
    /// refreshed. Only the resolved workspace directory is created.
    pub fn set_workspace(
        &self,
        name: &str,
        path: &str,
        explicit: bool,
    ) -> Result<Conversation, String> {
        let slug = Self::checked_slug(name)?;
        let mut conversation = self.load(&slug)?;
        let workspace = Self::resolve_workspace(path)?;
        fs::create_dir_all(&workspace)
            .map_err(|error| format!("cannot create workspace {}: {error}", workspace))?;

        conversation.workspace = workspace;
        conversation.workspace_explicit = explicit;
        conversation.updated_at = timestamp();

        let path_file = self.path_for(&slug);
        let json = serde_json::to_string_pretty(&conversation)
            .map_err(|error| format!("cannot serialize conversation: {error}"))?;
        fs::write(&path_file, json)
            .map_err(|error| format!("cannot write {}: {error}", path_file.display()))?;

        Ok(conversation)
    }

    /// Deletes a conversation by name, touching only that conversation's file.
    ///
    /// The name is normalized with [`ConversationStore::sanitize`]. Returns the
    /// slug of the removed conversation, or a clear error if it does not exist.
    pub fn delete(&self, name: &str) -> Result<String, String> {
        let slug = Self::checked_slug(name)?;
        let path = self.path_for(&slug);
        if !path.is_file() {
            return Err(format!("conversation not found: {slug}"));
        }
        let trash = self.root.join(".trash");
        fs::create_dir_all(&trash).map_err(|error| format!("cannot create conversation trash: {error}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&trash, fs::Permissions::from_mode(0o700));
        }
        let stamp = chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default();
        let archived = trash.join(format!("{stamp}-{slug}.json"));
        fs::rename(&path, &archived)
            .map_err(|error| format!("cannot archive {slug}: {error}"))?;
        Ok(slug)
    }

    /// Удаляет все пользовательские беседы, сохраняя системную Home и её историю.
    pub fn delete_all_except_home(&self) -> Result<usize, String> {
        let mut removed = 0usize;
        for item in self.list() {
            if item.name == "Home" || item.name == "home" {
                continue;
            }
            self.delete(&item.name)?;
            removed += 1;
        }
        Ok(removed)
    }

    /// Lists valid saved conversations, most recently updated first.
    ///
    /// A missing storage directory is an empty list. Unreadable or malformed
    /// entries are skipped because this convenience API has no error channel.
    pub fn list(&self) -> Vec<ConversationSummary> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(_) => return Vec::new(),
        };

        let mut conversations = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| is_json_file(path))
            .filter_map(|path| {
                let json = fs::read_to_string(path).ok()?;
                serde_json::from_str::<Conversation>(&json).ok()
            })
            .map(|conversation| ConversationSummary {
                name: conversation.name,
                created_at: conversation.created_at,
                updated_at: conversation.updated_at,
            })
            .collect::<Vec<_>>();

        conversations.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| left.name.cmp(&right.name))
        });
        conversations
    }

    /// Default workspace directory for a conversation name:
    /// `/home/<user>/wltr/<sanitize(name)>` on Linux.
    ///
    /// The name is normalized with [`ConversationStore::sanitize`].
    pub fn default_workspace(name: &str) -> String {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        home.join("wltr")
            .join(Self::sanitize(name))
            .to_string_lossy()
            .to_string()
    }

    /// Resolves a user-supplied workspace path to an absolute directory path.
    ///
    /// Leading and trailing whitespace is trimmed; an empty result is an error.
    /// `~` and `~/…` expand to the user's home directory, absolute paths are
    /// kept as-is, and every other path is resolved relative to the home
    /// directory.
    pub fn resolve_workspace(path: &str) -> Result<String, String> {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Err("workspace path is empty".to_string());
        }
        let home = dirs::home_dir()
            .ok_or_else(|| "cannot determine home directory".to_string())?;
        let resolved = if trimmed == "~" {
            home
        } else if let Some(rest) = trimmed.strip_prefix("~/") {
            home.join(rest)
        } else {
            let candidate = Path::new(trimmed);
            if candidate.is_absolute() {
                candidate.to_path_buf()
            } else {
                home.join(trimmed)
            }
        };
        Ok(resolved.to_string_lossy().to_string())
    }

    /// Converts a display name to a safe Unicode filename slug.
    ///
    /// Letters and numbers (including Cyrillic) are lowercased and preserved;
    /// every run of other characters becomes one `-`. Edge separators are
    /// omitted. An empty result means that the name cannot be used.
    pub fn sanitize(name: &str) -> String {
        let mut slug = String::new();
        let mut needs_separator = false;

        for character in name.trim().chars().flat_map(char::to_lowercase) {
            if character.is_alphanumeric() {
                if needs_separator && !slug.is_empty() {
                    slug.push('-');
                }
                slug.push(character);
                needs_separator = false;
            } else {
                needs_separator = true;
            }
        }

        slug
    }

    fn checked_slug(name: &str) -> Result<String, String> {
        let slug = Self::sanitize(name);
        if slug.is_empty() {
            Err("conversation name is empty after sanitization".to_string())
        } else {
            Ok(slug)
        }
    }

    fn path_for(&self, slug: &str) -> PathBuf {
        self.root.join(format!("{slug}.json"))
    }

    /// Builds a unique temporary sibling path used for atomic writes.
    fn temp_path_for(&self, slug: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock must be after the Unix epoch")
            .as_nanos();
        self.root.join(format!(".{slug}.{}.{nonce}.tmp", std::process::id()))
    }
}

impl Default for ConversationStore {
    fn default() -> Self {
        Self::new()
    }
}

fn is_json_file(path: &Path) -> bool {
    path.is_file() && path.extension().and_then(|value| value.to_str()) == Some("json")
}

/// Fixed-width UTC timestamps make chronological and lexicographic ordering
/// equivalent for all snapshots produced by this module.
fn timestamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TestRoot(PathBuf);

    impl TestRoot {
        fn new(test_name: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock must be after the Unix epoch")
                .as_nanos();
            Self(std::env::temp_dir().join(format!(
                "walter-conversations-{test_name}-{}-{nonce}",
                std::process::id()
            )))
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

    #[test]
    fn slug_preserves_cyrillic_and_normalizes_separators() {
        assert_eq!(
            ConversationStore::sanitize("  Привет, мир!  "),
            "привет-мир"
        );
        assert_eq!(
            ConversationStore::sanitize("Ёлка   и___агент #42"),
            "ёлка-и-агент-42"
        );
        assert_eq!(
            ConversationStore::sanitize("Already-Good-123"),
            "already-good-123"
        );
        assert_eq!(ConversationStore::sanitize(" *** "), "");
    }

    #[test]
    fn save_load_roundtrip_uses_isolated_root() {
        let temp = TestRoot::new("roundtrip");
        let store = ConversationStore::with_root(temp.path());
        let msgs = vec![
            json!({"role": "user", "content": "Привет"}),
            json!({"role": "assistant", "content": ["один", "два"]}),
        ];
        let history = vec![Entry {
            role: "user".to_string(),
            content: "Запомни этот разговор".to_string(),
            at: "01.12.2026 11:00:00".to_string(),
        }];

        let saved = store
            .save("Беседа №1", msgs.clone(), history)
            .expect("snapshot should save");
        assert_eq!(saved.name, "беседа-1");
        assert_eq!(saved.created_at, saved.updated_at);
        assert!(temp.path().join("беседа-1.json").is_file());

        let loaded = store
            .load("  Беседа 1 ")
            .expect("equivalent slug should load");
        assert_eq!(loaded.name, saved.name);
        assert_eq!(loaded.created_at, saved.created_at);
        assert_eq!(loaded.updated_at, saved.updated_at);
        assert_eq!(loaded.msgs, msgs);
        assert_eq!(loaded.history.len(), 1);
        assert_eq!(loaded.history[0].role, "user");
        assert_eq!(loaded.history[0].content, "Запомни этот разговор");
        assert_eq!(loaded.history[0].at, "01.12.2026 11:00:00");

        let listed = store.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, loaded.name);
        assert_eq!(listed[0].created_at, loaded.created_at);
        assert_eq!(listed[0].updated_at, loaded.updated_at);
    }

    #[test]
    fn rename_preserves_payload_and_created_at() {
        let temp = TestRoot::new("rename-preserve");
        let store = ConversationStore::with_root(temp.path());

        let msgs = vec![
            json!({"role": "user", "content": "вопрос"}),
            json!({"role": "assistant", "content": "ответ"}),
        ];
        let history = vec![Entry {
            role: "user".to_string(),
            content: "контекст".to_string(),
            at: "02.12.2026 10:00:00".to_string(),
        }];

        let saved = store
            .save("Старая беседа", msgs.clone(), history.clone())
            .expect("snapshot should save");
        let original_created = saved.created_at.clone();

        let renamed = store
            .rename("Старая беседа", "  Новая беседа!  ")
            .expect("conversation should rename");

        assert_eq!(renamed.name, "новая-беседа");
        assert_eq!(renamed.created_at, original_created);
        assert_eq!(renamed.msgs, msgs);
        assert_eq!(renamed.history.len(), 1);
        assert_eq!(renamed.history[0].role, "user");
        assert_eq!(renamed.history[0].content, "контекст");
        assert_eq!(renamed.history[0].at, "02.12.2026 10:00:00");
        assert!(renamed.updated_at >= saved.updated_at);

        assert!(!temp.path().join("старая-беседа.json").exists());
        assert!(temp.path().join("новая-беседа.json").is_file());

        let loaded = store
            .load("новая беседа")
            .expect("renamed conversation should load");
        assert_eq!(loaded.created_at, original_created);
        assert_eq!(loaded.msgs, msgs);
        assert_eq!(loaded.history.len(), 1);
        assert_eq!(loaded.history[0].role, "user");
        assert_eq!(loaded.history[0].content, "контекст");
        assert_eq!(loaded.history[0].at, "02.12.2026 10:00:00");

        let listed = store.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "новая-беседа");
    }

    #[test]
    fn rename_target_collision_keeps_source() {
        let temp = TestRoot::new("rename-collision");
        let store = ConversationStore::with_root(temp.path());

        store
            .save("alpha", vec![json!({"role": "user", "content": "a"})], vec![])
            .expect("alpha should save");
        store
            .save("beta", vec![json!({"role": "user", "content": "b"})], vec![])
            .expect("beta should save");

        let result = store.rename("alpha", "beta");
        assert!(
            result.is_err(),
            "collision must not rename over an existing conversation"
        );

        assert!(
            temp.path().join("alpha.json").is_file(),
            "source must survive a collision"
        );
        let alpha = store.load("alpha").expect("alpha should still load");
        assert_eq!(alpha.msgs, vec![json!({"role": "user", "content": "a"})]);
        let beta = store.load("beta").expect("beta should still load");
        assert_eq!(beta.msgs, vec![json!({"role": "user", "content": "b"})]);
    }

    #[test]
    fn delete_removes_only_selected_conversation() {
        let temp = TestRoot::new("delete-selected");
        let store = ConversationStore::with_root(temp.path());

        store.save("one", vec![], vec![]).expect("one should save");
        store.save("two", vec![], vec![]).expect("two should save");
        store.save("three", vec![], vec![]).expect("three should save");

        let removed = store.delete("two").expect("two should delete");
        assert_eq!(removed, "two");

        assert!(!temp.path().join("two.json").exists());
        let archived: Vec<_> = fs::read_dir(temp.path().join(".trash")).unwrap()
            .flatten().map(|entry| entry.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(archived.len(), 1);
        assert!(archived[0].ends_with("-two.json"));
        assert!(temp.path().join("one.json").is_file());
        assert!(temp.path().join("three.json").is_file());

        let mut names: Vec<String> = store.list().into_iter().map(|s| s.name).collect();
        names.sort();
        assert_eq!(names, vec!["one".to_string(), "three".to_string()]);

        let error = store.delete("two").unwrap_err();
        assert!(
            error.contains("not found"),
            "missing conversation should be a clear error: {error}"
        );

        store.load("one").expect("one should still load");
        store.load("three").expect("three should still load");
    }

    #[test]
    fn delete_all_except_home_preserves_home_history() {
        let temp = TestRoot::new("delete-all-home");
        let store = ConversationStore::with_root(temp.path());
        let history = vec![Entry {
            role: "user".to_string(),
            content: "домашняя история".to_string(),
            at: "04.12.2026 12:00:00".to_string(),
        }];
        store.save("Home", vec![], history).expect("Home should save");
        store.save("work", vec![], vec![]).expect("work should save");
        store.save("research", vec![], vec![]).expect("research should save");

        assert_eq!(store.delete_all_except_home().unwrap(), 2);
        assert_eq!(store.load("Home").unwrap().history.len(), 1);
        assert!(store.load("work").is_err());
        assert!(store.load("research").is_err());
    }

    #[test]
    fn default_workspace_rule() {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let expected = home
            .join("wltr")
            .join("моя-беседа")
            .to_string_lossy()
            .to_string();
        assert_eq!(
            ConversationStore::default_workspace("Моя беседа!"),
            expected
        );

        let conversation = Conversation::new("Тест беседа", vec![], vec![]);
        assert_eq!(
            conversation.workspace,
            ConversationStore::default_workspace("Тест беседа")
        );
        assert!(!conversation.workspace_explicit);
    }

    #[test]
    fn resolve_workspace_expands_paths() {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let home_str = home.to_string_lossy().to_string();

        assert_eq!(
            ConversationStore::resolve_workspace("  ~/work  ").unwrap(),
            home.join("work").to_string_lossy().to_string()
        );
        assert_eq!(ConversationStore::resolve_workspace("~").unwrap(), home_str);
        assert_eq!(
            ConversationStore::resolve_workspace("/abs/path").unwrap(),
            "/abs/path"
        );
        assert_eq!(
            ConversationStore::resolve_workspace("rel/path").unwrap(),
            home.join("rel/path").to_string_lossy().to_string()
        );
        assert!(ConversationStore::resolve_workspace("   ").is_err());
        assert!(ConversationStore::resolve_workspace("").is_err());
    }

    #[test]
    fn explicit_workspace_survives_save_and_rename() {
        let temp = TestRoot::new("explicit-ws");
        let store = ConversationStore::with_root(temp.path());
        let ws = TestRoot::new("explicit-ws-dir");
        let ws_path = ws.path().join("project");
        let ws_str = ws_path.to_string_lossy().to_string();

        let saved = store
            .save_with_workspace(
                "alpha",
                vec![json!({"role": "user", "content": "x"})],
                vec![],
                &ws_str,
                true,
            )
            .expect("save_with_workspace");
        assert_eq!(saved.workspace, ws_str);
        assert!(saved.workspace_explicit);
        assert!(ws_path.is_dir());

        let resaved = store
            .save("alpha", vec![json!({"role": "user", "content": "y"})], vec![])
            .expect("save must preserve workspace");
        assert_eq!(resaved.workspace, ws_str);
        assert!(resaved.workspace_explicit);

        let renamed = store.rename("alpha", "beta").expect("rename");
        assert_eq!(renamed.name, "beta");
        assert_eq!(renamed.workspace, ws_str);
        assert!(renamed.workspace_explicit);

        let loaded = store.load("beta").expect("load");
        assert_eq!(loaded.workspace, ws_str);
        assert!(loaded.workspace_explicit);
    }

    #[test]
    fn set_workspace_creates_only_requested_directory() {
        let temp = TestRoot::new("set-ws");
        let store = ConversationStore::with_root(temp.path());
        let created = store.save("conv", vec![], vec![]).expect("save");

        let ws = TestRoot::new("set-ws-dir");
        let target = ws.path().join("nested").join("dir");
        let target_str = target.to_string_lossy().to_string();

        let updated = store
            .set_workspace("conv", &target_str, true)
            .expect("set_workspace");
        assert_eq!(updated.workspace, target_str);
        assert!(updated.workspace_explicit);
        assert_eq!(updated.created_at, created.created_at);
        assert!(target.is_dir());

        let default_ws_string = ConversationStore::default_workspace("conv");
        let default_ws = Path::new(&default_ws_string);
        assert!(
            !default_ws.exists(),
            "set_workspace must not create the default workspace: {}",
            default_ws.display()
        );

        let loaded = store.load("conv").expect("load");
        assert_eq!(loaded.workspace, target_str);
        assert!(loaded.workspace_explicit);
    }

    #[test]
    fn old_snapshot_without_workspace_fields_loads() {
        let temp = TestRoot::new("old-snapshot");
        let store = ConversationStore::with_root(temp.path());
        fs::create_dir_all(temp.path()).expect("create root");
        let legacy = r#"{
            "name": "legacy",
            "created_at": "2026-01-01T00:00:00.000Z",
            "updated_at": "2026-01-01T00:00:00.000Z",
            "msgs": [{"role": "user", "content": "hi"}],
            "history": []
        }"#;
        fs::write(temp.path().join("legacy.json"), legacy).expect("write legacy snapshot");

        let loaded = store.load("legacy").expect("legacy should load");
        assert_eq!(loaded.name, "legacy");
        assert_eq!(
            loaded.workspace,
            ConversationStore::default_workspace("legacy")
        );
        assert!(!loaded.workspace_explicit);
        assert_eq!(loaded.msgs.len(), 1);
    }
}
