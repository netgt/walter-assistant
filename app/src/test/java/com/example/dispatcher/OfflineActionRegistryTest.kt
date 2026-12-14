package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class OfflineActionRegistryTest {
    @Test
    fun mapsIntentToSingleToolAndSlots() {
        assertEquals("open_app", OfflineActionRegistry.plan("открой MAX").action)
        assertEquals("MAX", OfflineActionRegistry.plan("открой MAX").query)
        assertEquals("Download", OfflineActionRegistry.plan("глянь, что там в загрузках").query)
        assertEquals("read_pushes", OfflineActionRegistry.plan("посмотри последние пуши и скажи вкратце").action)
        assertEquals("find_files", OfflineActionRegistry.plan("что в последнем pdf").action)
    }

    @Test
    fun dangerousAndNetworkActionsAreNotAllowed() {
        assertNull(OfflineActionRegistry.plan("удали файл /tmp/test.txt").action)
        assertNull(OfflineActionRegistry.plan("покажи процессы на компьютере").action)
        assertTrue(OfflineActionRegistry.plan("удали файл /tmp/test.txt").reason!!.contains("нужна сеть"))
    }
}
