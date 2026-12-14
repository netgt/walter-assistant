package com.example.dispatcher

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject

/** Последние уже прочитанные письма; offline-режим не делает IMAP-запросов. */
object OfflineMailCache {
    private const val KEY = "offline_mail_cache"

    fun save(context: Context, items: List<MailStore.MailItem>) {
        val prefs = context.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val arr = JSONArray()
        items.take(20).forEach { m ->
            arr.put(JSONObject()
                .put("from", m.from).put("subject", m.subject).put("date", m.date)
                .put("body", m.body.take(1200)).put("at", m.at))
        }
        SecurePrefs.write(context, prefs, KEY, arr.toString())
    }

    fun read(context: Context): String {
        val prefs = context.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val raw = SecurePrefs.read(context, prefs, KEY, "")
        val arr = runCatching { JSONArray(raw) }.getOrNull() ?: return "Офлайн: сохранённой почты пока нет. Сначала прочитай её онлайн."
        if (arr.length() == 0) return "Офлайн: сохранённой почты пока нет. Сначала прочитай её онлайн."
        val out = StringBuilder("Сохранённая почта (офлайн):\n")
        for (i in 0 until arr.length()) {
            val m = arr.getJSONObject(i)
            out.append("\n• ").append(m.optString("from"))
                .append(" — ").append(m.optString("subject"))
                .append("\n").append(m.optString("body").take(300)).append("\n")
        }
        return out.toString().trim()
    }
}
