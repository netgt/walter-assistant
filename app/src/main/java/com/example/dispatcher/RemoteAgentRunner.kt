package com.example.dispatcher

import android.content.Context
import okhttp3.OkHttpClient
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.TimeUnit

/** Remote Task = обычный chat loop с ограничениями на внешние действия. */
object RemoteAgentRunner {
    private val SYSTEM =
        "Ты — Walter. Выполняй удалённое задание так же, как обычный запрос в чате. " +
        "Доступен полный реестр READ_TOOLS: ${READ_TOOLS.joinToString(",") { it.id }}. " +
        "Используй JSON action/query/path/new. Для «папки» — read_dirs, для «пуши» — read_pushes, для «смс» — read_sms, для алертов — alert_list. " +
        "Не возвращай статус инструмента вместо ответа. Не отправляй сообщения/почту, не открывай приложения и не удаляй внешние данные. " +
        "alert_create/edit/delete/enable, capability_verify/edit и add_event разрешены. " +
        "Для остальных внешних действий верни {\"action\":\"chat\",\"reply\":\"needs_user_action: ...\"}. " +
        "Финальный ответ всегда {\"action\":\"chat\",\"reply\":\"содержательный ответ\"}."

    suspend fun execute(context: Context, query: String): String {
        val prefs = context.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val key = SecurePrefs.read(context, prefs, Prefs.KEY_API, "").trim()
        require(key.isNotBlank()) { "Не задан API key модели" }
        val baseUrl = prefs.getString(Prefs.KEY_BASE_URL, "https://api.deepseek.com/chat/completions")
            ?: "https://api.deepseek.com/chat/completions"
        val http = OkHttpClient.Builder()
            .connectTimeout(20, TimeUnit.SECONDS)
            .readTimeout(60, TimeUnit.SECONDS)
            .build()
        val messages = JSONArray()
            .put(JSONObject().put("role", "system").put("content", SYSTEM))
            .put(JSONObject().put("role", "user").put("content", query))
        repeat(12) {
            val reply = ModelApi.rawMessages(
                messages, key, baseUrl, http,
                ModelSettings.selected(prefs), ModelSettings.selectedEffort(prefs)
            )
            val action = runCatching { parseAction(reply) }.getOrElse { extractAction(reply) }
                ?: error("Agent loop: не удалось разобрать действие")
            if (action.action == "chat") {
                val text = action.reply.orEmpty()
                if (text.isNotBlank() && !BackgroundToolRunner.isStatusOnlyReply(text)) return text
                messages.put(JSONObject().put("role", "assistant").put("content", reply))
                messages.put(JSONObject().put("role", "user").put("content",
                    "Это статус инструмента, а не ответ. Дай фактический результат пользователю."))
                return@repeat
            }
            if (action.action == "ask_confirm") return "needs_user_action: ${action.query}"
            val result = BackgroundToolRunner.execute(context, action, http)
            DebugLog.log("remote-action", action.action)
            if (action.action == "alert_list") return result
            if (action.action !in DATA_ACTIONS) return result
            messages.put(JSONObject().put("role", "assistant").put("content", reply))
            messages.put(JSONObject().put("role", "user").put("content",
                "РЕЗУЛЬТАТ ${action.action}:\n${result.take(24_000)}\n" +
                    "Продолжай как в обычном чате и дай финальный action=chat с содержательным ответом."))
        }
        error("Agent loop завершился без финального ответа")
    }
}
