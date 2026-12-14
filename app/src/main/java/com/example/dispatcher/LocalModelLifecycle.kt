package com.example.dispatcher

/** Lifecycle локального inference. Сейчас модель не встроена; при переходе Online всегда выгружаем её. */
object LocalModelLifecycle {
    private var process: Process? = null
    var loadedModel: String? = null
        private set

    fun attach(process: Process, model: String) {
        this.process = process
        loadedModel = model
    }

    fun unload() {
        runCatching { process?.destroy() }
        process = null
        if (loadedModel != null) DebugLog.log("work-mode", "local model unloaded")
        loadedModel = null
    }
}
