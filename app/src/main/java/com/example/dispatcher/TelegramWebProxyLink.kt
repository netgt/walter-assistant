package com.example.dispatcher

import org.drinkless.tdlib.TdApi
import java.net.URI
import java.net.URLDecoder

/** Полная ссылка Telegram proxy → TDLib ProxyTypeWeb. Секрет никогда не логируется. */
data class TelegramWebProxyConfig(
    val server: String,
    val port: Int,
    val path: String,
    val secret: String
) {
    fun toTdProxy(): TdApi.Proxy = TdApi.Proxy(
        server, port, TdApi.ProxyTypeWeb(path, secret)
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
        val isProxy = uri.host?.equals("proxy", true) == true || uri.path?.trim('/')?.equals("proxy", true) == true
        require(isProxy) { "Это не ссылка Telegram proxy" }
        val server = query["server"]?.trim().orEmpty()
        require(Regex("^[A-Za-z0-9.-]+\\.[A-Za-z]{2,}$").matches(server)) { "Нужен домен proxy-сервера" }
        val port = query["port"]?.toIntOrNull() ?: error("В ссылке нет корректного port")
        require(port in 1..65535) { "Некорректный порт" }
        val secret = query["secret"]?.trim()?.lowercase().orEmpty()
        val bare = if (secret.startsWith("dd")) secret.removePrefix("dd") else secret
        require(Regex("^[0-9a-f]+$").matches(secret) && bare.length == 32) {
            "Secret должен быть 16-байтовым hex, опционально с dd"
        }
        val path = query["path"]?.trim()?.trim('/').orEmpty()
        require(path.length <= 128 && path.split('/').all {
            it.isEmpty() || Regex("^[A-Za-z0-9][A-Za-z0-9_-]*$").matches(it)
        }) { "Некорректный path relay" }
        return TelegramWebProxyConfig(server, port, path, secret)
    }
}
