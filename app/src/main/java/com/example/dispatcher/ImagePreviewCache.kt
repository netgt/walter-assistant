package com.example.dispatcher

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.security.MessageDigest

/** Кэш превью картинок: память + диск, чтобы прокрутка не перекачивала и не мигала. */
object ImagePreviewCache {
    private val memory = object : LinkedHashMap<String, ImageBitmap>(24, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, ImageBitmap>?): Boolean = size > 32
    }

    fun peek(url: String): ImageBitmap? = synchronized(memory) { memory[url] }

    private fun key(url: String): String = MessageDigest.getInstance("SHA-256")
        .digest(url.toByteArray()).joinToString("") { "%02x".format(it) }

    private fun diskFile(ctx: Context, url: String): File =
        File(File(ctx.cacheDir, "image_search").apply { mkdirs() }, key(url) + ".img")

    fun load(ctx: Context, url: String): ImageBitmap? {
        peek(url)?.let { return it }
        val file = diskFile(ctx, url)
        if (file.isFile) {
            runCatching { BitmapFactory.decodeFile(file.absolutePath)?.asImageBitmap() }.getOrNull()?.let {
                synchronized(memory) { memory[url] = it }
                return it
            }
        }
        val bitmap = runCatching {
            OkHttpClient().newCall(Request.Builder().url(url)
                .header("User-Agent", "Walter/1.0 (Android image preview)")
                .build()).execute().use { response ->
                if (!response.isSuccessful) null else {
                    val bytes = response.body?.bytes() ?: return@use null
                    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
                    var sample = 1
                    while (bounds.outWidth / sample > 1200 || bounds.outHeight / sample > 1200) sample *= 2
                    BitmapFactory.decodeByteArray(bytes, 0, bytes.size,
                        BitmapFactory.Options().apply { inSampleSize = sample })
                }
            }
        }.getOrNull()?.let { bmp ->
            runCatching {
                file.outputStream().use { bmp.compress(Bitmap.CompressFormat.JPEG, 88, it) }
            }
            synchronized(memory) { memory[url] = bmp.asImageBitmap() }
            bmp.asImageBitmap()
        }
        return bitmap
    }
}
