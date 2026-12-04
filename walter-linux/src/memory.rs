use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Memory {
    pub facts: Vec<String>,
}

impl Memory {
    pub fn path() -> PathBuf {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("walter")
            .join("memory.json")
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

    pub fn add(&mut self, fact: &str) -> bool {
        let fact = fact.trim();
        if fact.is_empty() || self.facts.iter().any(|f| f.eq_ignore_ascii_case(fact)) {
            return false;
        }
        self.facts.push(fact.to_string());
        if self.facts.len() > 500 {
            self.facts.remove(0);
        }
        true
    }

    pub fn forget(&mut self, needle: &str) -> usize {
        let needle = needle.trim().to_lowercase();
        let before = self.facts.len();
        self.facts.retain(|f| !f.to_lowercase().contains(&needle));
        before - self.facts.len()
    }

    pub fn text(&self) -> String {
        if self.facts.is_empty() {
            "Память пуста.".to_string()
        } else {
            self.facts
                .iter()
                .enumerate()
                .map(|(i, f)| format!("{}. {}", i + 1, f))
                .collect::<Vec<_>>()
                .join("\n")
        }
    }
}
