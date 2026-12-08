package com.example.dispatcher

import android.content.Context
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
        reasoningEffort: String = ModelSettings.DEFAULT_EFFORT,
        appContext: Context? = null
    ): String {
        val msgs = JSONArray()
            .put(JSONObject().put("role", "system").put("content", system))
            .put(JSONObject().put("role", "user").put("content", user))
        return rawMessages(msgs, key, baseUrl, client, model, reasoningEffort, appContext)
    }

    /** Многоходовый вызов для фонового tool-loop: история передаётся целиком. */
    suspend fun rawMessages(
        msgs: JSONArray,
        key: String,
        baseUrl: String,
        client: OkHttpClient,
        model: String = ModelSettings.DEFAULT_MODEL,
        reasoningEffort: String = ModelSettings.DEFAULT_EFFORT,
        appContext: Context? = null
    ): String {
        val mode = appContext?.let {
            LocalModelStore.mode(it.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE))
        } ?: ModelMode.DEEPSEEK
        if (appContext != null && mode != ModelMode.DEEPSEEK) {
            try {
                val local = LocalLlamaServer.rawMessages(appContext, msgs)
                if (local.isBlank()) error("Пустой ответ локальной модели")
                DebugLog.log("model-route", "local background OK")
                return local
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                if (mode == ModelMode.LOCAL) {
                    return "ERR::Локальная модель: ${e.message ?: e.javaClass.simpleName}"
                }
                DebugLog.log("model-fallback", "local background -> DeepSeek: ${e.javaClass.simpleName}")
            }
        }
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
