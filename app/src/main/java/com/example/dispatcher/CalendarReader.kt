package com.example.dispatcher

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.provider.CalendarContract
import okhttp3.OkHttpClient

/** Чтение системного и CalDAV-календарей без Activity. */
object CalendarReader {
    suspend fun read(
        ctx: Context,
        q: String,
        client: OkHttpClient,
        onEvents: (List<EventInfo>) -> Unit = {}
    ): String {
        val prefs = ctx.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val (start, end) = CalendarStore.parseRange(q)
        val now = System.currentTimeMillis()
        val wideFrom = now - 10L * 365 * 24 * 3600_000L
        val wideTo = now + 2L * 365 * 24 * 3600_000L
        val events = mutableListOf<CalendarStore.CalEvent>()
        var sysError: String? = null

        if (ctx.checkSelfPermission(Manifest.permission.READ_CALENDAR) == PackageManager.PERMISSION_GRANTED) {
            try {
                ctx.contentResolver.query(
                    CalendarContract.Events.CONTENT_URI,
                    arrayOf(
                        CalendarContract.Events.TITLE,
                        CalendarContract.Events.DTSTART,
                        CalendarContract.Events.DTEND,
                        CalendarContract.Events.EVENT_LOCATION
                    ),
                    "${CalendarContract.Events.DTSTART} <= ? AND ${CalendarContract.Events.DTEND} >= ?",
                    arrayOf(wideTo.toString(), wideFrom.toString()),
                    "${CalendarContract.Events.DTSTART} ASC"
                )?.use { c ->
                    val ti = c.getColumnIndexOrThrow(CalendarContract.Events.TITLE)
                    val ds = c.getColumnIndexOrThrow(CalendarContract.Events.DTSTART)
                    val de = c.getColumnIndexOrThrow(CalendarContract.Events.DTEND)
                    val lo = c.getColumnIndexOrThrow(CalendarContract.Events.EVENT_LOCATION)
                    while (c.moveToNext()) {
                        events += CalendarStore.CalEvent(
                            c.getString(ti) ?: "(без названия)",
                            c.getLong(ds), c.getLong(de), c.getString(lo) ?: ""
                        )
                    }
                }
            } catch (e: Exception) {
                sysError = "Не удалось прочитать системный календарь: ${e.message}"
            }
        }

        var caldavNote: String? = null
        val cdAccounts = CalDavAccounts.fromJson(SecurePrefs.read(ctx.applicationContext, prefs, Prefs.KEY_CALDAV_ACCOUNTS, ""))
        for (acc in cdAccounts) {
            try {
                val cdEvents = CalDavStore.fetchEvents(client, acc.url, acc.user, acc.pass, wideFrom, wideTo)
                val label = acc.label.ifBlank { acc.user.substringBefore('@') }
                events += cdEvents.map { it.copy(source = "Яндекс:$label") }
            } catch (e: Exception) {
                caldavNote = "Яндекс Календарь «${acc.label.ifBlank { acc.user.substringBefore('@') }}» недоступен: ${e.message ?: e.javaClass.simpleName}"
            }
        }

        if (events.isEmpty()) {
            val hints = mutableListOf<String>()
            if (sysError != null) hints += sysError
            if (caldavNote != null) hints += caldavNote
            return if (hints.isEmpty()) "Событий в календарях не найдено." else hints.joinToString("\n")
        }
        val expanded = CalendarStore.expandEvents(events, wideFrom, wideTo)
        val unique = expanded.distinctBy { it.title to it.start }
        val (inRange, upcoming, past) = CalendarStore.partitionRange(unique, start, end)
        val shown: List<CalendarStore.CalEvent> = when {
            inRange.isNotEmpty() -> inRange.take(40)
            upcoming.isNotEmpty() -> upcoming.take(20)
            else -> past.takeLast(20).reversed()
        }
        onEvents(shown.map { e ->
            EventInfo("calendar", e.source.ifBlank { "Календарь" }, e.title,
                CalendarStore.formatEventWhen(e), e.start)
        })
        val header = when {
            inRange.isNotEmpty() -> null
            upcoming.isNotEmpty() -> "В запрошенном диапазоне событий нет — ближайшие будущие:"
            else -> "В запрошенном диапазоне событий нет — недавние события:"
        }
        var text = CalendarStore.formatEvents(shown, start, end, header)
        if (inRange.isEmpty() || unique.size > inRange.size) {
            text += "\n(Всего событий в календарях: ${unique.size})"
        }
        if (caldavNote != null) text += "\n$caldavNote"
        if (sysError != null) text += "\n$sysError"
        return text
    }
}
