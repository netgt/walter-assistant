package com.example.dispatcher

/** Контекст выбранного пуша передаётся модели, но не подменяет текст пользователя. */
fun eventPromptText(raw: String, event: EventInfo?): String {
    if (event == null) return raw
    val context = buildString {
        append("Выбранное событие: ").append(event.kind).append(" / ").append(event.source)
        if (event.title.isNotBlank()) append("\nЗаголовок: ").append(event.title)
        if (event.text.isNotBlank()) append("\nТекст: ").append(event.text.take(2000))
        event.pkg?.let { append("\nПакет: ").append(it) }
    }
    return if (raw.isBlank()) context else "$raw\n\n$context"
}
