package com.example.dispatcher

import android.content.Context
import androidx.room.ColumnInfo
import androidx.room.Dao
import androidx.room.Database
import androidx.room.Entity
import androidx.room.Index
import androidx.room.Insert
import androidx.room.OnConflictStrategy
import androidx.room.PrimaryKey
import androidx.room.Query
import androidx.room.Room
import androidx.room.RoomDatabase
import androidx.room.Transaction

/** All timestamps in this store are Unix epoch milliseconds. */
@Entity(
    tableName = "remote_tasks",
    indices = [
        Index(value = ["idempotency_key"], unique = true),
        Index(value = ["state"])
    ]
)
data class RemoteTaskEntity(
    @PrimaryKey
    @ColumnInfo(name = "task_id")
    val taskId: String,
    @ColumnInfo(name = "idempotency_key")
    val idempotencyKey: String,
    @ColumnInfo(name = "source_device")
    val sourceDevice: String,
    @ColumnInfo(name = "target_device")
    val targetDevice: String,
    @ColumnInfo(name = "source_address")
    val sourceAddress: String,
    @ColumnInfo(name = "target_address")
    val targetAddress: String,
    val conversation: String,
    val query: String,
    val state: String,
    val reply: String? = null,
    val error: String? = null,
    @ColumnInfo(name = "created_at")
    val createdAt: Long,
    @ColumnInfo(name = "updated_at")
    val updatedAt: Long,
    @ColumnInfo(name = "started_at")
    val startedAt: Long? = null,
    @ColumnInfo(name = "completed_at")
    val completedAt: Long? = null
)

@Entity(
    tableName = "remote_results",
    indices = [Index(value = ["notified", "created_at"])]
)
data class RemoteResultEntity(
    @PrimaryKey
    @ColumnInfo(name = "task_id")
    val taskId: String,
    val status: String,
    val reply: String? = null,
    val error: String? = null,
    @ColumnInfo(name = "created_at")
    val createdAt: Long,
    val notified: Boolean = false
)

/**
 * Durable outbound task JSON. New rows start in `pending`; a sender moves them to
 * `sending`, then to `pending` for retry or to a terminal state such as `sent`/`failed`.
 */
@Entity(
    tableName = "remote_outbox",
    indices = [
        Index(value = ["idempotency_key"], unique = true),
        Index(value = ["task_id"]),
        Index(value = ["state", "next_attempt_at", "created_at"])
    ]
)
data class RemoteOutboxEntity(
    @PrimaryKey(autoGenerate = true)
    val id: Long = 0,
    @ColumnInfo(name = "task_id")
    val taskId: String,
    @ColumnInfo(name = "idempotency_key")
    val idempotencyKey: String,
    @ColumnInfo(name = "task_json")
    val taskJson: String,
    val state: String = "pending",
    val attempts: Int = 0,
    @ColumnInfo(name = "created_at")
    val createdAt: Long,
    @ColumnInfo(name = "updated_at")
    val updatedAt: Long,
    @ColumnInfo(name = "last_attempt_at")
    val lastAttemptAt: Long? = null,
    @ColumnInfo(name = "next_attempt_at")
    val nextAttemptAt: Long? = null,
    @ColumnInfo(name = "last_error")
    val lastError: String? = null
)

@Entity(
    tableName = "remote_processed_messages",
    primaryKeys = ["account_id", "folder", "uidvalidity", "uid"],
    indices = [
        Index(value = ["message_id"]),
        Index(value = ["task_id"])
    ]
)
data class RemoteProcessedMessageEntity(
    @ColumnInfo(name = "account_id")
    val accountId: String,
    val folder: String,
    val uidvalidity: Long,
    val uid: Long,
    @ColumnInfo(name = "message_id")
    val messageId: String? = null,
    @ColumnInfo(name = "task_id")
    val taskId: String? = null,
    @ColumnInfo(name = "processed_at")
    val processedAt: Long
)

@Entity(tableName = "remote_sync_state")
data class RemoteSyncStateEntity(
    @PrimaryKey
    @ColumnInfo(name = "key")
    val key: String,
    @ColumnInfo(name = "value")
    val value: String,
    @ColumnInfo(name = "updated_at")
    val updatedAt: Long
)

