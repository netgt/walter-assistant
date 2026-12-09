# Поиск

Walter вызывает **все настроенные провайдеры** для каждого `web_search`. Ошибка одного не отменяет остальные. URL дедуплицируются, но источники объединяются, поэтому видно ответ каждого провайдера. В начале отчёта перечисляются только фактические source labels текущего вызова. Если модель добавляет markdown-раздел провайдера вне этих ДАННЫХ, Walter автоматически отправляет ответ на коррекцию; это общая проверка без hardcoded-исключений.

## Yandex Cloud Search API v2

Старый `https://yandex.ru/search/xml` больше не принимает запросы и автоматически мигрируется на:

```text
https://searchapi.api.cloud.yandex.net/v2/web/search
```

Запрос выполняется POST с `Authorization: Api-Key`. Ответ `rawData` декодируется из Base64 XML; `passage` используется как snippet.

## DeepSeek Basic

Прямой Search API без model turn:

```text
POST /v1/tools/search
```

Тело запроса:

```json
{"query":"...","count":10,"need_content":false}
```

Настройки отдельные: `deepseek_basic_url`, `deepseek_basic_key`, `deepseek_basic_count`. Если Basic key пуст, используется Advanced/общий ключ.

## DeepSeek Advanced

Anthropic native `web_search_20250305` через model turn:

```text
https://api.deepseek.com/anthropic/v1/messages
```

Настройки отдельные: `deepseek_search_url`, `deepseek_search_key`, `deepseek_search_model`, `deepseek_search_max_uses`.

Ошибочный `/v1/tools/search/messages` автоматически мигрируется на `/anthropic/v1/messages`.

## DuckDuckGo

DDG удалён из цепочки поиска. Lite/html возвращали anti-bot challenge без result links, а Instant Answer для общих запросов мог вернуть пустой результат. Вместо неработающего provider используются Yandex, DeepSeek Basic и DeepSeek Advanced.

Ошибка одного источника не отменяет остальные. Недоступные источники явно перечисляются в отчёте.
