# Telegram WebProxyTransport — сторонний код

`TelegramWebProxyTransport` является производной реализацией от Telegram for Android:

- Источник: https://github.com/DrKLO/Telegram
- Исходный файл: `TMessagesProj/src/main/java/org/telegram/utils/proxy/WebProxyTransport.java`
- Лицензия исходника: **GNU GPL v2** — https://github.com/DrKLO/Telegram/blob/master/LICENSE

Изменения Walter: другой package/API, передача `Context` снаружи, локальные lifecycle/logging адаптеры, интеграция с TDLib через loopback MTProto endpoint. Секреты, proxy URL и содержимое сообщений не публикуются.

WebProxyTransport является экспериментальным foreground-only режимом. Наличие transport не считается подтверждением connectivity: нужны реальная TDLib история и серверно подтверждённая отправка.
