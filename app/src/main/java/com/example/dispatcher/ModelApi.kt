package com.example.dispatcher

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject

/**
 * Общий вызов модели без стриминга — для фоновых задач (движок следилок и др.).
 * Возвращает content ответа; ошибки сети/HTTP — исключение.
 */
object ModelApi {

    suspend fun raw(
        system: String,
        user: String,
        key: String,
        baseUrl: String,
        client: OkHttpClient,
        model: String = ModelSettings.DEFAULT_MODEL,
        reasoningEffort: String = ModelSettings.DEFAULT_EFFORT
    ): String {
        val msgs = JSONArray()
            .put(JSONObject().put("role", "system").put("content", system))
            .put(JSONObject().put("role", "user").put("content", user))
        return rawMessages(msgs, key, baseUrl, client, model, reasoningEffort)
    }

    /** Многоходовый вызов для фонового tool-loop: история передаётся целиком. */
    suspend fun rawMessages(
        msgs: JSONArray,
        key: String,
        baseUrl: String,
        client: OkHttpClient,
        model: String = ModelSettings.DEFAULT_MODEL,
        reasoningEffort: String = ModelSettings.DEFAULT_EFFORT
    ): String {
        val bodyObject = JSONObject()
            .put("model", model)
            .put("messages", msgs)
            .put("stream", false)
        ModelSettings.withReasoningEffort(bodyObject, reasoningEffort)
        val body = bodyObject.toString()
        val req = Request.Builder()
            .url(baseUrl)
            .header("Authorization", "Bearer $key")
            .post(body.toRequestBody("application/json".toMediaType()))
            .build()
        return CancellableHttp.withCall(client, req) { call ->
            withContext(Dispatchers.IO) {
                call.execute().use { r ->
                    if (!r.isSuccessful) throw IllegalStateException("HTTP ${r.code}")
                    val o = JSONObject(r.body?.string() ?: "{}")
                    ModelSettings.contentText(o.getJSONArray("choices").getJSONObject(0).getJSONObject("message"))
                }
            }
        }
    }
}
