package com.example.dispatcher

import android.content.Context
import android.os.Build
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.ServerSocket
import java.util.concurrent.TimeUnit

/**
 * Ленивый in-app llama-server: модель остаётся тёплой между запросами, а Stop отменяет HTTP call.
 * Runtime — официальный prebuilt llama.cpp; GGUF лежит вне APK и выбирается пользователем.
 */
object LocalLlamaServer {
    private val startMutex = Mutex()
    private val client = OkHttpClient.Builder()
        .connectTimeout(2, TimeUnit.SECONDS)
        .readTimeout(300, TimeUnit.SECONDS)
        .writeTimeout(30, TimeUnit.SECONDS)
        .build()
    @Volatile private var process: Process? = null
    @Volatile private var activeModel: String? = null
    @Volatile private var port = -1
    private var lastHealthLog = 0L

    private val actionSchema = JSONObject()
        .put("type", "object")
        .put("properties", JSONObject().apply {
            listOf("action", "app", "title", "when", "address", "reply", "query", "path", "new", "from", "to")
                .forEach { put(it, JSONObject().put("type", "string")) }
        })
        .put("required", JSONArray().put("action"))
        .put("additionalProperties", false)

    suspend fun rawMessages(context: Context, messages: JSONArray, onDelta: (String) -> Unit = {}): String =
        request(context, messages, stream = false, onDelta)

    suspend fun streamMessages(context: Context, messages: JSONArray, onDelta: (String) -> Unit): String =
        request(context, messages, stream = true, onDelta)

    suspend fun stop() = withContext(Dispatchers.IO) {
        startMutex.withLock { stopLocked() }
    }

    private fun stopLocked() {
        process?.let { p ->
            runCatching { p.destroy() }
            runCatching { p.waitFor(1, TimeUnit.SECONDS) }
            if (p.isAlive) runCatching { p.destroyForcibly() }
        }
        process = null
        activeModel = null
        port = -1
    }

    private suspend fun request(
        context: Context,
        messages: JSONArray,
        stream: Boolean,
        onDelta: (String) -> Unit
    ): String {
        val base = withContext(Dispatchers.IO) { ensureStarted(context) }
        val body = JSONObject()
            .put("model", "local")
            .put("messages", compactMessages(messages))
            .put("stream", stream)
            .put("temperature", 0.1)
            .put("max_tokens", 768)
            .put("json_schema", actionSchema)
            .toString()
        val request = Request.Builder()
            .url("$base/v1/chat/completions")
            .header("Content-Type", "application/json")
            .post(body.toRequestBody("application/json".toMediaType()))
            .build()
        return CancellableHttp.withCall(client, request) { call ->
            withContext(Dispatchers.IO) {
                call.execute().use { response ->
                    val errorBody = if (!response.isSuccessful) response.body?.string()?.take(300).orEmpty() else ""
                    if (!response.isSuccessful) error("Локальный сервер HTTP ${response.code}: $errorBody")
                    if (!stream) {
                        val root = JSONObject(response.body?.string() ?: "{}")
                        return@withContext ModelSettings.contentText(
                            root.getJSONArray("choices").getJSONObject(0).getJSONObject("message")
                        )
                    }
                    val full = StringBuilder()
                    response.body?.source()?.use { source ->
                        while (true) {
                            val line = source.readUtf8Line() ?: break
                            if (!line.startsWith("data:")) continue
                            val payload = line.removePrefix("data:").trim()
                            if (payload == "[DONE]") break
                            val obj = runCatching { JSONObject(payload) }.getOrNull() ?: continue
                            val delta = obj.optJSONArray("choices")?.optJSONObject(0)
                                ?.optJSONObject("delta")?.let { ModelSettings.contentText(it) }.orEmpty()
                            if (delta.isNotEmpty()) {
                                full.append(delta)
                                withContext(Dispatchers.Main) { onDelta(delta) }
                            }
                        }
                    }
                    full.toString()
                }
            }
        }
    }

