package com.example.dispatcher

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import java.io.File

/** Приём контента из системного Share sheet (ACTION_SEND / ACTION_SEND_MULTIPLE). */
object ShareResolver {
    private val IMAGE_EXT = setOf("jpg", "jpeg", "png", "webp", "gif", "bmp", "heic")
    private val VIDEO_EXT = setOf("mp4", "webm", "mkv", "mov", "3gp")

    /** Чистое имя без разделителей пути и управляющих символов. */
    fun normalizeName(raw: String?): String {
        val cleaned = (raw ?: "")
            .replace(Regex("[\\\\/:*?\"<>|\\p{Cntrl}]"), " ")
            .replace(Regex("\\s+"), " ")
            .replace(Regex("^[.\\s]+|[.\\s]+$"), "")
            .replace(Regex("\\s*[.]\\s*"), ".")
            .trim()
            .take(80)
        return if (cleaned.isBlank()) "shared" else cleaned
    }

    fun kindOfName(name: String): String {
        val ext = name.substringAfterLast('.', "").lowercase()
        return when {
            ext in IMAGE_EXT -> "image"
            ext in VIDEO_EXT -> "video"
            ext == "apk" -> "apk"
            else -> OfficeStore.kindOf(name) ?: "file"
        }
    }

    /** Текст для поля ввода: исходный текст + полные пути скопированных файлов. */
    fun composeHint(text: String, files: List<FileRef>): String = buildString {
        if (text.isNotBlank()) append(text.trim())
        if (files.isNotEmpty()) {
            if (isNotEmpty()) append("\n\n")
            append("Получено из «Поделиться» (файлы для чтения):\n")
            files.forEach { append(it.path).append('\n') }
        }
    }.trim()

    /** Копирует stream-URI в каталог Walter, возвращает карточку файла. */
    fun copyTo(context: Context, uri: Uri): FileRef? {
        val resolver = context.contentResolver
        val rawName = runCatching {
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) cursor.getString(0) else null
            }
        }.getOrNull()
        val name = normalizeName(rawName)
        val dir = File(context.getExternalFilesDir(null), "shared").apply { mkdirs() }
        var target = File(dir, name)
        var counter = 1
        while (target.exists()) {
            val dot = name.lastIndexOf('.')
            val base = if (dot > 0) name.substring(0, dot) else name
            val ext = if (dot > 0) name.substring(dot) else ""
            target = File(dir, "${base}_$counter$ext")
            counter++
        }
        return runCatching {
            val input = resolver.openInputStream(uri)
            if (input == null) {
                DebugLog.log("share", "openInputStream null: $uri")
                return null
            }
            input.use { ins ->
                target.outputStream().use { output -> ins.copyTo(output) }
            }
            DebugLog.log("share", "скопирован: ${target.absolutePath}")
            FileRef(target.name, target.absolutePath, kindOfName(target.name), target.length())
        }.getOrElse { e ->
            DebugLog.log("share", "копирование не удалось: ${e.message ?: e.javaClass.simpleName}")
            null
        }
    }
}
