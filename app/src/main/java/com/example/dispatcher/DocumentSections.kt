package com.example.dispatcher

/** Логический фрагмент документа с устойчивым id и диапазоном страниц, если они известны. */
data class DocSection(
    val id: String,
    val title: String,
    val text: String,
    val pageStart: Int? = null,
    val pageEnd: Int? = null
)

/** Структурное разбиение: заголовки → слишком длинные секции → части по бюджету символов. */
object DocumentSections {
    private val pageMarker = Regex("^#{1,3}\\s*(?:Страница|Page)\\s+(\\d+)\\s*$", RegexOption.IGNORE_CASE)
    private val numberedHeading = Regex("^\\d+(?:\\.\\d+){0,5}[.)]?\\s+\\S.*")
    private val namedHeading = Regex(
        "^(?:Глава|Раздел|Статья|Часть|Приложение|Chapter|Section|Article|Part|Appendix)\\s+[\\dIVXLCDM]+(?:\\.\\d+)*[.)]?(?:\\s+.*)?$",
        RegexOption.IGNORE_CASE
    )

    private data class MutableSection(
        var title: String,
        val lines: MutableList<String> = mutableListOf(),
        var pageStart: Int? = null,
        var pageEnd: Int? = null
    )

    fun split(text: String, maxSectionChars: Int = 12_000): List<DocSection> {
        if (text.isBlank()) return emptyList()
        val sections = mutableListOf<MutableSection>()
        var current = MutableSection("Начало документа")
        var currentPage: Int? = null

        fun flush() {
            if (current.lines.joinToString("\n").isNotBlank()) sections += current
            current = MutableSection("Начало документа", pageStart = currentPage, pageEnd = currentPage)
        }

        text.replace("\r\n", "\n").replace('\r', '\n').split("\n").forEach { raw ->
            val line = raw.trim()
            val page = pageMarker.matchEntire(line)
            if (page != null) {
                currentPage = page.groupValues[1].toIntOrNull() ?: currentPage
                return@forEach
            }
            if (isHeading(line)) {
                flush()
                current = MutableSection(cleanHeading(line), pageStart = currentPage, pageEnd = currentPage)
                current.lines += raw
            } else {
                if (current.lines.isEmpty() && line.isNotBlank()) {
                    current.pageStart = current.pageStart ?: currentPage
                }
                current.lines += raw
                if (line.isNotBlank()) current.pageEnd = currentPage
            }
        }
        flush()

        val chunks = sections.flatMap { section ->
            val full = section.lines.joinToString("\n").trim()
            chunkText(full, maxSectionChars).mapIndexed { index, chunk ->
                val suffix = if (index == 0) "" else " · часть ${index + 1}"
                DocSection("", section.title + suffix, chunk, section.pageStart, section.pageEnd)
            }
        }
        return chunks.mapIndexed { index, section -> section.copy(id = "S${index + 1}") }
    }

    /** Точный id/номер или нечувствительный к регистру фрагмент названия. */
    fun locate(sections: List<DocSection>, query: String): List<DocSection> {
        val q = query.trim()
        if (q.isBlank()) return emptyList()
        val idMatch = Regex("^S(\\d+)$", RegexOption.IGNORE_CASE).matchEntire(q)
        if (idMatch != null) {
            val index = idMatch.groupValues[1].toInt() - 1
            return sections.getOrNull(index)?.let(::listOf) ?: emptyList()
        }
        q.toIntOrNull()?.let { number ->
            return sections.getOrNull(number - 1)?.let(::listOf) ?: emptyList()
        }
        return sections.filter { it.title.contains(q, ignoreCase = true) }
    }

    fun indexText(path: String, sections: List<DocSection>, totalChars: Int): String = buildString {
        append("СЕКЦИИ ДОКУМЕНТА ").append(path).append("\n")
        append("Секций: ").append(sections.size).append(", символов: ").append(totalChars).append("\n")
        sections.forEach { s ->
            append(s.id).append(" | ").append(s.title)
            if (s.pageStart != null) {
                append(" | стр. ").append(s.pageStart)
                if (s.pageEnd != null && s.pageEnd != s.pageStart) append("–").append(s.pageEnd)
            }
            append(" | ").append(s.text.length).append(" знаков")
            val preview = s.text.replace(Regex("\\s+"), " ").trim().take(180)
            if (preview.isNotBlank()) append(" | ").append(preview)
            append("\n")
        }
        append("Для содержимого секции вызови doc_sections с query=S1, S2 и т.д.")
    }

    private fun cleanHeading(line: String): String =
        line.replace(Regex("^#{1,6}\\s+"), "").replace(Regex("\\s+#+\\s*$"), "").trim().take(140)

    private fun isHeading(line: String): Boolean {
        if (line.length < 3 || line.length > 140 || pageMarker.matches(line)) return false
        if (Regex("^#{1,6}\\s+\\S").containsMatchIn(line)) return true
        if (namedHeading.matches(line)) return true
        if (numberedHeading.matches(line) && line.any { it.isLetter() }) return true
        val letters = line.filter { it.isLetter() }
        return letters.length >= 5 && line.length <= 100 && letters.all { it.isUpperCase() } && line.contains(' ')
    }

    private fun chunkText(text: String, maxChars: Int): List<String> {
        if (text.length <= maxChars) return listOf(text)
        val out = mutableListOf<String>()
        val paragraphs = text.split(Regex("\\n\\s*\\n"))
        val current = StringBuilder()
        fun flush() {
            if (current.isNotBlank()) {
                out += current.toString().trim()
                current.setLength(0)
            }
        }
        paragraphs.forEach { paragraph ->
            if (paragraph.length > maxChars) {
                flush()
                var rest = paragraph
                while (rest.length > maxChars) {
                    val cut = rest.lastIndexOf('\n', maxChars).takeIf { it > maxChars / 2 } ?: maxChars
                    out += rest.take(cut).trim()
                    rest = rest.drop(cut).trimStart()
                }
                if (rest.isNotBlank()) out += rest.trim()
            } else {
                if (current.length + paragraph.length + 2 > maxChars) flush()
                if (current.isNotEmpty()) current.append("\n\n")
                current.append(paragraph)
            }
        }
        flush()
        return out.ifEmpty { listOf(text.take(maxChars)) }
    }
}
