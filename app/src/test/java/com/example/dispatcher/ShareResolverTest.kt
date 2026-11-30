package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ShareResolverTest {
    @Test
    fun normalizeNameStripsPathAndControlCharacters() {
        assertEquals("report final.pdf", ShareResolver.normalizeName("../../report:final?.pdf"))
        assertEquals("shared", ShareResolver.normalizeName(null))
        assertEquals("photo.png", ShareResolver.normalizeName(" photo.png "))
    }

    @Test
    fun composeHintAppendsFilePathsForReadableTools() {
        val hint = ShareResolver.composeHint(
            "Сделай краткую выжимку",
            listOf(FileRef("a.pdf", "/files/shared/a.pdf", "pdf", 10))
        )
        assertTrue(hint.startsWith("Сделай краткую выжимку"))
        assertTrue(hint.contains("/files/shared/a.pdf"))
        assertTrue(hint.contains("файлы для чтения"))
    }

    @Test
    fun composeHintWorksWithoutFilesAndWithoutText() {
        assertEquals("", ShareResolver.composeHint("", emptyList()))
        assertEquals("просто текст", ShareResolver.composeHint("просто текст", emptyList()))
    }

    @Test
    fun kindOfNameDetectsCommonFormats() {
        assertEquals("image", ShareResolver.kindOfName("scan.png"))
        assertEquals("pdf", ShareResolver.kindOfName("doc.pdf"))
        assertEquals("doc", ShareResolver.kindOfName("doc.docx"))
        assertEquals("file", ShareResolver.kindOfName("data.bin"))
    }
}
