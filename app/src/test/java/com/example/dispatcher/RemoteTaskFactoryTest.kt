package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RemoteTaskFactoryTest {
    private val config = RemoteMailConfig(deviceId = "phone-1")
    private val account = MailAccount(1, "imap.example.com", 993, "test@example.com", "x")

    @Test
    fun explicitTargetDeviceDoesNotDependOnAddress() {
        val task = RemoteTaskFactory.create(
            config, account, "user@example.com", "Проверь сеть", "", "desktop-home", "id-1", 1_000L
        )
        assertEquals("desktop-home", task.targetDevice)
        assertEquals("user@example.com", task.targetAddress)
        assertEquals("phone-1:id-1", task.idempotencyKey)
        assertEquals("test@example.com", task.sourceAddress)
    }

    @Test
    fun defaultTargetAndConversationAreDeterministic() {
        val task = RemoteTaskFactory.create(
            config, account, "b@example.com", "test", "", "", "id-2", 1_000L
        )
        assertEquals("b", task.targetDevice)
        assertEquals("remote-phone-1", task.conversation)
        assertTrue(task.createdAt.startsWith("1970-01-01T00:00:01"))
    }
}
