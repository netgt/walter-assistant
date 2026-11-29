# Глубокие действия capabilities — реализация и автодобавление

Статус: реализовано в коде. Документ переработан по решению владельца: **в новый каталог входят только приложения с параметризованными URI и открытым форматом**. Root-only, FAIL, callback-схемы и необратимые финансовые операции в `deep-actions.json` не включаются.

Root-only остаётся доступным в старом `open_app`/обычных capabilities, но не считается глубоким действием.

## 1. Curated-каталог

Файл: `app/src/main/assets/deep-actions.json`.

Сейчас: **26 действий, 34 цели, 24 приложения**. Из них 11 целей имеют `risk=CONFIRM`; 23 OPEN-цели проверены на IQOO и имеют `verified=true`.

| Область | Приложения | Примеры действий |
|---|---|---|
| Карты | Яндекс Карты, Google Maps | `maps.search`, `maps.point`, `maps.route` |
| Магазины | OZON, Авито | `shop.product`, `shop.search` |
| Видео | YouTube, VK Видео | `video.watch`, `video.search` |
| Музыка | Яндекс Музыка | `music.track`, `music.search` |
| Telegram | Telegram | `telegram.open`, `telegram.post`, `telegram.draft` |
| Соцсети | MAX, Tumblr | `max.open`, `social.blog`, `social.post` |
| Магазины приложений | Google Play, AppGallery | `store.details`, `store.search`, `store.huawei` |
| Браузеры | Яндекс Браузер, Chrome | `browser.search` |
| Почта/связь | Gmail, Яндекс Почта, Сообщения, Контакты | `mail.compose`, `sms.compose`, `phone.dial` |
| Такси | Яндекс Go | `taxi.order` (экран заказа, не автономный заказ) |
| VPN/DNS | OpenVPN Connect, AdGuard Mini | `network.openvpn_import`, `network.adguard_dns` |
| OTP | Google Authenticator, Яндекс Ключ | `security.otp_import` |
| Meshtastic | Meshtastic | `mesh.channel_import` |

