package com.example.dispatcher

import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.DocumentsContract
import java.io.File

/** Выбор режима и внешнего GGUF-файла; модель никогда не включается в APK. */
enum class ModelMode(val label: String) {
    CLOUD("Облачная модель"),
    LOCAL("Локальная модель")
}

object LocalModelStore {
    fun mode(prefs: android.content.SharedPreferences): ModelMode =
        when (prefs.getString(Prefs.KEY_MODEL_MODE, ModelMode.CLOUD.name)) {
            ModelMode.LOCAL.name -> ModelMode.LOCAL
            // Legacy DEEPSEEK и удалённый AUTO безопасно мигрируют в облачный режим.
            else -> ModelMode.CLOUD
        }

    fun selectedFile(prefs: android.content.SharedPreferences): File? {
        val raw = prefs.getString(Prefs.KEY_LOCAL_MODEL_PATH, "").orEmpty().trim()
        if (raw.isBlank()) return null
        return File(raw).takeIf { it.isFile && it.canRead() && it.length() > 1_000_000 }
    }

    /** primary:Download/... используется по реальному пути; остальные URI копируются в app-specific models. */
    fun resolveOrImport(context: Context, uri: Uri): Result<File> = runCatching {
        if (uri.authority == "com.android.externalstorage.documents") {
            val id = DocumentsContract.getDocumentId(uri)
            if (id.startsWith("primary:")) {
                val direct = File(Environment.getExternalStorageDirectory(), id.removePrefix("primary:"))
                validate(direct)
                return@runCatching direct
            }
        }
        val name = "model-${System.currentTimeMillis()}.gguf"
        val dir = File(context.getExternalFilesDir(null), "models").apply { mkdirs() }
        val target = File(dir, name)
        context.contentResolver.openInputStream(uri)?.use { input ->
            target.outputStream().use { output -> input.copyTo(output) }
        } ?: error("Не удалось открыть выбранный файл")
        validate(target)
        target
    }

    private fun validate(file: File) {
        require(file.isFile && file.canRead()) { "Файл модели недоступен" }
        require(file.extension.equals("gguf", true)) { "Нужен GGUF-файл" }
        require(file.length() > 1_000_000) { "GGUF-файл слишком мал или повреждён" }
    }

    fun formatSize(file: File): String = "%.2f ГБ".format(file.length() / 1_000_000_000.0)
}
