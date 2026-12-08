package com.example.dispatcher

/** Энергосберегающий Local-контур: только явно вызванные пользователем локальные действия. */
object LocalToolPolicy {
    private val allowed = setOf(
        "chat", "ask_confirm",
        "read_sms", "finance_learn", "finance_rules",
        "read_apps", "open_app",
        "capability_scan", "capability_list", "capability_edit", "capability_rule",
        "read_files", "read_dirs", "read_dir", "find_files", "grep_files",
        "read_file", "write_file", "create_file", "ocr_image", "doc_sections", "doc_diff",
        "read_system_prompt", "search_history",
        "remember", "forget", "memory",
        "location_now", "add_event"
    )

    fun allows(action: String): Boolean = action in allowed

    const val DISABLED_MESSAGE = "В режиме локальной модели этот инструмент отключён: доступны только пользовательские действия на устройстве без фоновых событий и интернета."
}
