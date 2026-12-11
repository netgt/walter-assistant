use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk4 as gtk;
use gtk::prelude::*;
use gtk::Box as GtkBox;

use crate::chat_links::{self, LinkHandler};

/// Фаза текущего шага: размышление/инструмент → поток ответа → завершено.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Thinking,
    Tool,
    Answer,
    Done,
}

/// Событие ленты, меняющее фазу текущего шага.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StepEvent {
    Reasoning,
    Tool,
    Stream,
    Reply,
}

/// Чистая (без GTK) логика переходов фаз шага.
/// Возвращает `(нужен_ли_новый_шаг, фаза_после_события)`.
pub fn phase_transition(current: Option<Phase>, event: StepEvent) -> (bool, Phase) {
    match event {
        StepEvent::Reasoning => match current {
            None | Some(Phase::Tool | Phase::Answer | Phase::Done) => (true, Phase::Thinking),
            Some(Phase::Thinking) => (false, Phase::Thinking),
        },
        StepEvent::Tool => match current {
            None | Some(Phase::Tool | Phase::Answer | Phase::Done) => (true, Phase::Tool),
            Some(Phase::Thinking) => (false, Phase::Tool),
        },
        StepEvent::Stream => match current {
            None | Some(Phase::Tool | Phase::Done) => (true, Phase::Answer),
            Some(Phase::Thinking | Phase::Answer) => (false, Phase::Answer),
        },
        StepEvent::Reply => match current {
            None | Some(Phase::Tool | Phase::Done) => (true, Phase::Done),
            Some(Phase::Thinking | Phase::Answer) => (false, Phase::Done),
        },
    }
}

/// Одна строка-шаг: собственный заголовок со стрелкой и текстом на одной линии,
/// свёрнутое по умолчанию содержимое и дата/время.
pub struct StepRow {
    root: gtk::Box,
    title_label: gtk::Label,
    reasoning: gtk::Label,
    reasoning_text: Rc<RefCell<String>>,
    phase: Rc<Cell<Phase>>,
    /// Id активного таймера мигания заголовка; `None`, если мигание не запущено.
    blink_source: Rc<RefCell<Option<glib::SourceId>>>,
}

