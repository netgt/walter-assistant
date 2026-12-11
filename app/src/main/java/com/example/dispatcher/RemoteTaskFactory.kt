package com.example.dispatcher

import java.time.Instant

/** Чистая фабрика TaskEnvelope: отделяет device_id от email local-part. */
object RemoteTaskFactory {
    fun create(
        config: RemoteMailConfig,
        account: MailAccount,
        target: String,
        query: String,
        conversation: String,
        targetDeviceId: String,
        id: String,
        nowMillis: Long
    ): TaskEnvelope {
        require(query.isNotBlank()) { "Пустой запрос удалённого задания" }
        require(target.contains('@')) { "Не найден email получателя для $target. Выбери alias из Remote Tasks или укажи email." }
        return TaskEnvelope(
            version = 1,
            taskId = id,
            idempotencyKey = "${config.deviceId}:$id",
            sourceDevice = config.deviceId,
            targetDevice = targetDeviceId.ifBlank { target.substringBefore('@') },
            sourceAddress = account.user,
            targetAddress = target,
            conversation = conversation.ifBlank { "remote-${config.deviceId}" },
            query = query.take(20_000),
            createdAt = Instant.ofEpochMilli(nowMillis).toString()
        )
    }
}
