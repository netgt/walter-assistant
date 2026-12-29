# Walter для Linux

Нативный агент-ассистент для Linux: GTK4 + Rust, работает в Wayland (в т.ч. niri), без Java и Electron. Модель думает и пишет текст, приложение исполняет инструменты и возвращает сырые данные; браузер и PDF работают через встроенный WebKitGTK.

## Статус

v0.32.16:

- Flash продолжил смешивать DSML с JSON-хвостом и незакрытыми тегами — парсер теперь разбирает и такие гибриды (включая вариант без пробела после маркера);
- найден механизм самоподдержки сбоев: каждый невалидный ответ сохранялся в контексте и провоцировал следующую такую же разметку;
- неудачные пары «ответ + ошибка схемы» исключаются из контекста модели, успешные DSML/XML вызовы переводятся в канонический JSON;
- реальная беседа: 1175 исходных сообщений → 809 после очистки → 157 в запросе; все 207 DSML распознаются;
- Prompt/context теперь не содержит нестандартную разметку, которую модель копировала;
- Privacy audit и Release core/tools/cli/SHA256.

v0.32.15:

- исправлена загрузка длинных бесед: `network-manipulation` весит 4,3 МБ, а IPC-кадр ограничивался 2 МБ;
- лимит кадра backend/GUI увеличен до 64 МБ, поэтому полная история снова открывается;
- Privacy audit и Release core/tools/cli/SHA256.

v0.32.14:

- найдена причина повторных schema-сбоев Flash: нативные DeepSeek DSML tool-calls (`<｜｜DSML｜｜ invoke name="shell_run">`) не разбирались;
- DSML нормализуется в XML и проходит обычный CORE_ACTIONS; поддерживается также DSML в конце reasoning при пустом content;
- найден переполненный контекст: `network-manipulation` содержал 1041 сообщение / 1 248 326 символов;
- перед запросом к модели контекст ограничивается 200 000 символов и 32 000 символов на сообщение; полная история остаётся на диске;
- реальная проблемная беседа: 1041 → 208 сообщений, 192 505 символов;
- Privacy audit и Release core/tools/cli/SHA256.

v0.32.13:

- установлено фактическое поведение Flash: итоговый JSON попал в `reasoning_content`, а `content` остался пустым;
- `deepseek.rs` восстанавливает строгий валидный action только из конца reasoning при пустом content и только если action входит в CORE_ACTIONS;
- `{"reply":"..."}` без `action` трактуется как финальный `chat`;
- при настоящем пустом потоке ошибка диагностирует объём reasoning, `finish_reason` и наличие `tool_calls`;
- API-проверка: `deepseek-flash`, 0.73 с, `finish=stop`;
- Privacy audit и Release core/tools/cli/SHA256.

v0.32.12:

- адаптация к DeepSeek Flash: поддерживаются native function-call `name`/`arguments`, вложенный `function`, `<tool_call>`/`<function_call>`, строковые arguments и регистр `Chat`;
- schema repair получает безопасную причину сбоя (обычный текст, JSON без action, native call и т.п.);
- journal пишет только категорию ошибки без содержимого ответа;
- добавлены 3 regression test форматов Flash;
- Privacy audit и Release core/tools/cli/SHA256.

v0.32.11:

- уточнены recovery-статусы: «Ответ модели не завершён (...)» и «Исправляю JSON-формат ответа модели»;
- явно сказано, что контекст и выполненные шаги сохранены, а незавершённый фрагмент отброшен;
- reasoning каждой повторной попытки отделяется шагом «Восстановление ответа» и больше не склеивается с предыдущей;
- журнал фиксирует оба типа восстановления;
- Privacy audit и Release core/tools/cli/SHA256.

v0.32.10:

- в system prompt добавлена безопасная `runtime_model_instruction` с фактическим `Config.model_name`;
- Walter больше не должен приписывать себе другую версию при смене профиля;
- проверка подтверждает: активный profile и API response содержат `deepseek-flash`, а не `deepseek-v4-pro`;
- regression test модели без секретов; Release core/tools/cli/SHA256.

v0.32.9 — MAX Web resource lifecycle:

- `resolve_page` использует CDP `/json/list` + `get_page(target_id)` вместо нестабильного `Browser::pages()`, поэтому polling не создаёт новые страницы;
- дубликаты MAX закрываются через `/json/close/{id}`; `ensure_navigated` не перезагружает уже открытый MAX;
- `StreamHandle::Drop` завершает background tools при смерти backend, чтобы не оставались старые `walter-tool-max-web`;
- ранее: 57→92 targets при polling; после 3 повторных max_status: 6 targets (page=1, browser_ui=1, service_worker=1, worker=4);
- Release core/tools/cli/SHA256.

v0.32.8:

- remote execution запускает `run_query_on_daemon(shared=true)`, поэтому live Delta/Reasoning/Reply доходят до GTK subscribers;
- больше не нужно перезаходить в беседу после завершения, чтобы увидеть выполнение;
- live socket subscriber получил 117 Delta, 74 Reasoning, 1 Reply, 2 Status, 0 errors;
- test cards/store очищены; Release core/tools/cli/SHA256.

v0.32.7:

- remote execution изолирован от current: `conversation_home`, `conversation_new` и `conversation_load` запрещены до завершения;
- задание остаётся в `remote-{source_device}` или явно заданной беседе;
- OOM root cause не фиксируем без новых доказательств: ждём повторения с новыми step/tool logs; backend memory cap не добавлен;
- Release core/tools/cli/SHA256.

v0.32.6:

- remote conversation сохраняется сразу при принятии; initial card уже содержит «Открыть беседу»;
- snapshot записывается на каждом новом step/tool, а не только после финального ответа;
- store сохраняет query: running после рестарта продолжается один раз, старая запись без query завершается ошибкой;
- live: recovery results=2, RECOVERY_STATE=succeeded, ATTEMPTED=true, IMMEDIATE_MARKER=true, initial card link подтверждена;
- OOM диагностирован: system RAM 27.2/29.1GB и swap 26.2/29.1GB >90%, backend peak 16GB+11.6GB swap; после исправлений OOM не повторился;
- Release core/tools/cli/SHA256.

v0.32.5:

- кнопка «Открыть беседу» вынесена из disclosure header в отдельный sibling, поэтому больше не активирует раскрытие карточки;
- action вызывает `walter://conversation/<name>` через существующий LinkHandler;
- live test: кнопка реально переключила окно в `remote-phone-1` с полным журналом;
- debug hooks удалены; Release core/tools/cli/SHA256.

v0.32.4:

- remote execution создаёт отсутствующую workspace и явно передаёт local/source device context;
- `remote_send` запрещён внутри удалённого задания, чтобы исключить recursion вместо локального выполнения;
- результат содержит conversation header и Home card с кнопкой «Открыть беседу»;
- карточки получили понятный kind: «Новое удалённое задание» или «Результат удалённого задания»;
- реальный email test «покажи процессы»: succeeded, process output есть, recursion нет, remote-phone-1 link и assistant history сохранены;
- Release core/tools/cli/SHA256.

v0.32.3:

- карточки удалённых заданий и результатов сохраняют до 12 000 символов вместо 500;
- disclosure card переносит длинный текст и раскрывается без потери содержимого;
- regression test длинного текста; Release core/tools/cli/SHA256.

v0.32.2:

- `remote_send` явно сообщает Email текущего устройства-отправителя как адрес результата;
- системная подсказка запрещает приписывать результат адресу исполнителя;
- transport не менялся: результат по-прежнему отправляется на `source_address` из TaskEnvelope;
- Release core/tools/cli/SHA256.

v0.32.1:

- `remote_send` сообщает, что результат появится карточкой в Home, создаст уведомление и дополнительно придёт по email;
- worker принимает входящие `[Walter-RESULT]` на устройстве-запросчике и показывает результат без нового Agent loop;
- результат дедуплицируется по `result:{task_id}`;
- live: RESULT_HOME_CARD=1, RESULT_NOTIFY=1, после duplicate card=1; test card удалена;
- Release core/tools/cli/SHA256.

v0.32.0 — device dictionary и выбор одного search provider:

