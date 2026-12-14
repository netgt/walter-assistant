package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkdownLinksTest {
    @Test
    fun detectsHttpLinksWithoutTrailingPunctuation() {
        assertEquals(listOf("https://example.com/path"), MarkdownText.links("Смотри https://example.com/path."))
        val rendered = MarkdownText.render("Смотри https://example.com/path.", androidx.compose.ui.graphics.Color.Black)
        assertTrue(rendered.spanStyles.any { it.item.textDecoration == androidx.compose.ui.text.style.TextDecoration.Underline })
    }
}
