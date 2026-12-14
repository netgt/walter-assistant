package com.example.dispatcher

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.net.URLEncoder
import java.net.URLDecoder

/** Поиск изображений через Wikimedia Commons API, без API key. */
object ImageSearch {
    suspend fun search(client: OkHttpClient, query: String, limit: Int = 8): List<FileRef> = withContext(Dispatchers.IO) {
        if (query.isBlank()) return@withContext emptyList()
        val url = "https://commons.wikimedia.org/w/api.php?action=query&format=json" +
            "&generator=search&gsrsearch=${URLEncoder.encode(query, "UTF-8")}" +
            "&gsrnamespace=6&gsrlimit=${limit.coerceIn(1, 12)}&prop=imageinfo&iiprop=url&iiurlwidth=480"
        val raw = client.newCall(Request.Builder().url(url)
            .header("User-Agent", "Walter/1.0 (Android image search)")
            .header("Accept", "application/json")
            .build()).execute().use { response ->
            val text = response.body?.string().orEmpty()
            if (!response.isSuccessful) error("Wikimedia HTTP ${response.code}")
            text
        }
        return@withContext parse(raw, limit, query)
    }

    internal fun parse(raw: String, limit: Int, query: String = ""): List<FileRef> {
        val pages = JSONObject(raw).optJSONObject("query")?.optJSONObject("pages") ?: return emptyList()
        val out = mutableListOf<FileRef>()
        pages.keys().forEach { key ->
            val page = pages.optJSONObject(key) ?: return@forEach
            val info = page.optJSONArray("imageinfo")?.optJSONObject(0) ?: return@forEach
            val thumb = info.optString("thumburl", info.optString("url"))
            val pageUrl = info.optString("descriptionurl", info.optString("url"))
            if (thumb.startsWith("https://")) {
                out += FileRef(page.optString("title", "image"), thumb, "image", 0L, url = pageUrl)
            }
        }
        val filtered = if (query.contains("black", ignoreCase = true)) {
            out.filter { it.name.contains("black", ignoreCase = true) }.ifEmpty { out }
        } else out
        return filtered.take(limit)
    }

    suspend fun searchYandex(client: OkHttpClient, query: String, limit: Int = 8): List<FileRef> = withContext(Dispatchers.IO) {
        if (query.isBlank()) return@withContext emptyList()
        val url = "https://yandex.ru/images/search?text=${URLEncoder.encode(query, "UTF-8")}"
        val raw = client.newCall(Request.Builder().url(url)
            .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/120 Safari/537.36")
            .build()).execute().use { response ->
            val text = response.body?.string().orEmpty()
            if (!response.isSuccessful) error("Yandex Images HTTP ${response.code}")
            text
        }
        return@withContext parseYandex(raw, limit)
    }

    internal fun parseYandex(raw: String, limit: Int): List<FileRef> {
        val html = raw.replace("&quot;", "\"").replace("&amp;", "&")
        val thumbs = Regex("\\\"thumb\\\":\\{\\\"url\\\":\\\"([^\\\"]+)").findAll(html).map { it.groupValues[1] }.toList()
        val originals = Regex("\\\"img_href\\\":\\\"([^\\\"]+)").findAll(html).map { it.groupValues[1] }.toList()
        return thumbs.mapIndexedNotNull { i, thumb ->
            val page = originals.getOrNull(i) ?: thumb
            val httpsThumb = if (thumb.startsWith("//")) "https:$thumb" else thumb
            if (!httpsThumb.startsWith("https://")) return@mapIndexedNotNull null
            FileRef("image ${i + 1}", httpsThumb, "image", 0L, url = page)
        }.take(limit)
    }
}
