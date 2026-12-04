package com.example.dispatcher

/** Человекочитаемая доставка хранится прямо в watchRule и синхронизируется с watchParam. */
object AlertRuleText {
    const val DELIVERY_MARKER = "Доставка результата (приложение):"
    private val autoDelivery = Regex("\\n{0,2}Доставка результата \\(приложение\\):[^\\n]*")

    fun syncDelivery(rule: String, delivery: String, target: String): String {
        val base = rule.replace(autoDelivery, "").trim()
        val description = when (delivery) {
            "telegram" -> "локальный пуш/чат и Telegram ${target.trim()}. Один и тот же текст отправляет BackgroundDelivery; отдельный tg_send и approvals не требуются."
            "mail" -> "локальный пуш/чат и почта ${target.trim()}. Один и тот же текст отправляет BackgroundDelivery; отдельные approvals не требуются."
            "push", "chat" -> return base
            else -> "локальный пуш/чат и $delivery ${target.trim()} средствами BackgroundDelivery."
        }
        return (if (base.isBlank()) "" else base + "\n\n") + "$DELIVERY_MARKER $description"
    }
}
