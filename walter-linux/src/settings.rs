// ComboBoxText (editable-селектор модели) объявлен deprecated в GTK 4.10,
// но он требуется контрактом формы — поэтому глушим предупреждение для модуля.
#![allow(deprecated)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::config::{models_endpoint, ApiProfile, Config, FileAssociation, RemoteDevice};
use gtk4 as gtk;
use gtk::prelude::*;
use gtk::{
    Application, ApplicationWindow, Box as GtkBox, Button, CheckButton, ComboBoxText, Entry, Label, Orientation,
    Overlay, ScrolledWindow, WindowHandle,
};

struct ProfileForm {
    profiles: Rc<RefCell<Vec<ApiProfile>>>,
    active: Rc<RefCell<String>>,
    updating: Rc<Cell<bool>>,
}

struct Form {
    entries: HashMap<&'static str, Entry>,
    model: ComboBoxText,
    reasoning_effort: ComboBoxText,
    associations: Rc<RefCell<Vec<Rc<AssociationRow>>>>,
    devices: Rc<RefCell<Vec<Rc<DeviceRow>>>>,
    profiles: ProfileForm,
}

/// Одна строка ассоциации «расширение → команда».
struct AssociationRow {
    container: GtkBox,
    ext: Entry,
    command: Entry,
}

impl AssociationRow {
    fn new() -> Self {
        let container = GtkBox::new(Orientation::Horizontal, 6);
        let ext = Entry::new();
        ext.set_placeholder_text(Some("docx"));
        ext.set_width_chars(14);
        ext.set_hexpand(false);
        let command = Entry::new();
        command.set_placeholder_text(Some("r7-office --view=%f"));
        command.set_hexpand(true);
        Self { container, ext, command }
    }
}

struct DeviceRow {
    root: GtkBox,
    device_id: Entry,
    email: Entry,
}