- `RemoteDevice{device_id,email}`: динамические строки с add/remove в конце «Связанные устройства», старый allowlist мигрируется;
- список одновременно allowlist и словарь для `remote_devices`/`remote_send` по Device ID или Email;
- `web_search` больше не вызывает всех провайдеров: селектор Yandex/DeepSeek Basic/DeepSeek Advanced выбирает только одного;
- параметры поиска переключаются вместе с провайдером, включая заголовки групп;
- live: каждый provider возвращает только свой source label, ошибок нет; device dictionary подтверждён; GUI screenshot;
- Release core/tools/cli/SHA256.

v0.31.1:

- новое принятое email-задание создаёт системное уведомление и persistent Home card с source_device и query;
- отправленный результат создаёт отдельную системную notification и Home card с task_id/status/reply;
- используется существующий `deliver_walter_task_event`, card сохраняется и появляется у открытых GTK subscribers;
- duplicate/pending/restart не создают повторных уведомлений при уже обработанном результате;
- live: задание + результат = 2 Home cards и 2 system Notify; после duplicate остаётся 2; тестовые cards затем удаляются;
- Release core/tools/cli/SHA256.

v0.31.0 — связанные устройства по email:

- отдельный блок настроек: device ID, Email, Password, IMAP/SMTP server:port, allowlist и poll interval;
- `remote_mail_worker` внутри `walterd`: IMAP raw messages, `[Walter]`, JSON TaskEnvelope и plain text;
- Agent execution через существующий ConversationPool без GTK fanout; результат `[Walter-RESULT]` через SMTP с X-Walter headers;
- persistent idempotency store, duplicate/restart не запускает Agent повторно; pending/running recovery без повторных действий;
- реальный Mail.ru roundtrip `test-remote-004: succeeded`; duplicate и restart duplicate: 4 records без роста;
- `scripts/send_remote_task.py` для заданий с этого компьютера; REMOTE-MAIL.md; Release core/tools/cli/SHA256.

v0.30.4:

- исправлено перекрытие страницы WebKit toolbar, включая `position:absolute` и `position:fixed` контент;
- toolbar вынесен из body в `documentElement`; body сдвигается через `transform: translateY(44px)`, поэтому fixed-потомки тоже учитывают панель;
- пустая `about:blank` панель находится ровно у верхней границы, без body/html margin;
- fixture подтверждает видимость TOP MARKER и FIXED MARKER ниже toolbar; blank screenshot подтверждён;
- Release core/tools/cli/SHA256.

v0.30.3:

- WebKit toolbar получил кнопку «Обновить» через `location.reload()`;
- toolbar переведён с fixed + body padding на sticky в потоке документа, чтобы страница не уезжала под панель;
- toolbar занимает весь viewport даже на сайтах с узкой центрированной колонкой;
- стартовая страница браузера теперь `about:blank`, Google автоматически не загружается; Home также возвращает blank;
- `about:` разрешён в normalize_url и browser chrome доступен на пустой странице;
- unit tests и GUI screenshots blank/sticky; Release core/tools/cli/SHA256.

v0.30.2:

- старая история подгружается порциями по 60 через GTK prepend, без clear/hide и мерцания;
- `rendered_history_start` отслеживает границу: 996 → 936 → 876 при двух прокрутках, полная история не рендерится сразу;
- scroll position восстанавливается по добавленной высоте;
- startup использует быстрый локальный tail до первого present; идентичный backend snapshot не рендерится повторно, поэтому нет видимой перемотки;
- regression tests snapshot comparison и scroll restore; integration screenshot первого кадра; Release core/tools/cli/SHA256.

v0.30.1:

- initial 60 entries дополнены автоматической загрузкой старой истории при прокрутке вверх;
- пользователю больше не нужна отдельная ссылка: при достижении верхней границы вся история подгружается из текущего snapshot без backend roundtrip;
- позиция сохраняется через добавленную высоту; GTK layout пересчитывается после показа ленты, чтобы избежать `upper=0`;
- переходы startup/рендера защищены от преждевременной автозагрузки;
- integration: tail upper=9206 → full upper=126207, restored=117001, entries=1056; Release core/tools/cli/SHA256.

v0.30.0 — WebKit browser chrome, window controls и быстрый initial history:

- браузер получил toolbar внутри WebKit DOM: назад, вперёд, стоп, домой и адресная строка с URL/search navigation; GTK-кнопки браузера не добавляются;
- реальная проверка: example.com → example.org через address form → назад → example.com;
- главное окно получило крестик закрытия справа; terminal/browser перенесены слева рядом с Home;
- initial history ограничена последними 60 entries, поэтому GTK не блокируется рендером сотен сообщений; `walter://history-all` открывает полную историю;
- unit tests toolbar/history tail, GUI screenshot; Release core/tools/cli/SHA256.

v0.29.3 — отзывчивость UI и надёжность SSE:

- startup больше не рендерит историю дважды: окно сразу показывает «Загружаю историю…», единственный backend-рендер скрыт до установки scroll в конец;
- при отправке сразу виден шаг «Соединяюсь с моделью…», затем он меняется на «Думаю»/«Пишу ответ»;
- SSE использует HTTP/1.1, отдельные connect/header/chunk timeouts вместо общего 180-секундного лимита длинного ответа;
- stream retry показывает конкретную безопасную причину и пишется в journal без запроса/секретов;
- regression tests: 175 main, 127 lib и остальные targets; Release core/tools/cli/SHA256.

v0.29.2:

- network-manipulation: подтверждена остановка после двух schema repairs из-за XML `<tool_calls><invoke name=...>` вместо JSON;
- `parse_action` безопасно разбирает XML invoke/parameter, multiline query и HTML entities до обычного CORE_ACTIONS flow;
- выполнение по-прежнему проходит стандартную проверку инструментов, произвольные XML-действия не добавляются;
- regression tests XML shell_run/chat, multiline code и `<`/`&lt;`/`&amp;`;
- Release core/tools/cli/SHA256.

v0.29.1:

- search report включает `Фактические провайдеры текущего вызова` из реальных source labels;
- добавлена общая проверка ответа по фактическим источникам: markdown-разделы провайдеров вне ДАННЫХ отправляются на автоматическую коррекцию, а не фильтруются;
- нет hardcoded-исключений для DDG или других провайдеров; работает при любом изменении списка провайдеров;
- live: модель повторила старого провайдера, validator исправил, FINAL_HAS_DDG=false;
- regression test общей проверки разделов; Release core/tools/cli/SHA256.

v0.29.0 — DeepSeek Basic + Advanced, без DDG:

- DeepSeek Basic: прямой `/v1/tools/search` с отдельными URL/key/count и результатами `results[]`;
- DeepSeek Advanced: существующий Anthropic `/anthropic/v1/messages`, отдельные URL/key/model/max_uses;
- настройки разделены на DeepSeek Basic и DeepSeek Advanced, старый config совместим;
- каждый настроенный провайдер вызывается всегда, ошибка одного не отменяет остальные; источники объединяются при дедупликации;
- DDG удалён: lite/html anti-bot без result links, Instant Answer для «чёрных дыр» вернул 0;
- live: Yandex=true, DeepSeek Basic=true, 29 ссылок, DDG=false; regression tests; Release core/tools/cli/SHA256.

v0.28.3 — исправлен поиск по всем трём источникам:

- Yandex v1 мигрирован на Cloud Search API v2: POST + Api-Key + Base64 XML rawData и `passage` snippets;
- DeepSeek Search `/v1/tools/search/messages` исправлен на `/anthropic/v1/messages`, duplicate `/messages` исключён;
- DDG lite/html получает fallback на Instant Answer API при anti-bot challenge;
- live tool: Yandex=true, DeepSeek Search=true, DDG Instant Answer=true, 39 ссылок, ошибок нет;
- regression tests endpoints, Yandex v2 XML и DDG Instant parsing; SEARCH.md; Release core/tools/cli/SHA256.

v0.28.2:

- в список усилений добавлено `xhigh` между `high` и `max`;
- преобразование индекса использует общий EFFORT_VALUES, поэтому `max` сохраняет правильное значение;
- `reasoning_effort` продолжает передаваться в API без изменения остальных профилей;
- regression test порядка значений; Release core/tools/cli/SHA256.

