use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::time::{SystemTime, UNIX_EPOCH};

use gtk4 as gtk;
use gtk::prelude::*;
use gtk::{Align, Label, Orientation};

static NEXT_PREVIEW_ID: AtomicU64 = AtomicU64::new(0);

/// Просмотрщик файлов для встраивания в правую панель приложения.
///
/// Все операции открытия и рендеринга выполняются синхронно в потоке GTK.
#[derive(Clone)]
pub struct DocumentPanel {
    pub root: gtk::Box,
    path_label: Label,
    status_label: Label,
    content: gtk::Box,
    open_button: gtk::Button,
    close_button: gtk::Button,
    current_path: Rc<RefCell<Option<String>>>,
    close_handler: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
    pdf_handler: Rc<RefCell<Option<Rc<dyn Fn(&str)>>>>,
}

impl DocumentPanel {
    pub fn new() -> Self {
        let root = gtk::Box::new(Orientation::Vertical, 8);
        root.set_margin_top(12);
        root.set_margin_bottom(12);
        root.set_margin_start(12);
        root.set_margin_end(12);
        root.add_css_class("document-panel");

        let path_label = Label::new(Some("Файл не выбран"));
        path_label.set_xalign(0.0);
        path_label.set_hexpand(true);
        path_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        path_label.set_tooltip_text(Some("Файл не выбран"));
        path_label.add_css_class("heading");

        // Верхняя строка: путь слева, справа две маленькие иконки —
        // открыть в назначенной программе и закрыть панель.
        let open_button = gtk::Button::new();
        set_icon_or_fallback(&open_button, "document-open-symbolic", "↗");
        open_button.set_tooltip_text(Some("Открыть в назначенной программе"));
        open_button.add_css_class("walter-tool-icon");
        open_button.set_sensitive(false);

        let close_button = gtk::Button::new();
        set_icon_or_fallback(&close_button, "window-close-symbolic", "✕");
        close_button.set_tooltip_text(Some("Закрыть панель"));
        close_button.add_css_class("walter-close");

        let header = gtk::Box::new(Orientation::Horizontal, 4);
        header.append(&path_label);
        header.append(&open_button);
        header.append(&close_button);
        root.append(&header);

        let status_label = Label::new(Some("Кликните на файл в чате для просмотра."));
        status_label.set_xalign(0.0);
        status_label.set_hexpand(true);
        status_label.set_wrap(true);
        status_label.set_selectable(true);
        status_label.add_css_class("dim-label");
        root.append(&status_label);

        let content = gtk::Box::new(Orientation::Vertical, 0);
        content.set_hexpand(true);
        content.set_vexpand(true);
        root.append(&content);

        let panel = Self {
            root,
            path_label,
            status_label,
            content,
            open_button,
            close_button,
            current_path: Rc::new(RefCell::new(None)),
            close_handler: Rc::new(RefCell::new(None)),
            pdf_handler: Rc::new(RefCell::new(None)),
        };

        {
            let panel = panel.clone();
            let button = panel.open_button.clone();
            button.connect_clicked(move |_| panel.open_current_externally());
        }
        {
            let close_handler = panel.close_handler.clone();
            panel.close_button.connect_clicked(move |_| {
                if let Some(handler) = close_handler.borrow().clone() {
                    handler();
                }
            });
        }

        panel
    }

    /// PDF передаётся во встроенный браузер; без обработчика работает Poppler.
    pub fn set_pdf_handler(&self, handler: Rc<dyn Fn(&str)>) {
        *self.pdf_handler.borrow_mut() = Some(handler);
    }

    /// Обработчик кнопки «закрыть панель»; в main.rs сюда передаётся hide_tool.
    pub fn set_close_handler(&self, handler: Rc<dyn Fn()>) {
        *self.close_handler.borrow_mut() = Some(handler);
    }

