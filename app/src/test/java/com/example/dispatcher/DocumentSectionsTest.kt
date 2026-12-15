package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class DocumentSectionsTest {
    @Test
    fun splitsHeadingsAndKeepsPages() {
        val text = """
            Вводная часть.
            ## Страница 1
            1. Общие положения
            Первый пункт.
            ## Страница 2
            2. Оплата
            Стоимость указана в договоре.
        """.trimIndent()
        val sections = DocumentSections.split(text)
        assertEquals(3, sections.size)
        assertEquals("Начало документа", sections[0].title)
        assertEquals("1. Общие положения", sections[1].title)
        assertEquals(1, sections[1].pageStart)
        assertEquals("2. Оплата", sections[2].title)
        assertEquals(2, sections[2].pageStart)
        assertTrue(sections[2].text.contains("Стоимость указана в договоре."))
    }

    @Test
    fun longSectionIsSplitWithoutLosingText() {
        val text = "1. Большой раздел\n" + ("Абзац с текстом. ".repeat(100))
        val sections = DocumentSections.split(text, maxSectionChars = 120)
        assertTrue(sections.size > 1)
        assertTrue(sections[1].title.contains("часть 2"))
        val restored = sections.joinToString(" ") { it.text }.replace(Regex("\\s+"), " ")
        assertTrue(restored.contains("Абзац с текстом."))
        assertTrue(sections.all { it.text.length <= 120 })
    }

    @Test
    fun locateByIdNumberAndTitle() {
        val sections = DocumentSections.split("1. Первая\nТекст\n2. Вторая\nДругой текст")
        assertEquals("S1", DocumentSections.locate(sections, "S1").single().id)
        assertEquals("S2", DocumentSections.locate(sections, "2").single().id)
        assertEquals("S2", DocumentSections.locate(sections, "втор").single().id)
    }

    @Test
    fun markdownAndNamedHeadingsWork() {
        val sections = DocumentSections.split("## Введение\nТекст\nГлава 2. Условия\nЕщё текст")
        assertEquals(listOf("Введение", "Глава 2. Условия"), sections.map { it.title })
    }
}
