package com.example.dispatcher

import org.json.JSONObject
import java.time.Instant
import javax.mail.BodyPart
import javax.mail.Message
import javax.mail.Multipart
import javax.mail.Session
import javax.mail.internet.InternetAddress
import javax.mail.internet.MimeMessage
import javax.mail.internet.MimeUtility

/** JSON contract shared with walter-linux/src/remote_mail.rs. */
data class TaskEnvelope(
    val version: Int = 0,
    val taskId: String = "",
    val idempotencyKey: String = "",
    val sourceDevice: String = "",
    val targetDevice: String = "",
    val sourceAddress: String = "",
    val targetAddress: String = "",
    val conversation: String = "",
    val query: String = "",
    val createdAt: String = ""
)

/**
 * Local representation of a result. Linux sends results as plain text plus X-Walter headers,
 * so [completedAt] is not available on received messages and [error] is inferred only for failed.
 */
data class ResultEnvelope(
    val version: Int = 0,
    val taskId: String = "",
    val sourceDevice: String = "",
    val targetDevice: String = "",
    val status: String = "",
    val reply: String = "",
    val error: String? = null,
    val completedAt: String = ""
)

class RemoteMailProtocolException(message: String, cause: Throwable? = null) :
    IllegalArgumentException(message, cause)

object RemoteMailProtocol {
    const val TASK_MARKER = "[Walter]"
    const val RESULT_MARKER = "[Walter-RESULT]"
    const val TASK_SUBJECT = "$TASK_MARKER Remote task"

    const val HEADER_VERSION = "X-Walter-Version"
    const val HEADER_TASK_ID = "X-Walter-Task-ID"
    const val HEADER_IDEMPOTENCY_KEY = "X-Walter-Idempotency-Key"
    const val HEADER_SOURCE_DEVICE = "X-Walter-Source-Device"
    const val HEADER_TARGET_DEVICE = "X-Walter-Target-Device"
    const val HEADER_RESULT_STATUS = "X-Walter-Result-Status"

    const val MAX_QUERY_CHARS = 20_000
    const val MAX_RESULT_CHARS = 60_000
    const val MAX_HEADER_CHARS = 180

    private const val UTF_8 = "UTF-8"
    private const val FAILURE_PREFIX = "Задание завершилось ошибкой: "

    /**
     * Parses a task, or returns null for ordinary mail, a result, an untrusted sender, or a
     * different target. Malformed Walter mail throws [RemoteMailProtocolException].
     * This method reads content but never changes Message flags.
     */
    fun parseTask(message: Message, config: RemoteMailConfig, uid: Long): TaskEnvelope? {
        val subject = messageSubject(message)
        if (!subject.startsWith(TASK_MARKER) || subject.startsWith(RESULT_MARKER)) return null

        val from = senderAddress(message)
        if (!allowedSender(config, from)) return null

        val body = plainBody(message).trim()
        if (body.isEmpty()) throw RemoteMailProtocolException("Пустое тело задания.")

        val rawMessageId = messageId(message)
        var task = if (body.startsWith('{')) {
            parseTaskJson(body)
        } else {
            TaskEnvelope(
                version = 1,
                taskId = taskIdFromMessage(rawMessageId, uid),
                idempotencyKey = idempotencyFromMessage(rawMessageId, uid),
                sourceDevice = "email",
                targetDevice = config.deviceId,
                sourceAddress = from,
                targetAddress = config.address,
                conversation = "remote-$from",
                query = takeChars(body, MAX_QUERY_CHARS),
                createdAt = Instant.now().toString()
            )
        }

        if (task.taskId.isBlank()) {
            task = task.copy(taskId = taskIdFromMessage(rawMessageId, uid))
        }
        if (task.idempotencyKey.isBlank()) {
            task = task.copy(idempotencyKey = idempotencyFromMessage(rawMessageId, uid))
        }
        if (task.sourceAddress.isBlank()) {
            task = task.copy(sourceAddress = from)
        }
        if (!allowedSender(config, task.sourceAddress)) return null
        if (task.targetDevice != config.deviceId) return null
        if (task.targetAddress.isNotEmpty() && !task.targetAddress.equals(config.address, ignoreCase = true)) {
            return null
        }
        if (task.conversation.isBlank()) {
            task = task.copy(conversation = "remote-${task.sourceDevice}")
        }
        if (task.query.isBlank()) throw RemoteMailProtocolException("TaskEnvelope без query.")
        return task.copy(query = takeChars(task.query, MAX_QUERY_CHARS))
    }

