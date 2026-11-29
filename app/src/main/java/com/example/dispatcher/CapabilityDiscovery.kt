package com.example.dispatcher

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri

/** Обнаружение обработчиков известных глубоких ссылок. Неизвестные параметры не выдумываются. */
object CapabilityDiscovery {
    private val callbackSchemes = setOf(
        "auth", "okauth", "recaptcha", "spaysdk", "fbconnect", "esia", "oauth",
        "sberbankidlogin", "genericidp"
    )
    private val callbackPrefixes = listOf("bank100", "growing.", "tagmanager.")

    internal fun eligible(def: CapabilityDef, target: CapabilityTarget): Boolean {
        val template = target.uriTemplate ?: return false
        if (!template.contains("{")) return false
        if (target.risk == CapabilityRisk.IRREVERSIBLE) return false
        val scheme = template.substringBefore(":", "").lowercase()
        return scheme.isNotBlank() && scheme !in callbackSchemes &&
            callbackPrefixes.none { scheme.startsWith(it) }
    }

    internal fun sampleValues(defId: String, target: CapabilityTarget): Map<String, String> =
        target.params.associate { p ->
            val value = when (p.name) {
                "query", "text" -> "test"
                "sku", "videoId", "trackId", "albumId", "postId", "messageId" -> "123"
                "ownerId" -> "-123"
                "lat" -> "55.7539"
                "lon" -> "37.6208"
                "from", "to" -> if (defId.startsWith("maps.") || defId == "taxi.order") {
                    if (p.name == "from") "55.7539,37.6208" else "55.7517,37.6178"
                } else if (defId == "mail.compose") "test@example.com" else "test"
                "username", "blogName" -> "example"
                "packageName" -> "com.example.app"
                "appId" -> "C100001"
                "number" -> "+10000000000"
                "subject" -> "Test"
                "body" -> "Test"
                "url" -> "https://example.com/profile.ovpn"
                "stamp" -> "AQMAAAAAAAAADTEyNy4wLjAuMQ"
                "secret" -> "JBSWY3DPEHPK3PXP"
                "issuer" -> "Example"
                "account" -> "user@example.com"
                "channelSet" -> "example"
                else -> "test"
            }
            p.name to value
        }

    private fun sampleIntent(def: CapabilityDef, target: CapabilityTarget, pkg: String? = null): Intent? {
        val uri = CapabilityRouter.renderUri(target, sampleValues(def.id, target)) ?: return null
        return Intent(Intent.ACTION_VIEW, Uri.parse(uri)).apply { if (pkg != null) `package` = pkg }
    }

    private fun dedicatedHandler(intent: Intent, info: android.content.pm.ResolveInfo): Boolean {
        val uri = intent.data ?: return false
        val scheme = uri.scheme?.lowercase() ?: return false
        // Результат query для custom scheme уже является конкретным обработчиком.
        if (scheme != "http" && scheme != "https") return true
        val filter = info.filter ?: return false
        if (!filter.hasDataScheme(scheme)) return false
        val host = uri.host?.lowercase() ?: return false
        // Для web App Links требуется конкретный host, а не generic browser filter.
        return (0 until filter.countDataAuthorities()).any {
            filter.getDataAuthority(it).host?.lowercase() == host
        }
    }

    private fun saveCandidates(ctx: Context, candidates: List<Pair<CapabilityDef, CapabilityTarget>>) {
        if (candidates.isEmpty()) return
        val byId = LinkedHashMap<String, CapabilityDef>()
        CapabilityStore.loadDiscovered(ctx).forEach { byId[it.id] = it }
        candidates.forEach { (templateDef, target) ->
            val old = byId[templateDef.id]
            if (old == null) {
                byId[templateDef.id] = templateDef.copy(targets = listOf(target))
            } else if (old.targets.none {
                it.packageName == target.packageName && it.uriTemplate == target.uriTemplate
            }) {
                byId[templateDef.id] = old.copy(targets = old.targets + target)
            }
        }
        CapabilityStore.saveDiscovered(ctx, byId.values.toList())
    }