impl StepRow {
    fn new(title: &str, time: &str) -> Self {
        let root_row = gtk::Box::new(gtk::Orientation::Vertical, 2);
        root_row.set_overflow(gtk::Overflow::Visible);
        let expanded = Rc::new(Cell::new(false));

        let header = gtk::Button::new();
        header.add_css_class("step-expander");
        header.set_has_frame(false);
        header.set_halign(gtk::Align::Start);
        header.set_valign(gtk::Align::Center);
        header.set_overflow(gtk::Overflow::Visible);

        let title_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        title_box.set_halign(gtk::Align::Start);
        title_box.set_valign(gtk::Align::Center);
        title_box.set_height_request(24);
        title_box.set_overflow(gtk::Overflow::Visible);
        let title_label = gtk::Label::new(Some(title));
        title_label.add_css_class("step-title");
        title_label.set_xalign(0.0);
        title_label.set_yalign(0.5);
        // DSH: заголовок шага — стабильная строка 24px, без clipping глифов.
        chat_links::set_line_height(&title_label, 24);
        title_label.set_height_request(24);
        title_label.set_margin_top(0);
        title_label.set_margin_bottom(0);
        title_label.set_overflow(gtk::Overflow::Visible);
        title_label.set_valign(gtk::Align::Center);
        // Плавное мигание: CSS-transition opacity применяется точечно к этому
        // Label, а не в глобальный main.css.
        attach_blink_css(&title_label);
        let arrow = gtk::DrawingArea::new();
        arrow.set_size_request(12, 16);
        arrow.set_halign(gtk::Align::Center);
        arrow.set_valign(gtk::Align::Center);
        arrow.set_can_target(false);
        arrow.set_draw_func({
            let expanded = expanded.clone();
            let title_label = title_label.clone();
            move |area, cr, width, height| {
                let w = width as f64;
                let h = height as f64;
                cr.set_source_rgb(0.38, 0.40, 0.42);
                cr.set_line_width(1.5);
                cr.set_line_cap(gtk::cairo::LineCap::Round);
                cr.set_line_join(gtk::cairo::LineJoin::Round);

                // Реальные ink-метрики Pango: вершина стрелки — центр видимых
                // букв, нижний край — фактический нижний край букв.
                let layout = title_label.layout();
                let (ink, _) = layout.extents();
                let scale = gtk::pango::SCALE as f64;
                let (_, offset_y) = title_label.layout_offsets();
                let top_in_label = offset_y as f64 + ink.y() as f64 / scale;
                let bottom_in_label = offset_y as f64
                    + (ink.y() + ink.height()) as f64 / scale;
                let center_in_label = (top_in_label + bottom_in_label) / 2.0;
                let cy = title_label
                    .translate_coordinates(area, 0.0, center_in_label)
                    .map(|(_, y)| y as f64)
                    .unwrap_or(h * 0.45);
                let text_bottom = title_label
                    .translate_coordinates(area, 0.0, bottom_in_label)
                    .map(|(_, y)| y as f64)
                    .unwrap_or(h * 0.75);

                if expanded.get() {
                    cr.move_to(w * 0.25, cy - 2.0);
                    cr.line_to(w * 0.50, cy + 2.0);
                    cr.line_to(w * 0.75, cy - 2.0);
                } else {
                    // Компактный шеврон: привязка к метрикам сохраняется,
                    // но высота не растянута на весь рост букв.
                    let half_height = ((text_bottom - cy) * 0.65).clamp(2.5, 4.0);
                    cr.move_to(w * 0.38, cy - half_height);
                    cr.line_to(w * 0.66, cy);
                    cr.line_to(w * 0.38, cy + half_height);
                }
                let _ = cr.stroke();
            }
        });
        title_box.append(&arrow);
        title_box.append(&title_label);
        header.set_child(Some(&title_box));

        let inner = gtk::Box::new(gtk::Orientation::Vertical, 8);
        inner.set_margin_top(6);
        inner.set_margin_bottom(6);
        inner.set_margin_start(18);
        inner.set_visible(false);

        let reasoning = gtk::Label::new(None);
        reasoning.set_wrap(true);
        reasoning.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        reasoning.set_selectable(true);
        reasoning.connect_map(|label| label.select_region(0, 0));
        chat_links::set_line_height(&reasoning, 22);
        reasoning.set_xalign(0.0);
        reasoning.add_css_class("step-reasoning");
        reasoning.set_visible(false);
        inner.append(&reasoning);

        header.connect_clicked({
            let inner = inner.clone();
            let arrow = arrow.clone();
            move |_| {
                let next = !expanded.get();
                expanded.set(next);
                inner.set_visible(next);
                arrow.queue_draw();
            }
        });

        let caption = gtk::Label::new(Some(time));
        caption.add_css_class("step-time");
        caption.set_xalign(0.0);
        root_row.append(&header);
        root_row.append(&inner);
        root_row.append(&caption);

        Self {
            root: root_row,
            title_label,
            reasoning,
            reasoning_text: Rc::new(RefCell::new(String::new())),
            phase: Rc::new(Cell::new(Phase::Thinking)),
            blink_source: Rc::new(RefCell::new(None)),
        }
    }

    pub fn set_title(&self, title: &str) {
        self.title_label.set_text(title);
    }

    pub fn append_reasoning(&self, delta: &str) {
        self.reasoning_text.borrow_mut().push_str(delta);
        self.reasoning.set_text(&self.reasoning_text.borrow());
        self.reasoning.set_visible(true);
    }

    pub fn phase(&self) -> Phase {
        self.phase.get()
    }

