package com.example.dispatcher

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import android.net.http.SslError
import android.os.Handler
import android.os.Looper
import android.util.Base64
import android.view.View
import android.view.ViewGroup
import android.webkit.RenderProcessGoneDetail
import android.webkit.SslErrorHandler
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.ScriptHandler
import androidx.webkit.WebMessageCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import org.drinkless.tdlib.TdApi
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.net.URI
import java.util.ArrayDeque
import java.util.Locale

/**
 * Hidden WebView carriers for TDLib ProxyTypeWeb.
 *
 * All public operations and callbacks are dispatched on the main thread. The carrier URL is
 * loaded unchanged (including its fragment) and is never included in errors or log messages.
 */
object TelegramWebProxyCarrier {
    interface Callbacks {
        fun onText(id: Int, text: String)
        fun onBinary(id: Int, data: ByteArray)
        fun onError(id: Int, kind: String, message: String)
    }

    const val ERROR_UNSUPPORTED = "unsupported"
    const val ERROR_LOAD_FAILED = "load_failed"
    const val ERROR_TERMINATED = "terminated"

    private const val CLOSE_GRACE_MS = 200L
    private const val ENVELOPE_PREFIX = "\u001dTDWP1:"
    private const val CLOSE_ENVELOPE = ENVELOPE_PREFIX + "T{\"t\":\"close\"}"

    private val mainHandler = Handler(Looper.getMainLooper())
    private val carriers = HashMap<Int, Entry>()

    private data class ValidatedCarrier(
        val url: String,
        val bridgeObjectName: String,
        val policy: Policy
    )

    private class Entry(
        val id: Int,
        val webView: WebView,
        val callbacks: Callbacks,
        val policy: Policy,
        val nativeBridgeName: String
    ) {
        var scriptHandler: ScriptHandler? = null
        var replyProxy: JavaScriptReplyProxy? = null
        var bridgeReady = false
        var sentAnyMessage = false
        var closing = false
        var destroyed = false
        val pendingData = ArrayDeque<ByteArray>()
    }

    /** Opens a new hidden WebView, replacing any carrier with the same id. */
    fun open(context: Context, carrier: TdApi.WebProxyCarrier, callbacks: Callbacks) {
        // Snapshot the Java fields: TDLib objects are mutable and this call can be made off-main.
        val id = carrier.id
        val url: String? = carrier.url
        val origin: String? = carrier.origin
        val pathPrefix: String? = carrier.pathPrefix
        val bridgeObjectName: String? = carrier.bridgeObjectName
        val appContext = context.applicationContext ?: context
        onMain {
            openOnMain(appContext, id, url, origin, pathPrefix, bridgeObjectName, callbacks)
        }
    }

    /** Lambda-based convenience overload; callbacks have the same main-thread contract. */
    fun open(
        context: Context,
        carrier: TdApi.WebProxyCarrier,
        onText: (id: Int, text: String) -> Unit,
        onBinary: (id: Int, data: ByteArray) -> Unit,
        onError: (id: Int, kind: String, message: String) -> Unit
    ) {
        val textCallback = onText
        val binaryCallback = onBinary
        val errorCallback = onError
        open(context, carrier, object : Callbacks {
            override fun onText(id: Int, text: String) = textCallback(id, text)
            override fun onBinary(id: Int, data: ByteArray) = binaryCallback(id, data)
            override fun onError(id: Int, kind: String, message: String) =
                errorCallback(id, kind, message)
        })
    }

    /** Delivers TDLib UpdateWebProxyCarrierData to the page as onmessage({data: ArrayBuffer}). */
    fun deliver(carrierId: Int, data: ByteArray) {
        val copy = data.copyOf()
        onMain { deliverOnMain(carrierId, copy) }
    }

    /** Ignores all subsequent page messages and destroys the carrier after the protocol grace period. */
    fun close(carrierId: Int) {
        onMain { carriers[carrierId]?.let { closeOnMain(it) } }
    }

    fun closeAll() {
        onMain { carriers.values.toList().forEach { closeOnMain(it) } }
    }

