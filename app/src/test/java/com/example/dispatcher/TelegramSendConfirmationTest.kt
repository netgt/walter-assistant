package com.example.dispatcher

import org.drinkless.tdlib.TdApi
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class TelegramSendConfirmationTest {
    @Test
    fun pendingMessageIsNotReportedAsSent() {
        val pending = TdApi.Message().apply { sendingState = TdApi.MessageSendingStatePending(1) }
        assertTrue(runCatching { TelegramClient.confirmedMessage(pending) }.isFailure)
        assertTrue(runCatching { TelegramClient.confirmedMessage(null) }.isFailure)
    }

    @Test
    fun acknowledgedMessageIsReturned() {
        val sent = TdApi.Message()
        assertSame(sent, TelegramClient.confirmedMessage(sent))
    }
}
