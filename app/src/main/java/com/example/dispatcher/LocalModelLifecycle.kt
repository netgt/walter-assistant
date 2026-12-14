package com.example.dispatcher

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.TimeUnit

/** One-shot локальная Qwen: загрузка по требованию, один inference, затем выгрузка. */
object LocalModelLifecycle {
    private const val MODEL_NAME = "Qwen3 0.6B Q4_K_M"
    private const val MODEL_URL = "https://modelscope.cn/models/unsloth/Qwen3-0.6B-GGUF/resolve/master/Qwen3-0.6B-Q4_K_M.gguf"
    private const val MODEL_SHA256 = "ac2d97712095a558e31573f62f466a3f9d93990898b0ec79d7c974c1780d524a"
    private var process: Process? = null
    private var downloadInProgress = false
    private val inferenceMutex = Mutex()
    var loadedModel: String? = null
        private set
    var lastError: String? = null
        private set

    private fun modelFile(ctx: Context) = File(ctx.filesDir, "models/Qwen3-0.6B-Q4_K_M.gguf")
    private fun hashFile(ctx: Context) = File(ctx.filesDir, "models/qwen3.sha256")

    fun isInstalled(ctx: Context): Boolean = modelFile(ctx).isFile && hashFile(ctx).readTextOrEmpty() == MODEL_SHA256

    fun status(ctx: Context): String = if (isInstalled(ctx)) "$MODEL_NAME установлена" else "Qwen3 0.6B не скачана"

    fun processStatus(ctx: Context): String = when {
        downloadInProgress -> "llama: скачивание модели…"
        process != null -> "llama: выполняется inference"
        lastError != null -> "llama: ${lastError}"
        isInstalled(ctx) -> "llama: модель установлена, процесс не активен"
        else -> "llama: модель не скачана"
    }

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

    suspend fun generate(ctx: Context, instruction: String, data: String): String {
        if (!isInstalled(ctx)) return ""
        return inferenceMutex.withLock {
            withTimeoutOrNull(95_000) {
                withContext(Dispatchers.IO) {
                    val model = modelFile(ctx)
                    val prompt = "<|im_start|>system\nТы Walter в offline-режиме. Отвечай кратко на русском только по данным, без выдумок, без инструментов и без reasoning. /no_think<|im_end|>\n" +
                        "<|im_start|>user\n$instruction\n\nДАННЫЕ:\n${data.take(2_500)}<|im_end|>\n<|im_start|>assistant\n"
                    val executable = File(ctx.applicationInfo.nativeLibraryDir, "libwalter_llama_completion.so")
                    val pb = ProcessBuilder(
                        executable.absolutePath, "-m", model.absolutePath, "-p", prompt,
                        "-n", "512", "-t", "4", "-c", "2048", "--temp", "0",
                        "--reasoning", "off", "--reasoning-budget", "0", "--no-warmup", "-no-cnv"
                    ).directory(executable.parentFile).redirectErrorStream(true)
                    pb.environment()["LD_LIBRARY_PATH"] = executable.parentFile.absolutePath
                    val p = runCatching { pb.start() }.getOrElse {
                        lastError = it.message ?: it.javaClass.simpleName
                        return@withContext ""
                    }
                    lastError = null
                    process = p
                    loadedModel = MODEL_NAME
                    val finished = p.waitFor(90, TimeUnit.SECONDS)
                    if (!finished) {
                        lastError = "Таймаут inference"
                        unload()
                        return@withContext ""
                    }
                    val code = p.exitValue()
                    val output = runCatching { p.inputStream.bufferedReader().readText() }.getOrDefault("")
                    unload()
                    if (code != 0) {
                        lastError = output.lineSequence().filter {
                            it.contains("error", true) || it.contains("failed", true) || it.contains("too long", true)
                        }.joinToString(" ").take(240).ifBlank { "exit=$code" }
                        return@withContext ""
                    }
                    output.lines().filterNot { line ->
                        line.trim().matches(Regex("\\d+\\.\\d+\\.\\d+\\.\\d+ [IWE] .*"))
                    }.joinToString("\n").substringAfterLast("assistant\n").substringAfterLast("</think>").substringBefore("<|im_end|>")
                        .replace(Regex("<think>.*?</think>", RegexOption.DOT_MATCHES_ALL), "")
                        .replace(Regex("\\[end of text\\]|<\\|endoftext\\|>|</s>"), "").trim()
                }
            } ?: run {
                unload()
                ""
            }
        }
    }

    fun unload() {
        runCatching { process?.destroy() }
        process = null
        if (loadedModel != null) DebugLog.log("work-mode", "local model unloaded")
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
