package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SecurePrefsTest {
    @Test
    fun encryptedValuesArePrefixed() {
        assertTrue(SecurePrefs.isEncrypted("enc:aW06:Y3Q="))
        assertFalse(SecurePrefs.isEncrypted("plain-secret"))
        assertFalse(SecurePrefs.isEncrypted(null))
        assertFalse(SecurePrefs.isEncrypted(""))
    }
}

class FtsQueryTest {
    @Test
    fun queryIsSanitizedForMatch() {
        assertEquals("\"кредит\"* OR \"покупка\"*", HistorySearch.ftsQuery("кредит покупка"))
        assertEquals("\"слово\"*", HistorySearch.ftsQuery("как слово это"))
    }

    @Test
    fun emptyQueryYieldsEmptyFts() {
        assertEquals("\"\"", HistorySearch.ftsQuery("   "))
        assertEquals("\"\"", HistorySearch.ftsQuery("как что это"))
    }
}
