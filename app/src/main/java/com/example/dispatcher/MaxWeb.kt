package com.example.dispatcher

import android.annotation.SuppressLint
import android.os.SystemClock
import android.webkit.CookieManager
import android.webkit.WebStorage
import android.webkit.WebView
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONTokener
import kotlin.coroutines.resume

/**
 * MAX Web в Android WebView: личная сессия, ручной QR-вход, DOM-действия.
 * Фонового polling и сервисов нет; WebView живёт только пока открыто приложение.
 */
object MaxWeb {
    const val HOME = "https://web.max.ru"
    private const val CHAT_SELECTORS = "div.item button.cell"
    private const val INPUT_SELECTORS = "textarea,[contenteditable=\"true\"],[contenteditable=\"plaintext-only\"],div[role=\"textbox\"]"
    private const val MESSAGE_SELECTORS = "[class*=\"message\"],[class*=\"Message\"],[class*=\"msg\"],[class*=\"Msg\"],[class*=\"bubble\"],[class*=\"Bubble\"],[role=\"listitem\"]"

    var active by mutableStateOf(false)
    var visible by mutableStateOf(false)

    private val mutex = Mutex()
    private val attached = CompletableDeferred<Unit>()
    @Volatile private var webView: WebView? = null

    @SuppressLint("SetJavaScriptEnabled")
    fun onCreated(view: WebView) {
        webView = view
        if (!attached.isCompleted) attached.complete(Unit)
    }

    fun onDestroyed(view: WebView) {
        if (webView === view) webView = null
        runCatching { view.destroy() }
    }

    suspend fun login(): String = mutex.withLock {
        withContext(Dispatchers.Main) { active = true; visible = true }
        if (!awaitAttach()) return@withLock "MAX Web: WebView не готов."
        withContext(Dispatchers.Main) {
            webView?.post { webView?.loadUrl(HOME) }
        }
        "MAX Web открыт. Войдите по QR-коду и нажмите «Готово» вверху."
    }

    suspend fun logout(): String = mutex.withLock {
        withContext(Dispatchers.Main) {
            active = true
            visible = true
            CookieManager.getInstance().removeAllCookies(null)
            CookieManager.getInstance().flush()
            WebStorage.getInstance().deleteAllData()
            webView?.loadUrl(HOME)
        }
        "Сессия MAX Web очищена. Для нового входа отсканируйте QR-код."
    }

    fun hide() {
        visible = false
    }

    suspend fun status(): String = mutex.withLock {
        prepareHidden()
        if (!awaitPage()) return@withLock "MAX Web: страница не загрузилась."
        if (waitReady(8_000)) "MAX Web: ready (вход выполнен)."
        else "MAX Web: login required. Запусти max_login и отсканируй QR-код."
    }

    suspend fun list(): String = mutex.withLock {
        prepareHidden()
        if (!awaitPage() || ensureReady() != null) return@withLock "MAX Web требует входа. Запусти max_login и отсканируй QR-код."
        val chats = loadChats(60)
        if (chats.isEmpty()) "MAX Web: видимых чатов нет."
        else chats.joinToString("\n") { "• ${it.first}${if (it.second.isNotBlank()) " — ${it.second}" else ""}" }
    }

    suspend fun read(query: String): String = mutex.withLock {
        if (query.isBlank()) return@withLock "max_read: укажи название чата (max_list)."
        prepareHidden()
        if (!awaitPage() || ensureReady() != null) return@withLock "MAX Web требует входа. Запусти max_login и отсканируй QR-код."
        if (!clickChat(query, scroll = true)) return@withLock "чат «$query» не найден в списке (max_list)."
        delay(900)
        val messages = extractMessages()
        if (messages.isEmpty()) "Чат «$query»: видимых сообщений нет."
        else "Чат «$query»:\n" + messages.take(50).joinToString("\n") { "• ${it.take(300)}" }
    }

