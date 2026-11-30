package com.example.dispatcher

import android.content.SharedPreferences
import org.json.JSONObject

/** Подтверждение внешней доставки хранится отдельно от model-authored watchParam. */
object DeliveryApproval {
    private const val KEY = "alert_delivery_approved"

    private fun canonical(alert: AlertDef): String =
        "${alert.name}|${AlertSchedule.delivery(alert)}|${AlertSchedule.deliveryTarget(alert).trim()}"

    fun approve(prefs: SharedPreferences, alert: AlertDef) {
        val o = runCatching { JSONObject(prefs.getString(KEY, "{}")) }.getOrDefault(JSONObject())
        o.put(alert.id.toString(), canonical(alert))
        prefs.edit().putString(KEY, o.toString()).apply()
    }

    fun isApproved(prefs: SharedPreferences, alert: AlertDef): Boolean {
        val o = runCatching { JSONObject(prefs.getString(KEY, "{}")) }.getOrNull() ?: return false
        return o.optString(alert.id.toString()) == canonical(alert)
    }

    fun revoke(prefs: SharedPreferences, alertId: Long) {
        val o = runCatching { JSONObject(prefs.getString(KEY, "{}")) }.getOrDefault(JSONObject())
        o.remove(alertId.toString())
        prefs.edit().putString(KEY, o.toString()).apply()
    }
}
