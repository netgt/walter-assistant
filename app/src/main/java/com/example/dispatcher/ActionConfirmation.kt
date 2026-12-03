package com.example.dispatcher

/** Одноразовые подтверждения действий, привязанные к action и содержимому. */
object ActionConfirmation {
    private data class Key(val action: String, val payload: String)
    private data class Pending(val key: Key, val expiresAt: Long)

    // Разные действия не затирают друг друга; подтверждается последняя показанная карточка.
    private val pending = linkedMapOf<Key, Pending>()
    private val granted = mutableMapOf<Key, Pending>()
    private var lastPending: Key? = null
    private var prompt: String = ""

    @Synchronized
    fun prepare(action: String, payload: String, now: Long = System.currentTimeMillis()) {
        val key = Key(action, payload)
        pending[key] = Pending(key, now + 300_000)
        granted.remove(key)
        lastPending = key
        prompt = ""
        DebugLog.log("confirm", "prepare $action")
    }

    @Synchronized
    fun notePrompt(text: String) {
        prompt = text
    }

    @Synchronized
    fun confirmPending(promptText: String, now: Long = System.currentTimeMillis()) {
        val key = lastPending ?: pending.keys.lastOrNull() ?: return
        val p = pending[key] ?: return
        if (p.expiresAt < now) {
            DebugLog.log("confirm", "rejected prompt/expiry for ${p.key.action}")
            pending.remove(key)
            lastPending = pending.keys.lastOrNull()
            return
        }
        granted[key] = p.copy(expiresAt = now + 120_000)
        pending.remove(key)
        lastPending = pending.keys.lastOrNull()
        prompt = ""
        DebugLog.log("confirm", "granted ${p.key.action}")
    }

    @Synchronized
    fun consume(action: String, payload: String, now: Long = System.currentTimeMillis()): Boolean {
        val key = Key(action, payload)
        val p = granted.remove(key)
        if (p == null) {
            DebugLog.log("confirm", "consume $action: no grant")
            return false
        }
        val ok = p.expiresAt >= now
        DebugLog.log("confirm", "consume $action: ok=$ok sameAction=true samePayload=true")
        return ok
    }

    @Synchronized
    fun reset() {
        pending.clear()
        granted.clear()
        lastPending = null
        prompt = ""
    }
}