    /**
     * Parses the Linux plain-text result representation. Required routing/status headers are
     * validated; an untrusted sender or a different target device returns null.
     * This method never changes Message flags.
     */
    fun parseResult(message: Message, config: RemoteMailConfig): ResultEnvelope? {
        if (!messageSubject(message).startsWith(RESULT_MARKER)) return null
        if (!allowedSender(config, senderAddress(message))) return null

        val targetDevice = requiredHeader(message, HEADER_TARGET_DEVICE)
        if (targetDevice != config.deviceId) return null

        val version = requiredHeader(message, HEADER_VERSION).toIntOrNull()
            ?: throw RemoteMailProtocolException("Некорректный $HEADER_VERSION.")
        if (version < 0) throw RemoteMailProtocolException("Некорректный $HEADER_VERSION.")
        val taskId = requiredHeader(message, HEADER_TASK_ID)
        val sourceDevice = requiredHeader(message, HEADER_SOURCE_DEVICE)
        val status = requiredHeader(message, HEADER_RESULT_STATUS)
        val body = takeChars(plainBody(message).trim(), MAX_RESULT_CHARS)

        return ResultEnvelope(
            version = version,
            taskId = taskId,
            sourceDevice = sourceDevice,
            targetDevice = targetDevice,
            status = status,
            reply = body,
            error = if (status == "failed") body else null,
            completedAt = ""
        )
    }

    /** Serializes every TaskEnvelope field using the Linux snake_case names. */
    fun taskToJson(task: TaskEnvelope): String = JSONObject()
        .put("version", task.version)
        .put("task_id", task.taskId)
        .put("idempotency_key", task.idempotencyKey)
        .put("source_device", task.sourceDevice)
        .put("target_device", task.targetDevice)
        .put("source_address", task.sourceAddress)
        .put("target_address", task.targetAddress)
        .put("conversation", task.conversation)
        .put("query", takeChars(task.query, MAX_QUERY_CHARS))
        .put("created_at", task.createdAt)
        .toString()

    /** Builds the full-JSON task message accepted by the Linux parser. */
    fun createTaskMessage(session: Session, from: String, task: TaskEnvelope): MimeMessage {
        val bounded = task.copy(query = takeChars(task.query, MAX_QUERY_CHARS))
        return MimeMessage(session).apply {
            setFrom(validAddress(from))
            setRecipient(Message.RecipientType.TO, validAddress(bounded.targetAddress))
            setSubject(TASK_SUBJECT, UTF_8)
            setText(taskToJson(bounded), UTF_8)
            setHeader(HEADER_VERSION, cleanHeader(bounded.version.toString()))
            setHeader(HEADER_TASK_ID, cleanHeader(bounded.taskId))
            setHeader(HEADER_IDEMPOTENCY_KEY, cleanHeader(bounded.idempotencyKey))
            setHeader(HEADER_SOURCE_DEVICE, cleanHeader(bounded.sourceDevice))
            setHeader(HEADER_TARGET_DEVICE, cleanHeader(bounded.targetDevice))
        }
    }

    /** Builds the same plain-text + five X-Walter headers result as Linux send_result. */
    fun createResultMessage(
        session: Session,
        from: String,
        to: String,
        result: ResultEnvelope
    ): MimeMessage = MimeMessage(session).apply {
        setFrom(validAddress(from))
        setRecipient(Message.RecipientType.TO, validAddress(to))
        setSubject("$RESULT_MARKER ${cleanHeader(result.taskId)}", UTF_8)
        setText(resultBody(result), UTF_8)
        setHeader(HEADER_VERSION, cleanHeader(result.version.toString()))
        setHeader(HEADER_TASK_ID, cleanHeader(result.taskId))
        setHeader(HEADER_SOURCE_DEVICE, cleanHeader(result.sourceDevice))
        setHeader(HEADER_TARGET_DEVICE, cleanHeader(result.targetDevice))
        setHeader(HEADER_RESULT_STATUS, cleanHeader(result.status))
    }

    /** Linux-compatible header cleanup: CR/LF become spaces, then trim and cap at 180 chars. */
    fun cleanHeader(value: String): String = takeChars(
        value.replace('\r', ' ').replace('\n', ' ').trim(),
        MAX_HEADER_CHARS
    )

    internal fun messageSubject(message: Message): String {
        val raw = message.subject.orEmpty()
        return runCatching { MimeUtility.decodeText(raw) }.getOrDefault(raw)
    }

