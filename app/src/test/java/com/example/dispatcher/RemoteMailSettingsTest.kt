package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class RemoteMailSettingsTest {
    @Test
    fun aliasesResolveOnlyKnownPeers() {
        val config = RemoteMailConfig(
            enabled = true,
            deviceId = "phone-1",
            email = "test@example.com",
            peers = listOf(RemotePeer("desktop-home", "user@example.com"))
        )
        assertEquals("user@example.com", config.peerAddress("desktop-home"))
        assertEquals("test@example.com", config.peerAddress("test@example.com"))
        assertEquals("other", config.peerAddress("other"))
        assertNull(config.validationError())
    }
}
