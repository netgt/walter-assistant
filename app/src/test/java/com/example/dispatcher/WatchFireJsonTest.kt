package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WatchFireJsonTest {
    @Test
    fun realFireJsonIsRecognized() {
        assertTrue(WatchEngine.isFireJson("""{"fire":true,"text":"Новое"}"""))
        assertTrue(WatchEngine.isFireJson("```json\n{\"fire\":false}\n```"))
        val (fire, text) = WatchEngine.parseFire("""{"fire":true,"text":"Готово"}""")
        assertTrue(fire)
        assertEquals("Готово", text)
    }

    @Test
    fun nestedOrMalformedFireIsNotAValidDecision() {
        assertFalse(WatchEngine.isFireJson("""{"action":"write_file","new":"{\"fire\":true}"}"""))
        assertFalse(WatchEngine.isFireJson("просто текст с fire=true"))
        assertFalse(WatchEngine.isFireJson("""{"text":"без fire"}"""))
    }
}
