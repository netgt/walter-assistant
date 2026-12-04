use std::sync::mpsc::Sender;
use std::time::Duration;

use crate::agent::{Agent, Outcome};
use crate::config::Config;
use crate::filters::{FilterLogEntry, LocalEventClassifier, append_filter_log};
use crate::mail;
use crate::schedule::{ScheduleTask, is_due, now_epoch};
use crate::backend::UiEvent;
use tokio_stream::StreamExt;

/// Фоновый worker ядра: только планировщик. Интеграционные входящие события
/// поставляют внешние инструменты через supervisor backend.
pub fn run_worker(sender: Sender<UiEvent>) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(30));
        let config = Config::load();
        if !config.api_key.is_empty() {
            run_due_tasks(&config, &sender);
        }
    });
}

fn watch_loop(config: &mut Config, sender: &Sender<UiEvent>) {
    if config.loop_server_url.is_empty() || config.loop_token.is_empty() {
        return;
    }
    let Ok(channels) = crate::messengers::loop_channels(&config.loop_server_url, &config.loop_token) else {
        return;
    };
    let first_run = config.loop_last_ts == 0;
    let mut last = config.loop_last_ts;
    let rules = config.event_filters.clone();
    for (channel_id, name, team) in channels {
        let Ok(posts) = crate::messengers::loop_posts(&config.loop_server_url, &config.loop_token, &channel_id, 5) else {
            continue;
        };
        for (ts, user, message) in posts {
            if ts > last {
                last = ts;
            }
            if first_run || ts <= config.loop_last_ts {
                continue;
            }
            let text = format!("Loop «{team}/{name}»: {user}: {}", message.chars().take(500).collect::<String>());
            let verdict = LocalEventClassifier::evaluate(&text, &name, &rules);
            if verdict.hide {
                append_filter_log(FilterLogEntry {
                    at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
                    source: name.clone(),
                    text,
                    reason: verdict.label,
                });
                continue;
            }
            notify("Loop", &format!("{team}/{name}: {}", message.chars().take(150).collect::<String>()));
            let _ = sender.send(UiEvent::Incoming(text));
        }
    }
    config.loop_last_ts = last;
    let _ = config.save();
}

fn watch_max(config: &mut Config, sender: &Sender<UiEvent>) {
    if config.max_token.is_empty() {
        return;
    }
    let first_run = config.max_offset == 0;
    let Ok((new_offset, texts)) = crate::messengers::max_poll(&config.max_token, config.max_offset) else {
        return;
    };
    config.max_offset = new_offset;
    let _ = config.save();
    if first_run {
        return;
    }
    let rules = config.event_filters.clone();
    for text in texts {
        let verdict = LocalEventClassifier::evaluate(&text, "MAX", &rules);
        if verdict.hide {
            append_filter_log(FilterLogEntry {
                at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
                source: "MAX".to_string(),
                text,
                reason: verdict.label,
            });
            continue;
        }
        notify("MAX", &text.chars().take(150).collect::<String>());
        let _ = sender.send(UiEvent::Incoming(text));
    }
}

/// Долгоживущий приём обновлений Telegram: новые входящие → фильтры → чат и оповещение.
fn run_telegram_watcher(sender: Sender<UiEvent>) {
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(_) => return,
    };
    let _ = runtime.block_on(async {
        use std::sync::Arc;
        let config = Config::load();
        let path = crate::telegram::session_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let session = match grammers_session::storages::SqliteSession::open(&path).await {
            Ok(s) => Arc::new(s),
            Err(_) => return,
        };
        let grammers_mtsender::SenderPool { runner, updates, handle } =
            grammers_mtsender::SenderPool::new(session, config.tg_api_id);
        let client = grammers_client::Client::new(handle);
        let pool_task = tokio::spawn(runner.run());
        if !client.is_authorized().await.unwrap_or(false) {
            pool_task.abort();
            return;
        }
        let mut stream = match client
            .stream_updates(updates, grammers_mtsender::UpdatesConfiguration { catch_up: true })
            .await
        {
            Ok(stream) => stream,
            Err(_) => {
                pool_task.abort();
                return;
            }
        };
        loop {
            let update = match stream.next().await {
                Ok(update) => update,
                Err(_) => continue,
            };
            if let grammers_client::update::Update::NewMessage(message) = update {
                if message.outgoing() {
                    continue;
                }
                let Some(peer) = message.peer() else { continue };
                let chat = peer.name().unwrap_or("чат").to_string();
                let text = if message.text().is_empty() { "(не текст)".to_string() } else { message.text().to_string() };
                let full = format!("Telegram «{chat}»: {}", text.chars().take(500).collect::<String>());
                let verdict = LocalEventClassifier::evaluate(&full, &chat, &Config::load().event_filters);
                if verdict.hide {
                    append_filter_log(FilterLogEntry {
                        at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
                        source: chat.clone(),
                        text: full,
                        reason: verdict.label,
                    });
                    continue;
                }
                notify("Telegram", &format!("{chat}: {}", text.chars().take(150).collect::<String>()));
                let _ = sender.send(UiEvent::Incoming(full));
            }
        }
        pool_task.abort();
    });
}

