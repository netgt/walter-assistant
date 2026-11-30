package com.example.dispatcher

import kotlin.math.max

enum class DocDiffKind { CHANGED, ADDED, REMOVED, MOVED, UNCHANGED }
data class DiffLine(val added: Boolean, val text: String)
data class SectionDiff(
    val kind: DocDiffKind,
    val title: String,
    val oldSection: DocSection?,
    val newSection: DocSection?,
    val lines: List<DiffLine> = emptyList(),
    val similarity: Double = 0.0
)
data class DocumentDiffResult(
    val changes: List<SectionDiff>,
    val unchangedCount: Int,
    val oldCount: Int,
    val newCount: Int
)

/** Структурный diff: сопоставление секций, затем строк внутри изменённых секций. */
object DocumentDiff {
    fun compare(oldText: String, newText: String): DocumentDiffResult {
        val oldSections = DocumentSections.split(oldText)
        val newSections = DocumentSections.split(newText)
        val pairs = mutableMapOf<Int, Int>()
        val oldByTitle = oldSections.indices.groupBy { titleKey(oldSections[it].title) }.mapValues { it.value.toMutableList() }
        newSections.indices.forEach { ni ->
            val candidates = oldByTitle[titleKey(newSections[ni].title)]
            val oi = candidates?.removeFirstOrNull()
            if (oi != null) pairs[oi] = ni
        }

        val candidates = mutableListOf<Triple<Double, Int, Int>>()
        oldSections.indices.filter { it !in pairs }.forEach { oi ->
            newSections.indices.filter { ni -> ni !in pairs.values }.forEach { ni ->
                val titleSimilarity = similarity(oldSections[oi].title, newSections[ni].title)
                val textSimilarity = similarity(oldSections[oi].text, newSections[ni].text)
                val score = titleSimilarity * 0.25 + textSimilarity * 0.75
                if (score >= 0.45) candidates += Triple(score, oi, ni)
            }
        }
        candidates.sortedByDescending { it.first }.forEach { (_, oi, ni) ->
            if (oi !in pairs && ni !in pairs.values) pairs[oi] = ni
        }

        val changes = mutableListOf<SectionDiff>()
        var unchanged = 0
        oldSections.indices.forEach { oi ->
            val old = oldSections[oi]
            val ni = pairs[oi]
            if (ni == null) {
                changes += SectionDiff(DocDiffKind.REMOVED, old.title, old, null)
            } else {
                val new = newSections[ni]
                val sameText = normalize(old.text) == normalize(new.text)
                val sameTitle = old.title == new.title
                when {
                    sameText && sameTitle && oi == ni -> unchanged++
                    sameText && oi != ni -> changes += SectionDiff(
                        DocDiffKind.MOVED, new.title, old, new, similarity = 1.0
                    )
                    sameText && sameTitle -> unchanged++
                    else -> changes += SectionDiff(
                        DocDiffKind.CHANGED, new.title, old, new,
                        lines = lineDiff(old.text, new.text),
                        similarity = similarity(old.text, new.text)
                    )
                }
            }
        }
        newSections.indices.filter { it !in pairs.values }.forEach { ni ->
            val new = newSections[ni]
            changes += SectionDiff(DocDiffKind.ADDED, new.title, null, new)
        }
        return DocumentDiffResult(changes, unchanged, oldSections.size, newSections.size)
    }

    fun format(result: DocumentDiffResult, maxChars: Int = 50_000): String {
        val counts = result.changes.groupingBy { it.kind }.eachCount()
        val out = StringBuilder()
        out.append("СТРУКТУРНЫЙ DIFF ДОКУМЕНТОВ\n")
        out.append("Секций: старого=${result.oldCount}, нового=${result.newCount}; ")
        out.append("изменено=${counts[DocDiffKind.CHANGED] ?: 0}, добавлено=${counts[DocDiffKind.ADDED] ?: 0}, ")
        out.append("удалено=${counts[DocDiffKind.REMOVED] ?: 0}, перемещено=${counts[DocDiffKind.MOVED] ?: 0}, ")
        out.append("без изменений=${result.unchangedCount}\n")
        if (result.changes.isEmpty()) out.append("Изменений не найдено.\n")
        result.changes.forEach { change ->
            val block = formatChange(change)
            if (out.length + block.length > maxChars) {
                out.append("\n…вывод сокращён по бюджету символов; запроси отдельные секции через doc_sections.\n")
                return out.toString()
            }
            out.append(block)
        }
        return out.toString()
    }