    /// Открывает файл и заменяет предыдущее содержимое панели.
    /// Ошибки не возвращаются наружу, а показываются в статусе и в области просмотра.
    pub fn open_path(&self, path: &str) {
        self.clear_content();
        self.path_label.set_text(if path.is_empty() { "Файл не выбран" } else { path });
        self.path_label.set_tooltip_text(Some(path));
        self.set_status("Открытие документа…", false);

        if path.trim().is_empty() {
            self.set_no_file();
            self.show_error("Файл не выбран", "Передайте в open_path непустой путь к файлу.");
            return;
        }

        let metadata = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) => {
                self.set_no_file();
                self.show_error("Файл недоступен", &format!("Не удалось открыть «{path}»: {error}"));
                return;
            }
        };
        if !metadata.is_file() {
            self.set_no_file();
            self.show_error("Это не файл", "Выберите обычный файл, а не каталог или специальное устройство.");
            return;
        }

        // Файл реально открыт: внешнее открытие доступно для любого типа файла,
        // включая PDF, изображения и видео.
        *self.current_path.borrow_mut() = Some(path.to_owned());
        self.open_button.set_sensitive(true);

        let extension = Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("")
            .to_lowercase();

        match extension.as_str() {
            "pdf" => {
                if let Some(handler) = self.pdf_handler.borrow().clone() {
                    handler(path);
                    self.set_status("PDF открыт во встроенном браузере.", false);
                } else {
                    self.open_pdf(path);
                }
            }
            "docx" | "xlsx" | "pptx" => {
                self.show_text(crate::docs::extract_text(path), "Документ Office");
            }
            extension if is_text_or_code(extension) => {
                self.show_text(extract_text_with_fallback(path), "Текст / исходный код");
            }
            extension if is_image(extension) => self.open_image(path),
            extension if is_video(extension) => self.open_video(path),
            _ => {
                // Неизвестный тип: ассоциация из настроек или текстовый редактор по умолчанию.
                let command = crate::config::Config::load().open_command_for(path);
                if command.is_empty() {
                    self.show_error(
                        "Тип файла не определён",
                        "Нет ассоциации для этого расширения. Задай её в настройках «Просмотр файлов» либо укажи текстовый редактор по умолчанию.",
                    );
                } else {
                    self.open_external(&command);
                }
            }
        }
    }

    /// Отключает внешнее открытие, когда в панели нет реально открытого файла.
    fn set_no_file(&self) {
        *self.current_path.borrow_mut() = None;
        self.open_button.set_sensitive(false);
    }

    /// Внешнее открытие текущего файла: ассоциация по расширению или текстовый
    /// редактор по умолчанию. При пустой команде ошибка показывается в статусе.
    fn open_current_externally(&self) {
        let Some(path) = self.current_path.borrow().clone() else {
            return;
        };
        let command = crate::config::Config::load().open_command_for(&path);
        if command.is_empty() {
            self.set_status(
                "Нет команды для открытия файла. Задай ассоциацию в настройках «Просмотр файлов» или текстовый редактор по умолчанию.",
                true,
            );
            return;
        }
        self.open_external(&command);
    }

    fn open_image(&self, path: &str) {
        let picture = gtk::Picture::for_filename(path);
        configure_picture(&picture);
        if picture.paintable().is_none() {
            self.show_error(
                "Не удалось загрузить изображение",
                "Файл повреждён либо его кодек не поддерживается установленными загрузчиками GTK.",
            );
            return;
        }

        let scrolled = scrolled_child(&picture);
        self.content.append(&scrolled);
        self.set_status("Изображение. Масштаб изменяется вместе с размером панели.", false);
    }

    fn open_video(&self, path: &str) {
        let media = gtk::MediaFile::for_filename(path);
        let video = gtk::Video::for_media_stream(Some(&media));
        video.set_hexpand(true);
        video.set_vexpand(true);
        video.set_halign(Align::Center);
        video.set_valign(Align::Center);
        video.add_css_class("document-video");
        self.content.append(&video);
        self.set_status(
            "Видео готово к воспроизведению. Управление находится поверх видео; автозапуск отключён.",
            false,
        );
    }

    fn show_text(&self, result: Result<String, String>, kind: &str) {
        match result {
            Ok(text) => {
                let length = text.chars().count();
                self.content.append(&text_view_widget(&text));
                if text.is_empty() {
                    self.set_status(&format!("{kind}: файл открыт, извлечённый текст пуст."), false);
                } else {
                    self.set_status(&format!("{kind}: {length} символов. Текст доступен для выделения."), false);
                }
            }
            Err(error) => self.show_error("Не удалось извлечь текст", &error),
        }
    }

    /// Запуск внешней программы для файла (ассоциация/редактор по умолчанию).
    fn open_external(&self, command: &[String]) {
        match Command::new(&command[0]).args(&command[1..]).spawn() {
            Ok(_) => self.set_status(
                &format!("Файл открыт во внешней программе: {}. Здесь можно задать ассоциацию в настройках.", command.join(" ")),
                false,
            ),
            Err(e) => self.show_error("Не удалось запустить программу", &format!("{}: {e}", command.join(" "))),
        }
    }

    fn open_pdf(&self, path: &str) {
        // Текст и растровый предпросмотр извлекаются независимо: сбой одного
        // системного инструмента не должен скрывать результат работы другого.
        let text = crate::docs::extract_text(path);
        let preview = pdf_preview_widget(path);

        match (text, preview) {
            (Ok(text), Ok(preview)) => {
                let length = text.chars().count();
                self.show_pdf_pages(preview, text_view_widget(&text));
                self.set_status(
                    &format!("PDF: предпросмотр страниц и извлечённый текст ({length} символов)."),
                    false,
                );
            }
            (Err(text_error), Ok(preview)) => {
                let message = format!("Не удалось извлечь текст PDF.\n\n{text_error}");
                self.show_pdf_pages(preview, text_view_widget(&message));
                self.set_status(
                    &format!("PDF: предпросмотр доступен, но текст не извлечён: {text_error}"),
                    true,
                );
            }
            (Ok(text), Err(preview_error)) => {
                self.content.append(&text_view_widget(&text));
                self.set_status(
                    &format!("PDF: показан текст; предпросмотр недоступен: {preview_error}"),
                    true,
                );
            }
            (Err(text_error), Err(preview_error)) => self.show_error(
                "Не удалось открыть PDF",
                &format!("Извлечение текста: {text_error}\nПредпросмотр: {preview_error}"),
            ),
        }
    }

    fn show_pdf_pages(&self, preview: gtk::Box, text: gtk::ScrolledWindow) {
        let stack = gtk::Stack::new();
        stack.set_hexpand(true);
        stack.set_vexpand(true);
        stack.add_titled(&preview, Some("preview"), "Предпросмотр");
        stack.add_titled(&text, Some("text"), "Текст");
        stack.set_visible_child_name("preview");

        let switcher = gtk::StackSwitcher::new();
        switcher.set_stack(Some(&stack));
        switcher.set_halign(Align::Center);

        let container = gtk::Box::new(Orientation::Vertical, 8);
        container.set_hexpand(true);
        container.set_vexpand(true);
        container.append(&switcher);
        container.append(&stack);
        self.content.append(&container);
    }

    fn clear_content(&self) {
        while let Some(child) = self.content.first_child() {
            self.content.remove(&child);
        }
        self.status_label.remove_css_class("error");
    }

    fn set_status(&self, message: &str, is_error: bool) {
        self.status_label.set_text(message);
        if is_error {
            self.status_label.remove_css_class("dim-label");
            self.status_label.add_css_class("error");
        } else {
            self.status_label.remove_css_class("error");
            self.status_label.add_css_class("dim-label");
        }
    }

    fn show_error(&self, title: &str, details: &str) {
        self.clear_content();
        self.set_status(title, true);

        let container = gtk::Box::new(Orientation::Vertical, 8);
        container.set_margin_top(18);
        container.set_margin_bottom(18);
        container.set_margin_start(12);
        container.set_margin_end(12);
        container.set_halign(Align::Fill);
        container.set_valign(Align::Start);

        let title_label = Label::new(Some(title));
        title_label.set_xalign(0.0);
        title_label.set_wrap(true);
        title_label.add_css_class("heading");
        container.append(&title_label);

        let details_label = Label::new(Some(details));
        details_label.set_xalign(0.0);
        details_label.set_wrap(true);
        details_label.set_selectable(true);
        container.append(&details_label);

        self.content.append(&container);
    }
}

