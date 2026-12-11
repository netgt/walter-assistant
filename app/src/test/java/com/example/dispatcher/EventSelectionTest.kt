package com.example.dispatcher

import org.junit.Assert.assertTrue
import org.junit.Test

class EventSelectionTest {
    @Test
    fun selectedEventIsIncludedInOutgoingPrompt() {
        val event = EventInfo("push", "Mail", "Subject", "Body", 1L)
        val text = eventPromptText("Что важного?", event)
        assertTrue(text.startsWith("Что важного?"))
        assertTrue(text.contains("Mail"))
        assertTrue(text.contains("Subject"))
        assertTrue(text.contains("Body"))
    }
}
