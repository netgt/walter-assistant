package com.example.dispatcher

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import androidx.core.content.ContextCompat
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** SMS-история без Activity: та же выборка, фильтры и пользовательские finance-правила. */
object SmsReader {
    private fun canRead(ctx: Context): Boolean =
        ContextCompat.checkSelfPermission(ctx, Manifest.permission.READ_SMS) == PackageManager.PERMISSION_GRANTED

    private fun rows(ctx: Context, days: Int): List<Triple<String, String, Long>> {
        if (!canRead(ctx)) return emptyList()
        val since = System.currentTimeMillis() - days * 24L * 3600_000L
        val out = mutableListOf<Triple<String, String, Long>>()
        try {
            ctx.contentResolver.query(
                Uri.parse("content://sms/inbox"), arrayOf("address", "body", "date"),
                "date >= ?", arrayOf(since.toString()), "date DESC"
            )?.use { c ->
                val ai = c.getColumnIndexOrThrow("address")
                val bi = c.getColumnIndexOrThrow("body")
                val di = c.getColumnIndexOrThrow("date")
                while (c.moveToNext()) {
                    out += Triple(c.getString(ai) ?: "?", c.getString(bi) ?: "", c.getLong(di))
                }
            }
        } catch (_: Exception) {
        }
        return out
    }

    private fun eventRows(ctx: Context): List<Triple<String, String, Long>> =
        EventHub.drain(ctx)
            .filter { it.kind == "sms" }
            .map { Triple(it.source, it.text, it.at) }

    fun read(ctx: Context, query: String, onEvents: (List<EventInfo>) -> Unit = {}): String {
        val allRows = if (canRead(ctx)) rows(ctx, 30) else eventRows(ctx)
        val rows = EventSort.latest(EventFilter.filterSms(allRows, query), 50) { it.third }
        if (rows.isEmpty()) {
            return if (query.isBlank()) "SMS не найдено (проверь доступ к SMS-истории: «+» → «Настройки»)."
            else "SMS по фильтру «$query» не найдено."
        }
        val userRules = FinanceRules.fromJson(
            ctx.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE).getString(Prefs.KEY_FINANCE_RULES, null)
        )
        fun noteFor(sender: String, body: String): String =
            FinanceRules.bestMatch(userRules, sender, body)?.structured(body).orEmpty()
        onEvents(rows.takeLast(20).map {
            EventInfo("sms", it.first, "", it.second.take(300), it.third, noteFor(it.first, it.second).ifBlank { null })
        })
        val df = SimpleDateFormat("dd.MM HH:mm", Locale.getDefault())
        val filterText = if (query.isBlank()) "" else " — фильтр «$query»"
        return "Последние SMS (${rows.size}$filterText):\n" + rows.joinToString("\n") {
            val note = noteFor(it.first, it.second)
            "[${df.format(Date(it.third))}] ${it.first}: ${it.second.take(160).replace("\n", " ")}" +
                if (note.isNotBlank()) "\n  ПРАВИЛО: $note" else ""
        }
    }
}
