package com.example.dispatcher

/** Готовые действия для пуша, когда подходящего промпта из истории нет. */
fun defaultEventSuggestions(event: EventInfo): List<String> {
    val context = listOf(event.source, event.title, event.text)
        .filter { it.isNotBlank() }
        .joinToString(" — ")
        .take(700)
    return listOf(
        "Разбери это событие и выдели главное: $context",
        "Что здесь важного и требует ли действия? $context",
        "Предложи подходящий ответ на это событие: $context"
    )
}
