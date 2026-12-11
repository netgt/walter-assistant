package com.example.dispatcher

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.time.Instant
import java.util.UUID

/** Durable outbox + IMAP/SMTP sync + idempotent remote Agent execution. */
object RemoteMailRepository {
    private val syncMutex = Mutex()

    suspend fun createTask(context: Context, target: String, query: String, conversation: String = "", targetDeviceId: String = ""): TaskEnvelope = withContext(Dispatchers.IO) {
        val (config, account) = configAndAccount(context)
        val now = System.currentTimeMillis()
        val targetAddress = config.peerAddress(target)
        val task = RemoteTaskFactory.create(
            config, account, targetAddress, query, conversation,
            targetDeviceId.ifBlank { if (targetAddress == target) "" else target },
            UUID.randomUUID().toString(), now
        )
        val db = WalterRemoteDb.get(context).dao()
        val entity = task.toEntity("outbox", now)
        val outbox = RemoteOutboxEntity(
            taskId = task.taskId,
            idempotencyKey = task.idempotencyKey,
            taskJson = RemoteMailProtocol.taskToJson(task),
            createdAt = now,
            updatedAt = now
        )
        if (!db.enqueueTask(entity, outbox)) {
            return@withContext db.findTaskByIdempotencyKey(task.idempotencyKey)?.toEnvelope() ?: task
        }
        RemoteUi.appendOutbound(context, task.taskId, task.targetDevice, task.query, "в outbox")
        RemoteMailScheduler.syncNow(context)
        task
    }

    suspend fun sync(context: Context) = withContext(Dispatchers.IO) {
        if (!syncMutex.tryLock()) return@withContext
        try {
            syncLocked(context)
        } finally {
            syncMutex.unlock()
        }
    }

    private suspend fun syncLocked(context: Context) {
        val (config, account) = configAndAccount(context)
        val dao = WalterRemoteDb.get(context).dao()
        val transport = RemoteMailTransport(account, config)
        val now = System.currentTimeMillis()
        dao.recoverSendingOutbox(now)
        sendOutbox(context, dao, transport)
        sendPendingResults(dao, transport)
        val poll = transport.poll()
        poll.results.forEach { message ->
            handleResult(context, dao, transport, config, poll, message)
        }
        if (config.allowInbound) {
            poll.tasks.forEach { message ->
                handleInboundTask(context, dao, transport, config, poll, message)
            }
        }
    }

    private fun sendOutbox(context: Context, dao: RemoteDao, transport: RemoteMailTransport) {
        val now = System.currentTimeMillis()
        dao.pendingOutbox(now, 20).forEach { row ->
            if (dao.markOutboxSending(row.id, now) == 0) return@forEach
            try {
                transport.sendTask(taskFromJson(row.taskJson))
                dao.finishOutboxAttempt(row.id, "sent", now, null, null)
                dao.updateTaskState(row.taskId, "sent", now)
                RemoteUi.updateStatus(context, row.taskId, "отправлено по SMTP")
            } catch (e: Exception) {
                dao.finishOutboxAttempt(
                    row.id, "pending", now,
                    now + 60_000L, e.javaClass.simpleName
                )
            }
        }
    }

    private fun sendPendingResults(dao: RemoteDao, transport: RemoteMailTransport) {
        dao.tasksByState("pending_result", 20).forEach { task ->
            val result = task.toResult()
            runCatching {
                transport.sendResult(result, task.sourceAddress)
            }.onSuccess {
                val now = System.currentTimeMillis()
                dao.completeTask(task.taskId, result.status, task.reply, task.error, now)
            }
        }
    }

    private fun handleResult(
        context: Context,
        dao: RemoteDao,
        transport: RemoteMailTransport,
        config: RemoteMailConfig,
        poll: RemoteMailPollResult,
        message: RemoteResultMessage
    ) {
        val result = message.result
        val localTask = dao.findTaskById(result.taskId) ?: return
        val now = System.currentTimeMillis()
        val inserted = dao.insertResultAndSyncState(
            RemoteResultEntity(result.taskId, result.status, result.reply, result.error, now),
            RemoteSyncStateEntity("result:${result.taskId}", result.status, now)
        )
        dao.completeTask(localTask.taskId, result.status, result.reply, result.error, now)
        dao.markProcessedIfNew(
            RemoteProcessedMessageEntity(
                config.accountId.toString(), poll.folder, poll.uidValidity,
                message.uid, message.messageId, result.taskId, now
            )
        )
        transport.markSeen(message.uid, poll.folder)
        RemoteUi.updateResult(context, result.taskId, result.status, result.reply, result.sourceDevice)
        if (inserted) {
            EventHub.post(EventInfo(
                "remote_result",
                "Walter на ${result.sourceDevice}",
                "Результат удалённого задания",
                result.reply,
                now,
                note = result.taskId
            ), context)
            RemoteUi.notifyResult(context, result.taskId, result.sourceDevice)
            dao.markResultNotified(result.taskId)
        }
    }