    suspend fun send(query: String): String = mutex.withLock {
        val spec = runCatching { parseSendSpec(query) }.getOrElse { return@withLock it.message ?: "max_send: неверный query." }
        prepareHidden()
        if (!awaitPage() || ensureReady() != null) return@withLock "MAX Web требует входа. Запусти max_login и отсканируй QR-код."
        if (!clickChat(spec.first, scroll = true)) return@withLock "чат «${spec.first}» не найден в списке (max_list)."
        delay(700)
        val set = evalRaw(
            "(() => {" +
                "const els = document.querySelectorAll(" + jsonStr(INPUT_SELECTORS) + ");" +
                "let el = null; for (const e of els) { const r = e.getBoundingClientRect(); if (r.width > 20 && r.height > 10) { el = e; break; } }" +
                "if (!el) return {ok:false};" +
                "el.focus();" +
                "if (el.tagName === 'TEXTAREA' || el.tagName === 'INPUT') {" +
                " const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;" +
                " const setter = Object.getOwnPropertyDescriptor(proto, 'value').set;" +
                " setter.call(el, " + jsonStr(spec.second) + ");" +
                " el.dispatchEvent(new InputEvent('input', {bubbles:true, inputType:'insertText', data:" + jsonStr(spec.second) + "}));" +
                "} else {" +
                " document.execCommand('insertText', false, " + jsonStr(spec.second) + ");" +
                "}" +
                "el.dispatchEvent(new Event('change', {bubbles:true}));" +
                "return {ok:true};" +
                "})()"
        )
        if (evalBool(set, "ok").not()) return@withLock "не найдено поле ввода сообщения."
        delay(300)
        val submitted = evalRaw(
            "(() => {" +
                "const buttons = Array.from(document.querySelectorAll('button[type=\"submit\"], button[aria-label*=\"Отправ\"], button[title*=\"Отправ\"], [class*=\"send\"] button, button[class*=\"send\"]'));" +
                "for (const b of buttons) { const r = b.getBoundingClientRect(); if (r.width > 12 && r.height > 12 && !b.disabled) { b.click(); return {ok:true}; } }" +
                "const els = document.querySelectorAll(" + jsonStr(INPUT_SELECTORS) + ");" +
                "for (const el of els) { const r = el.getBoundingClientRect(); if (r.width > 20 && r.height > 10) {" +
                " el.focus(); el.dispatchEvent(new KeyboardEvent('keydown', {key:'Enter', code:'Enter', keyCode:13, which:13, bubbles:true, cancelable:true}));" +
                " el.dispatchEvent(new KeyboardEvent('keypress', {key:'Enter', code:'Enter', keyCode:13, which:13, bubbles:true, cancelable:true}));" +
                " el.dispatchEvent(new KeyboardEvent('keyup', {key:'Enter', code:'Enter', keyCode:13, which:13, bubbles:true, cancelable:true}));" +
                " return {ok:true}; } }" +
                "return {ok:false};" +
                "})()"
        )
        if (evalBool(submitted, "ok").not()) return@withLock "не найдена кнопка отправки."
        delay(500)
        "MAX Web: отправлено в чат «${spec.first}»."
    }

    internal fun parseSendSpec(query: String): Pair<String, String> {
        val o = runCatching { org.json.JSONObject(query) }.getOrElse {
            error("max_send: query должен быть JSON {\"chat\":\"...\",\"text\":\"...\",\"confirm\":true}")
        }
        if (!o.optBoolean("confirm", o.optBoolean("confirmed", false))) error("max_send: для отправки требуется confirm:true.")
        val chat = o.optString("chat").trim()
        val text = o.optString("text")
        if (chat.isBlank() || text.isBlank()) error("max_send: нужны chat и text.")
        return chat to text
    }

    private suspend fun prepareHidden() {
        withContext(Dispatchers.Main) { active = true; visible = false }
    }

    private suspend fun awaitAttach(): Boolean {
        if (webView != null) return true
        return withTimeoutOrNull(15_000) { attached.await() } != null
    }

    private suspend fun awaitPage(timeoutMs: Long = 20_000): Boolean {
        if (!awaitAttach()) return false
        val start = SystemClock.uptimeMillis()
        while (SystemClock.uptimeMillis() - start < timeoutMs) {
            val state = evalString("document.readyState")
            val ready = state == "complete" || state == "interactive"
            if (ready) return true
            delay(300)
        }
        return false
    }

