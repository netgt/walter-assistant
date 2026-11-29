package com.example.dispatcher

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** Автодобавление глубоких действий при установке/обновлении приложения. */
class CapabilityPackageReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val pkg = intent.data?.schemeSpecificPart ?: return
        DebugLog.log("cap-discovery", "receiver ${intent.action} pkg=$pkg")
        val pending = goAsync()
        Thread {
            try {
                when (intent.action) {
                    Intent.ACTION_PACKAGE_ADDED, Intent.ACTION_PACKAGE_REPLACED ->
                        CapabilityDiscovery.discoverPackage(context.applicationContext, pkg)
                    Intent.ACTION_PACKAGE_REMOVED ->
                        if (!intent.getBooleanExtra(Intent.EXTRA_REPLACING, false)) {
                            CapabilityDiscovery.removePackage(context.applicationContext, pkg)
                        }
                }
            } finally {
                DebugLog.log("cap-discovery", "receiver done pkg=$pkg")
                pending.finish()
            }
        }.start()
    }
}
