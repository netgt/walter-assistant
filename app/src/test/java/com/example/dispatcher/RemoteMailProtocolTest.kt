package com.example.dispatcher

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.util.Properties
import javax.mail.Flags
import javax.mail.Session

class RemoteMailProtocolTest {
    private val session = Session.getInstance(Properties())

    private val taskConfig = RemoteMailConfig(
        deviceId = "desktop-home",
        email = "user@example.com",
        peers = listOf(RemotePeer("phone", "test@example.com"))
    )

    private val resultConfig = RemoteMailConfig(
        deviceId = "phone-1",
        email = "test@example.com",
        peers = listOf(RemotePeer("desktop", "user@example.com"))
    )

    @Test
    fun parsesPlainTextTaskWithLinuxFallbacks() {
        val message = rawMail(
            from = "test@example.com",
            to = "user@example.com",
            subject = "[Walter] network",
            messageId = "<user@example.com>",
            body = "Проверь сеть"
        )
        message.setFlag(Flags.Flag.SEEN, false)

        val task = RemoteMailProtocol.parseTask(message, taskConfig, uid = 7)!!

        assertEquals(1, task.version)
        assertEquals("user@example.com", task.taskId)
        assertEquals("user@example.com", task.idempotencyKey)
        assertEquals("email", task.sourceDevice)
        assertEquals("desktop-home", task.targetDevice)
        assertEquals("test@example.com", task.sourceAddress)
        assertEquals("user@example.com", task.targetAddress)
        assertTrue(task.conversation.startsWith("remote-"))
        assertEquals("Проверь сеть", task.query)
        assertFalse(task.createdAt.isEmpty())
        assertFalse(message.isSet(Flags.Flag.SEEN))
    }

    @Test
    fun parsesFullJsonTaskEnvelope() {
        val expected = TaskEnvelope(
            version = 1,
            taskId = "task-1",
            idempotencyKey = "phone-1:task-1",
            sourceDevice = "phone-1",
            targetDevice = "desktop-home",
            sourceAddress = "test@example.com",
            targetAddress = "user@example.com",
            conversation = "network-check",
            query = "Проверь домашнюю сеть",
            createdAt = "2026-12-10T12:00:00Z"
        )
        val message = rawMail(
            from = "test@example.com",
            to = "user@example.com",
            subject = "[Walter] Remote task",
            messageId = "<user@example.com>",
            body = RemoteMailProtocol.taskToJson(expected)
        )

        assertEquals(expected, RemoteMailProtocol.parseTask(message, taskConfig, uid = 8))
    }

    @Test
    fun jsonTaskGetsLinuxFallbackFields() {
        val body = JSONObject()
            .put("task_id", "task-2")
            .put("source_device", "phone-1")
            .put("target_device", "desktop-home")
            .put("source_address", "test@example.com")
            .put("target_address", "user@example.com")
            .put("query", "status")
            .toString()
        val message = rawMail(
            from = "test@example.com",
            to = "user@example.com",
            subject = "[Walter] status",
            messageId = "<user@example.com>",
            body = body
        )

        val task = RemoteMailProtocol.parseTask(message, taskConfig, uid = 9)!!

        assertEquals(0, task.version)
        assertEquals("task-2", task.taskId)
        assertEquals("user@example.com", task.idempotencyKey)
        assertEquals("remote-phone-1", task.conversation)
    }

    @Test
    fun parsesPlainTextResultAndHeaders() {
        val outgoing = ResultEnvelope(
            version = 1,
            taskId = "task-1",
            sourceDevice = "desktop-home",
            targetDevice = "phone-1",
            status = "succeeded",
            reply = "Сеть работает",
            error = null,
            completedAt = "2026-12-10T12:05:00Z"
        )
        val message = RemoteMailProtocol.createResultMessage(
            session,
            from = "user@example.com",
            to = "test@example.com",
            result = outgoing
        )

        val result = RemoteMailProtocol.parseResult(message, resultConfig)!!

        assertEquals("[Walter-RESULT] task-1", message.subject)
        assertEquals("1", message.getHeader(RemoteMailProtocol.HEADER_VERSION, null))
        assertEquals("task-1", message.getHeader(RemoteMailProtocol.HEADER_TASK_ID, null))
        assertEquals(1, result.version)
        assertEquals("task-1", result.taskId)
        assertEquals("desktop-home", result.sourceDevice)
        assertEquals("phone-1", result.targetDevice)
        assertEquals("succeeded", result.status)
        assertEquals("Сеть работает", result.reply)
        assertNull(result.error)
        assertEquals("", result.completedAt)
        assertNull(RemoteMailProtocol.parseTask(message, resultConfig, uid = 10))
    }

