package com.example.dispatcher

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.MediaType.Companion.toMediaType
import org.json.JSONObject
import java.net.URLEncoder
import java.net.URLDecoder
import android.util.Base64
import org.w3c.dom.Document
import org.xml.sax.InputSource
import java.io.ByteArrayInputStream
import javax.xml.parsers.DocumentBuilderFactory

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
                out += FileRef(page.optString("title", "image"), thumb, "image", 0L, url = pageUrl, source = "Wikimedia Commons")
            }
        }
        val filtered = if (query.contains("black", ignoreCase = true)) {
            out.filter { it.name.contains("black", ignoreCase = true) }.ifEmpty { out }
        } else out
        return filtered.take(limit)
    }

    fun requestedLimit(query: String): Int {
        val digits = Regex("(?i)(?:^|\\s)(\\d{1,2})(?:\\s|$)").find(query)?.groupValues?.get(1)?.toIntOrNull()
        val lower = query.lowercase()
        val words = when {
            lower.contains("one") || lower.contains("одну") || lower.contains("один") || lower.contains("одна") -> 1
            lower.contains("two") || lower.contains("два") || lower.contains("две") -> 2
            lower.contains("three") || lower.contains("три") -> 3
            lower.contains("four") || lower.contains("четыре") -> 4
            lower.contains("five") || lower.contains("пять") -> 5
            lower.contains("six") || lower.contains("шесть") -> 6
            else -> null
        }
        return (digits ?: words ?: 8).coerceIn(1, 12)
    }

    suspend fun searchYandexAdvanced(
        client: OkHttpClient, query: String, key: String, rawUrl: String, limit: Int
    ): List<FileRef> = withContext(Dispatchers.IO) {
        if (query.isBlank() || key.isBlank()) return@withContext emptyList()
        val endpoint = rawUrl.ifBlank { "https://searchapi.api.cloud.yandex.net/v2/image/search" }
        val body = org.json.JSONObject().put("query", org.json.JSONObject()
            .put("searchType", "SEARCH_TYPE_RU")
            .put("queryText", query)
            .put("familyMode", "FAMILY_MODE_MODERATE")
            .put("page", "0"))
            .put("imageSpec", org.json.JSONObject().put("size", "IMAGE_SIZE_LARGE"))
            .put("responseFormat", "FORMAT_XML")
        val raw = client.newCall(Request.Builder().url(endpoint)
            .header("Authorization", "Api-Key $key")
            .header("Content-Type", "application/json")
            .post(body.toString().toRequestBody("application/json".toMediaType()))
            .build()).execute().use { response ->
            val text = response.body?.string().orEmpty()
            if (!response.isSuccessful) error("Yandex Advanced HTTP ${response.code}")
            text
        }
        val encoded = org.json.JSONObject(raw).optString("rawData")
        if (encoded.isBlank()) return@withContext emptyList()
        val xml = String(Base64.decode(encoded, Base64.DEFAULT), Charsets.UTF_8)
        return@withContext parseAdvancedXml(xml, limit)
    }

    internal fun parseAdvancedXml(xml: String, limit: Int): List<FileRef> {
        val doc: Document = DocumentBuilderFactory.newInstance().newDocumentBuilder()
            .parse(ByteArrayInputStream(xml.toByteArray()))
        val docs = doc.getElementsByTagName("doc")
        val out = mutableListOf<FileRef>()
        for (i in 0 until docs.length) {
            val node = docs.item(i)
            val props = (node as? org.w3c.dom.Element)?.getElementsByTagName("image-properties")?.item(0) as? org.w3c.dom.Element
                ?: continue
            fun text(tag: String): String = props.getElementsByTagName(tag).item(0)?.textContent.orEmpty()
            val thumb = text("image-link").ifBlank { text("thumbnail-link") }.replace("http://", "https://")
            val page = text("html-link").ifBlank { text("image-link") }
            if (thumb.startsWith("https://")) {
                out += FileRef(text("domain").ifBlank { "image" }, thumb, "image", 0L, url = page, source = "Yandex Advanced")
            }
        }
        return out.take(limit)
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
            FileRef("image ${i + 1}", httpsThumb, "image", 0L, url = page, source = "Yandex Images")
        }.take(limit)
    }
}
