use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub role: String,
    pub content: String,
    pub at: String,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct History {
    pub entries: Vec<Entry>,
}

impl History {
    pub fn path() -> PathBuf {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("walter")
            .join("history.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)
    }

    pub fn push(&mut self, role: &str, content: &str) {
        if content.trim().is_empty() {
            return;
        }
        self.entries.push(Entry {
            role: role.to_string(),
            content: content.to_string(),
            at: Utc::now().format("%d.%m.%Y %H:%M:%S").to_string(),
        });
    }

    /// Лексический поиск по всей истории: совпадения по словам запроса.
    pub fn search(&self, query: &str, limit: usize) -> Vec<&Entry> {
        let needles: Vec<String> = query
            .split_whitespace()
            .map(|w| w.trim().to_lowercase())
            .filter(|w| w.len() >= 2)
            .collect();
        if needles.is_empty() {
            return Vec::new();
        }
        self.entries
            .iter()
            .filter(|e| {
                let hay = e.content.to_lowercase();
                needles.iter().any(|n| hay.contains(n))
            })
            .take(limit)
            .collect()
    }
}