v0.28.1:

- `ApiProfile.available_models` сохраняет список моделей отдельно для каждого профиля;
- загрузка `/models` записывает результат в профиль, инициировавший запрос;
- переключение восстанавливает именно сохранённый список, а не общий default;
- добавление профиля копирует его модели; миграция старого config сохраняет пустой кеш обратно совместимо;
- regression test сохранения моделей при переключении; Release core/tools/cli/SHA256.

v0.28.0 — переключаемые профили API:

- настройки получили `ApiProfile`: добавление копии, удаление, переключение активного профиля с отдельными URL/key/model;
- старый config автоматически мигрируется в `Основной` без потери ключа; legacy-поля backend синхронизируются с активным профилем;
- кнопка «Загрузить модели» вызывает `/models` в отдельном потоке по URL/key из формы и обновляет ComboBox;
- `/chat/completions` корректно преобразуется в `/models`; ошибки HTTP/JSON без response body и секретов;
- mock integration: add=2 profiles, loaded=2 models, delete=1/default; GUI screenshot подтверждён;
- regression tests миграции/switch/endpoint; API-PROFILES.md; Release core/tools/cli/SHA256.

v0.27.2 — встроенный terminal panel:

- transcript/chat_root/scrolled/tool panel получили явный zero-min-width и Paned shrink/resize contract;
- широкие ASCII tables прокручиваются внутри сообщения и больше не раздвигают чат/окно;
- VTE key controller: Ctrl+V и Ctrl+Shift+V вставляют, Ctrl+Shift+C копирует, Ctrl+C копирует только при выделении и иначе остаётся SIGINT;
- unit test shortcuts + реальный VTE round-trip: paste=true, selection=true, copy=true;
- screenshot: transcript остаётся в левой половине при открытом terminal;
- Release core/tools/cli/SHA256.

v0.27.1:

- restore Home во время Quick/CLI помечает последний незавершённый step активным, запускает blink и сохраняет current StepRow;
- последующие reasoning/delta/reply продолжают этот step вместо исчезновения/ответа «из ниоткуда»; завершённые steps остаются Done;
- regression test: первый/последний active, completed=false;
- live двукратный reopen: ACTIVE_RESTORE_EVENTS=2, RESTORE_REPLY=true;
- Settings: внутренняя рамка radius20 совпадает с niri, внешняя focus-ring/border отключена по точному title; одинарная рамка и целые углы подтверждены;
- Release core/tools/cli/SHA256.

v0.27.0 — live stream Quick/CLI в основном GTK:

- backend `Request::Run.shared` и `run_query_shared`: Quick/CLI events идут origin + GTK subscribers;
- обычные GUI-запросы не fan-out и не дублируются; subscriber fan-out не использует offline queue;
- Quick после ack вызывает `window.hide()` вместо `window.close()`: GTK loop/socket гарантированно живут до ready, затем process exit;
- Escape сохраняет close+exit;
- unit test origin+subscriber и отсутствие normal duplicate;
- live test: уже открытое окно получило status/reasoning/delta/reply без reopen;
- Release core/tools/cli/SHA256.

v0.26.2:

- Quick Query window закрывается после ack, но lightweight process и backend socket остаются до полного завершения запроса;
- это исключает обрыв чтения ответа при раннем process exit; Escape по-прежнему завершает процесс;
- live integration без основного окна: DETACH_LIVE_REPLY=true, DETACH_DISK_REPLY=true, visible quick windows=0;
- niri background-effect blur/xray отключены только у quick window, внешняя прозрачная область без blur;
- Escape exit0/~675ms, unit tests и ; Release core/tools/cli/SHA256.

v0.26.1:

- Quick Query: убраны голубой GTK focus ring, outline, shadow и цветная подложка;
- Entry имеет чёрную рамку `#111` в фокусе и вне фокуса, caret чёрный;
- niri rule для `dev.walter.app.quick` отключает compositor focus-ring/border только у quick window;
- `clip-to-geometry false` убирает срез верхних углов глобальным niri radius20; GTK radius14 остаётся;
- screenshots подтверждают чёрную рамку и целые углы; niri config валиден;
- поведение Enter/Escape/Home и анимации не менялись; Release core/tools/cli/SHA256.

v0.26.0 — Quick Query:

- `walter-linux --quick`: centered прозрачное frameless mini window с одним Entry, без заголовка и кнопок;
- Enter отправляет запрос в Home через общий walterd, backend ack закрывает overlay без ожидания ответа;
- Escape отменяет, ошибка сохраняет текст и позволяет повторить Enter;
- fade+slide open/close 140ms, `gtk-enable-animations=false` отключает анимацию;
- результат сохраняется и доступен при последующем открытии основного окна Home;
- integration: query exit0/688ms, Escape exit0/733ms, HOME_QUICK_REPLY=true; 2 unit tests;
- QUICK-QUERY.md, Release core/tools/cli/SHA256.

v0.25.1:

- внешние письма, Telegram/MAX messages и другие app updates больше не становятся ни системными уведомлениями, ни картами Walter;
- external poll/stream продолжает cursor/state и on-demand работу, но updates не поступают в UI;
- системное уведомление + постоянная Home card создаются только для результата внутренней задачи/запланированного анализа Walter;
- scheduler dispatch не применяет внешние event filters к результату собственной задачи;
- домашние `/home/netgt/src`, `walter-cef`, `walter_demo.sh` удалены как ненужные;
- regression tests и , core/tools/cli Release с SHA256.

v0.25.0 — скрытый MAX Web и постоянные Home events:

- Google Drive settings больше не содержит никакого user-facing legacy-token сообщения/поля;
- MAX после QR использует persistent hidden Chromium CDP9224; visible9223 автоматически закрывается после готовности; list/read/status/send/poll без окна;
- live: visible=false, hidden=true, list=12 rows, poll работает; MAX 16 unit tests;
- Walter не слушает и не ретранслирует системные уведомления других приложений; события только собственных background tools;
- каждое background event сохраняется в Home history как `background_event`, создаёт системное уведомление и disclosure card только в Home;
- offline queue дедуплицируется против Home history; активные сторонние беседы не получают события;
- новый BACKGROUND-EVENTS.md; core/tools/cli Release с SHA256.

v0.24.1:

- `gdrive_settings` явно сообщает: rclone OAuth настроен, legacy `google_drive_token` не используется;
- status отличает работоспособность доступа от количества папок в корне My Drive;
- пустой list больше не представляется как ошибка и поясняет исключение Shared with me/Shared drives;
- manifest направляет вопросы о настройках в gdrive_settings, а не в чтение legacy config;
- реальная проверка: OAuth ready, root My Drive=0 папок; core/tools/cli Release.

v0.24.0 — отдельные облачные tools и soft delete:

- Yandex Disk вынесен в `walter-tool-yandex-disk` и actions `yadisk_list/read/write/public`;
- Google Drive вынесен в `walter-tool-google-drive` и actions `gdrive_setup/status/list/read/write` через rclone 1.76+;
- setup использует browser OAuth без собственного Google Cloud, token только в памяти setup process и isolated rclone.conf mode600, никогда не в argv/stdout/stderr;
- rclone shared client retirement 2026 обнаруживается и сообщается безопасно; fallback — собственный OAuth client или системный Online Account/GVFS;
- старый объединённый disks manifest/binary удалены; tools depends rclone;
- conversation_delete/delete_all теперь перемещают snapshots в `conversations/.trash` mode700 вместо безвозвратного удаления;
- network-manipulation восстановлена из DSH (67 entries), network возвращена пустой с прежней workspace;
- tests: Google Drive 13, Yandex Disk 11, MAX 13, wltr 15; Release core/tools/cli/SHA256.

v0.23.1:

- MAX Web selectors откалиброваны после ручного QR login по sanitized DOM без вывода личного текста;
- chat cells `div.item button.cell`, title `h3.title`, visible-only QR; chat cells приоритетнее login words;
- privacy-safe live check: ready/chats=14, max_list=12 rows, max_read=7 visible messages; повторный poll diff=0;
- реальная отправка не выполнялась без отдельного получателя/подтверждения; confirm gate unit-tested;
- CLI reasoning выводится ANSI dim+italic (NO_COLOR/WLTR_NO_COLOR отключают стиль), финальный ответ обычный и всегда отделён пустой строкой;
- MAX Web 13 unit tests, wltr 15; core/tools/cli выпускаются с SHA256, обязателен.

