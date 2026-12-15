package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class MaxWebTest {
    @Test
    fun sendSpecRequiresConfirm() {
        val (chat, text) = MaxWeb.parseSendSpec("""{"chat":" Иван ","text":" привет ","confirm":true}""")
        assertEquals("Иван", chat)
        assertEquals(" привет ", text)
        assertThrows(IllegalStateException::class.java) {
            MaxWeb.parseSendSpec("""{"chat":"Иван","text":"привет","confirm":false}""")
        }
        assertThrows(IllegalStateException::class.java) {
            MaxWeb.parseSendSpec("""{"chat":"Иван","text":"привет"}""")
        }
        assertEquals("Иван", MaxWeb.parseSendSpec("""{"chat":"Иван","text":"привет","confirmed":true}""").first)
    }

    @Test
    fun sendSpecRequiresChatAndText() {
        assertThrows(IllegalStateException::class.java) {
            MaxWeb.parseSendSpec("""{"chat":"","text":"привет","confirm":true}""")
        }
        assertThrows(IllegalStateException::class.java) {
            MaxWeb.parseSendSpec("""{"chat":"Иван","text":"","confirm":true}""")
        }
        assertThrows(IllegalStateException::class.java) {
            MaxWeb.parseSendSpec("not-json")
        }
    }
}