/// Окно настроек: модель, поиск, визуальные инструменты, просмотр файлов.
/// Интеграции настраиваются через чат — конструктором навыков и config_set.
pub fn show(app: &Application, parent: &ApplicationWindow) -> ApplicationWindow {
    let config = Config::load();
    let window = ApplicationWindow::builder()
        .application(app)
        .transient_for(parent)
        .modal(true)
        .title("Настройки — Walter")
        .default_width(720)
        .default_height(1180)
        .build();
    window.add_css_class("walter-settings");

    let header = gtk::HeaderBar::new();
    header.add_css_class("walter-header");
    // Без резерва под несуществующие системные window-кнопки: «Сохранить» прижат к правому краю.
    header.set_show_title_buttons(false);
    // Внешние отступы шапки нулевые: положение кнопок задают их собственные margin 6.
    header.set_margin_top(0);
    header.set_margin_bottom(0);
    header.set_margin_start(0);
    header.set_margin_end(0);
    let title_widget = Label::new(Some("Настройки — Walter"));
    title_widget.add_css_class("walter-settings-title");
    header.set_title_widget(Some(&title_widget));

    let close_button = Button::with_label("✕");
    close_button.set_tooltip_text(Some("Закрыть"));
    close_button.add_css_class("walter-close");
    let save_button = Button::with_label("Сохранить");
    save_button.add_css_class("walter-save");
    // Центрируем надпись «Сохранить» внутри кнопки по горизонтали и вертикали:
    // Label-ребёнок — Center + xalign/yalign 0.5, внутренние отступы обнулены.
    if let Some(child) = save_button.child() {
        if let Ok(label) = child.downcast::<Label>() {
            label.set_halign(gtk::Align::Center);
            label.set_valign(gtk::Align::Center);
            label.set_xalign(0.5);
            label.set_yalign(0.5);
            label.set_margin_top(0);
            label.set_margin_bottom(0);
            label.set_margin_start(0);
            label.set_margin_end(0);
        }
    }

    // Обе кнопки — одного размера по вертикали и с одинаковыми внешними отступами.
    for button in [&close_button, &save_button] {
        button.set_valign(gtk::Align::Center);
        button.set_margin_top(6);
        button.set_margin_bottom(6);
        button.set_margin_start(6);
        button.set_margin_end(6);
        button.set_size_request(-1, 34);
    }

    // ✕ слева, «Сохранить» справа.
    header.pack_start(&close_button);
    header.pack_end(&save_button);
    // «Сохранить» прижат к правому краю, без растягивания; правый отступ — те же 6px.
    save_button.set_halign(gtk::Align::End);
    save_button.set_hexpand(false);
    {
        let window = window.clone();
        close_button.connect_clicked(move |_| window.close());
    }

    let content = GtkBox::new(Orientation::Vertical, 8);
    content.set_margin_top(10);
    content.set_margin_bottom(14);
    content.set_margin_start(12);
    content.set_margin_end(12);

    let mut entries = HashMap::new();
    let save_status = Label::new(None);
    save_status.set_xalign(0.0);
    save_status.set_margin_start(16);
    save_status.set_margin_end(16);
    save_status.set_margin_bottom(10);
    save_status.set_wrap(true);

    // --- Профили API и модель ---
    let (profiles, active_profile) = config.normalized_profiles();
    let profiles = Rc::new(RefCell::new(profiles));
    let active_profile = Rc::new(RefCell::new(active_profile));
    let updating = Rc::new(Cell::new(false));
    let card = section(&content, "Профиль API");
    let selector = ComboBoxText::new();
    for profile in profiles.borrow().iter() {
        selector.append(Some(&profile.id), &profile.name);
    }
    selector.set_active_id(Some(&active_profile.borrow()));
    selector.set_hexpand(true);
    let add_profile = Button::with_label("Добавить");
    let delete_profile = Button::with_label("Удалить");
    let profile_row = GtkBox::new(Orientation::Horizontal, 6);
    profile_row.append(&selector);
    profile_row.append(&add_profile);
    profile_row.append(&delete_profile);
    card.append(&profile_row);

    let current = config.active_api_profile();
    add_entry(&card, &mut entries, "profile_name", "Название", &current.name, false);
    add_entry(&card, &mut entries, "base_url", "API URL", &current.base_url, false);
    add_entry(&card, &mut entries, "api_key", "Ключ", &current.api_key, true);
    let model_label = Label::new(Some("Модель"));
    model_label.set_xalign(0.0);
    model_label.add_css_class("settings-field-label");
    card.append(&model_label);
    let model = build_model_combo(&current.model_name);
    model.set_hexpand(true);
    let reasoning_effort = build_effort_combo(&config.reasoning_effort);
    let model_row = GtkBox::new(Orientation::Horizontal, 8);
    model_row.append(&model);
    let effort_label = Label::new(Some("Усиление"));
    effort_label.add_css_class("settings-field-label");
    model_row.append(&effort_label);
    model_row.append(&reasoning_effort);
    card.append(&model_row);
    let load_models = Button::with_label("Загрузить модели");
    load_models.set_halign(gtk::Align::Start);
    card.append(&load_models);

    let entries = Rc::new(RefCell::new(entries));
    selector.connect_changed({
        let profiles = profiles.clone();
        let active_profile = active_profile.clone();
        let updating = updating.clone();
        let entries = entries.clone();
        let model = model.clone();
        move |selector| {
            if updating.get() {
                return;
            }
            let Some(id) = selector.active_id().map(|id| id.to_string()) else { return };
            save_profile_form(&profiles, &active_profile, &entries.borrow(), &model);
            *active_profile.borrow_mut() = id.clone();
            if let Some(profile) = profiles.borrow().iter().find(|profile| profile.id == id).cloned() {
                load_profile_form(&profile, &entries.borrow(), &model);
            }
        }
    });

    add_profile.connect_clicked({
        let profiles = profiles.clone();
        let active_profile = active_profile.clone();
        let updating = updating.clone();
        let entries = entries.clone();
        let model = model.clone();
        let selector = selector.clone();
        move |_| {
            save_profile_form(&profiles, &active_profile, &entries.borrow(), &model);
            let mut next = current_profile_form(&profiles, &active_profile, &entries.borrow(), &model);
            next.id = format!("profile-{}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default());
            next.name = format!("{} — копия", next.name);
            profiles.borrow_mut().push(next.clone());
            *active_profile.borrow_mut() = next.id.clone();
            updating.set(true);
            rebuild_profile_selector(&selector, &profiles.borrow(), &next.id);
            load_profile_form(&next, &entries.borrow(), &model);
            updating.set(false);
        }
    });

    delete_profile.connect_clicked({
        let profiles = profiles.clone();
        let active_profile = active_profile.clone();
        let updating = updating.clone();
        let entries = entries.clone();
        let model = model.clone();
        let selector = selector.clone();
        let save_status = save_status.clone();
        move |_| {
            if profiles.borrow().len() <= 1 {
                save_status.remove_css_class("success");
                save_status.add_css_class("error");
                save_status.set_text("Нельзя удалить последний профиль API.");
                return;
            }
            let active = active_profile.borrow().clone();
            profiles.borrow_mut().retain(|profile| profile.id != active);
            let next = profiles.borrow()[0].clone();
            *active_profile.borrow_mut() = next.id.clone();
            updating.set(true);
            rebuild_profile_selector(&selector, &profiles.borrow(), &next.id);
            load_profile_form(&next, &entries.borrow(), &model);
            updating.set(false);
            save_status.set_text("Профиль удалён. Нажмите «Сохранить».");
        }
    });

    load_models.connect_clicked({
        let profiles = profiles.clone();
        let active_profile = active_profile.clone();
        let entries = entries.clone();
        let model = model.clone();
        let save_status = save_status.clone();
        move |button| {
            let profile = current_profile_form(&profiles, &active_profile, &entries.borrow(), &model);
            let profile_id = profile.id.clone();
            button.set_sensitive(false);
            button.set_label("Загрузка…");
            save_status.set_text("Загружаю модели…");
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = sender.send(fetch_models(&profile.base_url, &profile.api_key));
            });
            let button = button.clone();
            let model = model.clone();
            let save_status = save_status.clone();
            let profiles_result = profiles.clone();
            glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                match receiver.try_recv() {
                    Ok(Ok(models)) => {
                        let current = combo_text(&model);
                        set_model_choices(&model, &current, &models);
                        if let Some(profile) = profiles_result.borrow_mut().iter_mut().find(|profile| profile.id == profile_id) {
                            profile.available_models = models.clone();
                        }
                        save_status.remove_css_class("error");
                        save_status.add_css_class("success");
                        save_status.set_text(&format!("Загружено моделей: {}. Нажмите «Сохранить».", models.len()));
                        button.set_sensitive(true);
                        button.set_label("Загрузить модели");
                        glib::ControlFlow::Break
                    }
                    Ok(Err(message)) => {
                        save_status.remove_css_class("success");
                        save_status.add_css_class("error");
                        save_status.set_text(&message);
                        button.set_sensitive(true);
                        button.set_label("Загрузить модели");
                        glib::ControlFlow::Break
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
                }
            });
        }
    });

    // --- Поиск ---
    let card = section(&content, "Поиск");
    let search_provider = ComboBoxText::new();
    search_provider.append(Some("yandex"), "Yandex");
    search_provider.append(Some("deepseek_basic"), "DeepSeek Basic");
    search_provider.append(Some("deepseek_advanced"), "DeepSeek Advanced");
    search_provider.set_active_id(Some(config.selected_search_provider()));
    search_provider.set_hexpand(true);
    card.append(&search_provider);
    let yandex = group(&card, "Yandex");
    add_entry(&yandex, &mut *entries.borrow_mut(), "yandex_url", "URL", &config.yandex_url, false);
    add_entry(&yandex, &mut *entries.borrow_mut(), "yandex_key", "Ключ", &config.yandex_key, true);
    let deepseek_basic = group(&card, "DeepSeek Basic");
    add_entry(
        &deepseek_basic,
        &mut *entries.borrow_mut(),
        "deepseek_basic_url",
        "URL",
        &config.deepseek_basic_url,
        false,
    );
    add_entry(
        &deepseek_basic,
        &mut *entries.borrow_mut(),
        "deepseek_basic_key",
        "Ключ",
        &config.deepseek_basic_key,
        true,
    );
    add_entry(
        &deepseek_basic,
        &mut *entries.borrow_mut(),
        "deepseek_basic_count",
        "Количество результатов на запрос",
        &config.deepseek_basic_count.to_string(),
        false,
    );
    let deepseek = group(&card, "DeepSeek Advanced");
    add_entry(
        &deepseek,
        &mut *entries.borrow_mut(),
        "deepseek_search_url",
        "URL",
        &config.deepseek_search_url,
        false,
    );
    add_entry(
        &deepseek,
        &mut *entries.borrow_mut(),
        "deepseek_search_key",
        "Ключ",
        &config.deepseek_search_key,
        true,
    );
    add_entry(
        &deepseek,
        &mut *entries.borrow_mut(),
        "deepseek_search_model",
        "Модель",
        &config.deepseek_search_model,
        false,
    );
    add_entry(
        &deepseek,
        &mut *entries.borrow_mut(),
        "deepseek_search_max_uses",
        "Количество поисков на запрос",
        &config.deepseek_search_max_uses.to_string(),
        false,
    );

    let update_search_groups = {
        let yandex = yandex.clone();
        let deepseek_basic = deepseek_basic.clone();
        let deepseek = deepseek.clone();
        move |provider: &str| {
            yandex.set_visible(provider == "yandex");
            deepseek_basic.set_visible(provider == "deepseek_basic");
            deepseek.set_visible(provider == "deepseek_advanced");
        }
    };
    update_search_groups(config.selected_search_provider());
    search_provider.connect_changed(move |combo| {
        if let Some(provider) = combo.active_id() {
            update_search_groups(provider.as_str());
        }
    });

    // --- Связанные устройства ---
    let card = section(&content, "Связанные устройства");
    let remote_enabled = CheckButton::with_label("Включить обмен заданиями по email");
    remote_enabled.set_active(config.remote_mail_enabled);
    card.append(&remote_enabled);
    add_entry(&card, &mut *entries.borrow_mut(), "device_id", "ID устройства", &config.device_id, false);
    add_entry(&card, &mut *entries.borrow_mut(), "remote_mail_email", "Email", &config.remote_mail_email, false);
    add_entry(&card, &mut *entries.borrow_mut(), "remote_mail_password", "Password", &config.remote_mail_password, true);
    add_entry(&card, &mut *entries.borrow_mut(), "remote_mail_imap", "IMAP server:port", &config.remote_mail_imap, false);
    add_entry(&card, &mut *entries.borrow_mut(), "remote_mail_smtp", "SMTP server:port", &config.remote_mail_smtp, false);
    add_entry(&card, &mut *entries.borrow_mut(), "remote_mail_poll_seconds", "Период опроса, секунды", &config.remote_mail_poll_seconds.to_string(), false);
    let devices: Rc<RefCell<Vec<Rc<DeviceRow>>>> = Rc::new(RefCell::new(Vec::new()));
    let device_list = GtkBox::new(Orientation::Vertical, 6);
    card.append(&device_list);
    for device in config.normalized_remote_devices() {
        add_device_row(&device_list, &devices, &device.device_id, &device.email);
    }
    let add_device = Button::with_label("Добавить устройство");
    add_device.set_halign(gtk::Align::Start);
    card.append(&add_device);
    {
        let device_list = device_list.clone();
        let devices = devices.clone();
        add_device.connect_clicked(move |_| add_device_row(&device_list, &devices, "", ""));
    }

    // --- Визуальные инструменты ---
    let card = section(&content, "Визуальные инструменты");
    add_entry(&card, &mut *entries.borrow_mut(), "browser_executable", "Команда браузера", &config.browser_executable, false);
    add_entry(
        &card,
        &mut *entries.borrow_mut(),
        "terminal_command",
        "Команда терминала (пример: alacritty -e /bin/fish)",
        &config.terminal_command,
        false,
    );

    // --- Просмотр файлов ---
    let card = section(&content, "Просмотр файлов");
    add_entry(&card, &mut *entries.borrow_mut(), "default_text_editor", "Программа по умолчанию", &config.default_text_editor, false);

    let associations: Rc<RefCell<Vec<Rc<AssociationRow>>>> = Rc::new(RefCell::new(Vec::new()));
    let list = GtkBox::new(Orientation::Vertical, 6);
    card.append(&list);
    for assoc in &config.file_associations {
        add_association_row(&list, &associations, &assoc.ext, &assoc.command);
    }
    let add_button = Button::with_label("Добавить ассоциацию");
    add_button.set_halign(gtk::Align::Start);
    card.append(&add_button);
    {
        let list = list.clone();
        let associations = associations.clone();
        add_button.connect_clicked(move |_| add_association_row(&list, &associations, "", ""));
    }

    let scrolled = ScrolledWindow::builder().child(&content).vexpand(true).build();
    scrolled.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Always);

    let root = GtkBox::new(Orientation::Vertical, 0);
    root.add_css_class("walter-settings-root");
    root.set_overflow(gtk::Overflow::Visible);

    // Внутренний контейнер обрезает содержимое, не срезая дуги рамки root.
    let inner = GtkBox::new(Orientation::Vertical, 0);
    inner.add_css_class("walter-settings-inner");
    inner.set_overflow(gtk::Overflow::Hidden);
    root.append(&inner);

    // HeaderBar больше не titlebar окна: оборачиваем его в GtkWindowHandle,
    // чтобы вся шапка оставалась зоной перетаскивания окна.
    let handle = gtk::WindowHandle::new();
    handle.set_child(Some(&header));
    inner.append(&handle);
    inner.append(&scrolled);
    inner.append(&save_status);

    // Содержимое окна и непрозрачный для мыши overlay с полной rounded-рамкой.
    let overlay = Overlay::new();
    overlay.add_css_class("walter-settings-frame");
    overlay.set_child(Some(&root));
    let border = gtk::DrawingArea::new();
    border.set_hexpand(true);
    border.set_vexpand(true);
    border.set_can_target(false);
    border.set_can_focus(false);
    border.set_draw_func(|area, cr, width, height| {
        if width < 20 || height < 20 {
            return;
        }
        let backdrop = area
            .style_context()
            .state()
            .contains(gtk::StateFlags::BACKDROP);
        cr.set_source_rgba(0.0, 0.0, 0.0, if backdrop { 0.65 } else { 0.50 });
        cr.set_line_width(1.5);
        // Совпадает с niri geometry-corner-radius=20, поэтому дуга не срезается.
        rounded_rectangle(cr, 2.0, 2.0, width as f64 - 4.0, height as f64 - 4.0, 20.0);
        let _ = cr.stroke();
    });
    overlay.add_overlay(&border);
    window.set_child(Some(&overlay));

    let form = Form {
        entries: entries.borrow().clone(),
        model,
        reasoning_effort,
        associations,
        devices,
        profiles: ProfileForm { profiles, active: active_profile, updating },
    };
    let window_for_save = window.clone();
    save_button.connect_clicked(move |_| {
        save_profile_form(&form.profiles.profiles, &form.profiles.active, &form.entries, &form.model);
        let mut next = Config::load();
        next.api_profiles = form.profiles.profiles.borrow().clone();
        next.active_profile = form.profiles.active.borrow().clone();
        next.sync_profiles();
        next.model_name = combo_text(&form.model);
        next.reasoning_effort = effort_value(&form.reasoning_effort);
        next.base_url = text(&form, "base_url");
        next.api_key = text(&form, "api_key");
        next.yandex_key = text(&form, "yandex_key");
        next.yandex_url = text(&form, "yandex_url");
        next.search_provider = search_provider.active_id().map(|id| id.to_string()).unwrap_or_else(|| "yandex".to_string());
        next.deepseek_basic_url = text(&form, "deepseek_basic_url");
        next.deepseek_basic_key = text(&form, "deepseek_basic_key");
        next.deepseek_search_url = text(&form, "deepseek_search_url");
        next.deepseek_search_key = text(&form, "deepseek_search_key");
        next.deepseek_search_model = text(&form, "deepseek_search_model");
        next.remote_mail_enabled = remote_enabled.is_active();
        next.device_id = text(&form, "device_id");
        next.remote_mail_email = text(&form, "remote_mail_email");
        next.remote_mail_password = text(&form, "remote_mail_password");
        next.remote_mail_imap = text(&form, "remote_mail_imap");
        next.remote_mail_smtp = text(&form, "remote_mail_smtp");
        next.browser_executable = text(&form, "browser_executable");
        next.terminal_command = text(&form, "terminal_command");
        next.default_text_editor = text(&form, "default_text_editor");

        if let Err(message) = (|| -> Result<(), String> {
            next.remote_mail_poll_seconds = text(&form, "remote_mail_poll_seconds")
                .parse::<u32>()
                .map_err(|_| "Период опроса должен быть целым числом секунд.".to_string())?;
            if next.remote_mail_poll_seconds < 10 {
                return Err("Период опроса не должен быть меньше 10 секунд.".to_string());
            }
            next.deepseek_basic_count = text(&form, "deepseek_basic_count")
                .parse::<u32>()
                .map_err(|_| "Количество результатов DeepSeek Basic должно быть целым числом.".to_string())?;
            if next.deepseek_basic_count == 0 {
                return Err("Количество результатов DeepSeek Basic должно быть больше нуля.".to_string());
            }
            next.deepseek_search_max_uses = text(&form, "deepseek_search_max_uses")
                .parse::<u32>()
                .map_err(|_| "Число поисков DeepSeek должно быть целым числом.".to_string())?;
            next.file_associations = collect_associations(&form)?;
            next.remote_devices = collect_devices(&form)?;
            next.remote_mail_allowed_senders = next.remote_devices.iter().map(|device| device.email.clone()).collect();
            Ok(())
        })() {
            save_status.remove_css_class("success");
            save_status.add_css_class("error");
            save_status.set_text(&message);
            return;
        }
        match next.save() {
            Ok(()) => {
                save_status.remove_css_class("error");
                save_status.add_css_class("success");
                save_status.set_text("Сохранено. Новые настройки подхватываются при следующем действии/опросе.");
                window_for_save.close();
            }
            Err(e) => {
                save_status.remove_css_class("success");
                save_status.add_css_class("error");
                save_status.set_text(&format!("Не удалось сохранить: {e}"));
            }
        }
    });

    window.present();
    // Захватываем фокус, чтобы диалог не оставался в backdrop-состоянии (niri).
    {
        let window = window.clone();
        glib::idle_add_local_once(move || {
            window.present();
            window.grab_focus();
        });
    }
    window
}