v0.23.0 — MAX Web и отдельный CLI:

- Bot API manifest MAX заменён на `walter-tool-max-web`: официальный web.max.ru, persistent Chromium profile, manual QR login, loopback CDP;
- `max_login/max_status/max_list/max_read/max_send(confirm:true)/max_poll`; list/read имеют headless fallback, poll без visible session молчит и не запускает процессы;
- MAX profile mode700, state mode600, без cookies/QR/session tokens в логах/GitHub; generic DOM требует live QR calibration;
- добавлен отдельный опциональный пакет `walter-linux-cli` с `/usr/bin/wltr`;
- `wltr` без args показывает все беседы включая Home; `wltr <conversation> <query...>` выполняет один запрос через общий walterd;
- CLI линейно выводит status/reasoning/tools/reply/cards без disclosures, фильтрует scoped events и использует exit codes 0/1/2;
- unit tests: MAX Web 13, wltr 14; Google Drive OAuth requirements documented в сессии;
- Release включает core, tools, cli и SHA256; обязателен.

v0.22.2:

- sender display name проходит RFC 2047 Base64/Q decode, включая Q token edge case;
- envelope address содержит mailbox@host вместо только local part;
- plain/HTML preview сохраняет переносы строк и абзацы, HTML block tags превращаются в текстовые строки/списки;
- regression tests для encoded sender, Q words, plain line breaks и HTML paragraphs;
- реальная privacy-safe проверка: 22 cards, RFC2047_SENDERS=0, FORMATTED_PREVIEWS=22, MIME_NOISE_PREVIEWS=0;
- обновляются core+tools, обязателен.

v0.22.1:

- mail preview больше не показывает сырой MIME/boundaries/quoted-printable;
- `BODY.PEEK[TEXT]` заменён на `BODY.PEEK[]<0.12000>`, сохраняющий MIME headers;
- preview проходит mailparse: multipart/alternative, text/plain, HTML→text, quoted-printable/base64;
- regression test проверяет отсутствие Content-Type/=D0/boundary/CSS в preview;
- реальная privacy-safe проверка: 18/18 previews заполнены, MIME_NOISE_PREVIEWS=0;
- обновляются core+tools, обязателен.

v0.22.0 — все почтовые аккаунты, рабочий CalDAV и карточки:

- `mail_list` по пустому query читает все аккаунты, по индексу — один; ошибка одного аккаунта не блокирует остальные; preview до 500 chars через PEEK;
- calendar read/agenda объединяют все calendar_paths + CalDAV cache;
- `calendar_sync` использует REPORT calendar-query, multistatus calendar-data XML/CDATA/unescape и фактический VEVENT count;
- protocol `{text,ui}` отделяет текст модели от типизированных mail/calendar cards;
- GTK disclosure cards полноширинные, с preview/description, unread/repeat/all-day metadata, без Android action/prompt buttons; cards сохраняются в history;
- реальная privacy-safe проверка: 2 mail accounts дали 22 cards из обоих; CalDAV sync=70 events, agenda=2, cache agenda=2;
- mock GUI: history restore и expanded mail card screenshot; все target-тесты зелёные (155 main, 112 lib, 13 external bin);
- обновляются core `walter-linux` и tools `walter-linux-tools`; обязателен.

v0.21.12:

- SSE `error decoding response body`, connection/network errors, HTTP 429/5xx и пустой поток получают до 2 автоматических повторов;
- повтор использует тот же Agent context и не добавляет частичный assistant message;
- reasoning/tool progress сохраняются; пользователю показывается понятный статус повтора;
- auth/HTTP 4xx и ошибки схемы не повторяются как сетевые;
- case network-manipulation: выполненные shell steps и 41 reasoning chunks сохранены, финального chat после обрыва не было;
- 150 тестов, core-only релиз, tools-пакет не менялся.

v0.21.11:

- найдена фактическая причина смещения: Settings был 42×42 при Send 32×32;
- `.walter-icon-control` теперь имеет padding=0, border=none, margin=0;
- измеренные allocation: Send и Settings оба 32×32 с одинаковой Y-позицией;
- кнопки остаются прижатыми книзу при auto-grow, placeholder отсутствует;
- 149 тестов, core-only релиз, tools-пакет не менялся.

v0.21.10:

- Settings использует явный Image 16px с центрированием вместо внутренней базовой линии Button;
- Send/Stop/Settings имеют фиксированный размер 32×32 и общий нижний край;
- placeholder отсутствует, compact Viewport и auto-grow сохранены;
- 149 тестов, core-only релиз, tools-пакет не менялся.

v0.21.9:

- placeholder и его Overlay полностью удалены из composer;
- Send/Stop/Settings получили `valign=End` и остаются прижатыми книзу при росте поля;
- compact Viewport, auto-grow, wheel scrolling, Enter/Shift+Enter и пустая высота 42px сохранены;
- 149 тестов, core-only релиз, tools-пакет не менялся.

v0.21.8:

- Viewport composer получил `valign=Center` и не растягивается на высоту ряда;
- Send/Stop/Settings выровнены тем же вертикальным центром;
- caret и placeholder используют общий 32px контейнер, уровни текста и кнопок совпадают;
- пустая высота 42px и auto-grow сохранены;
- 149 тестов, core-only релиз, tools-пакет не менялся.

v0.21.7:

- composer переведён со ScrolledWindow с жёстким min-height 58px на компактный Viewport;
- пустая высота реально уменьшена 58→42px; caret и placeholder выровнены;
- высота рассчитывается через Pango layout: 32px пустым, auto-grow до 180px;
- для длинного текста работают wheel scrolling и клавиатурная навигация Viewport;
- controls 32px и компактный vertical padding сохраняют нижнее выравнивание;
- 149 тестов, core-only релиз, tools-пакет не менялся.

v0.21.6:

- пустой composer уменьшен на одну строку: min_content_height 40→24;
- убраны вертикальные margins TextView, caret и placeholder выровнены;
- auto-grow, max-height 180px, Enter/Shift+Enter и нижнее выравнивание кнопок сохранены;
- 149 тестов, core-only релиз, tools-пакет не менялся.

v0.21.5:

- Stop всегда получает `sensitive=true` при новом запуске; ошибка Cancel возвращает BusyState и снова активирует кнопку;
- однострочный Entry заменён на auto-growing TextView с wrap и внутренней прокруткой после 180px;
- Enter отправляет, Shift+Enter добавляет строку; placeholder сохранён, Send/Stop/Settings выровнены по нижнему краю;
- composer contract: высота выросла 58→107 на длинном тексте; GUI screenshot проверен;
- 149 тестов, core-only релиз, tools-пакет не менялся.

v0.21.4:

- не-JSON промежуточный комментарий модели больше не обрывает всю задачу;
- Agent автоматически запрашивает исправление схемы до 2 раз, продолжая с последнего tool result и не повторяя выполненные действия;
- после нескольких нарушений ошибка явно сообщает, что прогресс и прочитанные данные сохранены;
- case `brain`: часть DSH/file работы была выполнена до не-JSON комментария, теперь предусмотрено восстановление без нового запуска;
- 149 тестов, core-only релиз, tools-пакет не менялся.

v0.21.3:

- простое создание оставляет запрос и ровно один ответ в исходной беседе; новая беседа открывается с пустой history и чистым system context;
- создание не отправляет Reply в новый view, поэтому временный второй ответ больше не появляется;
- followup-переключение исключает trailing assistant reply из switch history перед последующим Reply — ответ отображается один раз;
- проверено: NEW_HISTORY=0, NEW_VIEW_REPLIES=0, HOME_CREATION_REPLIES=1; followup VIEW_REPLIES=1/SAVED_FINAL_REPLIES=1;
- 149 тестов, core-only релиз, tools-пакет не менялся.

v0.21.2:

- внешний popover/arrow контекстного меню полностью прозрачный, без border и box-shadow;
- тёмный фон остаётся только у contents меню, внешнего прямоугольника нет;
- 149 тестов, core-only релиз, tools-пакет не менялся.