    private fun onMain(action: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            action()
        } else {
            mainHandler.post { action() }
        }
    }

    @Suppress("DEPRECATION")
    @SuppressLint("SetJavaScriptEnabled")
    private fun openOnMain(
        context: Context,
        id: Int,
        url: String?,
        origin: String?,
        pathPrefix: String?,
        bridgeObjectName: String?,
        callbacks: Callbacks
    ) {
        carriers[id]?.let { closeOnMain(it) }

        val validated = validateCarrier(url, origin, pathPrefix, bridgeObjectName)
        if (validated == null) {
            notifyError(callbacks, id, ERROR_LOAD_FAILED, "Invalid carrier configuration.")
            return
        }

        val supported = try {
            WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER) &&
                WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)
        } catch (_: Exception) {
            false
        }
        if (!supported) {
            notifyError(
                callbacks,
                id,
                ERROR_UNSUPPORTED,
                "The installed WebView does not support a secure document-start bridge."
            )
            return
        }

        val webView = try {
            WebView(context)
        } catch (_: Exception) {
            notifyError(callbacks, id, ERROR_UNSUPPORTED, "Hidden WebView creation failed.")
            return
        }

        val suffix = Integer.toHexString(System.identityHashCode(webView))
        var nativeBridgeName = "__tdAndroidWebProxyNative_${Integer.toHexString(id)}_$suffix"
        if (nativeBridgeName == validated.bridgeObjectName) nativeBridgeName += "_internal"
        val entry = Entry(id, webView, callbacks, validated.policy, nativeBridgeName)
        carriers[id] = entry

        try {
            webView.visibility = View.GONE
            webView.settings.apply {
                javaScriptEnabled = true
                domStorageEnabled = true
                allowFileAccess = false
                allowContentAccess = false
                allowFileAccessFromFileURLs = false
                allowUniversalAccessFromFileURLs = false
                javaScriptCanOpenWindowsAutomatically = false
                setSupportMultipleWindows(false)
                setGeolocationEnabled(false)
                mediaPlaybackRequiresUserGesture = true
                mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            }
            webView.webViewClient = carrierClient(entry)

            // Both calls must precede loadUrl. The public object is created by the document-start
            // script only in the top-level frame; the native object has a different, internal name.
            WebViewCompat.addWebMessageListener(
                webView,
                nativeBridgeName,
                setOf(validated.policy.originRule),
                WebViewCompat.WebMessageListener { _, message, sourceOrigin, isMainFrame, replyProxy ->
                    onPageMessage(entry, message, sourceOrigin, isMainFrame, replyProxy)
                }
            )
            entry.scriptHandler = WebViewCompat.addDocumentStartJavaScript(
                webView,
                bridgeScript(validated.bridgeObjectName, nativeBridgeName),
                setOf(validated.policy.originRule)
            )
            webView.onResume()
            webView.loadUrl(validated.url)
        } catch (e: Exception) {
            val kind = if (e is UnsupportedOperationException) ERROR_UNSUPPORTED else ERROR_TERMINATED
            fail(entry, kind, "Hidden WebView bridge initialization failed.", immediate = true)
        }
    }

    private fun deliverOnMain(carrierId: Int, data: ByteArray) {
        val entry = carriers[carrierId] ?: return
        if (!isCurrent(entry)) return
        if (!entry.bridgeReady) {
            entry.pendingData.addLast(data)
            return
        }
        if (!postEnvelope(entry, binaryEnvelope(data))) {
            fail(entry, ERROR_TERMINATED, "Passing binary data to the page failed.", immediate = true)
        }
    }

    private fun onPageMessage(
        entry: Entry,
        message: WebMessageCompat,
        sourceOrigin: Uri?,
        isMainFrame: Boolean,
        replyProxy: JavaScriptReplyProxy
    ) {
        if (!isCurrent(entry) || !isMainFrame || !entry.policy.matchesOrigin(sourceOrigin)) return
        if (message.type != WebMessageCompat.TYPE_STRING) return
        val envelope = message.data ?: return
        if (!envelope.startsWith(ENVELOPE_PREFIX)) return
        val kindIndex = ENVELOPE_PREFIX.length
        if (envelope.length <= kindIndex) return
        val body = envelope.substring(kindIndex + 1)

        when (envelope[kindIndex]) {
            'R' -> onBridgeReady(entry, replyProxy)
            'E' -> fail(entry, ERROR_TERMINATED, "Page bridge initialization failed.", immediate = true)
            'T' -> {
                entry.sentAnyMessage = true
                try {
                    entry.callbacks.onText(entry.id, body)
                } catch (_: Exception) {
                    fail(entry, ERROR_TERMINATED, "Text message callback failed.", immediate = true)
                }
            }
            'B' -> {
                val bytes = try {
                    Base64.decode(body, Base64.DEFAULT)
                } catch (_: IllegalArgumentException) {
                    fail(entry, ERROR_TERMINATED, "Invalid binary message from the page.", immediate = true)
                    return
                }
                entry.sentAnyMessage = true
                try {
                    entry.callbacks.onBinary(entry.id, bytes)
                } catch (_: Exception) {
                    fail(entry, ERROR_TERMINATED, "Binary message callback failed.", immediate = true)
                }
            }
            else -> Unit // The internal native object is not part of the page-facing protocol.
        }
    }

    private fun onBridgeReady(entry: Entry, replyProxy: JavaScriptReplyProxy) {
        entry.replyProxy = replyProxy
        entry.bridgeReady = true
        while (entry.pendingData.isNotEmpty()) {
            val next = entry.pendingData.first()
            if (!postEnvelope(entry, binaryEnvelope(next))) {
                fail(entry, ERROR_TERMINATED, "Passing binary data to the page failed.", immediate = true)
                return
            }
            entry.pendingData.removeFirst()
        }
    }

    private fun postEnvelope(entry: Entry, envelope: String): Boolean {
        val proxy = entry.replyProxy ?: return false
        return try {
            proxy.postMessage(envelope)
            true
        } catch (_: Exception) {
            false
        }
    }

    private fun binaryEnvelope(data: ByteArray): String =
        ENVELOPE_PREFIX + "B" + Base64.encodeToString(data, Base64.NO_WRAP)

    private fun fail(entry: Entry, kind: String, message: String, immediate: Boolean = false) {
        if (!isCurrent(entry)) return
        notifyError(entry.callbacks, entry.id, kind, message)
        closeOnMain(entry, immediate)
    }

    private fun notifyError(callbacks: Callbacks, id: Int, kind: String, message: String) {
        try {
            callbacks.onError(id, kind, message)
        } catch (_: Exception) {
            // Carrier cleanup must continue even if the integration callback fails.
        }
    }

    private fun closeOnMain(entry: Entry, immediate: Boolean = false) {
        if (entry.destroyed) return
        if (entry.closing) {
            if (immediate) destroy(entry)
            return
        }
        entry.closing = true
        if (carriers[entry.id] === entry) carriers.remove(entry.id)
        entry.pendingData.clear()

        val graceful = !immediate && entry.sentAnyMessage && entry.replyProxy != null
        if (graceful) {
            postEnvelope(entry, CLOSE_ENVELOPE)
            mainHandler.postDelayed({ destroy(entry) }, CLOSE_GRACE_MS)
        } else {
            destroy(entry)
        }
    }

    private fun destroy(entry: Entry) {
        if (entry.destroyed) return
        entry.destroyed = true
        if (carriers[entry.id] === entry) carriers.remove(entry.id)
        entry.pendingData.clear()
        entry.replyProxy = null

        try {
            entry.scriptHandler?.remove()
        } catch (_: Exception) {
        }
        entry.scriptHandler = null
        try {
            WebViewCompat.removeWebMessageListener(entry.webView, entry.nativeBridgeName)
        } catch (_: Exception) {
        }
        try {
            entry.webView.stopLoading()
            entry.webView.onPause()
            (entry.webView.parent as? ViewGroup)?.removeView(entry.webView)
            entry.webView.destroy()
        } catch (_: Exception) {
        }
    }

    private fun isCurrent(entry: Entry): Boolean =
        !entry.closing && !entry.destroyed && carriers[entry.id] === entry

    private fun carrierClient(entry: Entry): WebViewClient = object : WebViewClient() {
        private fun forbidNavigation(rawUrl: String?): Boolean {
            if (entry.policy.allows(rawUrl)) return false
            fail(entry, ERROR_LOAD_FAILED, "Forbidden navigation.")
            return true
        }

        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean =
            forbidNavigation(request.url?.toString())

        @Deprecated("Deprecated in Java")
        override fun shouldOverrideUrlLoading(view: WebView, url: String): Boolean =
            forbidNavigation(url)

        override fun shouldInterceptRequest(
            view: WebView,
            request: WebResourceRequest
        ): WebResourceResponse? {
            if (entry.policy.allows(request.url?.toString())) return null
            if (request.isForMainFrame) {
                onMain { fail(entry, ERROR_LOAD_FAILED, "Forbidden main-document request.") }
            }
            return blockedResource()
        }

        @Deprecated("Deprecated in Java")
        override fun shouldInterceptRequest(view: WebView, url: String): WebResourceResponse? =
            if (entry.policy.allows(url)) null else blockedResource()

        override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) {
            if (!entry.policy.allows(url)) {
                fail(entry, ERROR_LOAD_FAILED, "Forbidden navigation.")
            }
        }

        override fun onReceivedError(
            view: WebView,
            request: WebResourceRequest,
            error: WebResourceError
        ) {
            if (request.isForMainFrame) {
                fail(
                    entry,
                    ERROR_LOAD_FAILED,
                    "Main document load failed (WebView error ${error.errorCode})."
                )
            }
        }

        override fun onReceivedHttpError(
            view: WebView,
            request: WebResourceRequest,
            response: WebResourceResponse
        ) {
            if (request.isForMainFrame) {
                fail(entry, ERROR_LOAD_FAILED, "Main document returned HTTP ${response.statusCode}.")
            }
        }

        override fun onReceivedSslError(view: WebView, handler: SslErrorHandler, error: SslError) {
            handler.cancel()
            fail(entry, ERROR_LOAD_FAILED, "TLS certificate validation failed.")
        }

        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            fail(entry, ERROR_TERMINATED, "WebView renderer process terminated.", immediate = true)
            return true
        }
    }

    private fun blockedResource(): WebResourceResponse = WebResourceResponse(
        "text/plain",
        "UTF-8",
        403,
        "Forbidden",
        emptyMap(),
        ByteArrayInputStream(ByteArray(0))
    )

    private class Policy(
        val originRule: String,
        private val host: String,
        private val port: Int,
        private val pathPrefix: String
    ) {
        fun allows(rawUrl: String?): Boolean {
            val uri = parseUri(rawUrl) ?: return false
            if (!sameOrigin(uri)) return false
            val normalizedPath = uri.normalize().rawPath.orEmpty().ifEmpty { "/" }
            return normalizedPath.startsWith(pathPrefix)
        }

        fun matchesOrigin(uri: Uri?): Boolean = parseUri(uri?.toString())?.let(::sameOrigin) == true

        private fun sameOrigin(uri: URI): Boolean {
            val scheme = uri.scheme?.lowercase(Locale.ROOT) ?: return false
            val candidateHost = uri.host?.lowercase(Locale.ROOT) ?: return false
            val candidatePort = when {
                uri.port >= 0 -> uri.port
                scheme == "https" -> 443
                else -> return false
            }
            return scheme == "https" && candidateHost == host && candidatePort == port
        }
    }

    private fun validateCarrier(
        url: String?,
        origin: String?,
        pathPrefix: String?,
        bridgeObjectName: String?
    ): ValidatedCarrier? {
        if (url.isNullOrEmpty() || bridgeObjectName.isNullOrBlank()) return null
        if (pathPrefix.isNullOrEmpty() || !pathPrefix.startsWith("/")) return null
        if (pathPrefix.any { it == '?' || it == '#' || it.code < 0x20 }) return null

        val originUri = parseUri(origin) ?: return null
        val scheme = originUri.scheme?.lowercase(Locale.ROOT)
        val host = originUri.host?.lowercase(Locale.ROOT)?.takeIf { it.isNotEmpty() } ?: return null
        if (scheme != "https" || originUri.userInfo != null || originUri.query != null ||
            originUri.fragment != null || !(originUri.rawPath.isNullOrEmpty() || originUri.rawPath == "/")
        ) {
            return null
        }
        if (originUri.port < -1 || originUri.port > 65535) return null

        val port = if (originUri.port >= 0) originUri.port else 443
        val formattedHost = if (host.contains(':') && !host.startsWith("[")) "[$host]" else host
        val originRule = buildString {
            append("https://")
            append(formattedHost)
            if (originUri.port >= 0) append(':').append(originUri.port)
        }
        val policy = Policy(originRule, host, port, pathPrefix)
        if (!policy.allows(url)) return null
        return ValidatedCarrier(url, bridgeObjectName, policy)
    }

    private fun parseUri(raw: String?): URI? = try {
        if (raw.isNullOrEmpty()) null else URI(raw)
    } catch (_: Exception) {
        null
    }

    /**
     * The native listener transports strings only. This wrapper preserves exact text messages,
     * converts ArrayBuffer/typed-array views to base64, and exposes real ArrayBuffers inbound.
     * It has only the two protocol members and cannot be replaced by page JavaScript.
     */
    private fun bridgeScript(bridgeObjectName: String, nativeBridgeName: String): String {
        val publicName = JSONObject.quote(bridgeObjectName)
        val nativeName = JSONObject.quote(nativeBridgeName)
        val prefix = JSONObject.quote(ENVELOPE_PREFIX)
        return """
            (function() {
                "use strict";
                if (window !== window.top) { return; }
                var nativeBridge = window[$nativeName];
                if (!nativeBridge) { return; }
                var nativePost = nativeBridge.postMessage.bind(nativeBridge);
                var prefix = $prefix;
                try {
                    var handler = null;
                    var queue = [];

                    function emit(value) {
                        if (handler === null) {
                            if (queue.length >= 1024) {
                                nativePost(prefix + "E");
                                return;
                            }
                            queue.push(value);
                            return;
                        }
                        handler({data: value});
                    }

                    function bytesToBase64(bytes) {
                        var raw = "";
                        var chunkSize = 32768;
                        for (var offset = 0; offset < bytes.length; offset += chunkSize) {
                            raw += String.fromCharCode.apply(
                                null,
                                bytes.subarray(offset, Math.min(offset + chunkSize, bytes.length))
                            );
                        }
                        return btoa(raw);
                    }

                    var bridge = {};
                    Object.defineProperty(bridge, "postMessage", {
                        configurable: false,
                        enumerable: true,
                        writable: false,
                        value: function(value) {
                            if (typeof value === "string") {
                                nativePost(prefix + "T" + value);
                                return;
                            }
                            var bytes;
                            if (value instanceof ArrayBuffer) {
                                bytes = new Uint8Array(value);
                            } else if (ArrayBuffer.isView(value)) {
                                bytes = new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
                            } else {
                                throw new TypeError("postMessage accepts only a string, ArrayBuffer, or typed array");
                            }
                            nativePost(prefix + "B" + bytesToBase64(bytes));
                        }
                    });
                    Object.defineProperty(bridge, "onmessage", {
                        configurable: false,
                        enumerable: true,
                        get: function() { return handler; },
                        set: function(value) {
                            if (value !== null && typeof value !== "function") {
                                throw new TypeError("onmessage must be a function or null");
                            }
                            handler = value;
                            while (handler !== null && queue.length > 0) {
                                var next = queue.shift();
                                handler({data: next});
                            }
                        }
                    });
                    Object.preventExtensions(bridge);
                    Object.defineProperty(window, $publicName, {
                        configurable: false,
                        enumerable: true,
                        writable: false,
                        value: bridge
                    });

                    nativeBridge.onmessage = function(event) {
                        var envelope = event && event.data;
                        if (typeof envelope !== "string" || envelope.indexOf(prefix) !== 0) { return; }
                        var kind = envelope.charAt(prefix.length);
                        var body = envelope.substring(prefix.length + 1);
                        if (kind === "T") {
                            emit(body);
                        } else if (kind === "B") {
                            var raw = atob(body);
                            var bytes = new Uint8Array(raw.length);
                            for (var index = 0; index < raw.length; index++) {
                                bytes[index] = raw.charCodeAt(index);
                            }
                            emit(bytes.buffer);
                        }
                    };
                    nativePost(prefix + "R");
                } catch (error) {
                    nativePost(prefix + "E");
                }
            })();
        """.trimIndent()
    }
}
