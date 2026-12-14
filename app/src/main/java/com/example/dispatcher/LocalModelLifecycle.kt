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

/** One-shot локальная Qwen: загрузка по требованию, один inference, затем выгрузка. */
object LocalModelLifecycle {
    private const val MODEL_NAME = "Qwen3 0.6B Q4_K_M"
    private const val MODEL_URL = "https://modelscope.cn/models/unsloth/Qwen3-0.6B-GGUF/resolve/master/Qwen3-0.6B-Q4_K_M.gguf"
    private const val MODEL_SHA256 = "ac2d97712095a558e31573f62f466a3f9d93990898b0ec79d7c974c1780d524a"
    private var process: Process? = null
    private val inferenceMutex = Mutex()
    var loadedModel: String? = null
        private set

    private fun modelFile(ctx: Context) = File(ctx.filesDir, "models/Qwen3-0.6B-Q4_K_M.gguf")
    private fun hashFile(ctx: Context) = File(ctx.filesDir, "models/qwen3.sha256")

    fun isInstalled(ctx: Context): Boolean = modelFile(ctx).isFile && hashFile(ctx).readTextOrEmpty() == MODEL_SHA256

    fun status(ctx: Context): String = if (isInstalled(ctx)) "$MODEL_NAME установлена" else "Qwen3 0.6B не скачана"

    suspend fun ensureInstalled(ctx: Context): String = withContext(Dispatchers.IO) {
        if (isInstalled(ctx)) return@withContext status(ctx)
        val model = modelFile(ctx)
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
        }
    }

    suspend fun generate(ctx: Context, instruction: String, data: String): String {
        if (!isInstalled(ctx)) return ""
        return inferenceMutex.withLock {
            withTimeoutOrNull(60_000) {
                withContext(Dispatchers.IO) {
                    val model = modelFile(ctx)
                    val prompt = "<|im_start|>system\nТы Walter в offline-режиме. Отвечай кратко на русском только по данным, без выдумок и без инструментов.<|im_end|>\n" +
                        "<|im_start|>user\n$instruction\n\nДАННЫЕ:\n${data.take(12_000)}<|im_end|>\n<|im_start|>assistant\n"
                    val executable = File(ctx.applicationInfo.nativeLibraryDir, "libwalter_llama_completion.so")
                    val pb = ProcessBuilder(
                        executable.absolutePath, "-m", model.absolutePath, "-p", prompt,
                        "-n", "128", "-t", "4", "-c", "2048", "--temp", "0",
                        "--reasoning", "off", "--no-warmup"
                    ).directory(executable.parentFile).redirectErrorStream(true)
                    pb.environment()["LD_LIBRARY_PATH"] = executable.parentFile.absolutePath
                    val p = runCatching { pb.start() }.getOrElse { return@withContext "" }
                    process = p
                    loadedModel = MODEL_NAME
                    val output = runCatching { p.inputStream.bufferedReader().readText() }.getOrDefault("")
                    val code = runCatching { p.waitFor() }.getOrDefault(-1)
                    unload()
                    if (code != 0) return@withContext ""
                    output.removePrefix(prompt).substringBefore("<|im_end|>").trim()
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
