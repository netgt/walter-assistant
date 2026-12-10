package com.example.dispatcher

import org.drinkless.tdlib.TdApi
import java.net.URI
import java.net.URLDecoder

/** Полная ссылка Telegram proxy → TDLib ProxyTypeWeb. Секрет никогда не логируется. */
data class TelegramWebProxyConfig(
    val server: String,
    val port: Int,
    val path: String,
    val secret: String,
    val kind: Kind
) {
    enum class Kind { WEB, MTPROTO }

    fun toTdProxy(): TdApi.Proxy = TdApi.Proxy(
        server,
        port,
        when (kind) {
            Kind.WEB -> TdApi.ProxyTypeWeb(path, secret)
            Kind.MTPROTO -> TdApi.ProxyTypeMtproto(secret)
        }
    )
}

object TelegramWebProxyLink {
    fun parse(raw: String): TelegramWebProxyConfig {
        val text = raw.trim()
        require(text.isNotBlank()) { "Вставь ссылку https://t.me/proxy?…" }
        val uri = if (text.startsWith("server=", true)) URI("tg://proxy?$text") else URI(text)
        val query = uri.rawQuery.orEmpty().split('&').mapNotNull { part ->
            val at = part.indexOf('=')
            if (at <= 0) null else part.substring(0, at) to URLDecoder.decode(part.substring(at + 1), "UTF-8")
        }.toMap()
        val route = uri.host?.takeIf { it.equals("proxy", true) || it.equals("webproxy", true) }
            ?: uri.path?.trim('/')
        val kind = when {
            route.equals("proxy", true) -> TelegramWebProxyConfig.Kind.MTPROTO
            route.equals("webproxy", true) -> TelegramWebProxyConfig.Kind.WEB
            else -> error("Это не ссылка Telegram proxy/webproxy")
        }
        val server = query["server"]?.trim().orEmpty()
        require(Regex("^[A-Za-z0-9.-]+\\.[A-Za-z]{2,}$").matches(server)) { "Нужен домен proxy-сервера" }
        val port = query["port"]?.toIntOrNull()
            ?: if (kind == TelegramWebProxyConfig.Kind.WEB) 443 else error("В ссылке нет корректного port")
        require(port in 1..65535) { "Некорректный порт" }
        val secret = query["secret"]?.trim()?.lowercase().orEmpty()
        val bare = if (secret.startsWith("dd")) secret.removePrefix("dd") else secret
        val validSecret = if (kind == TelegramWebProxyConfig.Kind.WEB) {
            Regex("^[0-9a-f]+$").matches(secret) && bare.length == 32
        } else {
            Regex("^[0-9a-f]+$").matches(secret) && secret.length >= 32 && secret.length % 2 == 0
        }
        require(validSecret) { "Secret должен быть корректным hex для выбранного типа proxy" }
        val path = query["path"]?.trim()?.trim('/').orEmpty()
        require(path.length <= 128 && path.split('/').all {
            it.isEmpty() || Regex("^[A-Za-z0-9][A-Za-z0-9_-]*$").matches(it)
        }) { "Некорректный path relay" }
        require(kind != TelegramWebProxyConfig.Kind.WEB || port == 443) { "TDLib Web proxy требует порт 443" }
        return TelegramWebProxyConfig(server, port, path, secret, kind)
    }
}
