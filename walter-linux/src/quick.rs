use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk4 as gtk;
use gtk::prelude::*;
use gtk::{glib, Application, ApplicationWindow, Entry, EventControllerKey, Revealer};

use crate::backend::{self, UiEvent};

const ANIMATION_MS: u128 = 140;

#[derive(Debug, Clone, PartialEq, Eq)]
enum EventAction {
    Pending,
    Accepted,
    Failed(String),
}

fn classify_event(event: &UiEvent) -> EventAction {
    match event {
        UiEvent::Error(message) => EventAction::Failed(message.clone()),
        UiEvent::ConversationSwitched { .. } | UiEvent::Reply { .. } => EventAction::Accepted,
        UiEvent::BusyState { busy, .. } if *busy => EventAction::Accepted,
        UiEvent::Scoped { conversation, event } => {
            if conversation != "Home" {
                EventAction::Pending
            } else {
                classify_event(event)
            }
        }
        UiEvent::Status(_) | UiEvent::Delta(_) | UiEvent::Reasoning(_) => EventAction::Accepted,
        UiEvent::Incoming(_)
        | UiEvent::BackgroundEvent { .. }
        | UiEvent::MailCards { .. }
        | UiEvent::CalendarCards { .. }
        | UiEvent::OpenUrl(_)
        | UiEvent::StartupHome { .. }
        | UiEvent::BusyState { .. } => EventAction::Pending,
    }
}

fn animations_enabled() -> bool {
    gtk::Settings::default()
        .map(|settings| settings.property::<bool>("gtk-enable-animations"))
        .unwrap_or(true)
}