@Dao
interface RemoteDao {
    // Tasks
    @Insert(onConflict = OnConflictStrategy.IGNORE)
    fun insertTask(task: RemoteTaskEntity): Long

    @Query("SELECT * FROM remote_tasks WHERE task_id = :taskId LIMIT 1")
    fun findTaskById(taskId: String): RemoteTaskEntity?

    @Query("SELECT * FROM remote_tasks WHERE idempotency_key = :idempotencyKey LIMIT 1")
    fun findTaskByIdempotencyKey(idempotencyKey: String): RemoteTaskEntity?

    @Query("SELECT * FROM remote_tasks WHERE state = :state ORDER BY updated_at ASC LIMIT :limit")
    fun tasksByState(state: String, limit: Int): List<RemoteTaskEntity>

    @Query("UPDATE remote_tasks SET state = :state, updated_at = :updatedAt WHERE task_id = :taskId")
    fun updateTaskState(taskId: String, state: String, updatedAt: Long): Int

    @Query(
        "UPDATE remote_tasks SET state = 'running', started_at = :startedAt, " +
            "updated_at = :startedAt WHERE task_id = :taskId"
    )
    fun markTaskRunning(taskId: String, startedAt: Long): Int

    @Query(
        "UPDATE remote_tasks SET state = :state, reply = :reply, error = :error, " +
            "completed_at = :completedAt, updated_at = :completedAt WHERE task_id = :taskId"
    )
    fun completeTask(
        taskId: String,
        state: String,
        reply: String?,
        error: String?,
        completedAt: Long
    ): Int

    /** Atomically persists a new outbound task and its durable outbox entry. */
    @Transaction
    fun enqueueTask(task: RemoteTaskEntity, outbox: RemoteOutboxEntity): Boolean {
        require(task.taskId == outbox.taskId) { "Task and outbox taskId must match" }
        require(task.idempotencyKey == outbox.idempotencyKey) {
            "Task and outbox idempotencyKey must match"
        }
        if (findTaskById(task.taskId) != null ||
            findTaskByIdempotencyKey(task.idempotencyKey) != null ||
            findOutboxByTaskId(outbox.taskId) != null ||
            findOutboxByIdempotencyKey(outbox.idempotencyKey) != null ||
            (outbox.id != 0L && findOutboxById(outbox.id) != null)
        ) {
            return false
        }
        if (insertTask(task) == -1L || insertOutbox(outbox) == -1L) {
            // Roll back the first insert if an unexpected conflict hit the second one.
            throw IllegalStateException("Could not atomically enqueue remote task")
        }
        return true
    }

    // Results
    @Insert(onConflict = OnConflictStrategy.IGNORE)
    fun insertResult(result: RemoteResultEntity): Long

    @Query("SELECT * FROM remote_results WHERE task_id = :taskId LIMIT 1")
    fun findResultByTaskId(taskId: String): RemoteResultEntity?

    @Query("SELECT * FROM remote_results WHERE notified = 0 ORDER BY created_at ASC LIMIT :limit")
    fun unnotifiedResults(limit: Int): List<RemoteResultEntity>

    @Query("UPDATE remote_results SET notified = 1 WHERE task_id = :taskId")
    fun markResultNotified(taskId: String): Int

    /**
     * Ignores a duplicate result but still advances the sync cursor. Returns true only
     * when the result was newly inserted; both writes commit in the same transaction.
     */
    @Transaction
    fun insertResultAndSyncState(
        result: RemoteResultEntity,
        syncState: RemoteSyncStateEntity
    ): Boolean {
        val inserted = insertResult(result) != -1L
        upsertSyncState(syncState)
        return inserted
    }

    // Outbox
    @Insert(onConflict = OnConflictStrategy.IGNORE)
    fun insertOutbox(outbox: RemoteOutboxEntity): Long

    @Query("SELECT * FROM remote_outbox WHERE id = :id LIMIT 1")
    fun findOutboxById(id: Long): RemoteOutboxEntity?

    @Query("SELECT * FROM remote_outbox WHERE task_id = :taskId LIMIT 1")
    fun findOutboxByTaskId(taskId: String): RemoteOutboxEntity?

    @Query("SELECT * FROM remote_outbox WHERE idempotency_key = :idempotencyKey LIMIT 1")
    fun findOutboxByIdempotencyKey(idempotencyKey: String): RemoteOutboxEntity?

