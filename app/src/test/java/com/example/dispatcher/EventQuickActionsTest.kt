package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class EventQuickActionsTest {
    @Test
    fun alwaysOffersUsefulActionsWhenHistoryIsEmpty() {
        val event = EventInfo("push", "Mail App", "Subject", "Body", 1L)
        val actions = defaultEventSuggestions(event)
        assertEquals(3, actions.size)
        assertTrue(actions[0].contains("Mail App"))
        assertTrue(actions[0].contains("Subject"))
        assertTrue(actions[0].contains("Body"))
        assertTrue(actions.all { it.length <= 800 })
    }
}