    internal fun messageId(message: Message): String =
        message.getHeader("Message-ID")?.firstOrNull()?.trim().orEmpty()

    private fun parseTaskJson(body: String): TaskEnvelope {
        try {
            val o = JSONObject(body)
            val version = if (o.has("version")) o.getInt("version") else 0
            if (version < 0) throw RemoteMailProtocolException("TaskEnvelope version должен быть беззнаковым.")
            return TaskEnvelope(
                version = version,
                taskId = o.jsonString("task_id"),
                idempotencyKey = o.jsonString("idempotency_key"),
                sourceDevice = o.jsonString("source_device"),
                targetDevice = o.jsonString("target_device"),
                sourceAddress = o.jsonString("source_address"),
                targetAddress = o.jsonString("target_address"),
                conversation = o.jsonString("conversation"),
                query = o.jsonString("query"),
                createdAt = o.jsonString("created_at")
            )
        } catch (e: RemoteMailProtocolException) {
            throw e
        } catch (e: Exception) {
            throw RemoteMailProtocolException("TaskEnvelope JSON: ${e.message ?: e.javaClass.simpleName}", e)
        }
    }

    private fun JSONObject.jsonString(name: String): String =
        if (has(name)) getString(name) else ""

    private fun resultBody(result: ResultEnvelope): String {
        val body = if (result.status == "failed") {
            FAILURE_PREFIX + (result.error ?: result.reply)
        } else {
            result.reply
        }
        return takeChars(body, MAX_RESULT_CHARS)
    }

    private fun allowedSender(config: RemoteMailConfig, sender: String): Boolean {
        val normalized = sender.lowercase()
        return config.allowedSenders.any { allowed ->
            val candidate = allowed.trim().lowercase()
            candidate.isNotEmpty() && normalized.contains(candidate)
        }
    }

    private fun senderAddress(message: Message): String {
        val address = message.from?.firstOrNull() ?: return ""
        if (address is InternetAddress) return address.address.orEmpty()
        val raw = address.toString()
        return runCatching { MimeUtility.decodeText(raw) }.getOrDefault(raw)
    }

    private fun requiredHeader(message: Message, name: String): String {
        val raw = message.getHeader(name)?.firstOrNull()
            ?: throw RemoteMailProtocolException("Отсутствует заголовок $name.")
        val unfolded = runCatching { MimeUtility.unfold(raw) }.getOrDefault(raw)
        val value = cleanHeader(unfolded)
        if (value.isEmpty()) throw RemoteMailProtocolException("Пустой заголовок $name.")
        return value
    }

    private fun taskIdFromMessage(messageId: String, uid: Long): String {
        val id = messageId.trim().trim('<', '>')
        return if (id.isEmpty()) "imap-uid-$uid" else cleanHeader(id)
    }

    private fun idempotencyFromMessage(messageId: String, uid: Long): String {
        if (messageId.trim().isEmpty()) return "imap-uid:$uid"
        return messageId.trim().trim('<', '>')
    }

    private fun validAddress(value: String): InternetAddress =
        InternetAddress(value).apply { validate() }

    private fun plainBody(message: Message): String = when {
        message.isMimeType("text/plain") -> contentString(message.content)
        message.isMimeType("text/html") -> MailStore.htmlToText(contentString(message.content))
        message.isMimeType("multipart/*") -> multipartBody(message.content as? Multipart)
        else -> contentString(message.content)
    }

    private fun multipartBody(multipart: Multipart?): String {
        if (multipart == null) return ""
        var plain: String? = null
        var html: String? = null
        for (i in 0 until multipart.count) {
            val part: BodyPart = multipart.getBodyPart(i)
            when {
                part.isMimeType("text/plain") && plain == null ->
                    plain = contentString(part.content)
                part.isMimeType("text/html") && html == null ->
                    html = contentString(part.content)
                part.isMimeType("multipart/*") -> {
                    val nested = multipartBody(part.content as? Multipart)
                    if (nested.isNotEmpty() && plain == null) plain = nested
                }
            }
        }
        return plain ?: html?.let(MailStore::htmlToText).orEmpty()
    }

    private fun contentString(content: Any?): String = content as? String ?: content?.toString().orEmpty()

    private fun takeChars(value: String, limit: Int): String {
        val count = value.codePointCount(0, value.length)
        if (count <= limit) return value
        return value.substring(0, value.offsetByCodePoints(0, limit))
    }
}
