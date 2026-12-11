package com.example.dispatcher

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BackgroundToolRunnerStatusTest {
    @Test
    fun rejectsToolStatusInsteadOfFinalAnswer() {
        assertTrue(BackgroundToolRunner.isStatusOnlyReply("Читаю пуши"))
        assertTrue(BackgroundToolRunner.isStatusOnlyReply("Сейчас покажу список алертов."))
        assertTrue(BackgroundToolRunner.isStatusOnlyReply("Ищу в интернете…"))
        assertFalse(BackgroundToolRunner.isStatusOnlyReply("Последние 3 уведомления: …"))
    }
}
