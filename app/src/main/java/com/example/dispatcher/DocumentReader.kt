package com.example.dispatcher

import android.content.Context

/** Единое чтение документов: текст, офисные форматы, OCR для изображений и сканов PDF. */
object DocumentReader {
    suspend fun read(
        ctx: Context,
        path: String,
        maxChars: Int = 2_000_000,
        ocrPages: String = "all"
    ): String {
        return when (FileStore.kindOf(path)) {
            "image" -> formatOcr(OcrStore.recognizeImage(ctx, path), maxChars)
            "pdf" -> readPdf(ctx, path, maxChars, ocrPages)
            else -> FileStore.readText(path, maxChars)
        }
    }

    suspend fun readPdf(ctx: Context, path: String, maxChars: Int, ocrPages: String): String {
        val pages = OfficeStore.pdfTextPages(path)
        val meaningful = pages.sumOf { page -> page.count { it.isLetterOrDigit() } }
        return if (pages.isNotEmpty() && meaningful >= maxOf(40, pages.size * 20)) {
            val text = pages.mapIndexed { index, page -> "## Страница ${index + 1}\n$page" }.joinToString("\n\n")
            text.take(maxChars) + if (text.length > maxChars) "\n…текст сокращён по лимиту." else ""
        } else {
            formatOcr(OcrStore.recognizePdf(ctx, path, ocrPages), maxChars)
        }
    }

    fun formatOcr(result: OcrStore.Result, maxChars: Int): String = buildString {
        append("OCR: ").append(result.engine).append("\n")
        if (result.totalPages > 1) {
            append("Страниц в документе: ").append(result.totalPages)
            append(", распознано: ").append(result.pages.size)
            if (result.truncated) append(" (показана только выбранная часть)")
            append("\n")
        }
        result.pages.forEach { page ->
            append("\n## Страница ").append(page.page)
            append(" | уверенность OCR ").append(page.confidence).append("%\n")
            append(page.text.ifBlank { "[текст не распознан]" }).append("\n")
        }
        if (result.pages.isEmpty()) append("Страницы для OCR не выбраны.\n")
        if (length > maxChars) {
            setLength(maxChars)
            append("\n…OCR сокращён по лимиту символов.")
        }
    }
}