    /** Скан одного приложения после PACKAGE_ADDED/REPLACED. */
    fun discoverPackage(ctx: Context, pkg: String): Int {
        val pm = ctx.packageManager
        val found = mutableListOf<Pair<CapabilityDef, CapabilityTarget>>()
        CapabilityStore.loadDeepTemplates(ctx).forEach { def ->
            def.targets.filter { eligible(def, it) }.forEach { template ->
                val intent = sampleIntent(def, template, pkg) ?: return@forEach
                val handlers = runCatching {
                    pm.queryIntentActivities(intent, PackageManager.MATCH_ALL)
                }.getOrDefault(emptyList())
                val knownPackage = template.packageName == pkg
                if (handlers.isNotEmpty()) {
                    DebugLog.log("cap-discovery", "pkg=$pkg ${def.id} handlers=${handlers.size} known=$knownPackage")
                }
                if (handlers.isNotEmpty() && (knownPackage || handlers.any { dedicatedHandler(intent, it) })) {
                    if (!knownPackage) {
                        found += def to template.copy(
                            packageName = pkg, label = null, deepLink = null,
                            verified = false, source = "discovered"
                        )
                    }
                }
            }
        }
        saveCandidates(ctx, found)
        DebugLog.log("cap-discovery", "discoverPackage pkg=$pkg found=${found.size}")
        return found.size
    }

    /** Полный скан: около числа шаблонов запросов, без перебора всех пакетов по одному. */
    fun syncInstalled(ctx: Context): Int {
        val installed = ctx.packageManager.getInstalledPackages(0).map { it.packageName }.toSet()
        prune(ctx, installed)
        val found = mutableListOf<Pair<CapabilityDef, CapabilityTarget>>()
        CapabilityStore.loadDeepTemplates(ctx).forEach { def ->
            def.targets.filter { eligible(def, it) }.forEach { template ->
                val intent = sampleIntent(def, template) ?: return@forEach
                val handlers = runCatching {
                    ctx.packageManager.queryIntentActivities(intent, PackageManager.MATCH_ALL)
                }.getOrDefault(emptyList())
                handlers.forEach { info ->
                    val pkg = info.activityInfo?.packageName ?: return@forEach
                    if (pkg != template.packageName && pkg in installed && dedicatedHandler(intent, info)) {
                        found += def to template.copy(
                            packageName = pkg, label = null, deepLink = null,
                            verified = false, source = "discovered"
                        )
                    }
                }
            }
        }
        saveCandidates(ctx, found)
        return found.size
    }

    fun removePackage(ctx: Context, pkg: String) {
        val current = CapabilityStore.loadDiscovered(ctx)
        val pruned = current.mapNotNull { def ->
            val targets = def.targets.filterNot { it.packageName == pkg }
            if (targets.isEmpty()) null else def.copy(targets = targets)
        }
        if (pruned != current) CapabilityStore.saveDiscovered(ctx, pruned)
    }

    fun prune(ctx: Context, installed: Set<String>) {
        val current = CapabilityStore.loadDiscovered(ctx)
        val pruned = current.mapNotNull { def ->
            val targets = def.targets.filter { it.packageName in installed }
            if (targets.isEmpty()) null else def.copy(targets = targets)
        }
        if (pruned != current) CapabilityStore.saveDiscovered(ctx, pruned)
    }

    /** После явной пользовательской проверки успешно запущенный URI становится verified. */
    fun markVerified(ctx: Context, id: String, target: CapabilityTarget) {
        val defs = CapabilityStore.loadDiscovered(ctx).toMutableList()
        val index = defs.indexOfFirst { it.id == id }
        val verified = target.copy(verified = true, source = "verified")
        if (index < 0) {
            val template = CapabilityStore.loadDeepTemplates(ctx).firstOrNull { it.id == id } ?: return
            defs += template.copy(targets = listOf(verified))
        } else {
            val def = defs[index]
            val rest = def.targets.filterNot {
                it.packageName == target.packageName && it.uriTemplate == target.uriTemplate
            }
            defs[index] = def.copy(targets = rest + verified)
        }
        CapabilityStore.saveDiscovered(ctx, defs)
    }
}