v0.21.1:

- простое `conversation_new` завершается сразу, без второго API-запроса и самовольной проверки пустой workspace;
- создание с followup-задачей сохраняет исходный запрос в новом контексте и продолжает работу;
- явный `fresh_history` flag исключает наследование старой истории новой беседой;
- возвращено нативное GTK text selection вместо drag, selection очищается при map, Entry сохраняет focus;
- тёмное context menu получило одинаковый фон popover/contents/arrow и тёмную рамку без белого прямоугольника;
- fast-create: один короткий финальный ответ, 6 записей только текущего запуска; followup: task.txt создан, fresh snapshot без старой истории;
- 149 тестов, core-only релиз, tools-пакет не менялся.

v0.21.0 — DSH-like typography и сохранение reasoning:

- Step title/conversation title используют стабильную строку 24px; body/reasoning/code — увеличенный Pango line height, глифы не перекрываются и blink не обрезает верх букв;
- Settings расположен справа от Send; title перерисовывается/переразмеривается при смене беседы, старые вершины букв не остаются;
- шаги и полный reasoning сохраняются как `step`/`reasoning` entries и восстанавливаются внутри disclosures после переключения;
- follow-to-bottom как в DSH: запрос пользователя всегда скроллит вниз, новые шаги/ответы только у нижнего края; ручной scroll вверх сохраняется; двухфазный scroll учитывает поздний Pango layout;
- ASCII tables автоматически становятся моноширинными code blocks без wrap; заголовки/цитаты/разделители/шрифты приведены к аккуратному DSH-like виду;
- selectable labels не получают keyboard focus, Entry возвращает фокус после переключения — первое сообщение не выделяется само;
- проверки: SCROLL_TOP=0/follow=false, SCROLL_BOTTOM=max, reasoning 1430 chars сохранён, GUI typography/title/controls screenshot; 148 тестов;
- core-only релиз, tools-пакет не менялся.

v0.20.1:

- live-history активных бесед сохраняется отдельно от Agent mutex: выход/возврат во время задачи больше не показывает пустой snapshot;
- удалены остатки отключённых анимаций, оставлен только blink шагов; увеличен vertical margin заголовка, чтобы верх букв не обрезался;
- время бесед выводится в локальном формате `DD.MM.YYYY HH:MM:SS`, без T/Z/ms;
- создание беседы не добавляет серый дубль в новой истории, а в Home сохраняется одно подтверждение;
- Home перенесён в левую часть заголовка, Settings — рядом с Send; центрированный title не изменён;
- live-return, creation/Home note, controls screenshot и 147 тестов; core-only релиз, tools-пакет не менялся.

v0.20.0 — рабочие области и стабильная панель:

- все анимации переходов и правой панели отключены; оставлено только мигание «Думаю»; second-open повторно показывает WebKit;
- `conversation_delete_all` при активной Home не переключает view, поэтому текущий вопрос/ответ не исчезает;
- каждая беседа получает workspace `/home/<user>/wltr/<slug>`; явный путь имеет приоритет; `conversation_workspace` показывает/меняет его;
- snapshots хранят workspace/workspace_explicit, rename сохраняет явный путь, DSH-import использует исходный cwd;
- shell/file operations резолвятся относительно активной workspace без изменения process cwd; prompt содержит workspace;
- `conversation_new` продолжает agent loop до выполнения задачи, переключение UI — перед финальным ответом;
- live: файл создан в `/home/netgt/wltr/guard-workspace3`, delete_all сохраняет вопрос/ответ, system-management восстановлена импортом;
- 146 тестов, core-only релиз, tools-пакет не менялся.

v0.19.7:

- `about:blank` и пустой URI тоже переводят повторный open на стартовую страницу вместо белой панели;
- повторный attach WebKit дополнительно делает `set_visible(true)` + `queue_draw`;
- добавлен regression test `blank_webview_needs_home_page`, всего 136 тестов;
- core-only релиз, tools-пакет не менялся.

v0.19.6:

- `BrowserPanel::open_new` перезагружает текущий URL при повторном attach WebKit вместо сохранения пустого предыдущего кадра;
- file:// по-прежнему выходит в Google, HTTP(S) сохраняет адрес, но гарантированно перерисовывает страницу;
- instrumented second-open: opacity=1, reveals=true, attached=true, position=848, root_width=830, Google виден;
- 135 тестов, core-only релиз, tools-пакет не менялся.

v0.19.5:

- `conversation_new` обязательно принимает имя в query, сохраняет текущую беседу перед созданием новой и сразу сохраняет новую под заданным именем;
- существующая беседа с тем же именем не перезаписывается; Home больше не затирается при создании новой;
- возврат Home проверен после создания: история сохранена, `conversation_list` показывает новую именованную беседу;
- panel cycle test: 3 × open/close + повторный open дают opacity=1, reveals=true, attached=true;
- 135 тестов, live `guard-new-name` contract; core-only релиз, tools-пакет не менялся.

v0.19.4:

- `conversation_delete_all` и `conversation_home` выполняются только при явном намерении последнего пользовательского запроса; исторический «удали все беседы» больше не перехватывает `conversation_list`;
- DSH/imported history переведена в system-only контекст, чтобы старые незавершённые запросы не выглядели как новые user-инструкции;
- Home восстановлена с system-only continuation вместо сырого destructive user request;
- явные fade-анимации увеличены до заметных 440 мс для бесед и 320 мс для правой панели;
- instrumented panel contract: opacity=1, reveals=true, attached=true, Google отображается; 135 тестов;
- core-only релиз, tools-пакет не менялся.

v0.19.3:

- отдельный `OpenInitialHome` устраняет гонку: поздний стартовый ответ больше не затирает запрос/ответ пользователя надписью «Беседа: Home»;
- переходы бесед и правая панель используют явную покадровую opacity-анимацию; панель также сохраняет Revealer slide;
- рядом с моделью добавлен selector усиления: По умолчанию/low/medium/high/max;
- пустое усиление не меняет запрос, остальные передают `reasoning_effort` в Chat Completions; старые конфиги совместимы;
- startup race test с задержкой, opacity после анимации=1.0, settings selector screenshot; 134 теста;
- core-only релиз, tools-пакет не менялся.

v0.19.2:

- `conversation_delete_all` удаляет только пользовательские беседы и сохраняет системную Home с её историей и контекстом;
- после массового удаления происходит переключение на существующую Home, пустая Home создаётся только если её файла нет;
- добавлен unit-test `delete_all_except_home_preserves_home_history`, всего 133 теста;
- текущая Home пользователя восстановлена из 94 записей основной истории с резервной копией `/tmp/walter-home-empty-backup.json`;
- core-only релиз, tools-пакет не менялся.

v0.19.1:

- backend client распознаёт scoped `Status("Готов")`: `conversation_list` и другие запросы больше не завершаются ложной ошибкой закрытия socket;
- название беседы и отдельная icon-only Home-кнопка центрируются через `HeaderBar::set_title_widget`;
- Home исключена из `conversation_list`, но остаётся стартовой беседой и точкой выхода;
- fade-переход истории между беседами; slide+fade для правой панели с сохранением scroll и detach;
- live contract: READY=True, ERRORS=[], Home отсутствует в списке; 132 теста;
- core-only релиз, tools-пакет не менялся.

v0.19.0 — пул бесед и командный UX:

- `conversation_list` возвращает кликабельные markdown-ссылки `walter://conversation/<name>`; клик переключает беседу напрямую через backend без model loop;
- активная беседа отображается рядом с иконкой Home в заголовке; кнопка и `/home` возвращают в Home, добавлен `conversation_home`;
- GUI всегда стартует в Home, существующая история мигрируется в Home; канонические slug-имена исключают дубли контекстов;
- `conversation_delete_all` детерминированно удаляет все сохранённые беседы и открывает пустую Home;
- `walterd` содержит пул Agent по именам: независимые msgs/history/cancel, параллельное выполнение и переключение view без остановки задач;
- UI events имеют scope беседы, потоки не смешиваются; Stop адресован конкретной беседе; snapshots сохраняются после каждого запуска;
- активный заголовок шага плавно мигает opacity 1↔0.35 до завершения, таймер останавливается в Done/Drop;
- parallel contract: ParallelA/ParallelB с независимыми scope, Home switch во время задач и отдельный Cancel; GUI link/Home/pulse screenshots; 131 тест;
- core-only релиз, tools-пакет не менялся.

