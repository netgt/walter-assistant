package com.example.dispatcher

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import org.json.JSONArray
import org.json.JSONObject

object RemoteMailBus {
    private val _changes = MutableStateFlow(0L)
    val changes: StateFlow<Long> = _changes
    fun notifyChanged() { _changes.value = System.currentTimeMillis() }
}

object RemoteUi {
    fun appendOutbound(context: Context, taskId: String, device: String, query: String, state: String) {
        val prefs = context.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val arr = runCatching { JSONArray(prefs.getString(Prefs.KEY_MESSAGES, "[]")) }.getOrDefault(JSONArray())
        arr.put(JSONObject()
            .put("u", false)
            .put("t", "Удалённое задание для **$device**\n\n$query")
            .put("rid", taskId)
            .put("rst", state))
        prefs.edit().putString(Prefs.KEY_MESSAGES, arr.toString()).commit()
        RemoteMailBus.notifyChanged()
    }

    fun updateStatus(context: Context, taskId: String, state: String) {
        val prefs = context.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val arr = runCatching { JSONArray(prefs.getString(Prefs.KEY_MESSAGES, "[]")) }.getOrDefault(JSONArray())
        for (i in 0 until arr.length()) {
            val o = arr.optJSONObject(i) ?: continue
            if (o.optString("rid") == taskId) o.put("rst", state)
        }
        prefs.edit().putString(Prefs.KEY_MESSAGES, arr.toString()).commit()
        RemoteMailBus.notifyChanged()
    }

    fun updateResult(context: Context, taskId: String, status: String, reply: String, sourceDevice: String) {
        val prefs = context.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val arr = runCatching { JSONArray(prefs.getString(Prefs.KEY_MESSAGES, "[]")) }.getOrDefault(JSONArray())
        var found = false
        for (i in 0 until arr.length()) {
            val o = arr.optJSONObject(i) ?: continue
            if (o.optString("rid") != taskId) continue
            o.put("t", "Walter на **$sourceDevice**\n\n${reply.ifBlank { "Удалённое задание завершилось: $status" }}")
                .put("rst", status)
            found = true
            break
        }
        if (!found) {
            arr.put(JSONObject().put("u", false).put("t", "Walter на **$sourceDevice**\n\n$reply")
                .put("rid", taskId).put("rst", status))
        }
        prefs.edit().putString(Prefs.KEY_MESSAGES, arr.toString()).commit()
        RemoteMailBus.notifyChanged()
    }

    fun notifyResult(context: Context, taskId: String, sourceDevice: String) =
        notify(context, taskId, "Walter на $sourceDevice", "Готов результат удалённого задания")

    fun notifyIncomingTask(context: Context, taskId: String, sourceDevice: String) =
        notify(context, taskId, "Walter на $sourceDevice", "Новое удалённое задание на исполнение")

    private fun notify(context: Context, taskId: String, title: String, text: String) {
        val nm = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        runCatching {
            nm.createNotificationChannel(NotificationChannel("walter_watch", "Умные алерты Walter", NotificationManager.IMPORTANCE_DEFAULT))
        }
        val intent = Intent(context, MainActivity::class.java)
            .putExtra("remoteTaskId", taskId)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        val pi = PendingIntent.getActivity(
            context, taskId.hashCode(), intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val notification = Notification.Builder(context, "walter_watch")
            .setSmallIcon(android.R.drawable.ic_dialog_info)
            .setContentTitle(title)
            .setContentText(text)
            .setContentIntent(pi)
            .setAutoCancel(true)
            .setColorized(true)
            .setColor(0xFF3B5F9E.toInt())
            .build()
        runCatching { nm.notify("remote-$taskId", taskId.hashCode(), notification) }
            .onSuccess { DebugLog.log("remote-notify", "shown $taskId") }
            .onFailure { DebugLog.log("remote-notify", "failed ${it.javaClass.simpleName}") }
    }
}
