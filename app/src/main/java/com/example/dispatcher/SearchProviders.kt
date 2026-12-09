package com.example.dispatcher

import org.json.JSONArray
import org.json.JSONObject

data class SearchHit(
    val title: String,
    val url: String,
    val snippet: String,
    val sources: List<String>
)

/** Чистые схемы/merge поисковых провайдеров, совместимые с Walter Linux 0.29.0. */
object SearchProviders {
    const val YANDEX_V2 = "https://searchapi.api.cloud.yandex.net/v2/web/search"
    const val BASIC_DEFAULT = "https://api.deepseek.com/v1/tools/search"
    const val ADVANCED_DEFAULT = "https://api.deepseek.com/anthropic/v1/messages"

    fun normalizeYandexUrl(raw: String): String {
        val url = raw.trim()
        return if (url.isBlank() || url.contains("yandex.ru/search/xml") || url.contains("searchAsync")) YANDEX_V2 else url
    }

    fun basicEndpoint(raw: String): String {
        val base = raw.trim().ifBlank { BASIC_DEFAULT }.trimEnd('/')
        return if (base.endsWith("/search")) base else "$base/search"
    }

    fun advancedEndpoint(raw: String): String {
        var base = raw.trim().ifBlank { ADVANCED_DEFAULT }.trimEnd('/')
        if (base.contains("/v1/tools/search")) base = ADVANCED_DEFAULT
        return if (base.endsWith("/messages")) base else "$base/messages"
    }

    fun parseBasic(raw: String): List<SearchHit> {
        val items = JSONObject(raw).optJSONArray("results") ?: JSONArray()
        val out = mutableListOf<SearchHit>()
        for (i in 0 until items.length()) {
            val o = items.optJSONObject(i) ?: continue
            val url = o.optString("url").trim()
            if (url.isBlank()) continue
            val snippet = o.optString("snippet").ifBlank { o.optString("summary") }
            out += SearchHit(o.optString("title"), url, snippet, listOf("DeepSeek Basic"))
        }
        return out
    }

    fun parseAdvanced(raw: String): List<SearchHit> {
        val blocks = JSONObject(raw).optJSONArray("content") ?: JSONArray()
        val snippets = mutableMapOf<String, String>()
        for (i in 0 until blocks.length()) {
            val block = blocks.optJSONObject(i) ?: continue
            if (block.optString("type") != "text") continue
            val citations = block.optJSONArray("citations") ?: continue
            for (j in 0 until citations.length()) {
                val cite = citations.optJSONObject(j) ?: continue
                val url = cite.optString("url")
                val text = cite.optString("cited_text")
                if (url.isNotBlank() && text.isNotBlank()) snippets.putIfAbsent(url, text)
            }
        }
        val out = mutableListOf<SearchHit>()
        val seen = mutableSetOf<String>()
        for (i in 0 until blocks.length()) {
            val block = blocks.optJSONObject(i) ?: continue
            if (block.optString("type") != "web_search_tool_result") continue
            val items = block.optJSONArray("content") ?: continue
            for (j in 0 until items.length()) {
                val item = items.optJSONObject(j) ?: continue
                val url = item.optString("url").trim()
                if (url.isBlank() || !seen.add(url)) continue
                out += SearchHit(item.optString("title"), url, snippets[url].orEmpty(), listOf("DeepSeek Advanced"))
            }
        }
        return out
    }

    fun parseWikipedia(raw: String): List<SearchHit> {
        val root = JSONArray(raw)
        val titles = root.optJSONArray(1) ?: JSONArray()
        val descriptions = root.optJSONArray(2) ?: JSONArray()
        val urls = root.optJSONArray(3) ?: JSONArray()
        val out = mutableListOf<SearchHit>()
        for (i in 0 until titles.length()) {
            val url = urls.optString(i).trim()
            if (url.isBlank()) continue
            out += SearchHit(titles.optString(i), url, descriptions.optString(i), listOf("Википедия"))
        }
        return out
    }

    fun merge(input: List<SearchHit>): List<SearchHit> {
        val byUrl = linkedMapOf<String, SearchHit>()
        input.forEach { hit ->
            if (hit.url.isBlank()) return@forEach
            val key = hit.url.trim().trimEnd('/').lowercase()
            val old = byUrl[key]
            byUrl[key] = if (old == null) hit else old.copy(
                snippet = old.snippet.ifBlank { hit.snippet },
                sources = (old.sources + hit.sources).distinct()
            )
        }
        return byUrl.values.toList()
    }

    fun format(query: String, hits: List<SearchHit>, unavailable: List<String>): String {
        val lines = mutableListOf<String>()
        if (hits.isEmpty()) lines += "Поиск не дал результатов."
        else {
            lines += "Веб-поиск «$query» — ${hits.size} ссылок:"
            hits.take(40).forEach { hit ->
                lines += "• [${hit.sources.joinToString(" + ")}] ${hit.title.ifBlank { hit.url }}\n  ${hit.url}" +
                    if (hit.snippet.isNotBlank()) "\n  ${hit.snippet}" else ""
            }
        }
        if (unavailable.isNotEmpty()) lines += "Недоступные источники:\n• " + unavailable.joinToString("\n• ")
        return lines.joinToString("\n\n")
    }
}