impl Default for DocumentPanel {
    fn default() -> Self {
        Self::new()
    }
}

/// Ставит символическую иконку, а при её отсутствии в теме — надёжный Unicode-знак.
fn set_icon_or_fallback(button: &gtk::Button, icon_name: &str, fallback: &str) {
    if icon_available(icon_name) {
        button.set_icon_name(icon_name);
    } else {
        button.set_label(fallback);
    }
}

fn icon_available(name: &str) -> bool {
    gtk::gdk::Display::default()
        .map(|display| gtk::IconTheme::for_display(&display).has_icon(name))
        .unwrap_or(false)
}

fn text_view_widget(text: &str) -> gtk::ScrolledWindow {
    let view = gtk::TextView::new();
    view.set_editable(false);
    view.set_cursor_visible(false);
    view.set_monospace(true);
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_top_margin(12);
    view.set_bottom_margin(12);
    view.set_left_margin(12);
    view.set_right_margin(12);
    view.add_css_class("document-text-view");
    view.buffer().set_text(text);

    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_hexpand(true);
    scrolled.set_vexpand(true);
    scrolled.set_child(Some(&view));
    scrolled
}

fn scrolled_child(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_hexpand(true);
    scrolled.set_vexpand(true);
    scrolled.set_min_content_height(240);
    scrolled.set_child(Some(child));
    scrolled
}