    @Test
    fun rejectsUnknownTaskAndResultSenders() {
        val taskMessage = rawMail(
            from = "b@example.com",
            to = "user@example.com",
            subject = "[Walter] network",
            messageId = "<user@example.com>",
            body = "Проверь сеть"
        )
        assertNull(RemoteMailProtocol.parseTask(taskMessage, taskConfig, uid = 11))

        val forgedJson = RemoteMailProtocol.taskToJson(validTask().copy(sourceAddress = "test@example.com"))
        val forgedMessage = rawMail(
            from = "b@example.com",
            to = "user@example.com",
            subject = "[Walter] Remote task",
            messageId = "<user@example.com>",
            body = forgedJson
        )
        assertNull(RemoteMailProtocol.parseTask(forgedMessage, taskConfig, uid = 12))

        val resultMessage = resultMessage(from = "b@example.com", targetDevice = "phone-1")
        assertNull(RemoteMailProtocol.parseResult(resultMessage, resultConfig))
    }

    @Test
    fun rejectsJsonSourceAddressOutsideAllowlist() {
        val message = rawMail(
            from = "test@example.com",
            to = "user@example.com",
            subject = "[Walter] Remote task",
            messageId = "<user@example.com>",
            body = RemoteMailProtocol.taskToJson(validTask().copy(sourceAddress = "b@example.com"))
        )

        assertNull(RemoteMailProtocol.parseTask(message, taskConfig, uid = 13))
    }

    @Test
    fun rejectsWrongTaskDeviceAndAddress() {
        val wrongDevice = rawMail(
            from = "test@example.com",
            to = "user@example.com",
            subject = "[Walter] Remote task",
            messageId = "<user@example.com>",
            body = RemoteMailProtocol.taskToJson(validTask().copy(targetDevice = "another-device"))
        )
        assertNull(RemoteMailProtocol.parseTask(wrongDevice, taskConfig, uid = 14))

        val wrongAddress = rawMail(
            from = "test@example.com",
            to = "user@example.com",
            subject = "[Walter] Remote task",
            messageId = "<user@example.com>",
            body = RemoteMailProtocol.taskToJson(validTask().copy(targetAddress = "b@example.com"))
        )
        assertNull(RemoteMailProtocol.parseTask(wrongAddress, taskConfig, uid = 15))
    }

    @Test
    fun rejectsWrongResultTargetDevice() {
        val message = resultMessage(from = "user@example.com", targetDevice = "another-device")
        assertNull(RemoteMailProtocol.parseResult(message, resultConfig))
    }

    @Test
    fun enforcesBoundsAndCleansHeaders() {
        val longTask = validTask().copy(
            taskId = "task\r\nInjected: value",
            query = "😀".repeat(RemoteMailProtocol.MAX_QUERY_CHARS + 1)
        )
        val message = RemoteMailProtocol.createTaskMessage(
            session,
            from = "test@example.com",
            task = longTask
        )
        val json = JSONObject(message.content as String)

        assertEquals("task  Injected: value", message.getHeader(RemoteMailProtocol.HEADER_TASK_ID, null))
        assertFalse(message.getHeader(RemoteMailProtocol.HEADER_TASK_ID, null).contains('\n'))
        assertEquals(
            RemoteMailProtocol.MAX_QUERY_CHARS,
            json.getString("query").codePointCount(0, json.getString("query").length)
        )
        assertEquals("header  value", RemoteMailProtocol.cleanHeader(" header\r\nvalue "))

        val longResult = ResultEnvelope(
            version = 1,
            taskId = "task-1",
            sourceDevice = "desktop-home",
            targetDevice = "phone-1",
            status = "succeeded",
            reply = "x".repeat(RemoteMailProtocol.MAX_RESULT_CHARS + 1)
        )
        val result = RemoteMailProtocol.createResultMessage(
            session,
            from = "user@example.com",
            to = "test@example.com",
            result = longResult
        )
        assertEquals(RemoteMailProtocol.MAX_RESULT_CHARS, (result.content as String).length)
    }

    private fun validTask() = TaskEnvelope(
        version = 1,
        taskId = "task-1",
        idempotencyKey = "phone-1:task-1",
        sourceDevice = "phone-1",
        targetDevice = "desktop-home",
        sourceAddress = "test@example.com",
        targetAddress = "user@example.com",
        conversation = "remote-phone-1",
        query = "Проверь сеть",
        createdAt = "2026-12-10T12:00:00Z"
    )

    private fun resultMessage(from: String, targetDevice: String): javax.mail.Message =
        RemoteMailProtocol.createResultMessage(
            session,
            from = from,
            to = "test@example.com",
            result = ResultEnvelope(
                version = 1,
                taskId = "task-1",
                sourceDevice = "desktop-home",
                targetDevice = targetDevice,
                status = "succeeded",
                reply = "done"
            )
        )

    private fun rawMail(
        from: String,
        to: String,
        subject: String,
        messageId: String,
        body: String
    ): javax.mail.internet.MimeMessage {
        val raw = buildString {
            append("From: ").append(from).append("\r\n")
            append("To: ").append(to).append("\r\n")
            append("Subject: ").append(subject).append("\r\n")
            append("Message-ID: ").append(messageId).append("\r\n")
            append("Content-Type: text/plain; charset=utf-8\r\n")
            append("\r\n")
            append(body)
        }
        return javax.mail.internet.MimeMessage(
            session,
            ByteArrayInputStream(raw.toByteArray(Charsets.UTF_8))
        )
    }
}
