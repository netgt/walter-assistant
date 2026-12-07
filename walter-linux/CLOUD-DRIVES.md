# Облачные диски

Yandex Disk и Google Drive являются отдельными внешними инструментами Walter. Их manifests и executables не зависят друг от друга.

## Yandex Disk

Действия: `yadisk_list`, `yadisk_read`, `yadisk_write`, `yadisk_public`. Используется существующий локальный `yandex_disk_token` из настроек Walter; токен не печатается в ответах.

## Google Drive через rclone

Действия: `gdrive_setup`, `gdrive_status`, `gdrive_list`, `gdrive_read`, `gdrive_write`.

Настройка запускается из чата:

```text
Настрой Google Drive
```

Walter вызывает `rclone authorize drive`. В браузере пользователь подтверждает доступ к своему аккаунту Google. Собственный Google Cloud project не нужен, пока доступен встроенный OAuth client rclone.

OAuth result не выводится в чат, tool response, stderr или аргументы процесса. Он записывается непосредственно в `~/.config/walter/rclone.conf` с режимом 600; каталог Walter config имеет режим 700. Операции используют remote `wdrive` через `lsjson`, `cat` и `copyto`.

### Важное ограничение shared client

Согласно [официальной документации rclone](https://rclone.org/drive/), общий OAuth client выводится из эксплуатации в 2026 году. Если Google отклоняет его, `gdrive_setup` вернёт безопасную ошибку без секретов. Тогда остаются два пути:

1. Создать собственный OAuth Desktop Client в Google Cloud и передать client ID/secret через защищённую локальную настройку.
2. Использовать системный Google Online Account и GVFS/KIO без собственного Cloud project; Walter может работать с уже смонтированными файлами.

Walter не должен просить пользователя вставлять refresh token в чат или GitHub. Содержимое rclone config не является публичным fixture и не включается в пакеты.

## Soft delete бесед

`conversation_delete` и `conversation_delete_all` перемещают snapshots в `~/.local/share/walter/conversations/.trash` (режим 700), а не стирают их безвозвратно. Имя backup содержит timestamp и slug беседы.
