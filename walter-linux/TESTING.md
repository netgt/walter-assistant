# Проверка работоспособности Walter Linux

## Автоматические тесты

```bash
cargo test
```

Покрытые основные сценарии:

- **Bash end-to-end:** `file_write` → полная запись скрипта → `shell_run` → вывод `Walter bash OK` (`tools::tests::bash_script_write_and_execute_without_confirm`).
- **Async runtime:** `shell_run` внутри Agent/Tokio не создаёт вложенный runtime и не паникует (`agent::tests::shell_tool_works_inside_async_agent_runtime`).
- **Stop:** зависший HTTP-ответ прерывается флагом cancel менее чем за 2 секунды (`agent::tests::cancel_interrupts_stalled_model_response`).
- **SSE:** потоковые `content` и `reasoning_content` разделяются и собираются корректно (`deepseek::tests::sse_stream_separates_reasoning_and_content`).
- **Поток UI:** частичный `reply` показывается как текст, JSON действия остаётся скрытым от пользователя.
- **Конфиг:** ассоциации файлов и `%f`-подстановка (`config::tests`).
- **Навыки:** генерация секции навыков для системного промпта (`skills::tests`).
- **Документы:** DOCX/XLSX/PPTX, секции и diff, OCR route; PDF проверяется через Poppler.
- **Календарь:** ICS, agenda, диапазоны.
- **Почта:** MIME, base64-заголовки, HTML fallback.
- **Фильтры и фон:** show/hide, scope, расписания.
- **Беседы:** Unicode slug, сохранение/загрузка истории и контекста.
- **Настройки через чат:** `config_get` отвергает неизвестные ключи.
- **Терминал:** разбор shell и полной команды эмулятора (`alacritty -e /bin/fish`) — 10 тестов.
- **Поиск:** дедупликация URL без изменения регистра пути и объединённый отчёт источников.
- **Пул бесед:** независимые Agent/scope/cancel по именам, Home при GUI startup, прямая LoadConversation, snapshots после запуска; тестовые Parallel удалены после проверки.
- **Conversation UX:** markdown/raw `walter://` ссылки, кириллический percent-encoding, переключение ссылкой и заголовок/иконка Home, `/home` и `conversation_home`.
- **Плавность шагов:** один идемпотентный timer на StepRow, CSS opacity transition, Done/Drop останавливают мигание; GUI screenshot двух фаз.
- **DSH import:** потоковый zstd parser, только human user/assistant text, исключение runtime/reasoning/tools/subagent relay, malicious history не исполняется, полная UI history + ограниченный continuation + workspace index.
- **DSH live:** System Management/Run импортирован через модель (57 сообщений, 10 artifacts), следующий model reply использовал контекст без выполнения истории; chat rename/delete подтверждены файлами.
- **Зависшие tools:** внешний cancel освобождает Agent менее чем за 3 секунды даже при `sleep 20`; предельный timeout 180 с.
- **Беседы:** rename сохраняет created_at/payload, collision не трогает источник, delete удаляет только выбранную.
- **Внешние инструменты:** manifest validation, user-over-system priority, duplicate/core collision, add/list/execute/remove, fake executable roundtrip, timeout/kill, doctor, скрытые poll actions.
- **Backend:** JSON Lines Unix socket Ping/Run, GUI subscriber, модельный `tool_list` через walterd, cancel отдельным Arc<AtomicBool>.
- **Persistent events:** изолированный XDG contract: внешний poll → walterd → `event-queue.json` без GUI → Subscribe получает `QUEUED_EVENT_OK` → queue пустеет.
- **Официальные tools:** отдельные bins mail/Telegram/Loop+MAX/calendar/disks; `tool_doctor` проверяет manifests и executables, пароли/токены не выводятся.
- **Системный промпт:** порядок секций, JSON последним, project instructions только AGENTS.md, отсутствие секретов в окружении.

## Живой bash-сценарий с DeepSeek

В настройках должен быть задан ключ API. Тест создаёт только файл `/tmp/walter-e2e-hello.sh`:

```bash
./target/release/walter-linux --agent \
  "Создай простой bash-скрипт /tmp/walter-e2e-hello.sh, который выводит 'Walter bash OK', затем запусти его и покажи вывод. Это тестовый безопасный файл."
```

Ожидаемая цепочка в выводе:

1. `[delta]` с JSON `file_write` и текстом скрипта;
2. `[delta]` с JSON `shell_run` (подтверждения нет — выполняется сразу);
3. `[reply]` с результатом `Walter bash OK`.

## Браузер (панель WebKitGTK; Chromium CDP — для CLI)

```bash
./target/release/walter-linux --render https://example.com /tmp/walter-page.png
./target/release/walter-linux --open-url https://example.com
```

Первая команда проверяет CDP-рендер в PNG (Chromium), вторая — встроенный WebKitGTK в правой панели split-view (адресная строка, назад/вперёд, обновление).

## Документ в правой панели

```bash
./target/release/walter-linux --open-doc /path/to/file.pdf
./target/release/walter-linux --open-doc /path/to/image.png
```

## Графические проверки

```bash
./target/release/walter-linux --open-url https://example.com
./target/release/walter-linux --open-doc /tmp/walter-fixtures/sample.pdf
r7-office --single-window-app --view=/tmp/walter-fixtures/договор_валидный.docx
```

Для каждого окна делается скриншот `grim /tmp/walter-check.png` и проверяется через чтение изображения. Проверены: DSH-подобная колонка, пользовательские баблы, браузерная навигация, PDF viewer и R7 Office.

## Stop

Автоматический тест использует локальный сервер, который намеренно не отвечает 5 секунд. Agent обязан завершиться по cancel без ожидания сетевого таймаута.

В GUI кнопка **■** заменяет отправку во время работы. Она прерывает ожидание модели и следующий шаг; shell ограничен 60 секундами.

## Шаги ответа в чате

Каждый ход модели — раскрываемый шаг: «Размышления» (reasoning_content) и/или действие инструмента («Выполняю команду» и т.п.), финальный ответ — markdown с кнопками «↻ Повторить» и «⧉ Копировать». JSON модели в интерфейс не попадает.
