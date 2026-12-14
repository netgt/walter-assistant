package com.example.dispatcher

data class OfflinePlan(
    val intent: OfflineIntent,
    val action: String? = null,
    val query: String = "",
    val path: String? = null,
    val summary: Boolean = false,
    val reason: String? = null
)

/** Единственный источник разрешённых offline-действий: один intent → один tool. */
object OfflineActionRegistry {
    private fun folder(raw: String): String = when {
        raw.contains("download", true) || raw.contains("загруз", true) -> "Download"
        raw.contains("documents", true) || raw.contains("документ", true) -> "Documents"
        raw.contains("dcim", true) || raw.contains("камер", true) -> "DCIM"
        raw.contains("pictures", true) || raw.contains("картин", true) -> "Pictures"
        raw.contains("music", true) || raw.contains("музык", true) -> "Music"
        else -> ""
    }

    private fun app(raw: String): String = when {
        Regex("minimax", RegexOption.IGNORE_CASE).containsMatchIn(raw) -> "MiniMax"
        Regex("\\bmax\\b|макс", RegexOption.IGNORE_CASE).containsMatchIn(raw) -> "MAX"
        raw.contains("телеграм", true) || raw.contains("telegram", true) -> "Telegram"
        else -> raw.substringAfter("открой", "").substringAfter("запусти", "").trim()
    }

    private fun alertEnable(raw: String): String {
        val on = !Regex("выключ|отключ|disable", RegexOption.IGNORE_CASE).containsMatchIn(raw)
        val name = raw.replace(Regex("(?i)выключи|отключи|включи|активируй|алерт|оповещение|оповещения"), "")
            .trim().trim('.', ',')
        return "$name ${if (on) "on" else "off"}"
    }

    fun plan(raw: String): OfflinePlan {
        if (Regex("(?i)удали|удалить|delete").containsMatchIn(raw)) {
            return OfflinePlan(OfflineIntent.UNSUPPORTED,
                reason = "Офлайн удаление не выполняется через classifier. Для этого запроса нужна сеть и подтверждение.")
        }
        val c = OfflineIntentClassifier.classify(raw)
        val summary = c.summary
        return when (c.intent) {
            OfflineIntent.OPEN_APP -> OfflinePlan(c.intent, "open_app", app(raw), summary = summary)
            OfflineIntent.READ_PUSHES -> OfflinePlan(c.intent, "read_pushes", summary = summary)
            OfflineIntent.READ_SMS -> OfflinePlan(c.intent, "read_sms", summary = summary)
            OfflineIntent.READ_MAIL -> OfflinePlan(c.intent, "offline_mail_cache", summary = summary)
            OfflineIntent.READ_DIRS -> OfflinePlan(c.intent, "read_dirs", summary = summary)
            OfflineIntent.READ_DIR -> OfflinePlan(c.intent, "read_dir", folder(raw), summary = summary)
            OfflineIntent.READ_FILES -> OfflinePlan(c.intent, "read_files", summary = summary)
            OfflineIntent.FIND_FILES -> OfflinePlan(c.intent, "find_files", raw.substringAfter("найди").substringAfter("поищи").trim(), summary = summary)
            OfflineIntent.READ_FILE -> {
                val path = Regex("(/[A-Za-z0-9_./-]+)").find(raw)?.value.orEmpty()
                when {
                    path.isNotBlank() -> OfflinePlan(c.intent, "read_file", path = path, summary = summary)
                    raw.contains("последн", true) || raw.contains("pdf", true) ->
                        OfflinePlan(c.intent, "find_files", if (raw.contains("pdf", true)) "pdf" else "", summary = true)
                    else -> OfflinePlan(c.intent, reason = "Офлайн: укажи точный путь к файлу или выбери документ.")
                }
            }
            OfflineIntent.ALERT_LIST -> OfflinePlan(c.intent, "alert_list", summary = summary)
            OfflineIntent.ALERT_ENABLE -> OfflinePlan(c.intent, "alert_enable", alertEnable(raw), summary = summary)
            OfflineIntent.CAPABILITY_LIST -> OfflinePlan(c.intent, "capability_list", "all", summary = summary)
            OfflineIntent.CAPABILITY_VERIFY -> OfflinePlan(c.intent, "capability_verify", raw, summary = summary)
            OfflineIntent.READ_CALENDAR -> OfflinePlan(c.intent, "read_calendar", if (raw.contains("сегодня", true)) "сегодня" else "неделя", summary = summary)
            OfflineIntent.SEARCH_HISTORY -> OfflinePlan(c.intent, "search_history", raw, summary = summary)
            OfflineIntent.SELECTED_EVENT -> OfflinePlan(c.intent, "selected_event", raw, summary = true)
            OfflineIntent.UNSUPPORTED -> OfflinePlan(c.intent,
                reason = "Офлайн доступны только одиночные локальные действия: приложения, файлы, пуши, SMS, кэш почты, память, alerts и capabilities. Для этого запроса нужна сеть."
            )
        }
    }
}
