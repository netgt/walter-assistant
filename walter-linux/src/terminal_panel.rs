use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gtk4 as gtk;
use gtk::prelude::*;
use gtk::{glib, Box as GtkBox, Orientation};
use vte4::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClipboardAction {
    None,
    Copy,
    Paste,
}

/// Явные shortcuts встроенного VTE. Ctrl+C без выделения остаётся SIGINT.
fn clipboard_action(key: gtk::gdk::Key, ctrl: bool, shift: bool, has_selection: bool) -> ClipboardAction {
    let key = key.to_lower();
    if ctrl && key == gtk::gdk::Key::v {
        return ClipboardAction::Paste;
    }
    if ctrl && key == gtk::gdk::Key::c && (shift || has_selection) {
        return ClipboardAction::Copy;
    }
    ClipboardAction::None
}

/// Известные терминальные эмуляторы, у которых команда запуска задаётся
/// флагом `-e` / `--command` (или последним аргументом-оболочкой без флага).
/// Сравнение идёт по имени файла, поэтому подходят и `/usr/bin/alacritty`.
const KNOWN_EMULATORS: &[&str] = &[
    "alacritty",
    "kitty",
    "foot",
    "xterm",
    "uxterm",
    "konsole",
    "gnome-terminal",
    "terminator",
    "xfce4-terminal",
    "urxvt",
    "urxvtc",
    "rxvt",
    "rxvt-unicode",
    "wezterm",
    "wezterm-gui",
    "ghostty",
    "st",
    "sakura",
    "lxterminal",
    "qterminal",
    "mate-terminal",
    "tilix",
    "cool-retro-term",
    "contour",
    "kgx",
    "ptyxis",
];

/// Известные оболочки — по имени файла, чтобы распознавать и `/bin/fish`.
const KNOWN_SHELLS: &[&str] = &[
    "bash", "sh", "dash", "zsh", "fish", "ksh", "mksh", "ash", "tcsh", "csh",
    "nu", "nushell", "xonsh", "elvish", "ion",
];

/// Имя файла из пути (`/usr/bin/alacritty` -> `alacritty`), без потери значения
/// для простых имён без слэшей.
fn basename(s: &str) -> &str {
    std::path::Path::new(s)
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or(s)
}

fn is_known_emulator(program: &str) -> bool {
    KNOWN_EMULATORS.contains(&basename(program))
}

/// Похож ли аргумент на путь оболочки: имя файла — известная оболочка.
fn is_shell_path(arg: &str) -> bool {
    KNOWN_SHELLS.contains(&basename(arg))
}

/// Безопасный fallback: `$SHELL`, иначе `/bin/bash`.
fn fallback_shell() -> Vec<String> {
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "/bin/bash".to_string());
    vec![shell]
}

/// Разбирает строку команды терминала из настроек в argv для запуска во
/// встроенном VTE. Первый элемент результата — программа (оболочка),
/// остальные — её аргументы.
///
/// * Обычная оболочка («fish», «/bin/fish», «bash -l») возвращается как есть.
/// * Известный эмулятор: извлекаем команду после `-e`/`--command`/`--` и
///   запускаем её, не вкладывая GUI-эмулятор.
/// * Эмулятор без флага: если последний аргумент похож на путь оболочки —
///   используем его, иначе безопасный fallback.
/// * Неизвестная программа трактуется как обычная оболочка (старое поведение).
pub fn parse_terminal_command(command_line: &str) -> Vec<String> {
    let tokens: Vec<String> = command_line
        .split_whitespace()
        .map(str::to_string)
        .collect();

    if tokens.is_empty() {
        return fallback_shell();
    }

    if !is_known_emulator(&tokens[0]) {
        // Старое поведение: «/bin/fish» или «bash -l» запускаются напрямую.
        return tokens;
    }

    // Известный эмулятор: ищем флаг, задающий команду.
    for (i, token) in tokens.iter().enumerate() {
        if token == "-e" || token == "--command" || token == "-x" || token == "--" {
            let rest = &tokens[i + 1..];
            return if rest.is_empty() {
                fallback_shell()
            } else {
                rest.to_vec()
            };
        }
        if let Some(value) = token.strip_prefix("--command=") {
            let argv: Vec<String> = value.split_whitespace().map(str::to_string).collect();
            return if argv.is_empty() {
                fallback_shell()
            } else {
                argv
            };
        }
    }

    // Эмулятор без -e/--command: последний аргумент может быть путём оболочки.
    if let Some(last) = tokens.last() {
        if is_shell_path(last) {
            return vec![last.clone()];
        }
    }

    fallback_shell()
}

/// Голое окно терминала: только VTE + PTY, без тулбаров и подписей.
#[derive(Clone)]
pub struct TerminalPanel {
    pub root: GtkBox,
    command: String,
    exited: Rc<Cell<bool>>,
    terminal: vte4::Terminal,
}