fn current_profile_form(
    profiles: &Rc<RefCell<Vec<ApiProfile>>>,
    active: &Rc<RefCell<String>>,
    entries: &HashMap<&'static str, Entry>,
    model: &ComboBoxText,
) -> ApiProfile {
    profiles
        .borrow()
        .iter()
        .find(|profile| profile.id == active.borrow().as_str())
        .cloned()
        .map(|mut profile| {
            profile.name = entries["profile_name"].text().trim().to_string();
            profile.base_url = entries["base_url"].text().trim().to_string();
            profile.api_key = entries["api_key"].text().trim().to_string();
            profile.model_name = combo_text(model);
            profile
        })
        .unwrap_or_else(|| ApiProfile {
            id: active.borrow().clone(),
            name: entries["profile_name"].text().trim().to_string(),
            base_url: entries["base_url"].text().trim().to_string(),
            api_key: entries["api_key"].text().trim().to_string(),
            model_name: combo_text(model),
            available_models: Vec::new(),
        })
}

fn save_profile_form(
    profiles: &Rc<RefCell<Vec<ApiProfile>>>,
    active: &Rc<RefCell<String>>,
    entries: &HashMap<&'static str, Entry>,
    model: &ComboBoxText,
) {
    let current = current_profile_form(profiles, active, entries, model);
    let mut profiles = profiles.borrow_mut();
    if let Some(existing) = profiles.iter_mut().find(|profile| profile.id == current.id) {
        *existing = current;
    } else {
        profiles.push(current);
    }
}

