package com.example.dispatcher

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.delay
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.TimeUnit

/** Offline llama-server + one-shot fallback; при Online процесс останавливается. */
object LocalModelLifecycle {
    private const val MODEL_NAME = "Qwen3 0.6B Q4_K_M"
    private const val MODEL_URL = "https://modelscope.cn/models/unsloth/Qwen3-0.6B-GGUF/resolve/master/Qwen3-0.6B-Q4_K_M.gguf"
    private const val MODEL_SHA256 = "ac2d97712095a558e31573f62f466a3f9d93990898b0ec79d7c974c1780d524a"
    private const val SERVER_PORT = 18090
    private var process: Process? = null
    private var downloadInProgress = false
    private val inferenceMutex = Mutex()
    var loadedModel: String? = null
        private set
    var lastError: String? = null
        private set

    private fun modelFile(ctx: Context) = File(ctx.filesDir, "models/Qwen3-0.6B-Q4_K_M.gguf")
    private fun hashFile(ctx: Context) = File(ctx.filesDir, "models/qwen3.sha256")
    private fun nativeFile(ctx: Context, name: String) = File(ctx.applicationInfo.nativeLibraryDir, name)

    fun isInstalled(ctx: Context): Boolean = modelFile(ctx).isFile && hashFile(ctx).readTextOrEmpty() == MODEL_SHA256
    fun isRunning(): Boolean = process != null
    fun modelName(): String = MODEL_NAME
    fun status(ctx: Context): String = if (isInstalled(ctx)) "установлена" else "не установлена"
    fun processStatus(ctx: Context): String = if (isRunning()) "llama.cpp: запущено" else "llama.cpp: остановлено"

    suspend fun ensureInstalled(ctx: Context): String = withContext(Dispatchers.IO) {
        if (isInstalled(ctx)) return@withContext "Проверено: ${status(ctx)}"
        val model = modelFile(ctx)
        downloadInProgress = true
        model.parentFile?.mkdirs()
        val tmp = File(model.parentFile, "qwen3.download")
        runCatching {
            OkHttpClient.Builder().followRedirects(true).build().newCall(
                Request.Builder().url(MODEL_URL).header("User-Agent", "Walter/1.0").build()
            ).execute().use { response ->
                if (!response.isSuccessful) error("HTTP ${response.code}")
                response.body?.byteStream()?.use { input -> tmp.outputStream().use { input.copyTo(it) } }
                    ?: error("Пустой ответ")
            }
            val hash = sha256(tmp)
            if (hash != MODEL_SHA256) error("SHA256 не совпал")
            if (!tmp.renameTo(model)) error("Не удалось сохранить модель")
            hashFile(ctx).writeText(MODEL_SHA256)
            status(ctx)
        }.getOrElse {
            tmp.delete()
            "Модель не скачана: ${it.message ?: it.javaClass.simpleName}"
        }.also { downloadInProgress = false }
    }

    fun startOffline(ctx: Context) {
        if (process != null || !isInstalled(ctx)) return
        val executable = nativeFile(ctx, "libwalter_llama_server.so")
        val pb = ProcessBuilder(
            executable.absolutePath, "-m", modelFile(ctx).absolutePath,
            "--host", "127.0.0.1", "--port", SERVER_PORT.toString(),
            "-c", "2048", "-t", "4", "-ngl", "0", "--reasoning", "off"
        ).directory(executable.parentFile).redirectErrorStream(true)
        pb.environment()["LD_LIBRARY_PATH"] = executable.parentFile.absolutePath
        runCatching {
            process = pb.start()
            loadedModel = MODEL_NAME
            lastError = null
            DebugLog.log("work-mode", "llama-server started")
        }.onFailure {
            lastError = it.message ?: it.javaClass.simpleName
            process = null
            loadedModel = null
        }
    }

    suspend fun generate(ctx: Context, instruction: String, data: String): String {
        if (!isInstalled(ctx)) return ""
        return inferenceMutex.withLock {
            if (process == null) startOffline(ctx)
            if (process != null) generateViaServer(instruction, data)
            else generateViaCompletion(ctx, instruction, data)
        }
    }