    @Query(
        "SELECT * FROM remote_outbox WHERE state = 'pending' " +
            "AND (next_attempt_at IS NULL OR next_attempt_at <= :now) " +
            "ORDER BY created_at ASC, id ASC LIMIT :limit"
    )
    fun pendingOutbox(now: Long, limit: Int): List<RemoteOutboxEntity>

    @Query("UPDATE remote_outbox SET state = :state, updated_at = :updatedAt WHERE id = :id")
    fun updateOutboxState(id: Long, state: String, updatedAt: Long): Int

    /**
     * Atomically claims an eligible pending row and increments its attempt count.
     * A return value of 0 means another sender already claimed it or it is not due.
     */
    @Query(
        "UPDATE remote_outbox SET state = 'sending', attempts = attempts + 1, " +
            "last_attempt_at = :attemptedAt, updated_at = :attemptedAt, last_error = NULL " +
            "WHERE id = :id AND state = 'pending' " +
            "AND (next_attempt_at IS NULL OR next_attempt_at <= :attemptedAt)"
    )
    fun markOutboxSending(id: Long, attemptedAt: Long): Int

    /** Finishes a claimed send with `pending` (retry), `sent`, `failed`, or another state. */
    @Query(
        "UPDATE remote_outbox SET state = :state, updated_at = :updatedAt, " +
            "next_attempt_at = :nextAttemptAt, last_error = :lastError " +
            "WHERE id = :id AND state = 'sending'"
    )
    fun finishOutboxAttempt(
        id: Long,
        state: String,
        updatedAt: Long,
        nextAttemptAt: Long?,
        lastError: String?
    ): Int

    @Query("UPDATE remote_outbox SET state = 'pending', updated_at = :updatedAt WHERE state = 'sending'")
    fun recoverSendingOutbox(updatedAt: Long): Int

    // Processed incoming messages
    @Query(
        "SELECT EXISTS(SELECT 1 FROM remote_processed_messages WHERE " +
            "account_id = :accountId AND folder = :folder " +
            "AND uidvalidity = :uidvalidity AND uid = :uid)"
    )
    fun isProcessed(accountId: String, folder: String, uidvalidity: Long, uid: Long): Boolean

    @Query(
        "SELECT EXISTS(SELECT 1 FROM remote_processed_messages WHERE " +
            "(:messageId IS NOT NULL AND message_id = :messageId) " +
            "OR (:taskId IS NOT NULL AND task_id = :taskId))"
    )
    fun isProcessedFallback(messageId: String?, taskId: String?): Boolean

    @Insert(onConflict = OnConflictStrategy.IGNORE)
    fun insertProcessed(message: RemoteProcessedMessageEntity): Long

    /** Atomically checks both the stable IMAP key and fallback IDs before inserting. */
    @Transaction
    fun markProcessedIfNew(message: RemoteProcessedMessageEntity): Boolean {
        if (isProcessed(message.accountId, message.folder, message.uidvalidity, message.uid) ||
            isProcessedFallback(message.messageId, message.taskId)
        ) {
            return false
        }
        return insertProcessed(message) != -1L
    }

    // Sync key/value state
    @Query("SELECT value FROM remote_sync_state WHERE key = :key LIMIT 1")
    fun getSyncValue(key: String): String?

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    fun upsertSyncState(state: RemoteSyncStateEntity)

    fun setSyncValue(key: String, value: String, updatedAt: Long) {
        upsertSyncState(RemoteSyncStateEntity(key, value, updatedAt))
    }
}

@Database(
    entities = [
        RemoteTaskEntity::class,
        RemoteResultEntity::class,
        RemoteOutboxEntity::class,
        RemoteProcessedMessageEntity::class,
        RemoteSyncStateEntity::class
    ],
    version = 1,
    exportSchema = false
)
abstract class WalterRemoteDb : RoomDatabase() {
    abstract fun dao(): RemoteDao

    companion object {
        @Volatile
        private var instance: WalterRemoteDb? = null

        fun get(context: Context): WalterRemoteDb = instance ?: synchronized(this) {
            instance ?: Room.databaseBuilder(
                context.applicationContext,
                WalterRemoteDb::class.java,
                "walter_remote.db"
            ).build().also { instance = it }
        }
    }
}