fn configure_picture(picture: &gtk::Picture) {
    picture.set_can_shrink(true);
    picture.set_content_fit(gtk::ContentFit::Contain);
    picture.set_hexpand(true);
    picture.set_vexpand(true);
    picture.set_halign(Align::Center);
    picture.set_valign(Align::Center);
}

fn pdf_preview_widget(path: &str) -> Result<gtk::Box, String> {
    let first_page = render_pdf_page(path, 1)?;
    let (page_count, count_error) = match pdf_page_count(path) {
        Ok(count) => (Some(count), None),
        Err(error) => (None, Some(error)),
    };
    let maximum = page_count.unwrap_or(1).min(i32::MAX as u32);

    let picture = gtk::Picture::for_filename(first_page.path());
    configure_picture(&picture);
    let scrolled = scrolled_child(&picture);

    let page_label = Label::new(Some("Страница:"));
    let page_spin = gtk::SpinButton::with_range(1.0, maximum as f64, 1.0);
    page_spin.set_numeric(true);
    page_spin.set_value(1.0);
    page_spin.set_sensitive(maximum > 1);
    page_spin.set_tooltip_text(Some("Введите номер страницы или используйте стрелки"));

    let total_label = Label::new(page_count.map(|count| format!("из {count}")).as_deref());
    total_label.add_css_class("dim-label");

    let controls = gtk::Box::new(Orientation::Horizontal, 6);
    controls.set_halign(Align::Center);
    controls.append(&page_label);
    controls.append(&page_spin);
    controls.append(&total_label);

    let page_status = Label::new(None);
    page_status.set_xalign(0.0);
    page_status.set_wrap(true);
    page_status.set_selectable(true);
    if let Some(error) = count_error {
        page_status.set_text(&format!(
            "Показана первая страница. Переключение недоступно, потому что pdfinfo не определил число страниц: {error}"
        ));
        page_status.add_css_class("dim-label");
    } else {
        page_status.set_text("Рендеринг: pdftoppm, PNG, длинная сторона не более 1600 пикселей.");
        page_status.add_css_class("dim-label");
    }

    let container = gtk::Box::new(Orientation::Vertical, 6);
    container.append(&controls);
    container.append(&scrolled);
    container.append(&page_status);

    // Замыкание владеет временным PNG. Файл живёт, пока жив переключатель,
    // и удаляется при смене страницы либо при закрытии документа.
    let current_png = Rc::new(RefCell::new(Some(first_page)));
    let owned_path = path.to_owned();
    let callback_picture = picture.clone();
    let callback_status = page_status.clone();
    page_spin.connect_value_changed(move |spin| {
        let page = spin.value_as_int().max(1) as u32;
        callback_status.remove_css_class("error");
        callback_status.set_text(&format!("Рендеринг страницы {page}…"));

        match render_pdf_page(&owned_path, page) {
            Ok(png) => {
                callback_picture.set_filename(Some(png.path()));
                *current_png.borrow_mut() = Some(png);
                callback_status.add_css_class("dim-label");
                match page_count {
                    Some(count) => callback_status.set_text(&format!("Показана страница {page} из {count}.")),
                    None => callback_status.set_text(&format!("Показана страница {page}.")),
                }
            }
            Err(error) => {
                callback_status.remove_css_class("dim-label");
                callback_status.add_css_class("error");
                callback_status.set_text(&format!("Не удалось показать страницу {page}: {error}"));
            }
        }
    });

    Ok(container)
}

