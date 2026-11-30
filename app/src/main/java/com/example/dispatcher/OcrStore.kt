package com.example.dispatcher

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import com.googlecode.tesseract.android.TessBaseAPI
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import java.io.File
import kotlin.math.max
import kotlin.math.min

/** OCR на устройстве: Tesseract rus, изображения и страницы PDF через PdfRenderer. */
object OcrStore {
    data class PageText(val page: Int, val text: String, val confidence: Int)
    data class Result(
        val pages: List<PageText>,
        val totalPages: Int,
        val truncated: Boolean,
        val engine: String = "Tesseract rus (offline)"
    )

    private val initLock = Any()

    private fun prepareModels(ctx: Context) {
        synchronized(initLock) {
            val dir = File(ctx.filesDir, "tessdata")
            dir.mkdirs()
            listOf("rus.traineddata").forEach { name ->
                val target = File(dir, name)
                ctx.assets.open("tessdata/$name").use { input ->
                    if (!target.isFile || target.length() != input.available().toLong()) {
                        target.outputStream().use { output -> input.copyTo(output) }
                    }
                }
            }
        }
    }

    private inline fun <T> withApi(ctx: Context, block: (TessBaseAPI) -> T): T {
        prepareModels(ctx)
        val api = TessBaseAPI()
        try {
            // Основной язык Walter — русский: rus не латинизирует кириллицу в смешанном режиме.
            check(api.init(ctx.filesDir.absolutePath, "rus")) {
                "Tesseract не инициализирован (rus)"
            }
            api.pageSegMode = TessBaseAPI.PageSegMode.PSM_AUTO
            return block(api)
        } finally {
            api.end()
        }
    }

    suspend fun recognizeImage(ctx: Context, path: String): Result {
        val bitmap = decodeScaled(path)
            ?: throw IllegalArgumentException("Изображение не декодируется: $path")
        try {
            val page = withApi(ctx) { api -> ocrBitmap(api, bitmap, 1) }
            return Result(listOf(page), 1, false)
        } finally {
            bitmap.recycle()
        }
    }

    suspend fun recognizePdf(ctx: Context, path: String, pagesQuery: String = ""): Result {
        val descriptor = ParcelFileDescriptor.open(File(path), ParcelFileDescriptor.MODE_READ_ONLY)
        descriptor.use { fd ->
            PdfRenderer(fd).use { renderer ->
                val selection = OcrPages.select(pagesQuery, renderer.pageCount)
                val pages = mutableListOf<PageText>()
                withApi(ctx) { api ->
                    selection.pages.forEach { number ->
                        currentCoroutineContext().ensureActive()
                        val page = renderer.openPage(number - 1)
                        try {
                            val scale = min(2.5f, max(1.5f, 2200f / max(page.width, page.height)))
                            val bitmap = Bitmap.createBitmap(
                                (page.width * scale).toInt().coerceAtLeast(1),
                                (page.height * scale).toInt().coerceAtLeast(1),
                                Bitmap.Config.ARGB_8888
                            )
                            try {
                                page.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                                pages += ocrBitmap(api, bitmap, number)
                            } finally {
                                bitmap.recycle()
                            }
                        } finally {
                            page.close()
                        }
                    }
                }
                return Result(pages, renderer.pageCount, selection.truncated)
            }
        }
    }

    private fun ocrBitmap(api: TessBaseAPI, bitmap: Bitmap, page: Int): PageText {
        api.setImage(bitmap)
        val text = api.utF8Text?.trim().orEmpty()
        val confidence = runCatching { api.meanConfidence() }.getOrDefault(0)
        api.clear()
        return PageText(page, text, confidence)
    }

    private fun decodeScaled(path: String): Bitmap? {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(path, bounds)
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
        var sample = 1
        while (bounds.outWidth / sample > 2600 || bounds.outHeight / sample > 2600) sample *= 2
        val options = BitmapFactory.Options().apply { inSampleSize = sample }
        val decoded = BitmapFactory.decodeFile(path, options) ?: return null
        val largest = max(decoded.width, decoded.height)
        // Мелкие сканы слегка увеличиваем: Tesseract лучше распознаёт печатный текст.
        return if (largest < 1100) {
            val scale = 1100f / largest
            Bitmap.createScaledBitmap(decoded, (decoded.width * scale).toInt(), (decoded.height * scale).toInt(), true)
        } else decoded
    }
}
