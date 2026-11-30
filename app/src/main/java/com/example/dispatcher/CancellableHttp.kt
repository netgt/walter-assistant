package com.example.dispatcher

import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import okhttp3.Call
import okhttp3.OkHttpClient
import okhttp3.Request

/** Связывает отмену корутины с OkHttp Call: Stop реально обрывает сетевой запрос. */
object CancellableHttp {
    suspend fun <T> withCall(client: OkHttpClient, request: Request, block: suspend (Call) -> T): T {
        val call = client.newCall(request)
        val job = currentCoroutineContext()[Job]
        val handle = job?.invokeOnCompletion { call.cancel() }
        return try {
            block(call)
        } finally {
            handle?.dispose()
        }
    }
}