fn run_due_tasks(config: &Config, sender: &Sender<UiEvent>) {
    let mut config = config.clone();
    let mut changed = false;
    let now = now_epoch();
    for task in config.schedule_tasks.iter_mut() {
        if !is_due(task, now) {
            continue;
        }
        task.last_run = now;
        changed = true;
        let name = task.name.clone();
        let prompt = task.prompt.clone();
        let key = config.api_key.clone();
        let base_url = config.base_url.clone();
        let sender = sender.clone();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime");
            runtime.block_on(async {
                let mut agent = Agent::new(crate::history::History::load());
                let result = agent.start(&prompt, &key, &base_url, |_| {}, |_| {}, |_| {}).await;
                match result {
                    Ok(Outcome::Reply(reply)) => {
                        let text = format!("[Задача «{name}»]\n{reply}");
                        notify(&name, &reply);
                        let _ = sender.send(UiEvent::Incoming(text));
                    }
                    Ok(Outcome::ConversationSwitched { .. }) | Err(_) => {
                        let _ = sender.send(UiEvent::Error(format!("Фоновая задача «{name}»: смена беседы или ошибка; запусти вручную.")));
                    }
                }
            });
        });
    }
    if changed {
        let _ = config.save();
    }
}

fn watch_mail(config: &mut Config, sender: &Sender<UiEvent>) {
    if config.mail_accounts.is_empty() || config.watch_mail_minutes == 0 {
        return;
    }
    let mut changed = false;
    let mut accounts = config.mail_accounts.clone();
    for account in accounts.iter_mut() {
        let Ok(heads) = mail::list(account, &mail::default_folder(), 20) else {
            continue;
        };
        let mut new_heads: Vec<crate::mail::MailHead> = heads.into_iter().filter(|h| h.uid > account.last_uid).collect();
        new_heads.sort_by_key(|h| h.uid);
        if new_heads.is_empty() {
            continue;
        }
        if let Some(last) = new_heads.last() {
            account.last_uid = last.uid;
            changed = true;
        }
        let label = if account.label.is_empty() { account.user.clone() } else { account.label.clone() };
        let rules = config.event_filters.clone();
        for head in new_heads {
            let text = format!("Почта «{label}»: {} — {}", head.from, head.subject);
            let verdict = LocalEventClassifier::evaluate(&text, &label, &rules);
            if verdict.hide {
                append_filter_log(FilterLogEntry {
                    at: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
                    source: label.clone(),
                    text: text.clone(),
                    reason: verdict.label,
                });
                continue;
            }
            notify("Почта", &format!("{} — {}", head.from, head.subject));
            let _ = sender.send(UiEvent::Incoming(text));
        }
    }
    if changed {
        config.mail_accounts = accounts;
        let _ = config.save();
    }
}

/// Оповещение через DBus (org.freedesktop.Notifications) — работает и в niri.
pub fn notify(summary: &str, body: &str) {
    if !Config::load().notifications_enabled {
        return;
    }
    if let Ok(handle) = notify_rust::Notification::new()
        .appname("Walter")
        .summary(summary)
        .body(&body.chars().take(200).collect::<String>())
        .show()
    {
        let _ = handle;
    }
}

/// Ручной запуск задачи (инструмент schedule_run): синхронно возвращает ответ.
pub fn run_task_now(task: &ScheduleTask, key: &str, base_url: &str) -> Result<String, String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let mut agent = Agent::new(crate::history::History::load());
        match agent.start(&task.prompt, key, base_url, |_| {}, |_| {}, |_| {}).await {
            Ok(Outcome::Reply(reply)) => Ok(reply),
            Ok(Outcome::ConversationSwitched { .. }) => Err("смена беседы в фоновой задаче не поддерживается".to_string()),
            Err(e) => Err(e),
        }
    })
}
