package com.example.dispatcher

import android.content.Context
import android.content.SharedPreferences
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.sqrt

/** Пользовательские примеры для одного приложения или глобального правила (scope пустой). */
data class EventRule(
    val packageName: String = "",
    val source: String = "",
    val show: List<String> = emptyList(),
    val hide: List<String> = emptyList()
)

data class FilterVerdict(
    val hide: Boolean,
    val label: String = "",
    val hideScore: Double = 0.0,
    val showScore: Double = 0.0
)

/** Лёгкая локальная char n-gram kNN-классификация, без сети и скачивания модели. */
object LocalEventClassifier {
    private fun normalize(text: String): String = text.lowercase()
        .replace('ё', 'е')
        .replace(Regex("[^a-zа-я0-9]+"), " ")
        .trim()

    private fun features(text: String): Map<String, Int> {
        val normalized = " ${normalize(text)} "
        val out = mutableMapOf<String, Int>()
        for (n in 3..5) {
            if (normalized.length < n) continue
            for (i in 0..normalized.length - n) {
                val gram = normalized.substring(i, i + n)
                out[gram] = (out[gram] ?: 0) + 1
            }
        }
        return out
    }

    private fun hasWordAnchor(eventText: String, example: String): Boolean {
        val exampleWords = normalize(example).split(' ').filter { it.length >= 5 }
        val eventWords = normalize(eventText).split(' ').filter { it.length >= 5 }
        return exampleWords.any { stem -> eventWords.any { word -> word.startsWith(stem.dropLast(2)) } }
    }

    private fun score(eventText: String, example: String): Double {
        val eventNorm = normalize(eventText)
        val exampleNorm = normalize(example)
        // Слово-якорь: общий корень (>=5 символов, без 2 окончания) = точное совпадение типа.
        if (hasWordAnchor(eventText, example)) return 1.0
        if (exampleNorm.length >= 5 && eventNorm.contains(exampleNorm)) return 1.0
        val a = features(eventNorm)
        val b = features(exampleNorm)
        if (a.isEmpty() || b.isEmpty()) return 0.0
        var intersection = 0
        var normA = 0
        var normB = 0
        var totalB = 0
        a.forEach { (gram, count) ->
            normA += count * count
            val other = b[gram] ?: 0
            intersection += minOf(count, other)
        }
        b.values.forEach {
            normB += it * it
            totalB += it
        }
        val coverage = intersection.toDouble() / totalB
        val cosine = intersection.toDouble() / (sqrt(normA.toDouble()) * sqrt(normB.toDouble()))
        return coverage * 0.35 + cosine * 0.15
    }

    fun evaluate(eventText: String, packageName: String?, source: String, rules: List<EventRule>): FilterVerdict {
        val matching = rules.filter { rule ->
            when {
                rule.packageName.isNotBlank() -> rule.packageName.equals(packageName, ignoreCase = true)
                rule.source.isNotBlank() -> rule.source.equals(source, ignoreCase = true) ||
                    source.contains(rule.source, ignoreCase = true)
                else -> true
            }
        }
        if (matching.isEmpty()) return FilterVerdict(false)
        val hide = matching.flatMap { it.hide }.map { example -> example to score(eventText, example) }
            .maxByOrNull { it.second }
        val show = matching.flatMap { it.show }.map { example -> example to score(eventText, example) }
            .maxByOrNull { it.second }
        val hideScore = hide?.second ?: 0.0
        val showScore = show?.second ?: 0.0
        // Без слово-якоря скрываем только при очень высокой уверенности — консервативно к важному.
        val anchored = hide != null && hasWordAnchor(eventText, hide.first)
        val shouldHide = hide != null && (anchored || hideScore >= 0.65) &&
            hideScore >= 0.35 && hideScore >= showScore + 0.08
        return FilterVerdict(shouldHide, hide?.first.orEmpty(), hideScore, showScore)
    }
}

object EventFilterStore {
    const val KEY_RULES = "event_filter_rules"

    fun load(prefs: SharedPreferences): List<EventRule> {
        val raw = prefs.getString(KEY_RULES, null) ?: return emptyList()
        return runCatching {
            val arr = JSONArray(raw)
            (0 until arr.length()).map { i ->
                val o = arr.getJSONObject(i)
                EventRule(
                    packageName = o.optString("package"),
                    source = o.optString("source"),
                    show = o.optJSONArray("show").toStrings(),
                    hide = o.optJSONArray("hide").toStrings()
                )
            }
        }.getOrDefault(emptyList())
    }

    fun save(prefs: SharedPreferences, rules: List<EventRule>) {
        val arr = JSONArray()
        rules.forEach { rule ->
            arr.put(JSONObject()
                .put("package", rule.packageName)
                .put("source", rule.source)
                .put("show", rule.show.toJsonArray())
                .put("hide", rule.hide.toJsonArray()))
        }
        prefs.edit().putString(KEY_RULES, arr.toString()).apply()
    }

    fun upsert(rules: List<EventRule>, newRule: EventRule): List<EventRule> {
        val old = rules.singleOrNull {
            it.packageName.equals(newRule.packageName, true) && it.source.equals(newRule.source, true)
        }
        val merged = newRule.copy(
            show = ((old?.show ?: emptyList()) + newRule.show).distinct(),
            hide = ((old?.hide ?: emptyList()) + newRule.hide).distinct()
        )
        return rules.filterNot { it === old } + merged
    }

    fun reset(rules: List<EventRule>, packageName: String, source: String): List<EventRule> =
        rules.filterNot {
            it.packageName.equals(packageName, true) && it.source.equals(source, true)
        }

    fun format(rules: List<EventRule>): String {
        if (rules.isEmpty()) return "Пользовательских фильтров нет."
        return "Пользовательские фильтры (${rules.size}):\n\n" + rules.joinToString("\n\n") { rule ->
            buildString {
                append("Область: ").append(rule.packageName.ifBlank { rule.source }.ifBlank { "все приложения" })
                if (rule.show.isNotEmpty()) append("\nПОКАЗЫВАТЬ: ").append(rule.show.joinToString(" | "))
                if (rule.hide.isNotEmpty()) append("\nСКРЫВАТЬ: ").append(rule.hide.joinToString(" | "))
                append("\nНеопределённое — показывать; системный пуш не затрагивается.")
            }
        }
    }

    private fun JSONArray?.toStrings(): List<String> =
        if (this == null) emptyList() else (0 until length()).map { optString(it) }.filter { it.isNotBlank() }

    private fun List<String>.toJsonArray(): JSONArray = JSONArray().apply { forEach { put(it) } }
}

/** Скрытые события остаются в общем журнале с filtered=true и доступны отдельной командой. */
object EventFilterLog {
    fun format(events: List<EventInfo>): String {
        val hidden = events.filter { it.filtered }.sortedByDescending { it.at }.take(30)
        if (hidden.isEmpty()) return "Скрытых фильтром событий нет."
        val df = java.text.SimpleDateFormat("dd.MM HH:mm:ss", java.util.Locale.getDefault())
        return "Скрытые фильтром события (${hidden.size}):\n\n" + hidden.joinToString("\n\n") { e ->
            "[${df.format(java.util.Date(e.at))}] ${e.source}: ${e.title} — ${e.text}\n" +
                "Причина: ${e.filterTag ?: "пользовательский фильтр"}\nСистемный пуш не затронут."
        }
    }
}
