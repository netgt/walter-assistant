package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Test

class MarkdownLinksTest {
    @Test
    fun detectsHttpLinksWithoutTrailingPunctuation() {
        assertEquals(listOf("https://example.com/path"), MarkdownText.links("Смотри https://example.com/path."))
    }
}