fn load_profile_form(profile: &ApiProfile, entries: &HashMap<&'static str, Entry>, model: &ComboBoxText) {
    entries["profile_name"].set_text(&profile.name);
    entries["base_url"].set_text(&profile.base_url);
    entries["api_key"].set_text(&profile.api_key);
    set_model_choices(model, &profile.model_name, &profile.available_models);
}

fn rebuild_profile_selector(selector: &ComboBoxText, profiles: &[ApiProfile], active: &str) {
    selector.remove_all();
    for profile in profiles {
        selector.append(Some(&profile.id), &profile.name);
    }
    selector.set_active_id(Some(active));
}

fn set_model_choices(combo: &ComboBoxText, current: &str, models: &[String]) {
    let defaults: Vec<String> = ["deepseek-chat", "deepseek-reasoner", "deepseek-v4-pro", "deepseek-flash"]
        .into_iter().map(str::to_string).collect();
    let models = if models.is_empty() { defaults.as_slice() } else { models };
    combo.remove_all();
    let mut selected = None;
    for (index, model) in models.iter().enumerate() {
        combo.append_text(model);
        if model == current {
            selected = Some(index as u32);
        }
    }
    if selected.is_none() && !current.trim().is_empty() {
        combo.append_text(current);
        selected = Some(models.len() as u32);
    }
    combo.set_active(selected.or(Some(0)));
}