v0.18.0 — безопасный перенос DSH:

- `dsh_list` обнаруживает `session.v4.jsonl.zstd`, ищет по title/id/cwd с нормализацией пробелов/дефисов, по умолчанию скрывает subagents;
- `dsh_read` читает только настоящие user (`source.kind=user`) и видимый assistant text; runtime/skill/time context, reasoning, system/developer, tool calls/results и relay исключены;
- `dsh_import` детерминированно сохраняет полную UI history, artifact index и безопасный continuation context в конкретную беседу, ничего из импорта не выполняет; существующая цель не перезаписывается без `replace:true`;
- `conversation_rename` — настоящее rename без копии, сохраняет created_at/payload; `conversation_delete` удаляет только выбранный файл и корректно деактивирует текущую;
- sync tools получили внешний timeout/cancel: зависший импорт больше не держит Agent mutex бессрочно;
- живой contract System Management/Run: 57 сообщений + 10 artifacts, успешное продолжение модели, rename и delete; 127 тестов;
- core-only релиз, tools-пакет не менялся. См. DSH-IMPORT.md.

v0.17.2:

- `BrowserPanel::open_new` выходит из `file://`/PDF preview в browser mode и очищает document header/current_path;
- уже открытая HTTP(S)-страница по-прежнему не перезаписывается;
- GUI contract PDF → close → Browser: отображается Google без старого пути; 3 новых unit-теста, всего 116;
- core-only релиз, tools-пакет не менялся.

v0.17.1:

- восстановленная история после первого layout автоматически прокручивается к последнему сообщению;
- перед open/close правой панели сохраняется `Adjustment` чата и восстанавливается после перестроения `Paned`;
- если пользователь был внизу, остаётся внизу; при чтении середины сохраняется прежняя позиция;
- GUI contract: startup `13751/13751`, после close `13751/13751`; tools-пакет не менялся.

v0.17.0 — модульное ядро и backend:

- `walter-linux` содержит GTK UI, agent runtime, базовые инструменты и Unix-socket клиент;
- `walterd` работает как systemd user service без открытого окна, владеет агентом, планировщиком, persistent event queue и supervisor внешних процессов;
- `walter-linux-tools` — отдельный пакет официальных executable-инструментов: mail, Telegram, Loop, MAX, calendar, Yandex/Google disks;
- внешние инструменты регистрируются JSON-манифестами и вызываются через protocol v1 JSON stdin/stdout; язык реализации не ограничен;
- chat-управление: `tool_add`, `tool_remove`, `tool_list`, `tool_enable`, `tool_disable`, `tool_reload`, `tool_doctor`; отдельного management CLI нет;
- модельный промпт пересобирается с внешними действиями динамически; скрытые `*_poll`/`*_watch` модели не показываются;
- входящие внешние события проходят core filters/notify, а при закрытом GUI сохраняются в `event-queue.json` и доставляются при следующем подключении;
- Unix socket: `$XDG_RUNTIME_DIR/walter/backend.sock`; service: `systemctl --user status walterd`;
- пользовательские manifests: `~/.local/share/walter/tools.d`; системные: `/usr/lib/walter/tools.d`;
- contract-тесты: external add/list/execute/remove, dynamic prompt, daemon Ping/Run, очередь события при закрытом GUI.

v0.16.7:

- шеврон шага уменьшен до компактных 7–8px по высоте; Pango-привязка вершины к центру букв сохранена;
- заменяет неустановленную 0.16.6; тесты 90/90, увеличенная GUI-проверка.

v0.16.6:

- стрелка шага позиционируется по реальным Pango ink extents и translate_coordinates, без ручного угадывания сдвига;
- вершина совпадает с центром видимых букв, нижний край — с фактическим низом букв;
- заменяет неустановленную 0.16.5; тесты 90/90, увеличенная GUI-проверка.

v0.16.5:

- стрелка шага оптически привязана к строке текста: вершина на середине букв, нижний край — на нижней линии букв;
- проверено увеличенным GUI-скриншотом; тесты 90/90.

v0.16.4:

- GtkExpander заменён собственным заголовком шага: cairo-стрелка и текст вертикально отцентрированы в одном контейнере;
- спиннеры шагов полностью удалены;
- раскрытие reasoning по клику сохранено, стрелка меняет направление;
- тесты 90/90, GUI-проверка заголовка шага.

v0.16.3:

- Stop и Send используют cairo-иконки с явной геометрией: квадрат по центру, короткая толстая стрелка;
- текст Save отцентрирован по обеим осям;
- кнопки терминала и браузера прижаты к правому краю главного HeaderBar без резерва native window buttons;
- стрелка раскрытия шага поднята к линии заголовка;
- тесты 90/90, GUI-проверки Send/Stop/Save и активного шага.

v0.16.2:

- Save прижата к правому верхнему углу с равными отступами и закрывает окно после успешного сохранения; ошибки оставляют окно открытым;
- иконка повтора перенесена влево от пользовательского бабла;
- настройки используют внутренний HeaderBar с WindowHandle и отдельный cairo-overlay rounded-рамки: непрерывная линия и дуги видны в active/backdrop;
- тесты 90/90, автоматическая проверка save-and-close и увеличенная проверка углов.

v0.16.1:

- история выводится полностью и группируется по дням; убраны лимиты 60 отображаемых и 2000 хранимых записей; исходные дата/время сохраняются;
- вопросы и ответы показывают полную дату и время; старые ответы форматируются как обычные markdown-ответы;
- GTK symbolic-иконки повтора/копирования, DSH-шрифты и размеры, спиннер у активных шагов;
- Stop отцентрирован, Send увеличен и усилен;
- DeepSeek Search получил отдельный ключ с fallback на общий API-ключ;
- Save выровнена в правом углу с равными отступами; Yandex/DeepSeek разведены по вертикали;
- рамка и скругления настроек сохраняются в backdrop через прозрачный GtkWindow и рамку CSD-элементов;
- тесты 90/90, GUI-проверки активного и backdrop-окна.

v0.16.0:

- у запроса — иконка повтора именно этого запроса; у ответа — иконка копирования; время сохранено;
- шаги модели и размышления свёрнуты с текущим действием; финальный ответ сразу выводится форматированным markdown с код-блоками;
- документы и PDF имеют верхние иконки закрытия панели и открытия в назначенной программе;
- настройки: URL + ключ + селектор модели; Yandex/DeepSeek поиск без подсказок; две команды визуальных инструментов; ассоциации файлов редактируются строками без JSON;
- поиск выполняется сразу через Yandex, DeepSeek Search и DuckDuckGo с объединением URL и честным списком недоступных источников;
- системный промпт собирается секциями: идентичность, динамическое Linux-окружение, AGENTS.md, правила программирования/проверки, инструменты, навыки, память и JSON-схема;
- команда терминала поддерживает и shell напрямую, и полную строку вроде `alacritty -e /bin/fish` без вложенного GUI-эмулятора;
- тесты 89/89, живые проверки модели и поиска.

v0.15.1:

- правая панель гарантированно закрыта при обычном запуске: Revealer не присоединён к Paned до первого явного открытия;
- после анимации закрытия панель отсоединяется от Paned, поэтому не появляется при ресайзе или новом старте;
- исправлены семантика GTK Revealer, потоковый вывод и привязка повтора к исходному запросу.

v0.15.0:

