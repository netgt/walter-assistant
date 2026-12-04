use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Навык = инструмент, описываемый промптом и реализуемый моделью
/// с помощью базовых инструментов (shell, файлы, веб и интеграции).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Skill {
    pub name: String,
    pub prompt: String,
}

impl Default for Skill {
    fn default() -> Self {
        Self { name: String::new(), prompt: String::new() }
    }
}

fn path() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("walter")
        .join("skills.json")
}

pub fn load() -> Vec<Skill> {
    let path = path();
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<Skill>>(&raw).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|s| !s.name.trim().is_empty())
        .collect()
}

pub fn save(skills: &[Skill]) -> std::io::Result<()> {
    let path = path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(skills)?)
}

/// Секция навыков для системного промпта: имена, назначение и как их реализовывать.
pub fn help_text(skills: &[Skill]) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let mut out = String::from("\nНАВЫКИ (созданы пользователем через конструктор; применяй по имени, когда задача им соответствует):\n");
    for skill in skills {
        let prompt: String = skill.prompt.chars().take(600).collect();
        out.push_str(&format!("- {}\n  {prompt}\n", skill.name));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_lists_skills() {
        let skills = vec![Skill {
            name: "почта".to_string(),
            prompt: "Читай письма через mail_list/mail_read.".to_string(),
        }];
        let text = help_text(&skills);
        assert!(text.contains("почта"));
        assert!(text.contains("mail_list"));
    }
}