fn fetch_models(base_url: &str, api_key: &str) -> Result<Vec<String>, String> {
    if base_url.trim().is_empty() {
        return Err("Укажите API URL перед загрузкой моделей.".to_string());
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|_| "Не удалось создать HTTP client.".to_string())?;
    let response = client
        .get(models_endpoint(base_url))
        .bearer_auth(api_key)
        .send()
        .map_err(|_| "Не удалось подключиться к API моделей.".to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("Загрузка моделей: HTTP {status}"));
    }
    let value: serde_json::Value = response
        .json()
        .map_err(|_| "API моделей вернул неверный JSON.".to_string())?;
    let items = value
        .get("data")
        .or_else(|| value.get("models"))
        .and_then(serde_json::Value::as_array)
        .or_else(|| value.as_array())
        .cloned()
        .unwrap_or_default();
    let mut models: Vec<String> = items
        .iter()
        .filter_map(|item| item.get("id").and_then(serde_json::Value::as_str).map(str::to_string))
        .filter(|id| !id.trim().is_empty())
        .collect();
    models.sort();
    models.dedup();
    if models.is_empty() {
        return Err("API вернул пустой список моделей.".to_string());
    }
    Ok(models)
}

fn rounded_rectangle(
    cr: &gtk::cairo::Context,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    radius: f64,
) {
    use std::f64::consts::PI;
    let r = radius.min(width / 2.0).min(height / 2.0);
    cr.new_sub_path();
    cr.arc(x + width - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + width - r, y + height - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + height - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * PI / 2.0);
    cr.close_path();
}