fn animate_open(revealer: &Revealer) {
    if !animations_enabled() {
        revealer.set_opacity(1.0);
        revealer.set_reveal_child(true);
        return;
    }
    revealer.set_opacity(0.0);
    revealer.set_reveal_child(true);
    let started = Instant::now();
    revealer.add_tick_callback(move |widget, _| {
        let progress = (started.elapsed().as_millis() as f64 / ANIMATION_MS as f64).min(1.0);
        widget.set_opacity(progress);
        if progress >= 1.0 { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
    });
}

fn close_animated(window: &ApplicationWindow, revealer: &Revealer, closing: &Rc<Cell<bool>>, exit_after: bool) {
    if closing.replace(true) {
        return;
    }
    if !animations_enabled() {
        if exit_after {
            window.close();
            std::process::exit(0);
        }
        window.hide();
        return;
    }
    revealer.set_reveal_child(false);
    let started = Instant::now();
    let initial_opacity = revealer.opacity();
    revealer.add_tick_callback(move |widget, _| {
        let progress = (started.elapsed().as_millis() as f64 / ANIMATION_MS as f64).min(1.0);
        widget.set_opacity(initial_opacity * (1.0 - progress));
        if progress >= 1.0 { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
    });
    let window = window.clone();
    glib::timeout_add_local_once(Duration::from_millis(ANIMATION_MS as u64 + 25), move || {
        if exit_after {
            window.close();
            std::process::exit(0);
        }
        window.hide();
    });
}

fn build_window(app: &Application) {
    app.hold();
    let window = ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .resizable(false)
        .build();
    window.add_css_class("walter-quick-overlay");

    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);
    root.add_css_class("walter-quick-root");

    let revealer = Revealer::new();
    revealer.set_halign(gtk::Align::Center);
    revealer.set_valign(gtk::Align::Center);
    revealer.set_transition_type(gtk::RevealerTransitionType::SlideUp);
    revealer.set_transition_duration(ANIMATION_MS as u32);
    revealer.set_reveal_child(false);

    let entry = Entry::new();
    entry.add_css_class("walter-quick-entry");
    entry.set_placeholder_text(Some("Запрос Walter…"));
    entry.set_width_chars(64);
    entry.set_max_width_chars(90);
    entry.set_activates_default(false);
    revealer.set_child(Some(&entry));
    root.append(&revealer);
    window.set_child(Some(&root));

    let closing = Rc::new(Cell::new(false));
    let accepted = Rc::new(Cell::new(false));
    let (event_sender, event_receiver) = std::sync::mpsc::channel::<UiEvent>();
    let (result_sender, result_receiver) = std::sync::mpsc::channel::<Result<(), String>>();

    entry.connect_activate({
        let event_sender = event_sender.clone();
        let result_sender = result_sender.clone();
        let closing = closing.clone();
        move |entry| {
            if closing.get() {
                return;
            }
            let query = entry.text().trim().to_string();
            if query.is_empty() {
                return;
            }
            entry.set_editable(false);
            entry.set_sensitive(false);
            entry.set_tooltip_text(None);
            let events = event_sender.clone();
            let result = result_sender.clone();
            std::thread::spawn(move || {
                let response = backend::run_query_shared("Home".to_string(), query, events);
                let _ = result.send(response);
            });
        }
    });

    let key = EventControllerKey::new();
    key.connect_key_pressed({
        let window = window.clone();
        let revealer = revealer.clone();
        let closing = closing.clone();
        move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                close_animated(&window, &revealer, &closing, true);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    });
    window.add_controller(key);

    glib::timeout_add_local(Duration::from_millis(40), {
        let window = window.clone();
        let revealer = revealer.clone();
        let closing = closing.clone();
        let accepted = accepted.clone();
        let entry = entry.clone();
        move || {
            if closing.get() {
                while event_receiver.try_recv().is_ok() {}
            } else {
                while let Ok(event) = event_receiver.try_recv() {
                    match classify_event(&event) {
                        EventAction::Accepted => {
                            accepted.set(true);
                            // Окно исчезает, но процесс и socket живут до готовности.
                            close_animated(&window, &revealer, &closing, false);
                            break;
                        }
                        EventAction::Failed(message) => {
                            entry.set_editable(true);
                            entry.set_sensitive(true);
                            entry.set_tooltip_text(Some(&format!("Ошибка: {message}. Enter — повторить.")));
                            entry.grab_focus();
                        }
                        EventAction::Pending => {}
                    }
                }
            }
            match result_receiver.try_recv() {
                Ok(Ok(())) => std::process::exit(0),
                Ok(Err(message)) if accepted.get() => {
                    eprintln!("Quick Query: {message}");
                    std::process::exit(1);
                }
                Ok(Err(message)) if !closing.get() => {
                    entry.set_editable(true);
                    entry.set_sensitive(true);
                    entry.set_tooltip_text(Some(&format!("Ошибка: {message}. Enter — повторить.")));
                    entry.grab_focus();
                }
                _ => {}
            }
            glib::ControlFlow::Continue
        }
    });

    let provider = gtk::CssProvider::new();
    provider.load_from_data(
        "window.walter-quick-overlay, .walter-quick-root { background: transparent; }
         .walter-quick-entry,
         .walter-quick-entry:focus,
         .walter-quick-entry:focus-visible,
         .walter-quick-entry:focus-within {
           background: #FFFFFF;
           color: #0F1115;
           border: 1px solid #111111;
           border-radius: 14px;
           box-shadow: none;
           outline: none;
           background-clip: padding-box;
           padding: 12px 18px;
           font-size: 16px;
           caret-color: #0F1115;
         }",
    );
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    window.set_modal(true);
    window.set_default_size(700, 80);
    window.present();
    revealer.set_visible(true);
    animate_open(&revealer);
    entry.grab_focus();

    #[cfg(debug_assertions)]
    {
        if std::env::var_os("WALTER_QUICK_ESC_TEST").is_some() {
            glib::timeout_add_local_once(Duration::from_millis(400), {
                let window = window.clone();
                let revealer = revealer.clone();
                let closing = closing.clone();
                move || {
                    close_animated(&window, &revealer, &closing, true);
                }
            });
        }
        if let Ok(query) = std::env::var("WALTER_QUICK_QUERY_TEST") {
            entry.set_text(&query);
            glib::timeout_add_local_once(Duration::from_millis(400), move || {
                entry.emit_activate();
            });
        }
    }
}

pub fn run() -> glib::ExitCode {
    let app = Application::new(Some("dev.walter.app.quick"), Default::default());
    app.connect_activate(build_window);
    app.run_with_args(&["walter-linux"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_accepts_only_scoped_home_progress() {
        let home = UiEvent::Scoped {
            conversation: "Home".to_string(),
            event: Box::new(UiEvent::Status("Думаю".to_string())),
        };
        let other = UiEvent::Scoped {
            conversation: "work".to_string(),
            event: Box::new(UiEvent::Status("Думаю".to_string())),
        };
        assert_eq!(classify_event(&home), EventAction::Accepted);
        assert_eq!(classify_event(&other), EventAction::Pending);
    }

    #[test]
    fn quick_error_does_not_become_acceptance() {
        let event = UiEvent::Scoped {
            conversation: "Home".to_string(),
            event: Box::new(UiEvent::Error("network".to_string())),
        };
        assert_eq!(classify_event(&event), EventAction::Failed("network".to_string()));
    }
}