    private fun formatChange(change: SectionDiff): String = buildString {
        append("\n## ").append(change.kind.name).append(" | ").append(change.title)
        append(" | ").append(change.oldSection?.id ?: "—").append(" → ").append(change.newSection?.id ?: "—")
        if (change.kind == DocDiffKind.CHANGED) append(" | сходство ").append((change.similarity * 100).toInt()).append("%")
        append("\n")
        when (change.kind) {
            DocDiffKind.ADDED -> append(change.newSection?.text.orEmpty().take(4000)).append("\n")
            DocDiffKind.REMOVED -> append(change.oldSection?.text.orEmpty().take(4000)).append("\n")
            DocDiffKind.CHANGED -> {
                if (change.lines.isEmpty()) {
                    append("БЫЛО:\n").append(change.oldSection?.text.orEmpty().take(2000))
                    append("\nСТАЛО:\n").append(change.newSection?.text.orEmpty().take(2000)).append("\n")
                } else {
                    change.lines.take(120).forEach { line ->
                        append(if (line.added) "+ " else "- ").append(line.text).append("\n")
                    }
                    if (change.lines.size > 120) append("…ещё ").append(change.lines.size - 120).append(" изменений строк\n")
                }
            }
            DocDiffKind.MOVED -> append("Содержимое совпадает; изменилось положение секции.\n")
            DocDiffKind.UNCHANGED -> Unit
        }
    }

    private fun titleKey(title: String): String = title
        .replace(Regex("\\s*· часть \\d+$"), "")
        .replace(Regex("^[\\d.)(\\s]+"), "")
        .lowercase()
        .replace(Regex("[^a-zа-яё0-9]+"), " ")
        .trim()

    private fun normalize(text: String): String = text.replace(Regex("\\s+"), " ").trim()

    private fun tokens(text: String): Set<String> = normalize(text).lowercase()
        .split(Regex("[^a-zа-яё0-9]+"))
        .filter { it.length > 2 }
        .toSet()

    private fun similarity(a: String, b: String): Double {
        val ta = tokens(a)
        val tb = tokens(b)
        if (ta.isEmpty() && tb.isEmpty()) return 1.0
        if (ta.isEmpty() || tb.isEmpty()) return 0.0
        val intersection = ta.intersect(tb).size
        return intersection.toDouble() / max(ta.size, tb.size)
    }

    /** LCS по непустым строкам; для очень больших секций детализацию не строим. */
    internal fun lineDiff(oldText: String, newText: String): List<DiffLine> {
        val a = oldText.lines().map { it.trim() }.filter { it.isNotBlank() }
        val b = newText.lines().map { it.trim() }.filter { it.isNotBlank() }
        if (a.size > 220 || b.size > 220) return emptyList()
        val dp = Array(a.size + 1) { IntArray(b.size + 1) }
        for (i in a.size - 1 downTo 0) {
            for (j in b.size - 1 downTo 0) {
                dp[i][j] = if (a[i] == b[j]) dp[i + 1][j + 1] + 1
                else max(dp[i + 1][j], dp[i][j + 1])
            }
        }
        val out = mutableListOf<DiffLine>()
        var i = 0
        var j = 0
        while (i < a.size || j < b.size) {
            when {
                i < a.size && j < b.size && a[i] == b[j] -> { i++; j++ }
                j < b.size && (i == a.size || dp[i][j + 1] >= dp[i + 1][j]) -> {
                    out += DiffLine(true, b[j]); j++
                }
                else -> {
                    out += DiffLine(false, a[i]); i++
                }
            }
        }
        return out
    }
}
