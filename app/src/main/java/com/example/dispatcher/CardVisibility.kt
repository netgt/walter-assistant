package com.example.dispatcher

/** Карточки нужны для явного просмотра списка, а не для конкретного вопроса по данным. */
object CardVisibility {
    private val explicitView = listOf(
        "покажи", "показать", "выведи", "карточк", "список", "какие ", "какие\u00a0", "прочитай сообщения", "прочитай письма", "прочитай пуши", "прочитай sms"
    )

    fun shouldShow(query: String): Boolean {
        val q = query.trim().lowercase().replace('ё', 'е')
        return explicitView.any { q.contains(it) }
    }
}
