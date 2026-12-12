package com.example.dispatcher

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.file.Files

class FileStoreDeleteTest {
    @Test
    fun deletesOnlyExplicitTargetAndNeverStorageRoot() {
        val root = Files.createTempDirectory("walter-delete-test").toFile()
        val file = root.resolve("test.txt").apply { writeText("test") }
        assertTrue(FileStore.deletePath(file.absolutePath).contains("Удалено"))
        assertFalse(file.exists())
        assertTrue(runCatching { FileStore.deletePath("") }.isFailure)
    }
}