    private suspend fun ensureStarted(context: Context): String {
        val prefs = context.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val model = LocalModelStore.selectedFile(prefs)
            ?: error("Сначала выбери GGUF-файл в настройках")
        if (!Build.SUPPORTED_ABIS.contains("arm64-v8a")) {
            error("Локальный runtime доступен только на arm64-v8a")
        }
        val existing = process
        if (existing != null && existing.isAlive && activeModel == model.absolutePath && port > 0) {
            return "http://127.0.0.1:$port"
        }
        startMutex.withLock {
            val current = process
            if (current != null && current.isAlive && activeModel == model.absolutePath && port > 0) {
                return "http://127.0.0.1:$port"
            }
            stopLocked()
            val nativeDir = File(context.applicationInfo.nativeLibraryDir)
            val executable = File(nativeDir, "libllama-server-exec.so")
            if (!executable.isFile) {
                error("Локальный runtime не найден. Собери APK после tools/install_local_runtime.py")
            }
            val selectedPort = ServerSocket(0).use { it.localPort }
            val logFile = File(context.getExternalFilesDir(null), "local-model-server.log")
            val builder = ProcessBuilder(
                executable.absolutePath,
                "-m", model.absolutePath,
                "--host", "127.0.0.1",
                "--port", selectedPort.toString(),
                "-t", "4",
                "--ctx-size", "8192",
                "--no-warmup"
            ).redirectErrorStream(true)
            builder.environment()["LD_LIBRARY_PATH"] = nativeDir.absolutePath
            DebugLog.log("local-model", "запуск сервера, модель ${model.name}")
            val started = builder.start()
            process = started
            activeModel = model.absolutePath
            port = selectedPort
            Thread({
                runCatching {
                    started.inputStream.bufferedReader().use { reader ->
                        reader.forEachLine { line ->
                            logFile.appendText(line + "\n")
                        }
                    }
                }
            }, "walter-local-model-log").start()

            val deadline = System.currentTimeMillis() + 120_000
            while (System.currentTimeMillis() < deadline) {
                if (!started.isAlive) {
                    val tail = runCatching { logFile.readText().takeLast(500) }.getOrDefault("")
                    activeModel = null
                    port = -1
                    error("Локальный сервер завершился при загрузке: $tail")
                }
                if (isHealthy(selectedPort)) {
                    DebugLog.log("local-model", "сервер готов на $selectedPort")
                    return "http://127.0.0.1:$selectedPort"
                }
                delay(200)
            }
            stopLocked()
            error("Таймаут загрузки локальной модели (120 с)")
        }
    }

    private fun isHealthy(port: Int): Boolean = runCatching {
        val request = Request.Builder().url("http://127.0.0.1:$port/health").get().build()
        client.newCall(request).execute().use { it.isSuccessful }
    }.onFailure { error ->
        val now = System.currentTimeMillis()
        if (now - lastHealthLog > 5000) {
            lastHealthLog = now
            DebugLog.log("local-health", error.message ?: error.javaClass.simpleName)
        }
    }.getOrDefault(false)

    private fun compactMessages(messages: JSONArray): JSONArray {
        val source = mutableListOf<JSONObject>()
        for (i in 0 until messages.length()) source += messages.getJSONObject(i)
        val selected = if (source.size <= 14) source else listOf(source.first()) + source.takeLast(13)
        val out = JSONArray()
        selected.forEachIndexed { index, original ->
            val role = original.optString("role", "user")
            var content = original.optString("content", "")
            if (index == 0 && role == "system") content = compactSystem(content)
            if (content.length > 6000) content = content.take(6000) + "\n[контент сокращён]"
            out.put(JSONObject().put("role", role).put("content", content))
        }
        return out
    }

    private fun compactSystem(original: String): String {
        if (original.length < 2500 && !original.startsWith("Ты — Walter")) return original
        val event = Regex("(?m)^Событие: .*$").find(original)?.value.orEmpty()
        return """
Ты — Walter, локальный персональный ассистент на устройстве. Работай офлайн, не выдумывай данные.
$event
Отвечай строго одним JSON без markdown. Поле action обязательно. Для обычного ответа: {"action":"chat","reply":"текст"}.
Доступны только пользовательские локальные действия: open_app(app), capability_scan/list/edit/rule, read_apps, read_sms(query), finance_learn/finance_rules, read_files/read_dirs/read_dir/find_files/grep_files/read_file/write_file/create_file(path), ocr_image/doc_sections/doc_diff, search_history(query), read_system_prompt, remember/forget/memory, location_now, add_event(title,when).
Фоновые события, оповещения alert_*, read_pushes, event_filter, почта, Telegram, веб, Диск, CalDAV и сетевые геосервисы отключены. Не вызывай их и не обещай их выполнение.
Если просят открыть приложение, всегда используй open_app с точным app. Пример: «открой Карты» → {"action":"open_app","app":"Карты"}. Никогда не заменяй открытие приложения на location_now: местоположение нужно только для вопросов «где я», «какой у меня адрес», «определи координаты».
За один ответ выбери одно действие. После ДАННЫЕ инструмента продолжи задачу и верни chat с полным итогом. Не выдумывай результаты и не повторяй уже выполненные действия. Для рискованных действий используй ask_confirm один раз; приложение управляет биометрией. Если задача требует фон или интернет, честно скажи, что она недоступна в локальном режиме.
""".trimIndent()
    }
}
