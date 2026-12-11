# Поиск в Walter для Android

Схема повторяет Walter Linux 0.29.0, но на Android выбирается **один провайдер** через «Настройки → Веб-поиск → Провайдер поиска»: `yandex`, `basic` или `advanced`. SearchEngine вызывает только его; остальные не запускаются. Поля настроек зависят от выбора. Wikipedia остаётся fallback при пустом результате.

## Yandex Cloud Search API v2

```text
POST https://searchapi.api.cloud.yandex.net/v2/web/search
Authorization: Api-Key …
```

Тело содержит `query.queryText`, `SEARCH_TYPE_RU`, `FAMILY_MODE_MODERATE`, `page=0` и `responseFormat=FORMAT_XML`. `rawData` декодируется из Base64 XML; используются `title`, `url`, `headline`/`passage`.

Старый `yandex.ru/search/xml` автоматически мигрируется на v2.

## DeepSeek Basic

Прямой Search API без model turn:

```text
POST /v1/tools/search
```

```json
{"query":"…","count":10,"need_content":false}
```

Настройки: `deepseek_basic_url`, `deepseek_basic_key`, `deepseek_basic_count`. Пустой Basic key использует Advanced/общий API key. Ответ — `results[]` с `url/title/snippet/summary`.

## DeepSeek Advanced

Anthropic native search:

```text
https://api.deepseek.com/anthropic/v1/messages
```

Тело содержит `web_search_20250305`, отдельные `model` и `max_uses`. Настройки: `deepseek_search_url`, `deepseek_search_key`, `deepseek_search_model`, `deepseek_search_max_uses`. Пустой ключ использует общий API key. Результаты извлекаются из `web_search_tool_result`, сниппеты — из citations.

Ошибочный `/v1/tools/search/messages` автоматически мигрируется на `/anthropic/v1/messages`.

## Общие правила

- Вызываются **все настроенные провайдеры**, а не первый успешный.
- Ошибки и пустые ответы перечисляются как недоступные источники.
- URL дедуплицируются, список источников сохраняется.
- DDG не вызывается.
- Википедия используется только если остальные провайдеры не дали ни одной ссылки.
- Секреты хранятся через SecurePrefs и не выводятся в логи.
