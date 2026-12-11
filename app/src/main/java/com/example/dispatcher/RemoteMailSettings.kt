package com.example.dispatcher

import android.content.Context
import android.content.SharedPreferences
import org.json.JSONArray
import org.json.JSONObject

data class RemotePeer(val alias: String, val address: String)

data class RemoteMailConfig(
    val enabled: Boolean = false,
    val deviceId: String = "phone-1",
    val email: String = "",
    val imapHost: String = "imap.mail.ru",
    val imapPort: Int = 993,
    val smtpHost: String = "smtp.mail.ru",
    val smtpPort: Int = 465,
    val pollSeconds: Int = 60,
    val peers: List<RemotePeer> = emptyList(),
    val pollEnabled: Boolean = true,
    val allowInbound: Boolean = false
) {
    val address: String get() = email
    val accountId: Long get() = 1L
    val allowedSenders: Set<String> get() = peers.map { it.address.trim().lowercase() }.filter { it.contains('@') }.toSet()

    fun peerAddress(target: String): String {
        val clean = target.trim()
        if (clean.contains('@')) return clean
        val exact = peers.firstOrNull {
            it.alias.equals(clean, true) || it.address.substringBefore('@').equals(clean, true)
        }
        if (exact != null) return exact.address
        // Один peer — естественный default: "компьютер", "desktop-lin" и т.п.
        return if (peers.size == 1) peers.single().address else clean
    }

    fun toAccount(password: String): MailAccount = MailAccount(
        id = accountId,
        host = imapHost,
        port = imapPort,
        user = email,
        pass = password,
        ssl = true,
        smtpHost = smtpHost,
        smtpPort = smtpPort
    )

    fun validationError(): String? = when {
        !enabled -> "Remote Mail отключён"
        deviceId.isBlank() -> "Не задан Device ID"
        !email.contains('@') -> "Некорректный Email"
        imapHost.isBlank() || imapPort !in 1..65535 -> "Некорректный IMAP server:port"
        smtpHost.isBlank() || smtpPort !in 1..65535 -> "Некорректный SMTP server:port"
        allowedSenders.isEmpty() -> "Список разрешённых отправителей пуст"
        else -> null
    }
}

object RemoteMailSettings {
    fun load(prefs: SharedPreferences): RemoteMailConfig {
        val raw = prefs.getString(Prefs.KEY_REMOTE_MAIL_CONFIG, null) ?: return RemoteMailConfig()
        return runCatching {
            val o = JSONObject(raw)
            val peers = o.optJSONArray("peers")?.let { a ->
                (0 until a.length()).mapNotNull { i ->
                    val p = a.optJSONObject(i) ?: return@mapNotNull null
                    RemotePeer(p.optString("alias").trim(), p.optString("address").trim())
                        .takeIf { it.alias.isNotBlank() && it.address.contains('@') }
                }
            } ?: o.optJSONArray("allowedSenders")?.let { a ->
                (0 until a.length()).map { RemotePeer(a.optString(it).substringBefore('@'), a.optString(it)) }
            } ?: emptyList()
            RemoteMailConfig(
                enabled = o.optBoolean("enabled", false),
                deviceId = o.optString("deviceId", "phone-1"),
                email = o.optString("email", o.optString("address")).trim(),
                imapHost = o.optString("imapHost", "imap.mail.ru"),
                imapPort = o.optInt("imapPort", 993),
                smtpHost = o.optString("smtpHost", "smtp.mail.ru"),
                smtpPort = o.optInt("smtpPort", 465),
                pollSeconds = o.optInt("pollSeconds", 60).coerceIn(10, 3600),
                peers = peers,
                pollEnabled = o.optBoolean("pollEnabled", true),
                allowInbound = o.optBoolean("allowInbound", false)
            )
        }.getOrDefault(RemoteMailConfig())
    }

    fun save(prefs: SharedPreferences, config: RemoteMailConfig) {
        val peers = JSONArray()
        config.peers.forEach { peer ->
            peers.put(JSONObject().put("alias", peer.alias.trim()).put("address", peer.address.trim()))
        }
        val o = JSONObject()
            .put("enabled", config.enabled)
            .put("deviceId", config.deviceId.trim())
            .put("email", config.email.trim())
            .put("imapHost", config.imapHost.trim())
            .put("imapPort", config.imapPort)
            .put("smtpHost", config.smtpHost.trim())
            .put("smtpPort", config.smtpPort)
            .put("pollSeconds", config.pollSeconds.coerceIn(10, 3600))
            .put("peers", peers)
            .put("pollEnabled", config.pollEnabled)
            .put("allowInbound", config.allowInbound)
        prefs.edit().putString(Prefs.KEY_REMOTE_MAIL_CONFIG, o.toString()).apply()
    }

    fun readPassword(context: Context, prefs: SharedPreferences): String =
        SecurePrefs.read(context, prefs, Prefs.KEY_REMOTE_MAIL_PASSWORD, "")

    fun writePassword(context: Context, prefs: SharedPreferences, password: String) {
        SecurePrefs.write(context, prefs, Prefs.KEY_REMOTE_MAIL_PASSWORD, password)
    }
}
