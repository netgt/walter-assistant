use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FilterLogEntry {
    pub at: String,
    pub source: String,
    pub text: String,
    pub reason: String,
}

impl Default for FilterLogEntry {
    fn default() -> Self {
        Self { at: String::new(), source: String::new(), text: String::new(), reason: String::new() }
    }
}

pub fn filter_log_path() -> std::path::PathBuf {
    dirs::data_dir().unwrap_or_else(|| std::path::PathBuf::from(".")).join("walter").join("filter-log.json")
}

pub fn append_filter_log(entry: FilterLogEntry) {
    let path = filter_log_path();
    let mut entries = load_filter_log();
    entries.insert(0, entry);
    entries.truncate(200);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, serde_json::to_string_pretty(&entries).unwrap_or_default());
}

pub fn load_filter_log() -> Vec<FilterLogEntry> {
    std::fs::read_to_string(filter_log_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn format_filter_log(entries: &[FilterLogEntry]) -> String {
    if entries.is_empty() {
        return "Скрытых фильтром событий нет.".to_string();
    }
    let mut out = format!("Скрытые фильтром события ({}):\n", entries.len());
    for entry in entries.iter().take(30) {
        out.push_str(&format!("[{}] {}: {}\nПричина: {}\n\n", entry.at, entry.source, entry.text, entry.reason));
    }
    out
}

/// Правило фильтра входящих событий (по источнику, например метке почтовой учётки).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EventRule {
    pub scope: String,
    pub show: Vec<String>,
    pub hide: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Verdict {
    pub hide: bool,
    pub label: String,
    pub hide_score: f64,
    pub show_score: f64,
}

/// Локальная char n-gram kNN-классификация (порт с Android): без сети, без LLM.
pub struct LocalEventClassifier;

impl LocalEventClassifier {
    fn normalize(text: &str) -> String {
        let lower = text.to_lowercase().replace('ё', "е");
        lower
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { ' ' })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn features(text: &str) -> std::collections::HashMap<String, i32> {
        let normalized = format!(" {} ", Self::normalize(text));
        let chars: Vec<char> = normalized.chars().collect();
        let mut out = std::collections::HashMap::new();
        for n in 3..=5 {
            if chars.len() < n {
                continue;
            }
            for i in 0..=chars.len() - n {
                let gram: String = chars[i..i + n].iter().collect();
                *out.entry(gram).or_insert(0) += 1;
            }
        }
        out
    }

    fn has_word_anchor(event: &str, example: &str) -> bool {
        let example_words: Vec<String> = Self::normalize(example).split(' ').filter(|w| w.len() >= 5).map(str::to_string).collect();
        let event_words: Vec<String> = Self::normalize(event).split(' ').filter(|w| w.len() >= 5).map(str::to_string).collect();
        example_words.iter().any(|word| {
            let count = word.chars().count();
            let stem: String = if count > 2 { word.chars().take(count - 2).collect() } else { word.clone() };
            event_words.iter().any(|w| w.starts_with(&stem))
        })
    }

    fn score(event: &str, example: &str) -> f64 {
        let event_norm = Self::normalize(event);
        let example_norm = Self::normalize(example);
        if Self::has_word_anchor(event, example) {
            return 1.0;
        }
        if example_norm.len() >= 5 && event_norm.contains(&example_norm) {
            return 1.0;
        }
        let a = Self::features(&event_norm);
        let b = Self::features(&example_norm);
        if a.is_empty() || b.is_empty() {
            return 0.0;
        }
        let mut intersection = 0.0f64;
        let mut norm_a = 0.0f64;
        let mut norm_b = 0.0f64;
        let mut total_b = 0.0f64;
        for (gram, count) in &a {
            norm_a += (*count as f64) * (*count as f64);
            let other = b.get(gram).copied().unwrap_or(0);
            intersection += (*count.min(&other)) as f64;
        }
        for count in b.values() {
            norm_b += (*count as f64) * (*count as f64);
            total_b += *count as f64;
        }
        let coverage = intersection / total_b;
        let cosine = intersection / (norm_a.sqrt() * norm_b.sqrt());
        coverage * 0.35 + cosine * 0.15
    }

    pub fn evaluate(event_text: &str, scope: &str, rules: &[EventRule]) -> Verdict {
        let matching: Vec<&EventRule> = rules
            .iter()
            .filter(|rule| rule.scope.is_empty() || rule.scope.eq_ignore_ascii_case(scope) || scope.to_lowercase().contains(&rule.scope.to_lowercase()))
            .collect();
        if matching.is_empty() {
            return Verdict { hide: false, label: String::new(), hide_score: 0.0, show_score: 0.0 };
        }
        let mut best_hide: Option<(f64, String)> = None;
        let mut best_show: Option<f64> = None;
        for rule in matching {
            for example in &rule.hide {
                let score = Self::score(event_text, example);
                if best_hide.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                    best_hide = Some((score, example.clone()));
                }
            }
            for example in &rule.show {
                let score = Self::score(event_text, example);
                best_show = Some(best_show.map(|s| s.max(score)).unwrap_or(score));
            }
        }
        let (hide_score, label) = best_hide.unwrap_or((0.0, String::new()));
        let show_score = best_show.unwrap_or(0.0);
        let anchored = !label.is_empty() && Self::has_word_anchor(event_text, &label);
        let hide = (anchored || hide_score >= 0.65) && hide_score >= 0.35 && hide_score >= show_score + 0.08;
        Verdict { hide, label, hide_score, show_score }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bank_rules() -> Vec<EventRule> {
        vec![EventRule {
            scope: "Яндекс".to_string(),
            show: vec!["покупка".into(), "кэшбэк".into()],
            hide: vec!["предложение кредита".into(), "страховка".into()],
        }]
    }

    #[test]
    fn hides_credit_and_shows_purchase() {
        let rules = bank_rules();
        let credit = LocalEventClassifier::evaluate("Вам предварительно одобрен кредит до 1 000 000 ₽", "Яндекс", &rules);
        assert!(credit.hide);
        assert!(credit.label.contains("кредит"));
        let purchase = LocalEventClassifier::evaluate("Покупка 1250 ₽ MAGNIT", "Яндекс", &rules);
        assert!(!purchase.hide);
    }

    #[test]
    fn unknown_is_shown() {
        let rules = bank_rules();
        let verdict = LocalEventClassifier::evaluate("Обновление приложения завершено", "Яндекс", &rules);
        assert!(!verdict.hide);
    }

    #[test]
    fn scope_does_not_leak() {
        let rules = bank_rules();
        let verdict = LocalEventClassifier::evaluate("Вам одобрен кредит", "Gmail", &rules);
        assert!(!verdict.hide);
    }
}
