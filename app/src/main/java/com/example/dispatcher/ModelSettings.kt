package com.example.dispatcher

import android.content.SharedPreferences
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.net.URI

/** Выбранная модель и универсальный OpenAI-совместимый каталог /models. */
object ModelSettings {
    const val DEFAULT_MODEL = "deepseek-chat"
    const val DEFAULT_EFFORT = "default"
    val EFFORT_LEVELS = listOf("default", "low", "medium", "high", "xhigh", "max")

    fun selected(prefs: SharedPreferences): String =
        prefs.getString(Prefs.KEY_MODEL, DEFAULT_MODEL)?.trim()
            ?.takeIf { it.isNotBlank() } ?: DEFAULT_MODEL

    fun selectedEffort(prefs: SharedPreferences): String =
        prefs.getString(Prefs.KEY_REASONING_EFFORT, DEFAULT_EFFORT)?.trim().orEmpty()
            .takeIf { it in EFFORT_LEVELS } ?: DEFAULT_EFFORT

    /** /v1/chat/completions → /v1/models; /chat/completions → /models; /v1 → /v1/models. */
    fun modelsEndpoint(baseUrl: String): String {
        val uri = URI(baseUrl.trim())
        val path = uri.path.orEmpty().trimEnd('/')
        val modelsPath = when {
            path.endsWith("/chat/completions") ->
                path.removeSuffix("/chat/completions") + "/models"
            path.endsWith("/models") -> path
            else -> "$path/models"
        }.ifBlank { "/models" }
        return URI(uri.scheme, uri.authority, modelsPath, null, null).toString()
    }

    /** default не отправляет reasoning_effort; остальные уровни передаются провайдеру. */
    fun withReasoningEffort(body: JSONObject, effort: String): JSONObject {
        if (effort != DEFAULT_EFFORT && effort in EFFORT_LEVELS) body.put("reasoning_effort", effort)
        return body
    }

    /** JSONObject.optString(NULL) возвращает строку "null" — для потока это недопустимо. */
    fun contentText(container: JSONObject): String =
        if (!container.has("content") || container.isNull("content")) ""
        else container.optString("content", "")

    /** reasoning_content/reasoning/thinking: игнорирует JSON null и пустые чанки. */
    fun reasoningText(container: JSONObject?): String {
        if (container == null) return ""
        for (key in listOf("reasoning_content", "reasoning", "thinking")) {
            if (!container.has(key) || container.isNull(key)) continue
            val text = container.optString(key, "")
            if (text.isNotBlank() && text.trim() != "null") return text
        }
        return ""
    }

    /** Стандартный ответ OpenAI-совместимого /models: {"data":[{"id":"..."}]}. */
    fun parseModels(raw: String): List<String> {
        val data = JSONObject(raw).optJSONArray("data") ?: return emptyList()
        return (0 until data.length())
            .mapNotNull { i -> data.optJSONObject(i)?.optString("id")?.trim() }
            .filter { it.isNotBlank() }
            .distinct()
            .sorted()
    }
}

object ModelCatalog {
    data class Result(val models: List<String> = emptyList(), val error: String? = null)

    suspend fun fetch(
        baseUrl: String,
        key: String,
        client: OkHttpClient
    ): Result = withContext(Dispatchers.IO) {
        runCatching {
            val request = Request.Builder()
                .url(ModelSettings.modelsEndpoint(baseUrl))
                .header("Accept", "application/json")
                .header("Authorization", "Bearer $key")
                .get()
                .build()
            CancellableHttp.withCall(client, request) { call ->
                call.execute().use { response ->
                    val body = response.body?.string().orEmpty()
                    if (!response.isSuccessful) {
                        return@withCall Result(error = "HTTP ${response.code}: ${body.take(180)}")
                    }
                    val models = ModelSettings.parseModels(body)
                    if (models.isEmpty()) Result(error = "Провайдер вернул пустой список моделей")
                    else Result(models = models)
                }
            }
        }.getOrElse { e ->
            Result(error = e.message ?: e.javaClass.simpleName)
        }
    }
}