fn section(parent: &GtkBox, title: &str) -> GtkBox {
    let card = GtkBox::new(Orientation::Vertical, 6);
    card.add_css_class("settings-section");
    let title_label = Label::new(Some(title));
    title_label.set_xalign(0.0);
    title_label.add_css_class("settings-title");
    card.append(&title_label);
    parent.append(&card);
    card
}

/// Подраздел внутри карточки (например, «Yandex» / «DeepSeek» в поиске).
fn group(parent: &GtkBox, title: &str) -> GtkBox {
    let title_label = Label::new(None);
    title_label.set_markup(&format!("<b>{}</b>", title));
    title_label.set_xalign(0.0);
    title_label.set_margin_top(8);
    let body = GtkBox::new(Orientation::Vertical, 4);
    body.set_margin_start(4);
    body.set_margin_top(4);
    body.append(&title_label);
    parent.append(&body);
    body
}

fn add_entry(section: &GtkBox, entries: &mut HashMap<&'static str, Entry>, key: &'static str, label: &str, value: &str, secret: bool) {
    let label_widget = Label::new(Some(label));
    label_widget.set_xalign(0.0);
    label_widget.add_css_class("settings-field-label");
    section.append(&label_widget);
    let entry = Entry::new();
    entry.set_text(value);
    entry.set_hexpand(true);
    if secret {
        entry.set_visibility(false);
        entry.set_input_purpose(gtk::InputPurpose::Password);
        if value.is_empty() {
            entry.set_placeholder_text(Some("не задан"));
        }
    }
    section.append(&entry);
    entries.insert(key, entry);
}

