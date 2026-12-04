package com.example.dispatcher

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class ActionConfirmationTest {
    @Before
    fun reset() = ActionConfirmation.reset()

    @Test
    fun sendCannotConsumeWithoutRealConfirmation() {
        ActionConfirmation.prepare("tg_send", "chat|text", 1000)
        assertFalse(ActionConfirmation.consume("tg_send", "chat|text", 1001))
    }

    @Test
    fun confirmationIsPayloadBoundAndOneShot() {
        ActionConfirmation.prepare("tg_send", "chat|text", 1000)
        ActionConfirmation.notePrompt("Отправить?")
        ActionConfirmation.confirmPending("Отправить?", 1002)
        assertTrue(ActionConfirmation.consume("tg_send", "chat|text", 1003))
        assertFalse(ActionConfirmation.consume("tg_send", "chat|text", 1004))
    }

    @Test
    fun changedPayloadInvalidatesGrant() {
        ActionConfirmation.prepare("tg_send", "chat|text", 1000)
        ActionConfirmation.confirmPending("", 1001)
        assertFalse(ActionConfirmation.consume("tg_send", "chat|changed", 1002))
    }

    @Test
    fun normalizedUiPromptStillConfirmsPendingAction() {
        ActionConfirmation.prepare("tg_send_file", "file", 1000)
        ActionConfirmation.notePrompt("Отправить файл?")
        ActionConfirmation.confirmPending("Готово\n**Подтверди**", 1001)
        assertTrue(ActionConfirmation.consume("tg_send_file", "file", 1002))
    }

    @Test
    fun expiredGrantCannotBeUsed() {
        ActionConfirmation.prepare("tg_send", "chat|text", 1000)
        ActionConfirmation.confirmPending("", 1001)
        assertFalse(ActionConfirmation.consume("tg_send", "chat|text", 1001 + 120_001))
    }

    @Test
    fun preparingAnotherActionDoesNotErasePendingAction() {
        ActionConfirmation.prepare("tg_send", "chat|text", 1000)
        ActionConfirmation.prepare("mail_send", "to|subject", 1001)
        ActionConfirmation.confirmPending("", 1002)
        assertTrue(ActionConfirmation.consume("mail_send", "to|subject", 1003))
        ActionConfirmation.confirmPending("", 1004)
        assertTrue(ActionConfirmation.consume("tg_send", "chat|text", 1005))
    }

    @Test
    fun biometricReplayReturnsOriginalActionOnlyOnce() {
        ActionConfirmation.prepare(
            "tg_send", "chat|text", 1000,
            replayQuery = "{\"chat\":\"@user\",\"text\":\"я на месте\",\"confirmed\":false}"
        )
        ActionConfirmation.confirmPending("", 1001)
        val replay = ActionConfirmation.takeGrantedReplay()
        org.junit.Assert.assertEquals("tg_send", replay?.action)
        org.junit.Assert.assertEquals("{\"chat\":\"@user\",\"text\":\"я на месте\",\"confirmed\":false}", replay?.query)
        org.junit.Assert.assertNull(ActionConfirmation.takeGrantedReplay())
        assertTrue(ActionConfirmation.consume("tg_send", "chat|text", 1002))
        assertFalse(ActionConfirmation.consume("tg_send", "chat|text", 1003))
    }

    @Test
    fun confirmationBeforeTargetAllowsExactlyOneAction() {
        ActionConfirmation.confirmPending("", 1000)
        assertTrue(ActionConfirmation.consume("tg_send", "chat|text", 1001))
        assertFalse(ActionConfirmation.consume("tg_send", "chat|text", 1002))
    }
}
