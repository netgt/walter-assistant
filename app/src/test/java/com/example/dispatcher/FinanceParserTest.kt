package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FinanceParserTest {

    @Test
    fun detectsFinancialSms() {
        assertTrue(FinanceParser.looksFinancial("Покупка 100,50 ₽ в Магните. Баланс: 1 000 ₽"))
        assertFalse(FinanceParser.looksFinancial("Привет, как дела?"))
    }

    @Test
    fun extractsAmount() {
        assertEquals(100.5, FinanceParser.extractAmount("Покупка 100,50 ₽")!!, 0.001)
        assertEquals(100.0, FinanceParser.extractAmount("Списание 100 ₽")!!, 0.001)
        assertNull(FinanceParser.extractAmount("без цифр"))
    }

    @Test
    fun categorizes() {
        assertEquals("Еда и кафе", FinanceParser.categoryOf("Покупка в кафе Быстроном"))
        assertEquals("АЗС и авто", FinanceParser.categoryOf("АЗС Газпромнефть"))
        assertEquals("Маркетплейсы", FinanceParser.categoryOf("OZON.RU заказ"))
        assertEquals("Прочее", FinanceParser.categoryOf("какая-то покупка"))
    }

    @Test
    fun classifiesSpending() {
        val s = FinanceParser.classifySms("Списание 100 ₽ АЗС Газпромнефть")
        assertNotNull(s)
        assertTrue(s!!.contains("Расход"))
        assertTrue(s.contains("АЗС и авто"))
    }

    @Test
    fun classifiesBalance() {
        val s = FinanceParser.classifySms("Остаток по счёту: 1 000,00 ₽")
        assertNotNull(s)
        assertTrue(s!!.contains("Остаток"))
    }

    @Test
    fun analyzeSummary() {
        val now = System.currentTimeMillis()
        val sms = listOf(
            Triple("T-Bank", "Покупка 100,00 ₽ кафе", now),
            Triple("T-Bank", "Списание 100 ₽ АЗС", now),
            Triple("T-Bank", "Остаток 2 000,00 ₽", now),
            Triple("T-Bank", "Зачисление 500 ₽", now)
        )
        val s = FinanceParser.analyze(sms, 30)
        assertEquals(200.0, s.total, 0.001)
        assertEquals(2, s.count)
        assertEquals(1, s.balances.size)
        assertEquals(2, s.byCategory.size)
    }
}