    private suspend fun handleInboundTask(
        context: Context,
        dao: RemoteDao,
        transport: RemoteMailTransport,
        config: RemoteMailConfig,
        poll: RemoteMailPollResult,
        message: RemoteTaskMessage
    ) {
        val task = message.task
        val existing = dao.findTaskByIdempotencyKey(task.idempotencyKey)
        if (existing != null) {
            if (existing.state == "pending_result") {
                runCatching { transport.sendResult(existing.toResult(), existing.sourceAddress) }
                    .onSuccess {
                        val now = System.currentTimeMillis()
                        dao.completeTask(existing.taskId, existing.toResult().status, existing.reply, existing.error, now)
                        markProcessed(dao, config, poll, message, existing.taskId, now)
                        transport.markSeen(message.uid, poll.folder)
                    }
            } else if (existing.state == "running") {
                val failed = existing.copy(
                    state = "pending_result",
                    reply = "Предыдущий worker был остановлен до формирования результата. Задание не выполняется повторно автоматически.",
                    error = "worker restarted before completion"
                )
                dao.completeTask(failed.taskId, failed.state, failed.reply, failed.error, System.currentTimeMillis())
                runCatching { transport.sendResult(failed.toResult(), failed.sourceAddress) }
                    .onSuccess {
                        val now = System.currentTimeMillis()
                        dao.completeTask(failed.taskId, "failed", failed.reply, failed.error, now)
                        markProcessed(dao, config, poll, message, failed.taskId, now)
                        transport.markSeen(message.uid, poll.folder)
                    }
            } else {
                markProcessed(dao, config, poll, message, existing.taskId, System.currentTimeMillis())
                transport.markSeen(message.uid, poll.folder)
            }
            return
        }

        val now = System.currentTimeMillis()
        val inserted = dao.insertTask(task.toEntity("running", now).copy(startedAt = now))
        if (inserted == -1L) return
        EventHub.post(EventInfo(
            "remote_task",
            "Walter на ${task.sourceDevice}",
            "Удалённое задание на исполнение",
            task.query,
            now,
            note = task.taskId
        ), context)
        RemoteUi.notifyIncomingTask(context, task.taskId, task.sourceDevice)
        val completed = runCatching { RemoteAgentRunner.execute(context, task.query) }
            .fold(
                onSuccess = { reply -> task.toEntity("pending_result", System.currentTimeMillis()).copy(reply = reply) },
                onFailure = { error ->
                    task.toEntity("pending_result", System.currentTimeMillis()).copy(
                        reply = error.message ?: "Remote task failed",
                        error = (error.message ?: error.javaClass.simpleName).take(500)
                    )
                }
            )
        dao.completeTask(completed.taskId, completed.state, completed.reply, completed.error, System.currentTimeMillis())
        val result = completed.toResult()
        runCatching { transport.sendResult(result, task.sourceAddress) }
            .onSuccess {
                val finishedAt = System.currentTimeMillis()
                dao.completeTask(task.taskId, result.status, completed.reply, completed.error, finishedAt)
                markProcessed(dao, config, poll, message, task.taskId, finishedAt)
                transport.markSeen(message.uid, poll.folder)
            }
    }

    private fun markProcessed(
        dao: RemoteDao,
        config: RemoteMailConfig,
        poll: RemoteMailPollResult,
        message: RemoteTaskMessage,
        taskId: String,
        now: Long
    ) {
        dao.markProcessedIfNew(
            RemoteProcessedMessageEntity(
                config.accountId.toString(), poll.folder, poll.uidValidity,
                message.uid, message.messageId, taskId, now
            )
        )
    }

    private fun configAndAccount(context: Context): Pair<RemoteMailConfig, MailAccount> {
        val prefs = context.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val config = RemoteMailSettings.load(prefs)
        val error = config.validationError()
        require(error == null) { error ?: "Remote Mail configuration invalid" }
        val password = RemoteMailSettings.readPassword(context, prefs)
        require(password.isNotBlank()) { "Remote Mail password не задан" }
        return config to config.toAccount(password)
    }

    private fun TaskEnvelope.toEntity(state: String, now: Long) = RemoteTaskEntity(
        taskId = taskId,
        idempotencyKey = idempotencyKey,
        sourceDevice = sourceDevice,
        targetDevice = targetDevice,
        sourceAddress = sourceAddress,
        targetAddress = targetAddress,
        conversation = conversation,
        query = query,
        state = state,
        createdAt = now,
        updatedAt = now
    )

    private fun RemoteTaskEntity.toEnvelope() = TaskEnvelope(
        version = 1,
        taskId = taskId,
        idempotencyKey = idempotencyKey,
        sourceDevice = sourceDevice,
        targetDevice = targetDevice,
        sourceAddress = sourceAddress,
        targetAddress = targetAddress,
        conversation = conversation,
        query = query,
        createdAt = Instant.ofEpochMilli(createdAt).toString()
    )

    private fun RemoteTaskEntity.toResult() = ResultEnvelope(
        version = 1,
        taskId = taskId,
        sourceDevice = targetDevice,
        targetDevice = sourceDevice,
        status = if (error.isNullOrBlank()) "succeeded" else "failed",
        reply = reply.orEmpty(),
        error = error,
        completedAt = Instant.now().toString()
    )

    private fun taskFromJson(raw: String): TaskEnvelope {
        val o = JSONObject(raw)
        return TaskEnvelope(
            version = o.optInt("version", 1),
            taskId = o.optString("task_id"),
            idempotencyKey = o.optString("idempotency_key"),
            sourceDevice = o.optString("source_device"),
            targetDevice = o.optString("target_device"),
            sourceAddress = o.optString("source_address"),
            targetAddress = o.optString("target_address"),
            conversation = o.optString("conversation"),
            query = o.optString("query"),
            createdAt = o.optString("created_at")
        )
    }
}
