# Поиск

Walter объединяет результаты Yandex, DeepSeek Search и DuckDuckGo с дедупликацией URL.

## Yandex Cloud Search API v2

Старый `https://yandex.ru/search/xml` больше не принимает запросы и автоматически мигрируется на:

```text
https://searchapi.api.cloud.yandex.net/v2/web/search
```

Запрос выполняется POST с `Authorization: Api-Key`. Ответ `rawData` декодируется из Base64 XML; `passage` используется как snippet.

## DeepSeek Search

DeepSeek Search использует Anthropic-compatible endpoint:

```text
https://api.deepseek.com/anthropic/v1/messages
```

Ошибочный `/v1/tools/search/messages` автоматически мигрируется на `/anthropic/v1/messages`. Отдельный `deepseek_search_key` имеет приоритет над общим API key.

## DuckDuckGo

Сначала пробуются lite/html. Если DDG возвращает anti-bot HTML без result links, используется Instant Answer API с пометкой источника `DuckDuckGo Instant Answer`.

Ошибка одного источника не отменяет остальные. Недоступные источники явно перечисляются в отчёте.
