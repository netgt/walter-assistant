package com.example.dispatcher

import java.util.Properties
import javax.mail.Authenticator
import javax.mail.Flags
import javax.mail.Folder
import javax.mail.Message
import javax.mail.MessagingException
import javax.mail.PasswordAuthentication
import javax.mail.Session
import javax.mail.Transport
import javax.mail.UIDFolder
import javax.mail.internet.MimeMessage

data class RemoteTaskMessage(
    val uid: Long,
    val messageId: String,
    val task: TaskEnvelope
)

data class RemoteResultMessage(
    val uid: Long,
    val messageId: String,
    val result: ResultEnvelope
)

data class RemoteMailPollResult(
    val folder: String,
    val uidValidity: Long,
    val tasks: List<RemoteTaskMessage>,
    val results: List<RemoteResultMessage>
)

/**
 * Blocking JavaMail transport. Call every method from a background thread.
 * Poll/parse never marks mail as Seen; callers explicitly invoke [markSeen] after durable handling.
 */
class RemoteMailTransport(
    private val account: MailAccount,
    private val config: RemoteMailConfig
) {
    companion object {
        const val POLL_LIMIT = 50
        private const val CONNECT_TIMEOUT_MS = "15000"
        private const val READ_TIMEOUT_MS = "20000"
    }

    /** Returns at most the newest 50 messages; local processed store, not Seen, is authoritative. */
    fun poll(folderName: String = "INBOX"): RemoteMailPollResult {
        preferIpv4Stack()
        val protocol = if (account.ssl) "imaps" else "imap"
        val properties = Properties().apply {
            put("mail.store.protocol", protocol)
            put("mail.$protocol.host", account.host)
            put("mail.$protocol.port", account.port.toString())
            put("mail.$protocol.connectiontimeout", CONNECT_TIMEOUT_MS)
            put("mail.$protocol.timeout", READ_TIMEOUT_MS)
            // Do not let lazy MimeMessage content loads set \\Seen on the server.
            put("mail.$protocol.peek", "true")
            if (account.ssl) {
                put("mail.imaps.ssl.enable", "true")
            } else {
                put("mail.imap.starttls.enable", "true")
                put("mail.imap.starttls.required", "true")
            }
        }

        val store = Session.getInstance(properties).getStore(protocol)
        var openedFolder: Folder? = null
        return try {
            store.connect(account.host, account.port, account.user, account.pass)
            val folder = store.getFolder(folderName)
            openedFolder = folder
            folder.open(Folder.READ_ONLY)
            val uidFolder = folder as? UIDFolder
                ?: throw MessagingException("IMAP folder $folderName does not expose UIDFolder")
            val uidValidity = uidFolder.uidValidity
            val messages = folder.messages.takeLast(POLL_LIMIT)
            val tasks = mutableListOf<RemoteTaskMessage>()
            val results = mutableListOf<RemoteResultMessage>()

            for (message in messages) {
                if (message.isExpunged) continue
                val subject = RemoteMailProtocol.messageSubject(message)
                val uid = uidFolder.getUID(message)
                val messageId = RemoteMailProtocol.messageId(message)
                when {
                    subject.startsWith(RemoteMailProtocol.RESULT_MARKER) -> {
                        try {
                            val result = RemoteMailProtocol.parseResult(message, config)
                            if (result != null) results += RemoteResultMessage(uid, messageId, result)
                        } catch (_: RemoteMailProtocolException) {
                            // A malformed message must not block the rest of the bounded poll.
                        }
                    }
                    subject.startsWith(RemoteMailProtocol.TASK_MARKER) -> {
                        try {
                            val task = RemoteMailProtocol.parseTask(message, config, uid)
                            if (task != null) tasks += RemoteTaskMessage(uid, messageId, task)
                        } catch (_: RemoteMailProtocolException) {
                            // Linux likewise skips malformed Walter messages independently.
                        }
                    }
                }
            }
            RemoteMailPollResult(folderName, uidValidity, tasks.toList(), results.toList())
        } finally {
            runCatching { openedFolder?.close(false) }
            runCatching { store.close() }
        }
    }

    /** Separate, explicit READ_WRITE operation for a message already handled durably. */
    fun markSeen(uid: Long, folderName: String = "INBOX") {
        require(uid > 0L) { "IMAP UID must be positive" }
        preferIpv4Stack()
        val protocol = if (account.ssl) "imaps" else "imap"
        val properties = imapProperties(protocol)
        val store = Session.getInstance(properties).getStore(protocol)
        var openedFolder: Folder? = null
        try {
            store.connect(account.host, account.port, account.user, account.pass)
            val folder = store.getFolder(folderName)
            openedFolder = folder
            folder.open(Folder.READ_WRITE)
            val uidFolder = folder as? UIDFolder
                ?: throw MessagingException("IMAP folder $folderName does not expose UIDFolder")
            val message = uidFolder.getMessageByUID(uid)
                ?: throw MessagingException("Message UID $uid was not found in $folderName")
            message.setFlag(Flags.Flag.SEEN, true)
        } finally {
            runCatching { openedFolder?.close(false) }
            runCatching { store.close() }
        }
    }

    /** Sends a full JSON TaskEnvelope to task.targetAddress. */
    fun sendTask(task: TaskEnvelope) {
        sendResilient { session ->
            RemoteMailProtocol.createTaskMessage(session, account.user, task)
        }
    }

    /** Sends the Linux-compatible plain-text result to the original sender address. */
    fun sendResult(result: ResultEnvelope, to: String) {
        sendResilient { session ->
            RemoteMailProtocol.createResultMessage(session, account.user, to, result)
        }
    }

    private fun imapProperties(protocol: String): Properties = Properties().apply {
        put("mail.store.protocol", protocol)
        put("mail.$protocol.host", account.host)
        put("mail.$protocol.port", account.port.toString())
        put("mail.$protocol.connectiontimeout", CONNECT_TIMEOUT_MS)
        put("mail.$protocol.timeout", READ_TIMEOUT_MS)
        put("mail.$protocol.peek", "true")
        if (account.ssl) {
            put("mail.imaps.ssl.enable", "true")
        } else {
            put("mail.imap.starttls.enable", "true")
            put("mail.imap.starttls.required", "true")
        }
    }

    private fun sendResilient(messageFactory: (Session) -> MimeMessage) {
        val host = account.smtpHost.ifBlank { account.host }
        val port = account.smtpPort
        try {
            sendSmtp(host, port, implicitSsl = port == 465, messageFactory = messageFactory)
        } catch (primary: Exception) {
            if (port != 465) throw primary
            try {
                sendSmtp(host, 587, implicitSsl = false, messageFactory = messageFactory)
            } catch (fallback: Exception) {
                fallback.addSuppressed(primary)
                throw fallback
            }
        }
    }

    private fun sendSmtp(
        host: String,
        port: Int,
        implicitSsl: Boolean,
        messageFactory: (Session) -> MimeMessage
    ) {
        preferIpv4Stack()
        val properties = Properties().apply {
            put("mail.smtp.host", host)
            put("mail.smtp.port", port.toString())
            put("mail.smtp.auth", "true")
            put("mail.smtp.connectiontimeout", CONNECT_TIMEOUT_MS)
            put("mail.smtp.timeout", READ_TIMEOUT_MS)
            put("mail.smtp.writetimeout", READ_TIMEOUT_MS)
            if (implicitSsl) {
                put("mail.smtp.ssl.enable", "true")
            } else {
                put("mail.smtp.starttls.enable", "true")
                put("mail.smtp.starttls.required", "true")
            }
        }
        val session = Session.getInstance(properties, object : Authenticator() {
            override fun getPasswordAuthentication(): PasswordAuthentication =
                PasswordAuthentication(account.user, account.pass)
        })
        Transport.send(messageFactory(session))
    }

    private fun preferIpv4Stack() {
        runCatching { System.setProperty("java.net.preferIPv4Stack", "true") }
    }
}