    /** null — вход выполнен, иначе текст ошибки. */
    private suspend fun ensureReady(): String? = if (waitReady(12_000)) null else "login_required"

    /** Ждёт загрузку чатов; экран входа определяет только при отсутствии списка чатов. */
    private suspend fun waitReady(timeoutMs: Long): Boolean {
        val start = SystemClock.uptimeMillis()
        var loginSeen = 0
        while (SystemClock.uptimeMillis() - start < timeoutMs) {
            val s = scanStatus()
            if (s.chats > 0) return true
            if (s.loginVisible) {
                loginSeen++
                if (loginSeen >= 3) return false
            } else {
                loginSeen = 0
            }
            delay(350)
        }
        return false
    }

    private data class MaxStatus(val chats: Int, val loginVisible: Boolean)

    private suspend fun scanStatus(): MaxStatus {
        val raw = evalRaw(
            "(() => {" +
                "const els = Array.from(document.querySelectorAll(" + jsonStr(CHAT_SELECTORS) + "));" +
                "const chats = els.filter(e => { const r = e.getBoundingClientRect(); return r.width >= 40 && r.height >= 16; }).length;" +
                "const hasList = !!document.querySelector('.scrollListScrollable');" +
                "const text = ((document.body && document.body.innerText) || '').toLowerCase();" +
                "const qr = Array.from(document.querySelectorAll('canvas,[class*=\"qr\"],[class*=\"QR\"],[class*=\"qrcode\"]')).some(e => { const r=e.getBoundingClientRect(); return r.width>40 && r.height>40; });" +
                "const loginWords = /(войти|авториз|вход|логин|войдите|отсканиру|сканиру|qr[- ]?код|qr code)/i.test(text);" +
                "return {chats: chats, loginVisible: !hasList && (qr || loginWords)};" +
                "})()"
        )
        return runCatching {
            val o = org.json.JSONObject(raw)
            MaxStatus(o.optInt("chats", 0), o.optBoolean("loginVisible", false))
        }.getOrDefault(MaxStatus(0, false))
    }

    private suspend fun clickChat(query: String, scroll: Boolean = false): Boolean {
        if (!scroll) return clickChatCurrent(query)
        loadChats(60)
        scrollChatsTop()
        repeat(10) {
            if (clickChatCurrent(query)) return true
            if (!scrollChatsStep(down = true)) return false
            delay(550)
        }
        return false
    }

    private suspend fun clickChatCurrent(query: String): Boolean {
        val raw = evalRaw(
            "(() => {" +
                "const q = " + jsonStr(query.trim().lowercase()) + ";" +
                "const els = document.querySelectorAll(" + jsonStr(CHAT_SELECTORS) + ");" +
                "for (const el of els) {" +
                " const r = el.getBoundingClientRect(); if (r.width < 40 || r.height < 16) continue;" +
                " const t = ((el.innerText || el.textContent) || '').replace(/\\s+/g, ' ').trim().toLowerCase();" +
                " if (q && t.includes(q)) { el.click(); return {ok:true}; }" +
                "}" +
                "return {ok:false};" +
                "})()"
        )
        return evalBool(raw, "ok")
    }

    /** MAX Web догружает чаты при прокрутке: собираем все страницы списка. */
    private suspend fun loadChats(limit: Int): List<Pair<String, String>> {
        delay(1200)
        val merged = LinkedHashMap<String, String>()
        fun merge(items: List<Pair<String, String>>) {
            items.forEach { (title, preview) -> if (!merged.containsKey(title)) merged[title] = preview }
        }
        merge(extractChats())
        var stable = 0
        var page = 0
        while (page < 8 && merged.size < limit) {
            page++
            val moved = scrollChatsStep(down = true)
            delay(850)
            val before = merged.size
            merge(extractChats())
            if (merged.size == before) stable++ else stable = 0
            if (!moved && merged.size < 10 && page < 4) {
                delay(600)
                continue
            }
            if (!moved || stable >= 2) break
        }
        scrollChatsTop()
        return merged.entries.map { it.key to it.value }.take(limit)
    }