- убрана левая навигационная колонка — настройки снова в левом верхнем углу заголовка; справа кнопки терминала и браузера;
- убраны раздел и кнопка «Документы»: клик по файлу в чате открывает его в правой панели (вместо текущего содержимого);
- браузер — голый WebKitGTK без верхней панели и навигации: ссылки из чата и запросы модели (`browser_open`) открывают страницы прямо в правой панели;
- правая панель выезжает анимированно (SlideLeft, 220 мс) и делит окно пополам;
- шаги ответа как в DSH: в чате появляются раскрываемые шаги с размышлениями модели, финальный ответ — markdown с код-блоками; убраны «Думаю…», бабл «выполняю команду» и JSON-мусор из потока;
- кнопки «↻ Повторить» и «⧉ Копировать» у ответа; дата/время у запросов и шагов;
- круглая кнопка отправки крупнее, стрелка жирнее;
- механизм подтверждений полностью удалён: shell, запись файлов, отправка выполняются сразу;
- настройки сокращены до четырёх разделов: Модель, Поиск (Yandex + DeepSeek Search API), Визуальные инструменты (команда браузера; терминал одной строкой — программа + оболочка), Просмотр файлов (ассоциации по расширениям + текстовый редактор по умолчанию, например `alacritty -e micro %f`);
- интеграции (почта, Telegram, Loop, MAX, диски, календарь, оповещения и фон, фоновые задачи, фильтры событий) настраиваются через чат: `config_get`/`config_set` и конструктор навыков (`skill_add`/`skill_list`/`skill_edit`/`skill_remove`) — навыки описываются промптом и реализуются моделью;
- поиск: Yandex Search API → DeepSeek Search API (`web_search_20250305`, Anthropic-совместимый, ключ — от модели) → Bing → DDG → Википедия;
- тесты 51/51.

v0.14.0:

