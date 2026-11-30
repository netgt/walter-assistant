package com.example.dispatcher

import android.content.SharedPreferences
import org.json.JSONObject

/** Состояние фоновых алертов, не доступное для подделки через watchParam модели. */
object BackgroundAlertState {
    private const val COMPLETED = "bg_alert_completed_deadlines"
    private const val DELIVERED = "bg_alert_delivered_payloads"

    private fun json(prefs: SharedPreferences, key: String): JSONObject =
        runCatching { JSONObject(prefs.getString(key, "{}")) }.getOrDefault(JSONObject())

    fun isCompleted(prefs: SharedPreferences, id: Long, deadline: Long): Boolean =
        json(prefs, COMPLETED).optLong(id.toString(), 0) == deadline

    fun markCompleted(prefs: SharedPreferences, id: Long, deadline: Long) {
        val o = json(prefs, COMPLETED)
        o.put(id.toString(), deadline)
        prefs.edit().putString(COMPLETED, o.toString()).commit()
    }

    fun isDuplicate(prefs: SharedPreferences, id: Long, text: String): Boolean =
        json(prefs, DELIVERED).optString(id.toString()) == text

    fun markDelivered(prefs: SharedPreferences, id: Long, text: String) {
        val o = json(prefs, DELIVERED)
        o.put(id.toString(), text)
        prefs.edit().putString(DELIVERED, o.toString()).commit()
    }
}