    private suspend fun scrollChatsStep(down: Boolean): Boolean {
        val raw = evalRaw(
            "(() => {const s=document.querySelector('.scrollListScrollable');if(!s)return false;" +
                "const b=s.scrollTop;const max=Math.max(0,s.scrollHeight-s.clientHeight);" +
                "const t=" + (if (down) "Math.min(max,b+Math.max(300,s.clientHeight*0.8))" else "0") + ";" +
                "s.scrollTop=t;s.dispatchEvent(new Event('scroll'));return Math.abs(s.scrollTop-b)>2;})()"
        )
        return raw.trim() == "true"
    }

    private suspend fun scrollChatsTop() {
        evalRaw("(()=>{const s=document.querySelector('.scrollListScrollable');if(s){s.scrollTop=0;s.dispatchEvent(new Event('scroll'));}return true;})()")
    }

    private suspend fun extractChats(): List<Pair<String, String>> {
        val raw = evalRaw(
            "(() => {" +
                "const seen = new Set(); const out = [];" +
                "for (const el of document.querySelectorAll(" + jsonStr(CHAT_SELECTORS) + ")) {" +
                " const r = el.getBoundingClientRect(); if (r.width < 40 || r.height < 16) continue;" +
                " const rawFull = ((el.innerText || el.textContent) || '').replace(/\\u00a0/g, ' ').replace(/[ \\t]+/g, ' ').trim();" +
                " if (!rawFull) continue;" +
                " const raw = rawFull.length > 4000 ? rawFull.slice(0, 4000) : rawFull;" +
                " const lines = raw.split('\\n').map(s => s.trim()).filter(Boolean);" +
                " const titleNode = el.querySelector('h3.title');" +
                " const title = (((titleNode && titleNode.innerText) || lines[0] || raw).trim()).slice(0, 120);" +
                " const preview = lines.filter(s => s !== title).join(' ').slice(0, 200);" +
                " if (!title) continue;" +
                " const key = title + '\\u0001' + preview;" +
                " if (seen.has(key)) continue; seen.add(key); out.push({title, preview});" +
                " if (out.length >= 200) break;" +
                "}" +
                "return out;" +
                "})()"
        )
        return runCatching {
            val arr = JSONArray(raw)
            (0 until arr.length()).mapNotNull { i ->
                val o = arr.optJSONObject(i) ?: return@mapNotNull null
                val t = o.optString("title").trim()
                if (t.isBlank()) null else t to o.optString("preview").trim()
            }
        }.getOrDefault(emptyList())
    }

    private suspend fun extractMessages(): List<String> {
        val raw = evalRaw(
            "(() => {" +
                "const out = [];" +
                "for (const el of document.querySelectorAll(" + jsonStr(MESSAGE_SELECTORS) + ")) {" +
                " const r = el.getBoundingClientRect(); if (r.width < 10 || r.height < 10) continue;" +
                " const t = ((el.innerText || el.textContent) || '').replace(/\\u00a0/g, ' ').replace(/[ \\t]+/g, ' ').trim();" +
                " if (!t || t.length > 600) continue;" +
                " if (out.indexOf(t) >= 0) continue; out.push(t); if (out.length >= 60) break;" +
                "}" +
                "return out;" +
                "})()"
        )
        return runCatching {
            val arr = JSONArray(raw)
            (0 until arr.length()).map { arr.optString(it) }.filter { it.isNotBlank() }
        }.getOrDefault(emptyList())
    }

    private suspend fun evalRaw(js: String): String = withContext(Dispatchers.Main) {
        suspendCancellableCoroutine { cont ->
            val wv = webView
            if (wv == null) {
                if (cont.isActive) cont.resume("null")
                return@suspendCancellableCoroutine
            }
            wv.evaluateJavascript(js) { value ->
                if (cont.isActive) cont.resume(value ?: "null")
            }
        }
    }

    private suspend fun evalString(js: String): String = evalRaw(js).let { raw ->
        runCatching { JSONTokener(raw).nextValue() as? String }.getOrNull().orEmpty()
    }

    private fun evalBool(raw: String, key: String): Boolean =
        runCatching { org.json.JSONObject(raw).optBoolean(key, false) }.getOrDefault(false)

    private fun jsonStr(value: String): String = org.json.JSONObject.quote(value)
}
