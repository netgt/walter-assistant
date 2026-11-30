package com.example.dispatcher

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters

/** Совместимость со старым именем; фактическая работа — BackgroundAlertWorker. */
object TelegramAlertScheduler {
    internal fun isTelegramAlert(alert: AlertDef): Boolean =
        alert.watchChannel == "tool" && alert.watchTool == "tg_history" && alert.watchEvery > 0

    @Synchronized
    fun sync(ctx: Context) = BackgroundAlertScheduler.sync(ctx)
}

/** Старые persisted tg_alert_* работы становятся no-op, чтобы не было дублей. */
class TelegramAlertWorker(
    appContext: Context,
    params: WorkerParameters
) : CoroutineWorker(appContext, params) {
    override suspend fun doWork(): Result = Result.success()
}
