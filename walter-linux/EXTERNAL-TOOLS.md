# Внешние инструменты Walter

Внешний инструмент — обычная исполняемая программа на любом языке. Ядро не компилируется при его добавлении.

## Управление через чат

Можно написать обычной фразой («добавь инструмент из /path/tool.json») либо попросить конкретное действие:

- `tool_add` — `query`: путь к manifest;
- `tool_list` — список;
- `tool_remove` — `query`: имя;
- `tool_enable` / `tool_disable` — `query`: имя;
- `tool_reload` — перечитать manifests;
- `tool_doctor` — проверить executable/protocol без запуска кода.

Регистрация не исполняет программу. Удаление system-инструмента не удаляет root-owned файлы: оно отключает его для пользователя.

## Manifest

```json
{
  "name": "example",
  "version": "1.0.0",
  "protocol": "1",
  "executable": "/absolute/path/to/program",
  "description": "Описание для модели",
  "actions": [
    {
      "name": "example_echo",
      "description": "Возвращает текст",
      "usage": "query — строка",
      "timeout_secs": 30
    }
  ]
}
```

Имя действия должно быть уникальным и не пересекаться с core. User manifest в `~/.local/share/walter/tools.d` имеет приоритет над system manifest с тем же именем.

## Вызов

На stdin программа получает один JSON:

```json
{
  "protocol": "1",
  "request_id": "…",
  "action": "example_echo",
  "args": {"query": "текст", "path": "", "new": "", "title": ""},
  "cwd": "/home/user"
}
```

В stdout нужно вернуть один JSON:

```json
{"request_id":"…","ok":true,"data":"результат","error":null}
```

`data` может быть строкой, числом, массивом или объектом. Для инструментов с визуальными карточками объект может разделить текст модели и UI payload:

```json
{
  "text": "Текстовый результат для модели",
  "ui": {"kind": "mail_cards", "items": []}
}
```

Поддерживаемые kind: `mail_cards` и `calendar_cards`. Daemon передаёт items в GTK и сохраняет их в истории беседы; модель получает только `text`. Поля карточек соответствуют публичным `MailCardData`/`CalendarCardData` в `src/ui_event.rs`.

Ошибка:

```json
{"request_id":"…","ok":false,"data":null,"error":"понятное сообщение"}
```

Не печатайте в stdout ничего кроме ответа. stdout ограничен 2 МиБ, stderr — 20 КиБ. Таймаут задаётся в manifest.

## Фоновые события

Poll-инструмент получает скрытое действие и возвращает массив:

```json
[{"source":"example","text":"Входящее событие"}]
```

Manifest:

```json
"background":{"enabled":true,"interval_secs":60,"action":"example_poll","mode":"poll"}
```

Для долгоживущего watcher используется `mode":"stream"`; daemon запускает executable с `--watch` и читает JSON Lines:

```json
{"protocol":"1","tool":"example","source":"example","text":"Событие","at":1730000000000}
```

События проходят core-фильтры и оповещения. Если GTK закрыт, daemon сохраняет их в persistent queue.

## Пакеты

- `walter-linux`: ядро, UI и `walterd`.
- `walter-linux-tools`: официальные mail/Telegram/Loop/MAX Web/calendar/Yandex Disk/Google Drive (rclone).
- `walter-linux-cli`: опциональный клиент `wltr` с общей историей `walterd`.

Backend:

```bash
systemctl --user enable --now walterd.service
systemctl --user status walterd
```
