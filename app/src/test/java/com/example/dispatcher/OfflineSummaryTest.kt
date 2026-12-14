package com.example.dispatcher

import org.junit.Assert.assertTrue
import org.junit.Test

class OfflineSummaryTest {
    @Test
    fun summarizesRealEventsWithoutModel() {
        val events = listOf(
            EventInfo("push", "MAX", "Встреча", "Завтра в 10:00", 2L),
            EventInfo("push", "Bank", "Покупка", "100 RUB", 1L)
        )
        val text = OfflineSummary.events(events)
        assertTrue(text.contains("MAX"))
        assertTrue(text.contains("Завтра в 10:00"))
        assertTrue(text.contains("Bank"))
    }
}
