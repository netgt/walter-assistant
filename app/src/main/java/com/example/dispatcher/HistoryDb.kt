package com.example.dispatcher

import android.content.Context
import android.content.SharedPreferences
import androidx.room.Dao
import androidx.room.Database
import androidx.room.Entity
import androidx.room.Fts4
import androidx.room.Insert
import androidx.room.OnConflictStrategy
import androidx.room.PrimaryKey
import androidx.room.Query
import androidx.room.Room
import androidx.room.RoomDatabase
import org.json.JSONObject

/** Строка полной истории для FTS5. */
@Entity(tableName = "history")
data class HistoryEntity(
    @PrimaryKey(autoGenerate = true) val id: Long = 0,
    val fromUser: Boolean,
    val text: String,
    val source: String,
    val seq: Int
)

/** Полнотекстовый индекс Room FTS4 над history (индексация текста и источника). */
@Fts4(contentEntity = HistoryEntity::class)
@Entity(tableName = "history_fts")
data class HistoryFts(
    @PrimaryKey val rowid: Long,
    val text: String,
    val source: String
)

@Dao
interface HistoryDao {
    @Insert(onConflict = OnConflictStrategy.IGNORE)
    fun insertAll(rows: List<HistoryEntity>)

    @Query("SELECT COUNT(*) FROM history")
    fun count(): Int

    @Query("DELETE FROM history")
    fun clear()

    @Query(
        "SELECT h.id, h.fromUser, h.text, h.source, h.seq FROM history h " +
            "JOIN history_fts f ON h.id = f.rowid WHERE history_fts MATCH :query LIMIT :limit"
    )
    fun search(query: String, limit: Int): List<HistoryEntity>
}

@Database(entities = [HistoryEntity::class, HistoryFts::class], version = 1, exportSchema = false)
abstract class WalterHistoryDb : RoomDatabase() {
    abstract fun dao(): HistoryDao

    companion object {
        @Volatile
        private var instance: WalterHistoryDb? = null

        fun get(context: Context): WalterHistoryDb = instance ?: synchronized(this) {
            instance ?: Room.databaseBuilder(
                context.applicationContext,
                WalterHistoryDb::class.java,
                "walter_history.db"
            ).fallbackToDestructiveMigration().build().also { instance = it }
        }
    }
}

/** Синхронизация Room/FTS5 с основным хранилищем и поиск по всей истории. */
object HistoryStore {
    private const val KEY_INITIALIZED = "history_fts_initialized"
    private const val KEY_THREAD_COUNTS = "history_fts_thread_counts"

    // Комнатные операции из UI-потока (persist/saveThread) идут через один фоновый исполнитель.
    private val dbExecutor = java.util.concurrent.Executors.newSingleThreadExecutor { r ->
        Thread(r, "walter-history-db")
    }

    fun ensureInitialized(
        context: Context,
        prefs: SharedPreferences,
        main: List<Msg>,
        threads: Map<String, List<Msg>>
    ) {
        if (prefs.getBoolean(KEY_INITIALIZED, false)) return
        rebuild(context, prefs, main, threads)
        prefs.edit().putBoolean(KEY_INITIALIZED, true).apply()
    }

    private fun rebuild(
        context: Context,
        prefs: SharedPreferences,
        main: List<Msg>,
        threads: Map<String, List<Msg>>
    ) {
        val db = WalterHistoryDb.get(context)
        db.dao().clear()
        val rows = mutableListOf<HistoryEntity>()
        main.forEachIndexed { i, m ->
            val text = HistorySearch.textOf(m)
            if (text.isNotBlank()) rows += HistoryEntity(0, m.fromUser, text, "Основной чат", i + 1)
        }
        val counts = JSONObject()
        threads.forEach { (key, list) ->
            list.forEachIndexed { i, m ->
                val text = HistorySearch.textOf(m)
                if (text.isNotBlank()) rows += HistoryEntity(0, m.fromUser, text, key, i + 1)
            }
            counts.put(key, list.size)
        }
        if (rows.isNotEmpty()) db.dao().insertAll(rows)
        prefs.edit().putString(KEY_THREAD_COUNTS, counts.toString()).apply()
    }

    /** Инкрементальная синхронизация основного чата: новые сообщения добавляются в индекс. */
    fun syncMain(context: Context, main: List<Msg>) {
        if (main.isEmpty()) return
        val ctx = context.applicationContext
        dbExecutor.execute {
            val db = WalterHistoryDb.get(ctx)
            val stored = db.dao().count()
            if (stored >= main.size) return@execute
            val rows = mutableListOf<HistoryEntity>()
            for (i in stored until main.size) {
                val text = HistorySearch.textOf(main[i])
                if (text.isNotBlank()) rows += HistoryEntity(0, main[i].fromUser, text, "Основной чат", i + 1)
            }
            if (rows.isNotEmpty()) db.dao().insertAll(rows)
        }
    }

    /** Инкрементальная синхронизация ветки: новые сообщения добавляются в индекс. */
    fun syncThread(context: Context, prefs: SharedPreferences, key: String, list: List<Msg>) {
        if (list.isEmpty()) return
        val ctx = context.applicationContext
        dbExecutor.execute {
            val counts = runCatching { JSONObject(prefs.getString(KEY_THREAD_COUNTS, null) ?: "{}") }.getOrDefault(JSONObject())
            val previous = counts.optInt(key, 0)
            if (previous >= list.size) return@execute
            val db = WalterHistoryDb.get(ctx)
            val rows = mutableListOf<HistoryEntity>()
            for (i in previous until list.size) {
                val text = HistorySearch.textOf(list[i])
                if (text.isNotBlank()) rows += HistoryEntity(0, list[i].fromUser, text, key, i + 1)
            }
            if (rows.isNotEmpty()) db.dao().insertAll(rows)
            counts.put(key, list.size)
            prefs.edit().putString(KEY_THREAD_COUNTS, counts.toString()).apply()
        }
    }

    fun search(context: Context, query: String, limit: Int = 40): List<HistoryHit> {
        val fts = HistorySearch.ftsQuery(query)
        if (fts == "\"\"") return emptyList()
        return WalterHistoryDb.get(context).dao().search(fts, limit)
            .map { HistoryHit(it.source, it.seq, it.fromUser, it.text, 1) }
    }

    fun count(context: Context): Int = WalterHistoryDb.get(context).dao().count()
}
