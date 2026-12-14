package com.example.dispatcher

import android.content.Context
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import kotlinx.coroutines.withTimeout
import java.util.concurrent.TimeUnit

class RemoteMailWorker(
    appContext: Context,
    params: WorkerParameters
) : CoroutineWorker(appContext, params) {
    override suspend fun doWork(): Result = try {
        val prefs = applicationContext.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        if (WorkModeStore.get(prefs) == WorkMode.OFFLINE) {
            DebugLog.log("remote-mail", "skip offline")
            Result.success()
        } else {
        DebugLog.log("remote-mail", "worker start")
        withTimeout(8 * 60_000L) { RemoteMailRepository.sync(applicationContext) }
        DebugLog.log("remote-mail", "worker finish")
        Result.success()
        }
    } catch (e: Exception) {
        DebugLog.log("remote-mail", "worker ${e.javaClass.simpleName}")
        Result.success()
    } finally {
        RemoteMailScheduler.sync(applicationContext, reschedule = true)
    }
}

object RemoteMailScheduler {
    private const val PERIODIC = "remote-mail-periodic"
    private const val IMMEDIATE = "remote-mail-now"

    private fun constraints() = Constraints.Builder()
        .setRequiredNetworkType(NetworkType.CONNECTED)
        .build()

    fun sync(context: Context, reschedule: Boolean = false) {
        val manager = WorkManager.getInstance(context)
        val prefs = context.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        val config = RemoteMailSettings.load(prefs)
        if (!config.enabled || !config.pollEnabled) {
            manager.cancelUniqueWork(PERIODIC)
            return
        }
        val next = OneTimeWorkRequestBuilder<RemoteMailWorker>()
            .setConstraints(constraints())
            .setInitialDelay(config.pollSeconds.toLong(), TimeUnit.SECONDS)
            .build()
        manager.enqueueUniqueWork(PERIODIC, if (reschedule) ExistingWorkPolicy.APPEND else ExistingWorkPolicy.KEEP, next)
    }

    fun syncNow(context: Context) {
        val prefs = context.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        if (!RemoteMailSettings.load(prefs).enabled) return
        val work = OneTimeWorkRequestBuilder<RemoteMailWorker>()
            .setConstraints(constraints())
            .build()
        WorkManager.getInstance(context).enqueueUniqueWork(
            IMMEDIATE, ExistingWorkPolicy.KEEP, work
        )
    }
}