/// Селектор модели: текущее значение + стандартные модели, но с editable-полем,
/// чтобы не потерять произвольную модель.
fn build_model_combo(current: &str) -> ComboBoxText {
    let combo = ComboBoxText::builder().has_entry(true).build();
    let standard = ["deepseek-chat", "deepseek-reasoner", "deepseek-v4-pro", "deepseek-flash"];
    let current = current.trim();
    let mut selected = 0u32;
    for (index, model) in standard.iter().enumerate() {
        combo.append_text(model);
        if *model == current {
            selected = index as u32;
        }
    }
    if !current.is_empty() && !standard.contains(&current) {
        combo.append_text(current);
        selected = standard.len() as u32;
    }
    // append_text не назначает id, поэтому выбираем по индексу, а не set_active_id.
    combo.set_active(Some(selected));
    combo
}

fn combo_text(combo: &ComboBoxText) -> String {
    if let Some(child) = combo.child() {
        if let Ok(entry) = child.downcast::<Entry>() {
            return entry.text().trim().to_string();
        }
    }
    combo.active_text().map(|t| t.to_string()).unwrap_or_default().trim().to_string()
}

const EFFORT_VALUES: &[&str] = &["", "low", "medium", "high", "xhigh", "max"];

fn build_effort_combo(current: &str) -> ComboBoxText {
    let combo = ComboBoxText::new();
    let mut selected = 0u32;
    for (index, value) in EFFORT_VALUES.iter().enumerate() {
        combo.append_text(if value.is_empty() { "По умолчанию" } else { value });
        if *value == current.trim() {
            selected = index as u32;
        }
    }
    combo.set_active(Some(selected));
    combo
}

fn effort_value(combo: &ComboBoxText) -> String {
    EFFORT_VALUES.get(combo.active().unwrap_or(0) as usize).unwrap_or(&"").to_string()
}

