package com.example.dispatcher

import android.annotation.SuppressLint
import android.graphics.Color as AndroidColor
import android.view.View
import android.view.inputmethod.InputMethodManager
import android.webkit.CookieManager
import android.webkit.WebChromeClient
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.zIndex

/** Видимый WebView MAX Web; скрытый режим остаётся под основным UI. */
@SuppressLint("SetJavaScriptEnabled")
@Composable
fun MaxWebHost() {
    if (!MaxWeb.active) return
    Box(
        Modifier
            .fillMaxSize()
            .zIndex(if (MaxWeb.visible) 20f else 0f)
            .background(if (MaxWeb.visible) Color.White else Color.Transparent)
    ) {
        Column(Modifier.fillMaxSize()) {
            if (MaxWeb.visible) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .background(Color(0xFFF7F8FA))
                        .statusBarsPadding()
                        .padding(horizontal = 10.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        "MAX Web · войдите по QR-коду",
                        color = Color(0xFF111214),
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.weight(1f)
                    )
                    TextButton(onClick = { MaxWeb.hide() }) { Text("Готово") }
                }
            }
            AndroidView(
                factory = { ctx ->
                    if (BuildConfig.DEBUG) WebView.setWebContentsDebuggingEnabled(true)
                    WebView(ctx).apply {
                        setBackgroundColor(AndroidColor.WHITE)
                        settings.javaScriptEnabled = true
                        settings.domStorageEnabled = true
                        settings.databaseEnabled = true
                        settings.javaScriptCanOpenWindowsAutomatically = false
                        settings.allowFileAccess = false
                        settings.allowContentAccess = false
                        settings.useWideViewPort = true
                        settings.loadWithOverviewMode = true
                        val web = this
                        CookieManager.getInstance().apply {
                            setAcceptCookie(true)
                            setAcceptThirdPartyCookies(web, true)
                        }
                        var qrTried = false
                        var qrAttempts = 0
                        fun tryQrClick(view: WebView) {
                            if (qrTried || qrAttempts >= 15 || !MaxWeb.visible) return
                            qrAttempts++
                            view.postDelayed({
                                if (qrTried || !MaxWeb.visible) return@postDelayed
                                view.evaluateJavascript(
                                    "(()=>{const a=document.activeElement;if(a&&a!==document.body&&a.blur)a.blur();" +
                                        "if(document.querySelector('canvas'))return false;" +
                                        "const leaf=Array.from(document.querySelectorAll('button,a,span,div')).filter(e=>e.children.length===0&&/Войти по QR-коду/i.test((e.innerText||e.textContent||'').trim()));" +
                                        "if(leaf.length){const el=leaf[leaf.length-1];const t=el.closest('button,a,[role=\"button\"]')||el;t.click();return true;}return false;})()"
                                ) { result ->
                                    if (result == "true") qrTried = true
                                    else tryQrClick(view)
                                }
                            }, 600)
                        }
                        webViewClient = object : WebViewClient() {
                            override fun onPageFinished(view: WebView?, url: String?) {
                                runCatching { CookieManager.getInstance().flush() }
                                // Android WebView неверно резолвит 100dvh у MAX Web; задаём высоту явно.
                                view?.evaluateJavascript(
                                    "(()=>{const h=innerHeight+'px';document.documentElement.style.height=h;document.body.style.height=h;document.body.style.minHeight=h;" +
                                        "let s=document.getElementById('walter-max-height');if(!s){s=document.createElement('style');s.id='walter-max-height';document.head.appendChild(s);}" +
                                        "s.textContent='.container.svelte-12qhfyh{height:'+h+'!important}';})()"
                                ) { }
                                if (view != null) tryQrClick(view)
                            }
                        }
                        webChromeClient = WebChromeClient()
                        MaxWeb.onCreated(this)
                        post { loadUrl(MaxWeb.HOME) }
                    }
                },
                update = { view ->
                    view.importantForAccessibility = if (MaxWeb.visible) View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
                    else View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
                    if (!MaxWeb.visible) {
                        view.clearFocus()
                        runCatching {
                            (view.context.getSystemService(android.content.Context.INPUT_METHOD_SERVICE) as InputMethodManager)
                                .hideSoftInputFromWindow(view.windowToken, 0)
                        }
                    }
                },
                onRelease = { view -> MaxWeb.onDestroyed(view) },
                modifier = Modifier.fillMaxWidth().weight(1f)
            )
        }
    }
}
