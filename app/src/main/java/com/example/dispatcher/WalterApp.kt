package com.example.dispatcher

import android.app.Application
import android.content.Intent
import android.content.IntentFilter
import androidx.core.content.ContextCompat
import com.tom_roush.pdfbox.android.PDFBoxResourceLoader

/** Runtime package-monitor: manifest PACKAGE_ADDED ненадёжен для stopped apps на Android 8+. */
class WalterApp : Application() {
    private val capabilityReceiver = CapabilityPackageReceiver()

    override fun onCreate() {
        super.onCreate()
        runCatching { PDFBoxResourceLoader.init(this) }
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_PACKAGE_ADDED)
            addAction(Intent.ACTION_PACKAGE_REPLACED)
            addAction(Intent.ACTION_PACKAGE_REMOVED)
            addDataScheme("package")
        }
        ContextCompat.registerReceiver(this, capabilityReceiver, filter, ContextCompat.RECEIVER_EXPORTED)
    }
}
