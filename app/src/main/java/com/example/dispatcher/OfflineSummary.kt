package com.example.dispatcher

/** Детерминированная короткая сводка без вызова локальной LLM. */
object OfflineSummary {
    fun events(events: List<EventInfo>, limit: Int = 4): String {
        if (events.isEmpty()) return ""
        val latest = events.sortedByDescending { it.at }.distinctBy { it.source to it.title }.take(limit)
        return "Коротко:\n" + latest.joinToString("\n") { e ->
            val content = listOf(e.title, e.text).filter { it.isNotBlank() }.distinct()
                .joinToString(" — ").replace(Regex("\\s+"), " ").take(110)
            "• ${e.source}: $content"
        }
    }
}
