package com.example.dispatcher

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.workDataOf
import org.json.JSONObject
import java.util.concurrent.TimeUnit

/** Единый WorkManager-планировщик: интервалы, ежедневное/месячное время, дедлайны. */
object BackgroundAlertScheduler {
    private const val IDS = "bg_alert_ids"
    private const val KINDS = "bg_alert_kinds"
    private const val NEXT = "bg_alert_next"
    private const val NAMES = "bg_alert_names"

    private fun json(prefs: android.content.SharedPreferences, key: String): JSONObject =
        runCatching { JSONObject(prefs.getString(key, "{}")) }.getOrDefault(JSONObject())

    private fun saveJson(prefs: android.content.SharedPreferences, key: String, o: JSONObject) {
        prefs.edit().putString(key, o.toString()).commit()
    }

    @Synchronized
    fun sync(ctx: Context) {
        val app = ctx.applicationContext
        val prefs = app.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val manager = WorkManager.getInstance(app)
        val alerts = AlertStore.load(prefs)
        val disabled = WatchEngine.disabledFromJson(prefs.getString(WatchEngine.KEY_DISABLED, null))
        val active = if (LocalModelStore.mode(prefs) == ModelMode.LOCAL) emptySet() else alerts.filter { alert ->
            WatchEngine.isEnabled(alert.id, disabled) && AlertSchedule.isBackground(alert) &&
                !isCompleted(prefs, alert)
        }.map { it.id }.toSet()
        val previous = prefs.getString(IDS, "").orEmpty().split(',').mapNotNull { it.toLongOrNull() }.toSet()
        val names = json(prefs, NAMES)
        val kinds = json(prefs, KINDS)
        val next = json(prefs, NEXT)

        (previous - active).forEach { id ->
            names.optString(id.toString()).takeIf { it.isNotBlank() }?.let { manager.cancelUniqueWork(it) }
            manager.cancelUniqueWork("bg_alert_$id")
            manager.cancelUniqueWork("tg_alert_$id") // миграция старого Telegram-контура
            names.remove(id.toString())
            kinds.remove(id.toString())
            next.remove(id.toString())
        }
        // На всякий случай гасим старые Telegram-работы и у существующих алертов.
        alerts.forEach { manager.cancelUniqueWork("tg_alert_${it.id}") }

        active.forEach { id ->
            val alert = alerts.first { it.id == id }
            val kind = AlertSchedule.kind(alert)
            if (kinds.optString(id.toString()) != kind) {
                names.optString(id.toString()).takeIf { it.isNotBlank() }?.let { manager.cancelUniqueWork(it) }
                manager.cancelUniqueWork("bg_alert_$id")
            }
            if (kind == "interval") {
                val request = PeriodicWorkRequestBuilder<BackgroundAlertWorker>(
                    alert.watchEvery.toLong().coerceAtLeast(15), TimeUnit.MINUTES
                ).setInputData(workDataOf("alertId" to id))
                    .setConstraints(networkConstraints())
                    .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
                    .build()
                manager.enqueueUniquePeriodicWork("bg_alert_$id", ExistingPeriodicWorkPolicy.UPDATE, request)
                next.remove(id.toString())
                names.put(id.toString(), "bg_alert_$id")
            } else {
                val at = AlertSchedule.nextTrigger(alert, System.currentTimeMillis()) ?: return@forEach
                val oldAt = next.optLong(id.toString(), 0)
                if (oldAt == at && kinds.optString(id.toString()) == kind) return@forEach
                names.optString(id.toString()).takeIf { it.isNotBlank() && oldAt != at }?.let {
                    manager.cancelUniqueWork(it)
                }
                val workName = "bg_alert_${id}_$at"
                val request = OneTimeWorkRequestBuilder<BackgroundAlertWorker>()
                    .setInputData(workDataOf("alertId" to id, "expectedRunAt" to at))
                    .setInitialDelay((at - System.currentTimeMillis()).coerceAtLeast(0), TimeUnit.MILLISECONDS)
                    .setConstraints(networkConstraints())
                    .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
                    .build()
                manager.enqueueUniqueWork(workName, ExistingWorkPolicy.REPLACE, request)
                names.put(id.toString(), workName)
                next.put(id.toString(), at)
            }
            kinds.put(id.toString(), kind)
        }
        prefs.edit().putString(IDS, active.sorted().joinToString(",")).commit()
        saveJson(prefs, KINDS, kinds)
        saveJson(prefs, NEXT, next)
        saveJson(prefs, NAMES, names)
    }

    private fun isCompleted(prefs: android.content.SharedPreferences, alert: AlertDef): Boolean {
        val deadline = AlertSchedule.deadlineMillis(AlertSchedule.params(alert)) ?: return false
        return BackgroundAlertState.isCompleted(prefs, alert.id, deadline)
    }

    /** Вызывается после валидного terminal-результата; дедлайн завершается один раз. */
    fun onFinished(ctx: Context, alert: AlertDef) {
        val prefs = ctx.applicationContext.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val deadline = AlertSchedule.deadlineMillis(AlertSchedule.params(alert))
        if (deadline != null) BackgroundAlertState.markCompleted(prefs, alert.id, deadline)
        if (AlertSchedule.kind(alert) == "time" || deadline != null) {
            val next = json(prefs, NEXT)
            next.remove(alert.id.toString())
            saveJson(prefs, NEXT, next)
            sync(ctx)
        }
    }

    private fun networkConstraints(): Constraints =
        Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()
}
