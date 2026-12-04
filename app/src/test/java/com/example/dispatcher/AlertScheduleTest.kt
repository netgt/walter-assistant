package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.ZoneId
import java.time.ZonedDateTime

class AlertScheduleTest {
    private val zone: ZoneId = ZoneId.of("Europe/Moscow")
    private val now: ZonedDateTime = ZonedDateTime.of(2026, 11, 30, 10, 0, 0, 0, zone)

    private fun alert(param: String, every: Int = 0): AlertDef = AlertDef(
        id = 1, name = "Тест", watchChannel = "tool", watchTool = "read_mail",
        watchEvery = every, watchParam = param
    )

    @Test
    fun dailyUsesTodayIfTimeIsInFuture() {
        val a = alert("""{"at":"18:30","repeat":"daily"}""")
        val next = AlertSchedule.nextTrigger(a, now.toInstant().toEpochMilli(), zone)
        assertEquals(ZonedDateTime.of(2026, 11, 30, 18, 30, 0, 0, zone).toInstant().toEpochMilli(), next)
    }

    @Test
    fun dailyMovesToTomorrowAfterTime() {
        val a = alert("""{"at":"09:00","repeat":"daily"}""")
        val next = AlertSchedule.nextTrigger(a, now.toInstant().toEpochMilli(), zone)
        assertEquals(ZonedDateTime.of(2026, 12, 1, 9, 0, 0, 0, zone).toInstant().toEpochMilli(), next)
    }

    @Test
    fun monthlyClampsDayToMonthLength() {
        val a = alert("""{"at":"09:00","repeat":"monthly","day":31}""")
        val next = AlertSchedule.nextTrigger(a, now.toInstant().toEpochMilli(), zone)
        assertEquals(ZonedDateTime.of(2026, 12, 31, 9, 0, 0, 0, zone).toInstant().toEpochMilli(), next)
    }

    @Test
    fun deadlineSupportsEpochAndIso() {
        val epoch = 1796100000000L
        assertEquals(epoch, AlertSchedule.nextTrigger(alert("""{"deadline":$epoch}"""), now.toInstant().toEpochMilli(), zone))
        val iso = AlertSchedule.nextTrigger(alert("""{"deadline":"2026-12-01T09:00:00+03:00"}"""), now.toInstant().toEpochMilli(), zone)
        assertEquals(ZonedDateTime.of(2026, 12, 1, 9, 0, 0, 0, zone).toInstant().toEpochMilli(), iso)
    }

    @Test
    fun invalidTimeAndMixedKindsAreVisible() {
        assertNull(AlertSchedule.nextTrigger(alert("""{"at":"25:99"}"""), now.toInstant().toEpochMilli(), zone))
        assertEquals("deadline", AlertSchedule.kind(alert("""{"at":"18:00","deadline":1796100000000}""")))
        assertTrue(AlertSchedule.isBackground(alert("""{"at":"18:00"}""")))
        assertFalse(AlertSchedule.isBackground(alert("{}")))
    }

    @Test
    fun deliveryReadsDataButApprovalIsExternal() {
        val a = alert("""{"delivery":"telegram","target":"me","deliveryApproved":true}""")
        assertEquals("telegram", AlertSchedule.delivery(a))
        assertEquals("me", AlertSchedule.deliveryTarget(a))
    }

    @Test
    fun scheduledToolAlwaysUsesBackgroundChannel() {
        assertEquals("tool", AlertSchedule.creationChannel("push", "read_pushes", 15, org.json.JSONObject("{}")))
        assertEquals("tool", AlertSchedule.creationChannel("push", "read_mail", 0, org.json.JSONObject("{\"at\":\"12:00\"}")))
        assertEquals("push", AlertSchedule.creationChannel("push", "", 0, org.json.JSONObject("{}")))
    }

    @Test
    fun telegramRuleRequiresStructuredDelivery() {
        assertTrue(AlertSchedule.telegramDeliveryRequested("Отправить текст в Telegram пользователю @user"))
        assertTrue(AlertSchedule.telegramDeliveryRequested("Переслать через tg_send"))
        assertFalse(AlertSchedule.telegramDeliveryRequested("Не отправлять ничего в Telegram"))
        assertFalse(AlertSchedule.telegramDeliveryRequested("Показать баланс только в чате"))
    }
}
