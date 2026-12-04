package com.example.dispatcher

import org.json.JSONObject
import java.time.Instant
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter

/** Расписание и доставка алерта в watchParam JSON, без изменения старого AlertDef. */
object AlertSchedule {
    fun params(alert: AlertDef): JSONObject = runCatching { JSONObject(alert.watchParam) }.getOrDefault(JSONObject())

    fun kind(alert: AlertDef): String {
        val p = params(alert)
        if (deadlineMillis(p) != null) return "deadline"
        if (p.optString("at").isNotBlank()) return "time"
        if (alert.watchEvery > 0) return "interval"
        return "none"
    }

    fun isBackground(alert: AlertDef): Boolean =
        alert.watchChannel == "tool" && alert.watchTool.isNotBlank() && kind(alert) != "none"

    fun delivery(alert: AlertDef): String = params(alert).optString("delivery", "push").ifBlank { "push" }
    fun deliveryTarget(alert: AlertDef): String = params(alert).optString("target")

    /** every/at/deadline + tool — фоновый WorkManager, даже если модель ошибочно написала channel=ПУШ. */
    fun creationChannel(requested: String, tool: String, every: Int, params: JSONObject): String =
        if (tool.isNotBlank() && (every > 0 || params.has("at") || params.has("deadline"))) "tool"
        else requested

    /** Запрет ложного «создано»: Telegram в правиле не заменяет delivery/target. */
    fun telegramDeliveryRequested(rule: String): Boolean {
        val normalized = rule.lowercase()
        if (normalized.contains("tg_send")) return true
        val channel = Regex("telegram|телеграм").containsMatchIn(normalized)
        val action = Regex("отправ|пересыл|достав").containsMatchIn(normalized)
        val negated = Regex("не\\s+(?:отправ|пересыл|достав)").containsMatchIn(normalized)
        return channel && action && !negated
    }

    fun deadlineMillis(p: JSONObject): Long? {
        if (!p.has("deadline")) return null
        val raw = p.opt("deadline") ?: return null
        raw as? Number ?: return runCatching {
            Instant.parse(raw.toString()).toEpochMilli()
        }.recoverCatching {
            ZonedDateTime.parse(raw.toString()).toInstant().toEpochMilli()
        }.getOrNull()
        return raw.toLong().takeIf { it > 0 }
    }

    /** Следующее локальное время: ежедневно или ежемесячно (day + at). */
    fun nextTrigger(alert: AlertDef, nowMillis: Long, zone: ZoneId = ZoneId.systemDefault()): Long? {
        val p = params(alert)
        deadlineMillis(p)?.let { return it }
        val at = p.optString("at").trim()
        if (at.isBlank()) return null
        val time = runCatching { LocalTime.parse(at, DateTimeFormatter.ofPattern("HH:mm")) }.getOrNull()
            ?: return null
        val now = ZonedDateTime.ofInstant(Instant.ofEpochMilli(nowMillis), zone)
        val repeat = p.optString("repeat", "daily").lowercase()
        var candidate = if (repeat == "monthly") {
            val requestedDay = p.optInt("day", now.dayOfMonth).coerceAtLeast(1)
            val day = minOf(requestedDay, now.toLocalDate().lengthOfMonth())
            ZonedDateTime.of(now.toLocalDate().withDayOfMonth(day), time, zone)
        } else {
            ZonedDateTime.of(now.toLocalDate(), time, zone)
        }
        if (!candidate.isAfter(now)) {
            candidate = if (repeat == "monthly") {
                val next = candidate.plusMonths(1)
                val requestedDay = p.optInt("day", now.dayOfMonth).coerceAtLeast(1)
                next.withDayOfMonth(minOf(requestedDay, next.toLocalDate().lengthOfMonth()))
            } else {
                candidate.plusDays(1)
            }
        }
        return candidate.toInstant().toEpochMilli()
    }
}
