package com.example.dispatcher

import android.content.Context
import android.content.SharedPreferences
import android.util.Base64
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import java.net.URLEncoder

/** Один выбранный провайдер: Yandex / DeepSeek Basic / DeepSeek Advanced. */
object SearchEngine {
    suspend fun search(
        context: Context,
        prefs: SharedPreferences,
        query: String,
        client: OkHttpClient,
        onEngine: (String) -> Unit
    ): String {
        if (query.isBlank()) return "Не указан поисковый запрос."
        val commonKey = SecurePrefs.read(context, prefs, Prefs.KEY_API, "").trim()
        val advancedKey = SecurePrefs.read(context, prefs, Prefs.KEY_DEEPSEEK_SEARCH_KEY, "").trim()
            .ifBlank { commonKey }
        val basicKey = SecurePrefs.read(context, prefs, Prefs.KEY_DEEPSEEK_BASIC_KEY, "").trim()
            .ifBlank { advancedKey }
        val hits = mutableListOf<SearchHit>()
        val unavailable = mutableListOf<String>()
        val selectedProvider = when (prefs.getString(Prefs.KEY_SEARCH_PROVIDER, "yandex")) {
            "basic", "advanced" -> prefs.getString(Prefs.KEY_SEARCH_PROVIDER, "yandex")
            else -> "yandex"
        }
        val searchStarted = System.currentTimeMillis()
        DebugLog.log("search-start", "запуск провайдеров")

        val yandexKey = SecurePrefs.read(context, prefs, Prefs.KEY_YANDEX_KEY, "").trim()
        if (selectedProvider == "yandex" && yandexKey.isBlank()) unavailable += "Yandex (нет ключа)"
        else if (selectedProvider == "yandex") {
            onEngine("Ищу в Яндексе…")
            val stepStarted = System.currentTimeMillis()
            runCatching { yandex(query, yandexKey, prefs.getString(Prefs.KEY_YANDEX_URL, "").orEmpty(), client) }
                .onSuccess {
                    DebugLog.log("search-provider", "Yandex results=${it.size}")
                    if (it.isEmpty()) unavailable += "Yandex (пустой результат)" else hits += it
                }
                .onFailure { unavailable += "Yandex (${it.message ?: it.javaClass.simpleName})" }
            DebugLog.log("search-step", "Yandex elapsed_ms=${System.currentTimeMillis() - stepStarted}")
        }

        val basicUrl = prefs.getString(Prefs.KEY_DEEPSEEK_BASIC_URL, SearchProviders.BASIC_DEFAULT).orEmpty()
        if (selectedProvider == "basic" && basicKey.isBlank()) unavailable += "DeepSeek Basic (нет ключа)"
        else if (selectedProvider == "basic") {
            onEngine("Ищу через DeepSeek Basic…")
            val stepStarted = System.currentTimeMillis()
            val count = prefs.getInt(Prefs.KEY_DEEPSEEK_BASIC_COUNT, 10).coerceAtLeast(1)
            runCatching { basic(query, basicUrl, basicKey, count, client) }
                .onSuccess {
                    DebugLog.log("search-provider", "DeepSeek Basic results=${it.size}")
                    if (it.isEmpty()) unavailable += "DeepSeek Basic (пустой результат)" else hits += it
                }
                .onFailure { unavailable += "DeepSeek Basic (${it.message ?: it.javaClass.simpleName})" }
            DebugLog.log("search-step", "DeepSeek Basic elapsed_ms=${System.currentTimeMillis() - stepStarted}")
        }

        val advancedUrl = prefs.getString(Prefs.KEY_DEEPSEEK_SEARCH_URL, SearchProviders.ADVANCED_DEFAULT).orEmpty()
        if (selectedProvider == "advanced" && advancedKey.isBlank()) unavailable += "DeepSeek Advanced (нет ключа)"
        else if (selectedProvider == "advanced") {
            onEngine("Ищу через DeepSeek Advanced…")
            val stepStarted = System.currentTimeMillis()
            val model = prefs.getString(Prefs.KEY_DEEPSEEK_SEARCH_MODEL, "deepseek-v4-flash").orEmpty()
                .ifBlank { "deepseek-v4-flash" }
            val maxUses = prefs.getInt(Prefs.KEY_DEEPSEEK_SEARCH_MAX_USES, 5).coerceAtLeast(1)
            runCatching { advanced(query, advancedUrl, advancedKey, model, maxUses, client) }
                .onSuccess {
                    DebugLog.log("search-provider", "DeepSeek Advanced results=${it.size}")
                    if (it.isEmpty()) unavailable += "DeepSeek Advanced (пустой результат)" else hits += it
                }
                .onFailure { unavailable += "DeepSeek Advanced (${it.message ?: it.javaClass.simpleName})" }
            DebugLog.log("search-step", "DeepSeek Advanced elapsed_ms=${System.currentTimeMillis() - stepStarted}")
        }

        var merged = SearchProviders.merge(hits)
        if (merged.isEmpty()) {
            onEngine("Ищу в Википедии…")
            runCatching { wikipedia(query, client) }
                .onSuccess { hits += it; merged = SearchProviders.merge(hits) }
                .onFailure { unavailable += "Википедия (${it.message ?: it.javaClass.simpleName})" }
        }
        DebugLog.log("search-merge", "links=${merged.size} unavailable=${unavailable.size}")
        DebugLog.log("search-total", "elapsed_ms=${System.currentTimeMillis() - searchStarted}")
        return SearchProviders.format(query, merged, unavailable)
    }