fn add_association_row(
    list: &GtkBox,
    associations: &Rc<RefCell<Vec<Rc<AssociationRow>>>>,
    ext: &str,
    command: &str,
) {
    let row = AssociationRow::new();
    row.ext.set_text(ext);
    row.command.set_text(command);
    let row = Rc::new(row);

    let delete = Button::from_icon_name("edit-delete-symbolic");
    delete.set_tooltip_text(Some("Удалить ассоциацию"));
    delete.set_has_frame(false);
    delete.add_css_class("walter-assoc-delete");
    {
        let row = row.clone();
        let list = list.clone();
        let associations = associations.clone();
        delete.connect_clicked(move |_| {
            list.remove(&row.container);
            if let Ok(mut rows) = associations.try_borrow_mut() {
                rows.retain(|r| !Rc::ptr_eq(r, &row));
            }
        });
    }

    row.container.append(&row.ext);
    row.container.append(&row.command);
    row.container.append(&delete);
    list.append(&row.container);
    if let Ok(mut rows) = associations.try_borrow_mut() {
        rows.push(row);
    }
}

fn add_device_row(
    list: &GtkBox,
    devices: &Rc<RefCell<Vec<Rc<DeviceRow>>>>,
    device_id: &str,
    email: &str,
) {
    let root = GtkBox::new(Orientation::Horizontal, 6);
    let id_entry = Entry::new();
    id_entry.set_placeholder_text(Some("Device ID"));
    id_entry.set_width_chars(18);
    id_entry.set_text(device_id);
    let email_entry = Entry::new();
    email_entry.set_placeholder_text(Some("Email"));
    email_entry.set_hexpand(true);
    email_entry.set_text(email);
    let row = Rc::new(DeviceRow { root: root.clone(), device_id: id_entry.clone(), email: email_entry.clone() });
    let delete = Button::from_icon_name("edit-delete-symbolic");
    delete.set_tooltip_text(Some("Удалить устройство"));
    delete.set_has_frame(false);
    delete.add_css_class("walter-assoc-delete");
    {
        let row = row.clone();
        let list = list.clone();
        let devices = devices.clone();
        delete.connect_clicked(move |_| {
            list.remove(&row.root);
            if let Ok(mut rows) = devices.try_borrow_mut() {
                rows.retain(|item| !Rc::ptr_eq(item, &row));
            }
        });
    }
    root.append(&id_entry);
    root.append(&email_entry);
    root.append(&delete);
    list.append(&root);
    if let Ok(mut rows) = devices.try_borrow_mut() {
        rows.push(row);
    }
}

fn collect_associations(form: &Form) -> Result<Vec<FileAssociation>, String> {
    let rows = form.associations.borrow();
    let mut out = Vec::new();
    for row in rows.iter() {
        let ext = row.ext.text().trim().to_string();
        let command = row.command.text().trim().to_string();
        match (ext.is_empty(), command.is_empty()) {
            (true, true) => continue,
            (false, false) => out.push(FileAssociation { ext, command }),
            _ => {
                return Err(
                    "Ассоциация заполнена частично: укажите и расширение, и команду (или удалите строку)."
                        .to_string(),
                )
            }
        }
    }
    Ok(out)
}

fn collect_devices(form: &Form) -> Result<Vec<RemoteDevice>, String> {
    let mut out = Vec::new();
    for row in form.devices.borrow().iter() {
        let device_id = row.device_id.text().trim().to_string();
        let email = row.email.text().trim().to_string();
        match (device_id.is_empty(), email.is_empty()) {
            (true, true) => continue,
            (false, false) => {
                if !email.contains('@') {
                    return Err(format!("Некорректный Email устройства {device_id}."));
                }
                if out.iter().any(|device: &RemoteDevice| device.device_id == device_id) {
                    return Err(format!("Device ID повторяется: {device_id}."));
                }
                out.push(RemoteDevice { device_id, email });
            }
            _ => return Err("Устройство заполнено частично: укажите Device ID и Email или удалите строку.".to_string()),
        }
    }
    Ok(out)
}

fn text(form: &Form, key: &str) -> String {
    form.entries[key].text().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::EFFORT_VALUES;

    #[test]
    fn xhigh_is_between_high_and_max() {
        assert_eq!(EFFORT_VALUES, &["", "low", "medium", "high", "xhigh", "max"]);
        assert_eq!(EFFORT_VALUES[4], "xhigh");
        assert_eq!(EFFORT_VALUES[5], "max");
    }
}
