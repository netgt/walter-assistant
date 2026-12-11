package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PushReplyPackageTest {
    @Test
    fun maxAndMinimaxAreDifferentApplications() {
        assertEquals("ru.oneme.app", PushReply.knownPackageForLabel("MAX"))
        assertEquals("com.minimax.ai", PushReply.knownPackageForLabel("MiniMax"))
        assertEquals("ru.oneme.app", PushReply.knownPackageForLabel("макс"))
        assertNull(PushReply.knownPackageForLabel("Other"))
    }
}
