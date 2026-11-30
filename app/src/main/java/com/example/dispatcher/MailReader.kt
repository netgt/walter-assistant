package com.example.dispatcher

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Чтение почты без Activity: общий код чата и фоновых алертов. */
object MailReader {
    suspend fun read(ctx: Context, q: String, onEvents: (List<EventInfo>) -> Unit = {}): String {
        val prefs = ctx.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val accounts = MailAccounts.fromJson(SecurePrefs.read(ctx.applicationContext, prefs, Prefs.KEY_MAIL_ACCOUNTS, ""))
        if (accounts.isEmpty()) return "Почта не настроена: скажи пользователю выполнить команду «настрой почту» (IMAP-аккаунт с паролем приложения)."
        val count = q.trim().toIntOrNull()?.coerceIn(1, 20) ?: 10
        val per = maxOf(1, count / accounts.size)
        return withContext(Dispatchers.IO) {
            val cardEvents = mutableListOf<EventInfo>()
            val parts = accounts.map { acc ->
                val res = runCatching { MailStore.fetch(acc.host, acc.port, acc.user, acc.pass, acc.ssl, per, acc.id) }
                res.fold(
                    onSuccess = { items ->
                        cardEvents += items.map { m ->
                            EventInfo("mail", m.from, m.subject, m.body.take(400), m.at)
                        }
                        "### ${acc.user} (${acc.host})\n" + MailStore.formatItems(items)
                    },
                    onFailure = { e -> "### ${acc.user}: ОШИБКА — ${e.message ?: e.javaClass.simpleName}" }
                )
            }
            onEvents(cardEvents.sortedBy { it.at })
            "Почта (аккаунтов: ${accounts.size}, писем карточками: ${cardEvents.size}):\n\n" + parts.joinToString("\n\n")
        }
    }
}