impl TerminalPanel {
    pub fn new(command_line: String) -> Self {
        let root = GtkBox::new(Orientation::Vertical, 0);
        root.set_hexpand(true);
        root.set_size_request(0, -1);
        let terminal = vte4::Terminal::builder().scrollback_lines(10_000).build();
        terminal.add_css_class("walter-terminal");
        // VTE берёт цвета из своего API, а не из CSS: светлая тема в тон окну.
        let foreground = gtk::gdk::RGBA::new(0.059, 0.067, 0.078, 1.0); // #0F1115
        let background = gtk::gdk::RGBA::new(1.0, 1.0, 1.0, 1.0); // #FFFFFF
        terminal.set_colors(Some(&foreground), Some(&background), &[]);
        terminal.set_hexpand(true);
        terminal.set_vexpand(true);
        root.append(&terminal);

        let clipboard_terminal = terminal.clone();
        let key_controller = gtk::EventControllerKey::new();
        key_controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        key_controller.connect_key_pressed(move |_, key, _, state| {
            let action = clipboard_action(
                key,
                state.contains(gtk::gdk::ModifierType::CONTROL_MASK),
                state.contains(gtk::gdk::ModifierType::SHIFT_MASK),
                clipboard_terminal.has_selection(),
            );
            match action {
                ClipboardAction::Copy => {
                    clipboard_terminal.copy_clipboard_format(vte4::Format::Text);
                    glib::Propagation::Stop
                }
                ClipboardAction::Paste => {
                    clipboard_terminal.paste_clipboard();
                    glib::Propagation::Stop
                }
                ClipboardAction::None => glib::Propagation::Proceed,
            }
        });
        terminal.add_controller(key_controller);

        let command = if command_line.trim().is_empty() {
            "bash".to_string()
        } else {
            command_line.trim().to_string()
        };
        let exited = Rc::new(Cell::new(false));
        let panel = Self {
            root,
            command,
            exited: exited.clone(),
            terminal: terminal.clone(),
        };
        panel.spawn();
        terminal.connect_child_exited(move |_, _| exited.set(true));
        panel
    }

    fn spawn(&self) {
        self.exited.set(false);
        let terminal = self.terminal.clone();
        // argv: первый элемент — оболочка, дальше — её аргументы.
        let argv = parse_terminal_command(&self.command);
        let cwd = Rc::new(RefCell::new(dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))));
        let cwd_text = cwd.borrow().to_string_lossy().to_string();
        glib::MainContext::default().spawn_local(async move {
            let argv_refs: Vec<&str> = argv.iter().map(String::as_str).collect();
            let env: &[&str] = &[];
            let _ = terminal
                .spawn_future(
                    vte4::PtyFlags::DEFAULT,
                    Some(cwd_text.as_str()),
                    &argv_refs,
                    env,
                    glib::SpawnFlags::DEFAULT,
                    || {},
                    -1,
                )
                .await
                .map(|pid| terminal.watch_child(pid));
        });
    }

    /// При открытии панели: если прошлый процесс завершился — поднять свежий PTY.
    pub fn ensure_alive(&self) {
        if self.exited.get() {
            self.spawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_shortcuts_cover_copy_paste_and_preserve_interrupt() {
        let c = gtk::gdk::Key::c;
        let v = gtk::gdk::Key::v;
        assert_eq!(clipboard_action(v, true, false, false), ClipboardAction::Paste);
        assert_eq!(clipboard_action(v, true, true, false), ClipboardAction::Paste);
        assert_eq!(clipboard_action(c, true, true, false), ClipboardAction::Copy);
        assert_eq!(clipboard_action(c, true, false, true), ClipboardAction::Copy);
        assert_eq!(clipboard_action(c, true, false, false), ClipboardAction::None);
        assert_eq!(clipboard_action(v, false, false, false), ClipboardAction::None);
    }

    #[test]
    fn plain_fish_kept_as_is() {
        assert_eq!(parse_terminal_command("fish"), vec!["fish"]);
    }

    #[test]
    fn shell_path_kept_as_is() {
        assert_eq!(parse_terminal_command("/bin/fish"), vec!["/bin/fish"]);
    }

    #[test]
    fn bash_login_kept_as_is() {
        assert_eq!(parse_terminal_command("bash -l"), vec!["bash", "-l"]);
    }

    #[test]
    fn alacritty_e_extracts_shell() {
        assert_eq!(parse_terminal_command("alacritty -e fish"), vec!["fish"]);
    }

    #[test]
    fn alacritty_e_extracts_shell_with_args() {
        assert_eq!(
            parse_terminal_command("alacritty -e /bin/fish -l"),
            vec!["/bin/fish", "-l"]
        );
    }

    #[test]
    fn alacritty_command_flag_extracts_shell() {
        assert_eq!(
            parse_terminal_command("alacritty --command zsh"),
            vec!["zsh"]
        );
    }

    #[test]
    fn emulator_without_flag_uses_shell_last_arg() {
        assert_eq!(parse_terminal_command("kitty fish"), vec!["fish"]);
        assert_eq!(parse_terminal_command("alacritty /bin/zsh"), vec!["/bin/zsh"]);
    }

    #[test]
    fn emulator_without_shell_falls_back() {
        let argv = parse_terminal_command("alacritty --class foo");
        assert_eq!(argv.len(), 1);
        assert_ne!(argv[0], "alacritty");
        assert_ne!(argv[0], "foo");
    }

    #[test]
    fn unknown_command_does_not_break() {
        // Неизвестная программа (не эмулятор) трактуется как обычная оболочка.
        assert_eq!(
            parse_terminal_command("frobnicate --zap"),
            vec!["frobnicate", "--zap"]
        );
    }

    #[test]
    fn empty_command_falls_back_to_shell() {
        let argv = parse_terminal_command("   ");
        assert_eq!(argv.len(), 1);
        let expected = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string());
        assert_eq!(argv[0], expected);
    }
}
