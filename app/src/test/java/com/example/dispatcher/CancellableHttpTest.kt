package com.example.dispatcher

import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.runBlocking
import okhttp3.OkHttpClient
import okhttp3.Request
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicReference

class CancellableHttpTest {
    @Test
    fun cancellationCancelsRegisteredCallImmediately() = runBlocking {
        val entered = CountDownLatch(1)
        val callRef = AtomicReference<okhttp3.Call>()
        val jobRef = AtomicReference<kotlinx.coroutines.Job>()
        val client = OkHttpClient()
        val request = Request.Builder().url("http://127.0.0.1/").build()
        val task = async(kotlinx.coroutines.Dispatchers.IO) {
            jobRef.set(currentCoroutineContext()[kotlinx.coroutines.Job])
            CancellableHttp.withCall(client, request) { call ->
                callRef.set(call)
                entered.countDown()
                awaitCancellation()
            }
        }
        assertTrue(entered.await(2_000L, java.util.concurrent.TimeUnit.MILLISECONDS))
        CancellableHttp.cancelFor(listOf(jobRef.get()))
        assertTrue("Call должен быть отменён сразу при Stop", callRef.get().isCanceled())
        task.cancel()
    }
}