Форматы основаны на открытой документации: [Яндекс Карты](https://www.yandex.ru/dev/yandex-apps-launch-maps/doc/ru), [Telegram](https://core.telegram.org/api/links), [OZON](https://dev.ozon.ru/community/937-Poluchenie-ssylki-na-tovar), [Яндекс Go](https://www.yandex.ru/support/taxi-distr/ru/api/deeplinks), [MAX](https://dev.max.ru/help/deeplinks), [Tumblr](https://github.com/TumblrArchive/TumblrLaunchSample), [AppGallery](https://developer.huawei.com/consumer/cn/doc/AppGallery-connect-Guides/agdlink-getlink-manual-0000001117762114), [OpenVPN](https://openvpn.net/as-docs/v3/token-url/).

## 2. Модель данных

`CapabilityTarget` расширен обратносовместимо:

```kotlin
data class CapabilityTarget(
    val packageName: String = "",
    val label: String? = null,
    val deepLink: String? = null,       // старый статический формат
    val uriTemplate: String? = null,    // например yandexmaps://...?text={query}
    val params: List<CapabilityParam> = emptyList(),
    val risk: CapabilityRisk = OPEN,
    val verified: Boolean = false,
    val source: String = "builtin"
)

data class CapabilityParam(
    val name: String,
    val required: Boolean = true,
    val encode: Boolean = true,
    val default: String? = null
)
```

`CapabilityRouter.renderUri` подставляет только объявленные параметры, URL-encodes значения и не возвращает URI, если остался любой `{placeholder}`.

Риски:
- `OPEN` — поиск/карточка/точка/просмотр; запуск без подтверждения.
- `CONFIRM` — черновик, импорт конфигурации/ключа, экран заказа; требуется `ask_confirm` и одноразовый `ActionConfirmation`.
- `IRREVERSIBLE` — в curated-каталоге отсутствует; роутер для него всегда делает безопасный fallback на главный экран.

Только `verified=true` разрешает deep link. Непроверенный кандидат возвращает `MainApp`.

## 3. Вызов из чата

Обычное открытие продолжает работать:

```text
open_capability("счётчик калорий")
```

Глубокое действие:

```json
{
  "action": "open_capability",
  "query": "{\"capability\":\"maps.search\",\"params\":{\"query\":\"Красная площадь\"}}"
}
```

Если обязательных данных нет, роутер возвращает `NeedsParams` со списком полей. Модель должна запросить их или получить через существующий инструмент (например geocode), а не выдумывать.

Для `CONFIRM` первый вызов создаёт payload-bound pending, затем модель вызывает `ask_confirm`; после текстового «подтверди» повторяет вызов с `confirmed=true`. Повтор/другой URI требует нового подтверждения.

## 4. Автоматическое добавление нового приложения

### Источники

1. `WalterApp` регистрирует runtime `CapabilityPackageReceiver` для `PACKAGE_ADDED`, `PACKAGE_REPLACED`, `PACKAGE_REMOVED`.
2. При запуске MainActivity выполняется полный `CapabilityDiscovery.syncInstalled` — покрывает приложения, установленные, пока процесс Walter был выгружен.
3. Команда `capability_scan` повторяет сканирование вручную.

Manifest-only `PACKAGE_ADDED` не используется: для stopped apps на Android 8+ он ненадёжен.

### Как определяется обработчик

Для каждого curated-шаблона строится безопасный sample URI. Затем `PackageManager.queryIntentActivities` проверяет реальные обработчики:

- custom scheme — результат query сам подтверждает обработчик;
- HTTP/HTTPS — у `ResolveInfo.filter` должен быть объявлен **конкретный host**, поэтому generic-браузер не добавляется ко всем действиям;
- callback-схемы и шаблоны без параметров отбрасываются;
- неизвестные параметры не генерируются.

Новый обработчик сохраняется в `files/discovered-capabilities.json`:

```text
source=discovered
verified=false
```

При удалении приложения его discovered-цели удаляются автоматически.

## 5. Верификация

`capability_verify` выполняется **только по явной просьбе пользователя**:

```json
{
  "capability": "telegram.open",
  "package": "com.example.handler",
  "params": {"username": "example"}
}
```

Приложение запускает конкретный URI в выбранном пакете. При успешном `startActivity` цель получает `verified=true`, `source=verified`. Это ручная проверка запуска, а не утверждение о прохождении всего внутреннего сценария приложения.

Для `CONFIRM` дополнительно требуется текстовое подтверждение.

Встроенные curated-цели изначально `verified=false`, пока соответствующий URI не проверен на устройстве. Это не мешает обычному открытию приложения. После проверки на IQOO 23 OPEN-цели отмечены `verified=true`; 11 CONFIRM-целей остаются `verified=false` до отдельной проверки.

## 6. Слияние каталогов

`CapabilityStore.loadCatalog` объединяет:

1. `assets/capabilities.json` — старые возможности;
2. `assets/deep-actions.json` — curated глубокие действия;
3. `files/discovered-capabilities.json` — обнаруженные/проверенные цели.

При одинаковых package+URI verified-override имеет приоритет над непроверенным вариантом.

## 7. Проверки реализации

JVM-тесты:
- рендеринг и URL-encoding;
- обязательные и optional/default параметры;
- запрет частично заполненных URI;
- unverified/IRREVERSIBLE fallback;
- verified merge;
- отсев root-only/callback;
- все curated-шаблоны имеют безопасные sample values.

E2E на эмуляторе с временным тестовым APK (не входит в релиз):
- установка `tg://resolve` handler → автоматически добавлены 3 discovered-кандидата;
- `capability_verify` для OPEN → `verified=true`;
- `open_capability` с `username=verified-user` → открыт `tg://resolve?domain=verified-user`;
- `capability_verify` для CONFIRM → до «подтверди» не запускается, после — запускается;
- удаление handler → все его discovered-цели удалены;
- generic HTTPS-браузеры не добавлены.

## 8. Проверка curated URI на IQOO

Все 23 OPEN-цели запущены на реальном IQOO и проверены по фактически открывшемуся пакету:

- Яндекс Карты: поиск, точка, маршрут; Google Maps: аналогично;
- OZON: товар/поиск; Авито: поиск;
- YouTube: видео/поиск; VK Видео: видео;
- Яндекс Музыка: трек/поиск;
- Telegram: чат и пост;
- MAX, Play details/search, AppGallery, оба браузера;
- Tumblr: HTTPS app link `https://www.tumblr.com/{blogName}`.

Устаревший `tumblr://x-callback-url/...` на установленной версии не поддерживается и удалён; `social.post` исключён как недоказанный.

11 CONFIRM-целей (черновики/импорты/экран заказа) остаются `verified=false` до отдельной проверки и не запускаются автоматически.
