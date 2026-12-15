package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class DocumentDiffTest {
    @Test
    fun detectsChangedAddedAndRemovedSections() {
        val oldText = """
            1. Общие
            Одинаковый текст.
            2. Оплата
            Стоимость указана в договоре.
            3. Удалённый раздел
            Этого больше нет.
        """.trimIndent()
        val newText = """
            1. Общие
            Одинаковый текст.
            2. Оплата
            Стоимость уточняется в договоре.
            4. Новый раздел
            Добавленное условие.
        """.trimIndent()
        val result = DocumentDiff.compare(oldText, newText)
        val kinds = result.changes.map { it.kind }
        assertTrue(DocDiffKind.CHANGED in kinds)
        assertTrue(DocDiffKind.ADDED in kinds)
        assertTrue(DocDiffKind.REMOVED in kinds)
        assertEquals(1, result.unchangedCount)
        val changed = result.changes.single { it.kind == DocDiffKind.CHANGED }
        assertTrue(changed.lines.any { !it.added && it.text.contains("Стоимость указана в договоре.") })
        assertTrue(changed.lines.any { it.added && it.text.contains("Стоимость уточняется в договоре.") })
    }

    @Test
    fun detectsMovedSectionWithoutCallingItEdit() {
        val oldText = "1. Первая\nА\n2. Вторая\nБ"
        val newText = "2. Вторая\nБ\n1. Первая\nА"
        val result = DocumentDiff.compare(oldText, newText)
        assertTrue(result.changes.any { it.kind == DocDiffKind.MOVED })
        assertTrue(result.changes.none { it.kind == DocDiffKind.CHANGED })
    }

    @Test
    fun lineDiffMarksOnlyDelta() {
        val lines = DocumentDiff.lineDiff("один\nдва\nтри", "один\nдва изменено\nтри")
        assertTrue(lines.any { !it.added && it.text == "два" })
        assertTrue(lines.any { it.added && it.text == "два изменено" })
        assertTrue(lines.none { it.text == "один" })
    }

    @Test
    fun identicalDocumentsProduceNoChanges() {
        val result = DocumentDiff.compare("1. Раздел\nТекст", "1. Раздел\nТекст")
        assertTrue(result.changes.isEmpty())
        assertEquals(1, result.unchangedCount)
        assertTrue(DocumentDiff.format(result).contains("Изменений не найдено"))
    }
}
