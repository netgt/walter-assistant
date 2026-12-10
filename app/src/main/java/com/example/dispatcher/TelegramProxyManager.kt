package com.example.dispatcher

import android.content.Context
import org.drinkless.tdlib.TdApi

/** Включение proxy только внутри TDLib; модель и остальные сетевые инструменты не затрагиваются. */
object TelegramProxyManager {
    suspend fun configure(context: Context, raw: String): String {
        val config = TelegramWebProxyLink.parse(raw)
        val td = TelegramAuth.client(context) ?: error("TDLib не инициализирован")
        td.awaitInit()
        DebugLog.log("tg-proxy", "AddProxy")
        val added = td.send(TdApi.AddProxy(config.toTdProxy(), true, "Walter Web Proxy"))
        DebugLog.log("tg-proxy", "EnableProxy id=${added.id}")
        runCatching { td.send(TdApi.EnableProxy(added.id)) }
        SecurePrefs.write(context, context.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE), Prefs.KEY_TG_PROXY, raw.trim())
        DebugLog.log("tg-proxy", "PingProxy")
        val ping = runCatching { td.send(TdApi.PingProxy(config.toTdProxy())).seconds }
        ping.onSuccess {
            DebugLog.log("tg-proxy", "${config.kind.name} proxy ping успешен")
        }.onFailure {
            DebugLog.log("tg-proxy", "${config.kind.name} ping не прошёл: ${it.javaClass.simpleName}")
        }
        return ping.fold(
            onSuccess = { "${config.kind.name} proxy включён. Ping: ${"%.2f".format(it)} с" },
            onFailure = { "${config.kind.name} proxy включён. Ping не отвечает; проверьте чаты или отправку." }
        )
    }

    /** Контрольный режим: та же ссылка как классический MTProto proxy, без WebView carrier. */
    suspend fun configureMtproto(context: Context, raw: String): String {
        val config = TelegramWebProxyLink.parse(raw)
        val td = TelegramAuth.client(context) ?: error("TDLib не инициализирован")
        td.awaitInit()
        val proxy = TdApi.Proxy(config.server, config.port, TdApi.ProxyTypeMtproto(config.secret))
        DebugLog.log("tg-proxy", "MTProto PingProxy")
        val added = td.send(TdApi.AddProxy(proxy, true, "Walter MTProto Proxy"))
        runCatching { td.send(TdApi.EnableProxy(added.id)) }
        val seconds = td.send(TdApi.PingProxy(proxy)).seconds
        return "MTProto proxy ping: ${"%.2f".format(seconds)} с"
    }

    suspend fun disable(context: Context) {
        val prefs = context.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val td = TelegramAuth.client(context)
        if (td != null) {
            td.awaitInit()
            runCatching {
                td.send(TdApi.GetProxies()).proxies.forEach { added ->
                    if (added.isEnabled) td.send(TdApi.DisableProxy())
                }
            }
        }
        SecurePrefs.write(context, prefs, Prefs.KEY_TG_PROXY, "")
        TelegramWebProxyCarrier.closeAll()
        DebugLog.log("tg-proxy", "proxy отключён")
    }
}
