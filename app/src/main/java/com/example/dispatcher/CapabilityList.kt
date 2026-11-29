package com.example.dispatcher

/** Полный текст capability-каталога с фильтрами; чистая функция для JVM-тестов. */
object CapabilityList {
    private val filters = setOf("all", "verified", "discovered", "open", "confirm")

    fun format(catalog: List<CapabilityDef>, rawFilter: String): String {
        val filter = rawFilter.trim().lowercase().ifBlank { "all" }
        if (filter !in filters) {
            return "Неизвестный фильтр «$rawFilter». Используй all, verified, discovered, open или confirm."
        }
        var actionCount = 0
        var targetCount = 0
        val blocks = catalog.mapNotNull { def ->
            val targets = def.targets.filter { target ->
                when (filter) {
                    "verified" -> target.verified
                    "discovered" -> target.source != "builtin"
                    "open" -> target.risk == CapabilityRisk.OPEN
                    "confirm" -> target.risk == CapabilityRisk.CONFIRM
                    else -> true
                }
            }
            if (targets.isEmpty()) return@mapNotNull null
            actionCount++
            targetCount += targets.size
            val targetsText = targets.joinToString("\n") { target ->
                val app = target.packageName.ifBlank { target.label.orEmpty() }
                val uri = target.uriTemplate ?: target.deepLink ?: "(главный экран)"
                "  - $app | risk=${target.risk.name.lowercase()} | verified=${target.verified} | source=${target.source} | $uri"
            }
            "### ${def.id}\nАлиасы: ${def.aliases.joinToString(", ")}\n$targetsText"
        }
        if (blocks.isEmpty()) return "По фильтру «$filter» capabilities не найдены."
        return "Capabilities ($filter): действий=$actionCount, целей=$targetCount\n\n" + blocks.joinToString("\n\n")
    }
}
