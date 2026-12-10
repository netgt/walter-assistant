package com.example.dispatcher

import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import okhttp3.Call
import okhttp3.OkHttpClient
import okhttp3.Request

import java.util.concurrent.ConcurrentHashMap

/** Связывает отмену корутины с OkHttp Call: Stop реально обрывает сетевой запрос. */
object CancellableHttp {
    private val activeCalls = ConcurrentHashMap<Job, Call>()

    fun cancelFor(jobs: Collection<Job>) {
        jobs.forEach { activeCalls[it]?.cancel() }
    }
    @OptIn(kotlinx.coroutines.InternalCoroutinesApi::class)
    suspend fun <T> withCall(client: OkHttpClient, request: Request, block: suspend (Call) -> T): T {
        val call = client.newCall(request)
        val job = currentCoroutineContext()[Job]
        if (job != null) activeCalls[job] = call
        val handle = job?.invokeOnCompletion(onCancelling = true) {
            call.cancel()
        }
        return try {
            block(call)
        } finally {
            handle?.dispose()
            if (job != null) activeCalls.remove(job)
        }
    }
}