- браузер: назад/вперёд/обновить, адресная строка и открытие URL через штатную историю WebKit;
- PDF открываются во встроенном браузере; Office — встроенный текст и настраиваемый запуск R7 Office отдельным окном (`pdf_viewer_mode`, `office_viewer_command`);
- DSH-подобная левая колонка (новая сессия, инструменты, настройки) без дерева бесед;
- исправлен пользовательский бабл: generic CSS override больше не перебивает #EDF3FE; bold и ссылки совместимы;
- WebKit переводит страницу в light color-scheme после загрузки;
- графические проверки grim + чтение скриншотов: браузер, PDF, баблы и R7 Office; тесты 49/49;
- дизайн перенесён с фактического CSS DeepSeek Harness: палитра (фон #fff, чернила #0F1115, вторичный #61666B, третичный #81858C, синий #4176E6), радиусы 4/8/12/16/20/28, волосяные рамки rgba(0,0,0,.1), шрифт кода SF Mono/JetBrains Mono;
- сообщения — настоящие баблы: пользовательские с заливкой #EDF3FE и радиусом 20px, ответы модели без фона, статусы третичным текстом; ссылки кликабельны в баблах;
- композер-карточка 28px с мягкой тенью, круглая синяя кнопка отправки 32px; заголовок, правая панель и настройки приведены к тем же токенам;
- сборочный процесс больше не использует `makepkg --clean` (он удалял исходники из src/); версия пакета теперь безопасна;
- исправлено зависание bash-сценария: синхронные инструменты исполняются на отдельном потоке, вложенный Tokio runtime больше не паникует;
- panic в worker теперь перехватывается и показывается в чате вместо молчаливого зависания;
- новые автотесты: bash end-to-end, async runtime, SSE reasoning/content, Stop на зависшем HTTP, поток UI; всего 49 тестов;
- split-view как в DeepSeek Harness: слева чат, справа визуальные инструменты — Terminal, Browser, Document;
- браузер — встроенный WebKitGTK с живой страницей и классической навигацией; Chromium CDP остаётся для CLI `--render`;
- терминал: встроенный shell с сохранением cwd и таймаутом + настраиваемый Alacritty (`terminal_external_command`);
- документы по клику на путь в чате: PDF (страницы + текст), DOCX/XLSX/PPTX, TXT/code, изображения и видео;
- URL и локальные файлы в сообщениях стали кликабельными;
- поток ответа/действий модели и отдельный `reasoning_content`; Stop прерывает сетевое ожидание и следующий шаг, shell ограничен 60 с, модель — 180 с;
- именованные беседы по команде: conversation_save/list/load/new с полной историей и контекстом, без дерева чатов;
- заметная тёмная иконка настроек слева;
- светлый чат в стиле мобильного Walter: белый фон, мягкие пилюли, синяя карточка пользователя, круглая чёрная кнопка отправки;
- настройки открываются кнопкой слева и живут в отдельном окне: модель, поиск, визуальные инструменты, просмотр файлов;
- статус в заголовке убран; «Думаю…»/инструменты видны над полем ввода;
- системные оповещения управляются из настроек и работают независимо от ключа модели;
- чат-окно GTK4 на Wayland/niri;
- цикл «запрос → действие → ДАННЫЕ → chat» с выбором инструментов моделью (до 100 шагов);
- стриминг DeepSeek (`deepseek-chat`);
- подтверждения удалены: shell, запись файлов и отправки выполняются сразу;
- память и история с поиском;
- документы: docx/xlsx/pptx (разбор zip+XML), pdf (poppler `pdftotext`), секции больших документов (`doc_sections`) и структурное сравнение версий (`doc_diff`);
- OCR: распознавание изображений tesseract (rus+eng, traineddata скачиваются сами), инструмент `ocr_image` и автоматический маршрут в `file_read`;
- календарь: разбор ICS (RFC 5545), `calendar_read`/`calendar_agenda`, CalDAV `calendar_sync` с кешем и basic auth;
- почта: IMAP (`mail_list`/`mail_read`, MIME multipart, base64-заголовки) и SMTP `mail_send`; учётки в `mail_accounts`;
- Telegram: полный MTProto-клиент (grammers) — `tg_list`/`tg_read`/`tg_send`, фоновый приём новых сообщений в чат с фильтрами и оповещениями; вход через `walter-linux --tg-login`;
- Loop: REST v4 (Mattermost-совместимый) — `loop_list`/`loop_read`/`loop_send`, фоновый опрос каналов;
- MAX: Bot API (`platform-api2.max.ru`) — `max_list`/`max_read`/`max_send`, long-poll `/updates` в фоне;
- фоновые процессы: планировщик задач (`schedule_add/list/remove/run`, интервал или ежедневно), опрос почты/Loop/MAX с оповещениями через DBus и событиями в чат;
- фильтры входящих событий: правила show/hide с локальной char n-gram классификацией (`event_filter`), скрытое — в журнале;
- облачные диски: Yandex Disk (`disk_list`/`disk_read`/`disk_write`/`disk_public`) и Google Drive (список/скачивание/загрузка);
- веб-поиск: Yandex Search API (если задан ключ) → Bing → DDG lite → Википедия; `fetch_url`;
- CLI-режим проверки инструментов: `walter-linux --tool '{"action":"..."}'`;
- русский интерфейс и промпты.

Инструменты: `shell_run`, `file_read`, `file_write`, `file_list`, `browser_open`, `doc_sections`, `doc_diff`, `ocr_image`, `web_search`, `fetch_url`, `skill_add`, `skill_list`, `skill_edit`, `skill_remove`, `config_get`, `config_set`, `calendar_read`, `calendar_agenda`, `calendar_sync`, `mail_list`, `mail_read`, `mail_send`, `tg_list`, `tg_read`, `tg_send`, `loop_list`, `loop_read`, `loop_send`, `max_list`, `max_read`, `max_send`, `schedule_add`, `schedule_list`, `schedule_remove`, `schedule_run`, `event_filter`, `disk_list`, `disk_read`, `disk_write`, `disk_public`, `memory`, `remember`, `forget`, `search_history`, `read_system_prompt`.

## Сборка и запуск

```bash
cargo build --release
./target/release/walter-linux
```

Зависимости сборки: GTK4, poppler (`pdftotext` — нужен только для чтения PDF в рантайме), tesseract + leptonica (для OCR; на этой машине собраны в `~/.local` из исходников, `PKG_CONFIG_PATH=~/.local/lib/pkgconfig`).

## Arch / CachyOS: пакет и установка

Каждый билд можно собрать и сразу установить одной командой:

```bash
./build-arch.sh
```

Скрипт прогоняет тесты, синхронизирует `pkgver` с `Cargo.toml`, ставит зависимости, собирает `dist/walter-linux-VERSION-1-x86_64.pkg.tar.zst` и устанавливает его через pacman. Для только пакета:

```bash
./build-arch.sh --no-install
```

В систему устанавливаются:

- `/usr/bin/walter-linux`;
- `/usr/share/applications/dev.walter.app.desktop` — пункт **Walter** в меню Noctalia/других лончерах;
- иконка `dev.walter.app` в hicolor;
- документация в `/usr/share/doc/walter-linux/`.

Зависимости (Chromium, Tesseract, Poppler, GTK4, GStreamer и др.) ставятся через pacman, локальные сборки из `~/.local` не нужны.

## OCR

- `file_read` картинки или `ocr_image` — распознавание tesseract (по умолчанию `rus+eng`);
- traineddata скачиваются автоматически в `~/.local/share/walter/tessdata/` при первом использовании;
- на других машинах: `sudo pacman -S tesseract tesseract-data-rus tesseract-data-eng leptonica` (Arch) или аналог дистрибутива.

Все настройки — в отдельном окне по кнопке слева вверху. Хранятся в `~/.config/walter/config.json`. В окне четыре раздела: Модель, Поиск, Визуальные инструменты, Просмотр файлов; интеграции — через чат (см. «Навыки и интеграции»).

## Визуальные инструменты

Кнопки справа в заголовке открывают/закрывают правую панель (выезжает анимацией и делит окно пополам):

- **Терминал** — настоящий VTE/PTY-эмулятор; команда настраивается одной строкой `terminal_command` (программа + оболочка, например `alacritty -e bash` или `fish`);
- **Браузер** — голый встроенный WebKitGTK без тулбара и навигации; страницы открываются ссылками из чата и инструментом `browser_open`; Chromium (CDP) остаётся только для CLI-рендера `--render`;
- **Файл** — клик по файлу в чате открывает его в правой панели: PDF — во встроенном браузере, Office — текст + кнопка «Открыть в программе», текст/код/изображения/видео — встроенный просмотр; для остальных типов — ассоциация из настроек или текстовый редактор по умолчанию.

Проверка: `--render https://example.com /tmp/page.png`, `--open-url https://example.com`, `--open-doc /path/file.pdf`, `--open-terminal`.

## Именованные беседы

Без визуального дерева. Команды модели: «сохрани беседу как работа», «покажи беседы», «переключись на работу», «начни новую беседу». Сохраняются сообщения, контекст модели и история в `~/.local/share/walter/conversations/`.

## Календарь

- `calendar_paths` — список путей к .ics или папкам с .ics (например, экспорт из Google/Yandex Календаря);
- `caldav_url`/`caldav_user`/`caldav_pass` — удалённый CalDAV; `calendar_sync` тянет события и кеширует в `~/.local/share/walter/caldav-cache.ics`.

```json
{"calendar_paths": ["/home/user/Calendar/"], "caldav_url": "https://dav.yandex.ru/calendars/user@example/", "caldav_user": "user", "caldav_pass": "pass"}
```

## Почта

Учётки — `mail_accounts` в конфиге (IMAP + SMTP):

```json
{"mail_accounts": [{"label": "Яндекс", "imap_host": "imap.yandex.ru", "imap_port": 993, "smtp_host": "smtp.yandex.ru", "smtp_port": 465, "user": "user", "pass": "app-password"}]}
```

- «прочитай почту» — последние 20 писем INBOX;
- «покажи письмо 123» — полное письмо с MIME-разбором;
- «напиши письмо …» — отправка сразу, без подтверждения.

## Фоновые задачи и оповещения

- «каждый час делай сводку новостей» — `schedule_add`; воркер проверяет каждые 30 с, результат приходит в чат и системным оповещением;
- опрос почты — `watch_mail_minutes` (по умолчанию 5): новые письма появляются в чате и в оповещениях;
- `notifications_enabled` — системные оповещения DBus, по умолчанию включены; входящие события работают и без ключа модели;
- Telegram-подключение после сохранения ключей поднимается автоматически, без перезапуска;
- «не показывай от Яндекса кредиты и страховки» — `event_filter`; скрытое остаётся в журнале («покажи, что фильтр скрыл»).

## Облачные диски

- Yandex Disk: `yandex_disk_token` (OAuth-токен приложения Яндекса) — «покажи файлы на диске», «скачай отчёт», «загрузи файл на диск», публичные ссылки;
- Google Drive: `google_drive_token` (OAuth-токен) — список последних, скачивание по id (Google Docs экспортируются как текст), загрузка;
- скачанное попадает в `~/.local/share/walter/downloads/`.

## Навыки и интеграции через чат

Подтверждений в десктопной версии нет: действия выполняются сразу. Интеграции настраиваются голосом/текстом в чате:

- **Конструктор навыков:** «создай навык …» → `skill_add` (имя + промпт, описывающий, когда применять навык и как реализовывать его имеющимися инструментами); `skill_list` / `skill_edit` / `skill_remove`. Навыки попадают в системный промпт со следующего шага.
- **Настройки интеграций:** «настрой почту/телеграм/календарь…» → `config_set` (ключи: `mail_accounts`, `tg_api_id`, `tg_api_hash`, `loop_server_url`, `loop_token`, `max_token`, `yandex_disk_token`, `google_drive_token`, `calendar_paths`, `caldav_url`, `caldav_user`, `caldav_pass`, `watch_mail_minutes`, `notifications_enabled`); `config_get` показывает, что настроено (токены/пароли не печатаются).

## Telegram

- полный MTProto-клиент (grammers): чтение диалогов и сообщений, отправка;
- настройка: `tg_api_id`/`tg_api_hash` в конфиге (получить на https://my.telegram.org → API development tools);
- вход: `walter-linux --tg-login` (телефон → код → при необходимости 2FA), сессия в `~/.local/share/walter/telegram.session`;
- новые входящие приходят в чат и в оповещения, проходят через `event_filter`.

## Loop и MAX

- Loop: `loop_server_url` + `loop_token` (REST v4, Mattermost-совместимый; токен — в настройках профиля Loop);
- MAX: `max_token` — токен бота из кабинета MAX (Чат-боты → Настройки); бот должен быть добавлен в нужные чаты; домен `platform-api2.max.ru` использует сертификат Минцифры — при ошибке TLS добавь корневой сертификат Минцифры в системное хранилище доверия;
- новые сообщения из Loop и MAX приходят в чат и оповещения через фоновые опросы (`loop_last_ts`/`max_offset` хранятся в конфиге).

## Поиск в интернете

- `yandex_key`/`yandex_url` в `~/.config/walter/config.json` — ключ Yandex Search API (folderid/URL как в консоли Yandex); самый надёжный источник из России.
- Без ключа: Bing → DuckDuckGo lite → Википедия (деградирует до энциклопедических запросов).

## CLI-проверка инструментов

```bash
./target/release/walter-linux --settings
./target/release/walter-linux --agent "создай и запусти /tmp/test.sh"
./target/release/walter-linux --render https://example.com /tmp/walter-page.png
./target/release/walter-linux --tool '{"action":"shell_run","query":"df -h"}'
./target/release/walter-linux --tool '{"action":"doc_diff","query":"{\"oldPath\":\"a.docx\",\"newPath\":\"b.docx\"}"}'
```

## Данные

- история — `~/.local/share/walter/history.json`;
- память — `~/.local/share/walter/memory.json`.

## Архитектура

- `main.rs` — GTK4 UI, канал событий в главный поток;
- `agent.rs` — цикл модели с инструментами;
- `chat_ui.rs` — шаги ответа с размышлениями в стиле DSH;
- `prompt.rs` — секционный системный промпт и динамическое Linux-окружение;
- `skills.rs` — конструктор навыков (промпт-описания, реализуются моделью);
- `ui_event.rs` — запросы из инструментов в UI (например, `browser_open`).
- `deepseek.rs` — стриминг и нестрим DeepSeek API.
- `tools.rs` — инструменты и реестр описаний; shell с таймаутом и allowlist безопасных команд.
- `schema.rs` — JSON-схема действия с ремонтом битого вывода.
- `history.rs`, `memory.rs`, `config.rs` — хранение.

## Дорожная карта

Scope владельца выполнен, Arch-пакет (PKGBUILD + `build-arch.sh`) готов. Дальше — по необходимости: системный демон (systemd), авто-старт, AppImage для других дистрибутивов, отладка живых подключений с реальными токенами.