    pub fn set_phase(&self, phase: Phase) {
        self.phase.set(phase);
        match phase {
            Phase::Thinking | Phase::Tool | Phase::Answer => self.start_blink(),
            Phase::Done => self.stop_blink(),
        }
    }

    /// Запускает единственную цепочку мигания заголовка. Идемпотентно: если
    /// таймер уже работает, повторный вызов не порождает параллельных цепочек.
    fn start_blink(&self) {
        if self.blink_source.borrow().is_some() {
            return;
        }
        let title_label = self.title_label.clone();
        let dimmed = Rc::new(Cell::new(false));
        let source = glib::timeout_add_local(Duration::from_millis(480), move || {
            let next = !dimmed.get();
            dimmed.set(next);
            if next {
                title_label.add_css_class("step-title-blink");
            } else {
                title_label.remove_css_class("step-title-blink");
            }
            glib::ControlFlow::Continue
        });
        *self.blink_source.borrow_mut() = Some(source);
    }

    /// Отменяет таймер мигания и возвращает заголовку полную непрозрачность.
    fn stop_blink(&self) {
        if let Some(source) = self.blink_source.borrow_mut().take() {
            source.remove();
        }
        self.title_label.remove_css_class("step-title-blink");
    }
}

impl Drop for StepRow {
    /// Гарантирует остановку таймера, когда строка удаляется (clear/замена шага),
    /// чтобы не оставлять «мёртвое» мигание и не удерживать виджет.
    fn drop(&mut self) {
        if let Some(source) = self.blink_source.borrow_mut().take() {
            source.remove();
        }
    }
}

