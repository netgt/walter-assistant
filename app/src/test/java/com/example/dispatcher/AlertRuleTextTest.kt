package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AlertRuleTextTest {
    @Test
    fun deliveryIsVisibleInsideRule() {
        val result = AlertRuleText.syncDelivery("Сообщай о новом пороге", "telegram", "@recipient")
        assertTrue(result.startsWith("Сообщай о новом пороге"))
        assertTrue(result.contains("Telegram @recipient"))
        assertTrue(result.contains("BackgroundDelivery"))
    }

    @Test
    fun editingTargetDoesNotDuplicateDeliveryBlock() {
        val first = AlertRuleText.syncDelivery("Правило", "telegram", "@one")
        val second = AlertRuleText.syncDelivery(first, "telegram", "@two")
        assertEquals(1, second.split(AlertRuleText.DELIVERY_MARKER).size - 1)
        assertTrue(second.contains("@two"))
        assertFalse(second.contains("@one"))
    }

    @Test
    fun userInstructionsSurviveAndRemovingExternalDeliveryRemovesOnlyAutoText() {
        val rule = "Сохрани новый порог.\nДополнительно объясни сумму пользователю."
        val withDelivery = AlertRuleText.syncDelivery(rule, "telegram", "@user")
        val localOnly = AlertRuleText.syncDelivery(withDelivery, "push", "")
        assertEquals(rule, localOnly)
    }
}
