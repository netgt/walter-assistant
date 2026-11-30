package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class EventFilterModelTest {
    private val bankRule = EventRule(
        packageName = "ru.alfabank.mobile.android",
        show = listOf("покупка", "списание", "кэшбэк"),
        hide = listOf("предложение кредита", "страховка", "инвестиции")
    )

    @Test
    fun purchaseIsShownAndCreditOfferIsHidden() {
        val purchase = LocalEventClassifier.evaluate(
            "Покупка 1250,00 ₽ MAGNIT", "ru.alfabank.mobile.android", "Альфа-Банк", listOf(bankRule)
        )
        assertFalse(purchase.hide)
        val credit = LocalEventClassifier.evaluate(
            "Вам предварительно одобрен кредит до 1 000 000 ₽", "ru.alfabank.mobile.android", "Альфа-Банк", listOf(bankRule)
        )
        assertTrue(credit.hide)
        assertTrue(credit.label.contains("кредит"))
    }

    @Test
    fun unknownTextIsShownConservatively() {
        val verdict = LocalEventClassifier.evaluate(
            "Обновление приложения завершено", "ru.alfabank.mobile.android", "Альфа-Банк", listOf(bankRule)
        )
        assertFalse(verdict.hide)
    }

    @Test
    fun ruleAppliesByPackageScope() {
        val other = LocalEventClassifier.evaluate(
            "Вам одобрен кредит", "com.example.other", "Другой банк", listOf(bankRule)
        )
        assertFalse(other.hide)
    }

    @Test
    fun ruleAppliesBySourceLabelWhenNoPackage() {
        val rule = EventRule(source = "Альфа-Банк", hide = listOf("кредит"))
        val verdict = LocalEventClassifier.evaluate(
            "Вам одобрен кредит", null, "Альфа-Банк", listOf(rule)
        )
        assertTrue(verdict.hide)
    }

    @Test
    fun showMatchesProtectFromHide() {
        val rule = EventRule(
            packageName = "ru.alfabank.mobile.android",
            show = listOf("кэшбэк за покупку"),
            hide = listOf("предложение кредита")
        )
        val verdict = LocalEventClassifier.evaluate(
            "Кэшбэк за покупку начислен", "ru.alfabank.mobile.android", "Альфа-Банк", listOf(rule)
        )
        assertFalse(verdict.hide)
    }

    @Test
    fun upsertMergesExamplesAndResetRemovesScope() {
        val first = EventRule(packageName = "pkg", hide = listOf("кредит"))
        val second = EventRule(packageName = "pkg", show = listOf("покупка"))
        val merged = EventFilterStore.upsert(listOf(first), second)
        assertEquals(1, merged.size)
        assertEquals(listOf("покупка"), merged.single().show)
        assertEquals(listOf("кредит"), merged.single().hide)
        val afterReset = EventFilterStore.reset(merged, "pkg", "")
        assertTrue(afterReset.isEmpty())
    }

    @Test
    fun formatMentionsScopeAndSafety() {
        val text = EventFilterStore.format(listOf(bankRule))
        assertTrue(text.contains("ru.alfabank.mobile.android"))
        assertTrue(text.contains("системный пуш"))
    }
}
