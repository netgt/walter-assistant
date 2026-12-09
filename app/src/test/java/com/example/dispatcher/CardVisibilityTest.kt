package com.example.dispatcher

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CardVisibilityTest {
    @Test
    fun explicitListsShowCards() {
        listOf("покажи последние пуши", "покажи SMS", "список писем", "какие файлы есть в Download", "прочитай сообщения Telegram")
            .forEach { assertTrue(it, CardVisibility.shouldShow(it)) }
    }

    @Test
    fun concreteQuestionsStayTextOnly() {
        listOf("закрыты ли ворота", "что было в последних пушах", "какой баланс на карте", "сколько писем пришло")
            .forEach { assertFalse(it, CardVisibility.shouldShow(it)) }
    }
}
