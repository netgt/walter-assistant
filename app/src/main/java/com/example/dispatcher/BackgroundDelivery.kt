package com.example.dispatcher

import android.content.Context
import android.os.Environment
import java.io.File

/** Доставка фонового результата: локальный алерт + необязательный заранее подтверждённый канал. */
object BackgroundDelivery {
    suspend fun deliver(
        ctx: Context,
        alert: AlertDef,
        text: String,
        prompt: String?,
        artifacts: List<String> = emptyList()
    ) {
        val channel = AlertSchedule.delivery(alert)
        val target = AlertSchedule.deliveryTarget(alert).trim()
        val prefs = ctx.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val approved = DeliveryApproval.isApproved(prefs, alert)
        DebugLog.log("bg-delivery", "alert=${alert.id} channel=$channel target=$target approved=$approved")
        var externalNote = ""
        if (channel != "push" && channel != "chat") {
            if (target.isBlank() || !DeliveryApproval.isApproved(prefs, alert)) {
                externalNote = "\nВнешняя доставка не выполнена: получатель не подтверждён."
            } else {
                externalNote = runCatching {
                    when (channel) {
                        "telegram" -> {
                            TelegramClient.sendText(ctx, target, text)
                            val existing = artifacts.map { artifactFile(it) }.filter { it.isFile }
                            existing.forEach { TelegramClient.sendFile(ctx, target, it.absolutePath, "") }
                            "Telegram: $target"
                        }
                        "mail" -> {
                            val acc = MailAccounts.fromJson(SecurePrefs.read(ctx.applicationContext, prefs, Prefs.KEY_MAIL_ACCOUNTS, "")).firstOrNull()
                                ?: error("Почта не настроена")
                            val host = acc.smtpHost.ifBlank { acc.host.replace("imap.", "smtp.") }
                            val files = artifacts.map { artifactFile(it) }.filter { it.isFile }.map { it.absolutePath }
                            MailStore.sendResilient(host, acc.smtpPort, acc.user, acc.pass,
                                target, alert.name, text, files)
                            "Почта: $target"
                        }
                        else -> error("Неизвестный канал $channel")
                    }
                }.fold(
                    onSuccess = {
                        DebugLog.log("bg-delivery", "alert=${alert.id} внешняя доставка: $it")
                        "\nВнешняя доставка: $it."
                    },
                    onFailure = {
                        DebugLog.log("bg-delivery", "alert=${alert.id} ошибка: ${it.message ?: it.javaClass.simpleName}")
                        "\nВнешняя доставка не выполнена: ${it.message ?: it.javaClass.simpleName}"
                    }
                )
            }
        }
        WatchEngine.deliver(ctx, alert, text + externalNote, prompt)
    }

    private fun artifactFile(raw: String): File {
        if (File(raw).isAbsolute) return File(raw)
        return File(
            Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
            "walter-artifacts/$raw"
        )
    }
}