/// Точечный CSS для плавного мигания заголовка шага: переход opacity 400 мс
/// прикладывается к конкретному Label через его style context, а не в
/// глобальный main.css.
#[allow(deprecated)]
fn attach_blink_css(label: &gtk::Label) {
    let provider = gtk::CssProvider::new();
    provider.load_from_data(
        r#"
        .step-title { transition: opacity 400ms ease-in-out; }
        .step-title-blink { opacity: 0.35; }
        "#,
    );
    label
        .style_context()
        .add_provider(&provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
}

/// Общий label карточки данных: перенос, выделение и фиксированная
/// межстрочная высота. Ширина ограничена, чтобы строка переносилась в карточке.
fn card_label(class: &str, line_height: i32) -> gtk::Label {
    let label = gtk::Label::new(None);
    label.add_css_class(class);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_selectable(true);
    label.connect_map(|label| label.select_region(0, 0));
    chat_links::set_line_height(&label, line_height);
    label.set_xalign(0.0);
    label.set_max_width_chars(72);
    label
}

/// Склеивает непустые части разделителем (для подзаголовков карточек).
fn join_nonempty(parts: &[&str], sep: &str) -> String {
    let mut out = String::new();
    for part in parts.iter().filter(|part| !part.trim().is_empty()) {
        if !out.is_empty() {
            out.push_str(sep);
        }
        out.push_str(part);
    }
    out
}

/// Раскрывающаяся карточка данных: rounded surface, header-кнопка со скрытым
/// телом и текстовый chevron, поворачивающийся при раскрытии. Визуальные стили
/// (surface, padding, цвета) задаёт CSS классов `walter-data-card*`.
fn disclosure_card(content: gtk::Box, body: gtk::Label) -> gtk::Box {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class("walter-data-card");
    root.set_halign(gtk::Align::Fill);
    root.set_hexpand(true);
    root.set_overflow(gtk::Overflow::Visible);
    let expanded = Rc::new(Cell::new(false));

    let chevron = gtk::Label::new(Some("▸"));
    chevron.add_css_class("walter-data-card-chevron");
    chevron.set_halign(gtk::Align::Center);
    chevron.set_valign(gtk::Align::Center);
    chat_links::set_line_height(&chevron, 16);

    let header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    header.set_halign(gtk::Align::Fill);
    header.set_valign(gtk::Align::Center);
    content.set_hexpand(true);
    header.append(&content);
    header.append(&chevron);

    let header_button = gtk::Button::new();
    header_button.set_has_frame(false);
    header_button.set_halign(gtk::Align::Fill);
    header_button.set_overflow(gtk::Overflow::Visible);
    header_button.set_child(Some(&header));

    root.append(&header_button);
    root.append(&body);

    header_button.connect_clicked({
        let body = body.clone();
        let chevron = chevron.clone();
        move |_| {
            let next = !expanded.get();
            expanded.set(next);
            body.set_visible(next);
            chevron.set_text(if next { "▾" } else { "▸" });
        }
    });

    root
}

/// Лента сообщений: баблы пользователя и шаги модели в стиле DSH.
#[derive(Clone)]
pub struct Transcript {
    pub container: gtk::Box,
    current: Rc<RefCell<Option<StepRow>>>,
    count: Rc<Cell<u32>>,
    on_link: Rc<RefCell<Option<LinkHandler>>>,
    repeat: Rc<RefCell<Option<Rc<dyn Fn(String)>>>>,
}

fn now() -> String {
    chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string()
}

impl Transcript {
    pub fn new(container: gtk::Box) -> Self {
        Self {
            container,
            current: Rc::new(RefCell::new(None)),
            count: Rc::new(Cell::new(0)),
            on_link: Rc::new(RefCell::new(None)),
            repeat: Rc::new(RefCell::new(None)),
        }
    }

    pub fn set_link_handler(&self, handler: LinkHandler) {
        *self.on_link.borrow_mut() = Some(handler);
    }

    pub fn set_repeat_handler(&self, handler: Rc<dyn Fn(String)>) {
        *self.repeat.borrow_mut() = Some(handler);
    }

    /// Бабл пользователя с маленькой иконкой ↻, повторяющей именно этот запрос.
    pub fn user_bubble(&self, text: &str) {
        self.user_bubble_at(text, &now());
    }

    /// Бабл пользователя с переданной датой (для живой ленты и истории).
    pub fn user_bubble_at(&self, text: &str, time: &str) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        row.set_halign(gtk::Align::End);
        row.set_valign(gtk::Align::Center);
        let repeat = self.repeat.clone();
        let query = text.to_string();
        let icon = gtk::Button::new();
        chat_links::set_icon_or_fallback(&icon, "view-refresh-symbolic", "↻");
        icon.set_tooltip_text(Some("Повторить запрос"));
        icon.set_valign(gtk::Align::Center);
        icon.connect_clicked(move |_| {
            if let Some(handler) = repeat.borrow().as_ref() {
                handler(query.clone());
            }
        });
        row.append(&icon);
        {
            let link = self.on_link.borrow();
            if let Some(link) = link.as_ref() {
                row.append(&chat_links::bubble_label(chat_links::BubbleKind::User, text, link));
            }
        }
        self.container.append(&row);
        chat_links::append_time_caption(&self.container, time);
        if let Some(caption) = self.container.last_child() {
            caption.set_halign(gtk::Align::End);
        }
    }

    pub fn status_bubble(&self, text: &str) {
        let link = self.on_link.borrow();
        let link = link.as_ref().unwrap();
        chat_links::append_bubble(&self.container, chat_links::BubbleKind::Status, text, link);
    }

    pub fn set_visible(&self, visible: bool) {
        self.container.set_visible(visible);
    }

    /// Переносит детей другого контейнера в начало без очистки текущей ленты.
    /// Используется для lazy-prepend старых сообщений без мерцания.
    pub fn prepend_container(&self, other: &GtkBox) {
        let mut children = Vec::new();
        let mut child = other.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            children.push(widget);
        }
        for widget in children.into_iter().rev() {
            other.remove(&widget);
            self.container.prepend(&widget);
        }
    }

    /// Мгновенный шаг ожидания до первого reasoning/delta.
    pub fn step_wait(&self, text: &str) {
        self.new_step(text, Phase::Thinking);
    }

    fn with_link(&self, f: impl FnOnce(&LinkHandler)) {
        let link = self.on_link.borrow();
        if let Some(link) = link.as_ref() {
            f(link);
        }
    }

    fn new_step(&self, title: &str, phase: Phase) {
        self.count.set(self.count.get() + 1);
        let row = StepRow::new(title, &now());
        row.set_phase(phase);
        self.container.append(&row.root.clone());
        *self.current.borrow_mut() = Some(row);
    }

    /// Восстановленный завершённый шаг с полным reasoning в disclosure.
    pub fn history_step_at(&self, title: &str, reasoning: &str, time: &str) {
        let row = StepRow::new(title, time);
        row.set_phase(Phase::Done);
        if !reasoning.trim().is_empty() {
            row.append_reasoning(reasoning);
        }
        self.container.append(&row.root.clone());
    }

    /// Восстановленный активный шаг Quick/CLI: продолжает blink и принимает
    /// последующие reasoning/delta/reply как текущий StepRow.
    pub fn history_step_active_at(&self, title: &str, reasoning: &str, time: &str) {
        let row = StepRow::new(title, time);
        row.set_phase(if title == "Думаю" { Phase::Thinking } else { Phase::Tool });
        if !reasoning.trim().is_empty() {
            row.append_reasoning(reasoning);
        }
        self.container.append(&row.root.clone());
        *self.current.borrow_mut() = Some(row);
    }

    /// Событие размышления модели: при необходимости начинает новый шаг «Думаю».
    pub fn step_reasoning(&self, delta: &str) {
        let current = self.current.borrow().as_ref().map(|row| row.phase());
        let (need_new, phase) = phase_transition(current, StepEvent::Reasoning);
        if need_new {
            self.new_step("Думаю", phase);
        }
        if let Some(row) = self.current.borrow().as_ref() {
            row.set_title("Думаю");
            row.set_phase(phase);
            row.append_reasoning(delta);
        }
    }

    /// Модель выбрала инструмент: шаг размышления переименовывается в действие.
    pub fn step_tool(&self, label: &str) {
        let current = self.current.borrow().as_ref().map(|row| row.phase());
        let (need_new, phase) = phase_transition(current, StepEvent::Tool);
        if need_new {
            self.new_step(label, phase);
        } else if let Some(row) = self.current.borrow().as_ref() {
            row.set_title(label);
            row.set_phase(phase);
        }
    }

    /// Поток финального ответа: только обновляет свёрнутое состояние шага
    /// (заголовок «Пишу ответ»), не выводя сырой markdown в ленту.
    pub fn step_stream(&self, _text: &str) {
        let current = self.current.borrow().as_ref().map(|row| row.phase());
        let (need_new, phase) = phase_transition(current, StepEvent::Stream);
        if need_new {
            self.new_step("Пишу ответ", phase);
        } else if let Some(row) = self.current.borrow().as_ref() {
            row.set_title("Пишу ответ");
            row.set_phase(phase);
        }
    }

    /// Финальный ответ модели: отдельный отформатированный markdown-ответ в ленте
    /// (текстовые баблы и .chat-code-block) с маленькой иконкой копирования ⧉.
    pub fn step_reply(&self, markdown: &str, _query: &str) {
        let current = self.current.borrow().as_ref().map(|row| row.phase());
        let (_need_new, phase) = phase_transition(current, StepEvent::Reply);
        if let Some(row) = self.current.borrow().as_ref() {
            row.set_phase(phase);
        }
        self.reply_bubble_at(markdown, &now());
    }

    /// Отформатированный ответ (markdown + код) с иконкой копирования и переданной датой.
    /// Переиспользуется для истории — шаги не добавляются.
    pub fn reply_bubble_at(&self, markdown: &str, time: &str) {
        self.with_link(|link| {
            chat_links::append_markdown(&self.container, markdown, link);
            let md = markdown.to_string();
            let copy = gtk::Button::new();
            chat_links::set_icon_or_fallback(&copy, "edit-copy-symbolic", "⧉");
            copy.set_tooltip_text(Some("Скопировать ответ"));
            copy.set_halign(gtk::Align::Start);
            copy.connect_clicked(move |_| {
                if let Some(display) = gtk::gdk::Display::default() {
                    display.clipboard().set_text(&md);
                }
            });
            self.container.append(&copy);
            chat_links::append_time_caption(&self.container, time);
        });
    }

    /// Группа карточек писем (disclosure): unread-маркер, тема, отправитель/дата,
    /// аккаунт/папка; внутри — preview. Одна подпись времени на всю группу.
    pub fn mail_cards_at(&self, items: &[crate::ui_event::MailCardData], time: &str) {
        if items.is_empty() {
            return;
        }
        for item in items {
            let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
            content.set_halign(gtk::Align::Start);

            let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            title_row.set_halign(gtk::Align::Start);
            if !item.seen {
                let unread = gtk::Label::new(Some("●"));
                unread.add_css_class("walter-data-card-unread");
                unread.set_valign(gtk::Align::Start);
                chat_links::set_line_height(&unread, 22);
                title_row.append(&unread);
            }
            let title = card_label("walter-data-card-title", 22);
            title.set_text(&item.subject);
            title_row.append(&title);
            content.append(&title_row);

            let from_date = join_nonempty(&[item.from.as_str(), item.date.as_str()], " · ");
            if !from_date.is_empty() {
                let subtitle = card_label("walter-data-card-subtitle", 19);
                subtitle.set_text(&from_date);
                content.append(&subtitle);
            }

            let account_folder = join_nonempty(&[item.account.as_str(), item.folder.as_str()], " / ");
            if !account_folder.is_empty() {
                let meta = card_label("walter-data-card-subtitle", 19);
                meta.set_text(&account_folder);
                content.append(&meta);
            }

            let body = card_label("walter-data-card-body", 21);
            body.set_text(&item.preview);
            body.set_visible(false);

            self.container.append(&disclosure_card(content, body));
        }
        chat_links::append_time_caption(&self.container, time);
    }

    /// Группа карточек календаря (disclosure): название, начало–конец, место,
    /// весь день/повтор; внутри — описание. Одна подпись времени на всю группу.
    pub fn calendar_cards_at(&self, items: &[crate::ui_event::CalendarCardData], time: &str) {
        if items.is_empty() {
            return;
        }
        for item in items {
            let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
            content.set_halign(gtk::Align::Start);

            let title = card_label("walter-data-card-title", 22);
            title.set_text(&item.title);
            content.append(&title);

            let range = join_nonempty(&[item.start.as_str(), item.end.as_str()], " – ");
            if !range.is_empty() {
                let subtitle = card_label("walter-data-card-subtitle", 19);
                subtitle.set_text(&range);
                content.append(&subtitle);
            }

            let mut meta_parts: Vec<&str> = Vec::new();
            if !item.location.trim().is_empty() {
                meta_parts.push(item.location.as_str());
            }
            if item.all_day {
                meta_parts.push("весь день");
            }
            if item.recurring {
                meta_parts.push("повторяется");
            }
            let meta = join_nonempty(&meta_parts, " · ");
            if !meta.is_empty() {
                let meta_label = card_label("walter-data-card-subtitle", 19);
                meta_label.set_text(&meta);
                content.append(&meta_label);
            }

            let body = card_label("walter-data-card-body", 21);
            body.set_text(&item.description);
            body.set_visible(false);

            self.container.append(&disclosure_card(content, body));
        }
        chat_links::append_time_caption(&self.container, time);
    }

    /// Постоянная карточка фонового события Walter; сохраняется только в Home.
    pub fn background_event_at(&self, event: &crate::ui_event::BackgroundEventData, time: &str) {
        let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let title = card_label("walter-data-card-title", 22);
        title.set_text(&event.source);
        content.append(&title);
        let subtitle = card_label("walter-data-card-subtitle", 19);
        let kind = if event.kind.trim().is_empty() { "Фоновое событие Walter" } else { event.kind.as_str() };
        subtitle.set_text(kind);
        content.append(&subtitle);
        let body = card_label("walter-data-card-body", 21);
        body.set_text(&event.text);
        body.set_visible(false);
        if let Some(link) = event.link.clone() {
            let button = gtk::Button::with_label("Открыть беседу");
            button.set_halign(gtk::Align::Start);
            button.add_css_class("walter-tool-icon");
            let handler = self.on_link.borrow().clone();
            button.connect_clicked(move |_| {
                if let Some(handler) = handler.as_ref() {
                    handler(&link);
                }
            });
            content.append(&button);
        }
        self.container.append(&disclosure_card(content, body));
        chat_links::append_time_caption(&self.container, time);
    }

    /// Разделитель дня в истории: аккуратный центрированный вторичный label.
    pub fn date_section(&self, text: &str) {
        let label = gtk::Label::new(Some(text));
        label.add_css_class("chat-date-section");
        label.set_halign(gtk::Align::Center);
        label.set_xalign(0.5);
        self.container.append(&label);
    }

    pub fn finish(&self) {
        if let Some(row) = self.current.borrow().as_ref() {
            row.set_phase(Phase::Done);
        }
    }

    pub fn clear(&self) {
        chat_links::clear(&self.container);
        *self.current.borrow_mut() = None;
        self.count.set(0);
    }
}