fn pdf_page_count(path: &str) -> Result<u32, String> {
    let output = Command::new("pdfinfo")
        .arg(path)
        .output()
        .map_err(|error| format!("запуск pdfinfo: {error}"))?;

    if !output.status.success() {
        return Err(command_error("pdfinfo", &output.stderr));
    }

    let info = String::from_utf8_lossy(&output.stdout);
    for line in info.lines() {
        if let Some(value) = line.strip_prefix("Pages:") {
            let count = value
                .trim()
                .parse::<u32>()
                .map_err(|error| format!("некорректное число страниц в pdfinfo: {error}"))?;
            if count == 0 {
                return Err("pdfinfo сообщил о нулевом числе страниц".to_owned());
            }
            return Ok(count);
        }
    }
    Err("в выводе pdfinfo нет строки Pages".to_owned())
}

fn render_pdf_page(path: &str, page: u32) -> Result<PdfPagePng, String> {
    let png = PdfPagePng::new(page);
    let output = Command::new("pdftoppm")
        .arg("-f")
        .arg(page.to_string())
        .arg("-l")
        .arg(page.to_string())
        .arg("-singlefile")
        .arg("-scale-to")
        .arg("1600")
        .arg("-png")
        .arg(path)
        .arg(png.prefix())
        .output()
        .map_err(|error| {
            format!("запуск pdftoppm: {error}. Установите Poppler (утилиты pdftoppm и pdfinfo)")
        })?;

    if !output.status.success() {
        return Err(command_error("pdftoppm", &output.stderr));
    }
    if !png.path().is_file() {
        return Err("pdftoppm завершился без ошибки, но PNG-файл не создан".to_owned());
    }
    Ok(png)
}

fn command_error(program: &str, stderr: &[u8]) -> String {
    let message = String::from_utf8_lossy(stderr);
    let message = message.trim();
    if message.is_empty() {
        format!("{program} завершился с ошибкой без диагностики")
    } else {
        format!("{program}: {message}")
    }
}

struct PdfPagePng {
    prefix: PathBuf,
    png_path: PathBuf,
}

impl PdfPagePng {
    fn new(page: u32) -> Self {
        let serial = NEXT_PREVIEW_ID.fetch_add(1, AtomicOrdering::Relaxed);
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let prefix = std::env::temp_dir().join(format!(
            "walter-document-panel-{}-{timestamp}-{serial}-page-{page}",
            std::process::id()
        ));
        let png_path = prefix.with_extension("png");
        Self { prefix, png_path }
    }

    fn prefix(&self) -> &Path {
        &self.prefix
    }

    fn path(&self) -> &Path {
        &self.png_path
    }
}

impl Drop for PdfPagePng {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.png_path);
    }
}

fn extract_text_with_fallback(path: &str) -> Result<String, String> {
    match crate::docs::extract_text(path) {
        Ok(text) => Ok(text),
        Err(extract_error) => match std::fs::read(path) {
            // docs::extract_text знает не все расширения исходного кода.
            // Для остальных текстовых файлов используем то же lossy-декодирование.
            Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
            Err(_) => Err(extract_error),
        },
    }
}

fn is_text_or_code(extension: &str) -> bool {
    matches!(
        extension,
        "txt"
            | "text"
            | "md"
            | "markdown"
            | "rs"
            | "toml"
            | "py"
            | "json"
            | "yaml"
            | "yml"
            | "sh"
            | "bash"
            | "zsh"
            | "fish"
            | "log"
            | "csv"
            | "tsv"
            | "html"
            | "htm"
            | "xml"
            | "conf"
            | "ini"
            | "c"
            | "h"
            | "cc"
            | "cpp"
            | "cxx"
            | "hpp"
            | "java"
            | "js"
            | "jsx"
            | "ts"
            | "tsx"
            | "css"
            | "scss"
            | "sass"
            | "go"
            | "php"
            | "rb"
            | "lua"
            | "sql"
            | "swift"
            | "kt"
            | "kts"
            | "dart"
            | "r"
            | "pl"
            | "pm"
            | "ps1"
            | "bat"
            | "cmake"
            | "lock"
            | "diff"
            | "patch"
    )
}

fn is_image(extension: &str) -> bool {
    matches!(
        extension,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "tif" | "tiff" | "ico" | "avif" | "heic" | "heif"
    )
}

fn is_video(extension: &str) -> bool {
    matches!(
        extension,
        "mp4" | "m4v" | "mkv" | "webm" | "mov" | "avi" | "mpg" | "mpeg" | "ogv" | "ogg" | "ts"
    )
}
