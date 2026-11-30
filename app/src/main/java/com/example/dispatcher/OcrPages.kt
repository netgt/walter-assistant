package com.example.dispatcher

/** Выбор страниц OCR: пусто — первые 5, all — до 50, диапазоны 1-3,7. */
object OcrPages {
    data class Selection(val pages: List<Int>, val truncated: Boolean)

    fun select(query: String, totalPages: Int, defaultLimit: Int = 5, maxLimit: Int = 50): Selection {
        require(totalPages >= 0)
        if (totalPages == 0) return Selection(emptyList(), false)
        val q = query.trim().lowercase()
        if (q.isBlank()) {
            val end = minOf(totalPages, defaultLimit)
            return Selection((1..end).toList(), totalPages > defaultLimit)
        }
        val requested = if (q == "all" || q == "все") (1..totalPages).toList() else parseRanges(q, totalPages)
        val selected = requested.distinct().sorted().take(maxLimit)
        return Selection(selected, requested.distinct().size > selected.size)
    }

    private fun parseRanges(query: String, totalPages: Int): List<Int> {
        val out = mutableListOf<Int>()
        query.split(',').forEach { partRaw ->
            val part = partRaw.trim()
            require(part.isNotBlank()) { "Пустой фрагмент страниц" }
            val bounds = part.split('-', '–').map { it.trim() }
            require(bounds.size <= 2 && bounds.all { it.toIntOrNull() != null }) {
                "Некорректные страницы: $part. Используй 1-5, 1,3,7 или all"
            }
            val start = bounds[0].toInt()
            val end = bounds.getOrElse(1) { bounds[0] }.toInt()
            require(start >= 1 && end >= start && end <= totalPages) {
                "Страницы вне документа: $part (всего $totalPages)"
            }
            out += (start..end).toList()
        }
        return out
    }
}