#[cfg(test)]
mod tests {
    use super::{Phase, StepEvent, phase_transition};

    #[test]
    fn reasoning_starts_new_thinking_step() {
        assert_eq!(phase_transition(None, StepEvent::Reasoning), (true, Phase::Thinking));
    }

    #[test]
    fn reasoning_continues_current_thinking_step() {
        assert_eq!(phase_transition(Some(Phase::Thinking), StepEvent::Reasoning), (false, Phase::Thinking));
    }

    #[test]
    fn reasoning_after_tool_starts_new_step() {
        assert_eq!(phase_transition(Some(Phase::Tool), StepEvent::Reasoning), (true, Phase::Thinking));
    }

    #[test]
    fn reasoning_after_answer_starts_new_step() {
        assert_eq!(phase_transition(Some(Phase::Answer), StepEvent::Reasoning), (true, Phase::Thinking));
    }

    #[test]
    fn tool_renames_thinking_step_in_place() {
        assert_eq!(phase_transition(Some(Phase::Thinking), StepEvent::Tool), (false, Phase::Tool));
    }

    #[test]
    fn tool_without_thinking_starts_new_step() {
        assert_eq!(phase_transition(None, StepEvent::Tool), (true, Phase::Tool));
    }

    #[test]
    fn tool_after_tool_starts_new_step() {
        assert_eq!(phase_transition(Some(Phase::Tool), StepEvent::Tool), (true, Phase::Tool));
    }

    #[test]
    fn stream_after_tool_starts_answer_step() {
        assert_eq!(phase_transition(Some(Phase::Tool), StepEvent::Stream), (true, Phase::Answer));
    }

    #[test]
    fn stream_continues_thinking_into_answer() {
        assert_eq!(phase_transition(Some(Phase::Thinking), StepEvent::Stream), (false, Phase::Answer));
    }

    #[test]
    fn reply_after_tool_starts_final_step() {
        assert_eq!(phase_transition(Some(Phase::Tool), StepEvent::Reply), (true, Phase::Done));
    }

    #[test]
    fn reply_finalizes_answer_step_in_place() {
        assert_eq!(phase_transition(Some(Phase::Answer), StepEvent::Reply), (false, Phase::Done));
    }

    #[test]
    fn reply_after_done_starts_new_step() {
        assert_eq!(phase_transition(Some(Phase::Done), StepEvent::Reply), (true, Phase::Done));
    }
}