    private suspend fun yandex(query: String, key: String, rawUrl: String, client: OkHttpClient): List<SearchHit> {
        val body = JSONObject().put("query", JSONObject()
            .put("searchType", "SEARCH_TYPE_RU")
            .put("queryText", query)
            .put("familyMode", "FAMILY_MODE_MODERATE")
            .put("page", "0"))
            .put("responseFormat", "FORMAT_XML")
        val raw = post(SearchProviders.normalizeYandexUrl(rawUrl), key, body, client, apiKey = true)
        val encoded = JSONObject(raw).optString("rawData")
        if (encoded.isBlank()) error("Yandex v2: нет rawData")
        val xml = String(Base64.decode(encoded, Base64.DEFAULT), Charsets.UTF_8)
        return YandexSearch.parseXml(xml).take(10).map {
            SearchHit(it.title, it.url, it.snippet, listOf("Yandex"))
        }
    }

    private suspend fun basic(query: String, url: String, key: String, count: Int, client: OkHttpClient): List<SearchHit> {
        val body = JSONObject().put("query", query).put("count", count).put("need_content", false)
        return SearchProviders.parseBasic(post(SearchProviders.basicEndpoint(url), key, body, client))
    }

    private suspend fun advanced(
        query: String,
        url: String,
        key: String,
        model: String,
        maxUses: Int,
        client: OkHttpClient
    ): List<SearchHit> {
        val body = JSONObject()
            .put("model", model)
            .put("max_tokens", 4096)
            .put("messages", JSONArray().put(JSONObject().put("role", "user")
                .put("content", JSONArray().put(JSONObject().put("type", "text")
                    .put("text", "Perform a web search for the query: $query")))))
            .put("tools", JSONArray().put(JSONObject().put("type", "web_search_20250305")
                .put("name", "web_search").put("max_uses", maxUses)))
            .put("thinking", JSONObject().put("type", "disabled"))
        return SearchProviders.parseAdvanced(post(SearchProviders.advancedEndpoint(url), key, body, client))
    }

    private suspend fun wikipedia(query: String, client: OkHttpClient): List<SearchHit> {
        val url = "https://ru.wikipedia.org/w/api.php?action=opensearch&format=json&limit=5&search=" +
            URLEncoder.encode(query, "UTF-8")
        val raw = withContext(Dispatchers.IO) {
            client.newCall(Request.Builder().url(url).build()).execute().use { response ->
                val text = response.body?.string().orEmpty()
                if (!response.isSuccessful) error("HTTP ${response.code}")
                text
            }
        }
        return SearchProviders.parseWikipedia(raw)
    }

    private suspend fun post(
        url: String,
        key: String,
        body: JSONObject,
        client: OkHttpClient,
        apiKey: Boolean = false
    ): String = withContext(Dispatchers.IO) {
        val builder = Request.Builder().url(url)
            .header("Content-Type", "application/json")
            .post(body.toString().toRequestBody("application/json".toMediaType()))
        if (apiKey) builder.header("Authorization", "Api-Key $key")
        else {
            builder.header("x-api-key", key)
                .header("Authorization", "Bearer $key")
                .header("anthropic-version", "2023-06-01")
        }
        client.newCall(builder.build()).execute().use { response ->
            val text = response.body?.string().orEmpty()
            if (!response.isSuccessful) error("HTTP ${response.code}: ${text.take(200)}")
            text
        }
    }
}
