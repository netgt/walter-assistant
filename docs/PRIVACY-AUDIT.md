# Privacy audit перед публикацией

В публичный репозиторий и GitHub Releases не попадают реальные username, email, имена, телефоны,
адреса, координаты, ключи и содержимое устройства. Публичные примеры используют `@recipient`,
`test@example.com` и формулировку «заданный получатель».

## Локально

```bash
python3 tools/privacy_audit.py --all
python3 tools/privacy_audit.py --staged
python3 tools/privacy_audit.py --history-messages
python3 tools/privacy_audit.py --release-file /path/to/release-body.md
```

Личный denylist хранится вне git: `~/.config/walter/privacy-denylist`, один литерал на строку.
Скрипт никогда не печатает найденное личное значение, только файл/строку и категорию.

`.git/hooks/pre-commit` запускает проверку staged diff. Перед GitHub Release текст сначала
сохраняется в файл и проверяется `--release-file`; затем публикуется только проверенный текст.

## CI

`.github/workflows/privacy.yml` запускает `privacy_audit.py --all` на каждый push в main и PR.
Если проверка падает, публикацию нужно остановить и заменить личные данные нейтральными placeholders.