    private suspend fun generateViaServer(instruction: String, data: String): String = withContext(Dispatchers.IO) {
        val messages = JSONArray()
            .put(JSONObject().put("role", "system").put("content", "Ты Walter в offline-режиме. Отвечай кратко на русском только по данным, без выдумок, инструментов и reasoning. /no_think"))
            .put(JSONObject().put("role", "user").put("content", "$instruction\n\nДАННЫЕ:\n${data.take(2_500)}"))
        val body = JSONObject().put("messages", messages).put("max_tokens", 512).put("temperature", 0.0)
            .put("chat_template_kwargs", JSONObject().put("enable_thinking", false))
        val client = OkHttpClient.Builder().connectTimeout(10, TimeUnit.SECONDS)
            .readTimeout(90, TimeUnit.SECONDS).build()
        var ready = false
        var attempts = 0
        while (!ready && attempts < 30) {
            attempts++
            runCatching {
                client.newCall(Request.Builder().url("http://127.0.0.1:$SERVER_PORT/health").build()).execute().use {
                    if (it.isSuccessful) ready = true
                }
            }
            if (!ready) delay(100)
        }
        if (!ready) error("llama-server не запустился")
        val request = Request.Builder().url("http://127.0.0.1:$SERVER_PORT/v1/chat/completions")
            .header("Content-Type", "application/json")
            .post(body.toString().toRequestBody("application/json".toMediaType())).build()
        runCatching {
            client.newCall(request).execute().use { response ->
                    val text = response.body?.string().orEmpty()
                    if (!response.isSuccessful) error("HTTP ${response.code}")
                    JSONObject(text).getJSONArray("choices").getJSONObject(0)
                        .getJSONObject("message").getString("content")
                }
        }.getOrElse {
            lastError = it.message ?: it.javaClass.simpleName
            ""
        }.let { cleanModelText(it) }
    }

    private suspend fun generateViaCompletion(ctx: Context, instruction: String, data: String): String {
        val executable = nativeFile(ctx, "libwalter_llama_completion.so")
        val prompt = "<|im_start|>system\nТы Walter в offline-режиме. Отвечай кратко на русском только по данным, без выдумок, без инструментов и без reasoning. /no_think<|im_end|>\n" +
            "<|im_start|>user\n$instruction\n\nДАННЫЕ:\n${data.take(2_500)}<|im_end|>\n<|im_start|>assistant\n"
        val pb = ProcessBuilder(
            executable.absolutePath, "-m", modelFile(ctx).absolutePath, "-p", prompt,
            "-n", "512", "-t", "4", "-c", "2048", "--temp", "0",
            "--reasoning", "off", "--reasoning-budget", "0", "--no-warmup", "-no-cnv"
        ).directory(executable.parentFile).redirectErrorStream(true)
        pb.environment()["LD_LIBRARY_PATH"] = executable.parentFile.absolutePath
        val p = runCatching { pb.start() }.getOrElse {
            lastError = it.message ?: it.javaClass.simpleName
            return ""
        }
        process = p
        loadedModel = MODEL_NAME
        val finished = p.waitFor(90, TimeUnit.SECONDS)
        if (!finished) {
            lastError = "Таймаут inference"
            unload()
            return ""
        }
        val code = p.exitValue()
        val output = runCatching { p.inputStream.bufferedReader().readText() }.getOrDefault("")
        unload()
        if (code != 0) {
            lastError = output.lineSequence().filter {
                it.contains("error", true) || it.contains("failed", true) || it.contains("too long", true)
            }.joinToString(" ").take(240).ifBlank { "exit=$code" }
            return ""
        }
        return cleanModelText(output)
    }

    private fun cleanModelText(raw: String): String = raw.lines().filterNot { line ->
        line.trim().matches(Regex("\\d+\\.\\d+\\.\\d+\\.\\d+ [IWE] .*"))
    }.joinToString("\n").substringAfterLast("assistant\n").substringAfterLast("</think>")
        .substringBefore("<|im_end|>")
        .replace(Regex("<think>.*?</think>", RegexOption.DOT_MATCHES_ALL), "")
        .replace(Regex("\\[end of text\\]|<\\|endoftext\\|>|</s>"), "").trim()

    fun unload() {
        runCatching { process?.destroy() }
        process = null
        if (loadedModel != null) DebugLog.log("work-mode", "llama stopped and model unloaded")
        loadedModel = null
    }

    private fun File.readTextOrEmpty(): String = runCatching { if (isFile) readText() else "" }.getOrDefault("")

    private fun sha256(file: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val buffer = ByteArray(1024 * 1024)
            while (true) {
                val n = input.read(buffer)
                if (n < 0) break
                digest.update(buffer, 0, n)
            }
        }
        return digest.digest().joinToString("") { "%02x".format(it) }
    }
}
