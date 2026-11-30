package com.example.dispatcher

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject

data class CapabilityParam(
    val name: String,
    val required: Boolean = true,
    val encode: Boolean = true,
    val default: String? = null
)

enum class CapabilityRisk { OPEN, CONFIRM, IRREVERSIBLE }

/** Цель приложения для capability. Deep link/шаблон используется только при verified=true. */
data class CapabilityTarget(
    val packageName: String = "",
    val label: String? = null,
    val deepLink: String? = null,
    val uriTemplate: String? = null,
    val params: List<CapabilityParam> = emptyList(),
    val risk: CapabilityRisk = CapabilityRisk.OPEN,
    val verified: Boolean = false,
    val source: String = "builtin"
)

data class CapabilityDef(
    val id: String,
    val aliases: List<String>,
    val targets: List<CapabilityTarget>
)

/** Пользовательские правила поверх встроенного каталога. */
data class RoutingRules(
    val preferred: Map<String, String> = emptyMap(),
    val excluded: Map<String, Set<String>> = emptyMap(),
    val aliases: Map<String, String> = emptyMap()
)

sealed interface CapabilityResolution {
    data class DeepLink(
        val id: String,
        val packageName: String,
        val uri: String,
        val risk: CapabilityRisk = CapabilityRisk.OPEN
    ) : CapabilityResolution
    data class MainApp(val id: String, val packageName: String) : CapabilityResolution
    data class Ambiguous(val id: String, val packages: List<String>) : CapabilityResolution
    data class NeedsParams(val id: String, val missing: List<String>) : CapabilityResolution
    data class NotFound(val query: String) : CapabilityResolution
}

/** Детерминированный capability-роутер: модель формулирует функцию, код выбирает маршрут. */
object CapabilityRouter {
    fun parseCatalog(raw: String): List<CapabilityDef> {
        val arr = JSONArray(raw)
        return (0 until arr.length()).map { i ->
            val o = arr.getJSONObject(i)
            val aliases = o.getJSONArray("aliases")
            val targets = o.getJSONArray("targets")
            CapabilityDef(
                id = o.getString("id"),
                aliases = (0 until aliases.length()).map { aliases.getString(it) },
                targets = (0 until targets.length()).map { j ->
                    val t = targets.getJSONObject(j)
                    CapabilityTarget(
                        packageName = t.optString("package"),
                        label = t.optString("label").takeIf { it.isNotBlank() },
                        deepLink = t.optString("deepLink").takeIf { it.isNotBlank() },
                        uriTemplate = t.optString("uriTemplate").takeIf { it.isNotBlank() },
                        params = t.optJSONArray("params")?.let { arr ->
                            (0 until arr.length()).map { k ->
                                val p = arr.getJSONObject(k)
                                CapabilityParam(
                                    name = p.getString("name"),
                                    required = p.optBoolean("required", true),
                                    encode = p.optBoolean("encode", true),
                                    default = if (p.has("default")) p.optString("default") else null
                                )
                            }
                        } ?: emptyList(),
                        risk = runCatching {
                            CapabilityRisk.valueOf(t.optString("risk", "OPEN").uppercase())
                        }.getOrDefault(CapabilityRisk.OPEN),
                        verified = t.optBoolean("verified", false),
                        source = t.optString("source", "builtin").ifBlank { "builtin" }
                    )
                }
            )
        }
    }

    fun parseRules(raw: String?): RoutingRules {
        if (raw.isNullOrBlank()) return RoutingRules()
        return runCatching {
            val o = JSONObject(raw)
            fun stringMap(key: String): Map<String, String> {
                val obj = o.optJSONObject(key) ?: return emptyMap()
                return buildMap {
                    obj.keys().forEach { k -> put(k, obj.optString(k)) }
                }
            }
            val preferred = stringMap("preferred")
            val aliases = stringMap("aliases")
            val excludedObj = o.optJSONObject("excluded")
            val excluded = buildMap<String, Set<String>> {
                excludedObj?.keys()?.forEach { k ->
                    val arr = excludedObj.optJSONArray(k)
                    if (arr != null) put(k, (0 until arr.length()).map { arr.optString(it) }.toSet())
                }
            }
            RoutingRules(preferred, excluded, aliases)
        }.getOrDefault(RoutingRules())
    }

    fun rulesToJson(rules: RoutingRules): String {
        val o = JSONObject()
        o.put("preferred", JSONObject().apply { rules.preferred.forEach { (k, v) -> put(k, v) } })
        o.put("aliases", JSONObject().apply { rules.aliases.forEach { (k, v) -> put(k, v) } })
        o.put("excluded", JSONObject().apply {
            rules.excluded.forEach { (k, values) -> put(k, JSONArray().apply { values.forEach { put(it) } }) }
        })
        return o.toString()
    }

    private fun normalize(text: String): String = text.lowercase()
        .replace('ё', 'е')
        .replace(Regex("[^\\p{L}\\p{N}]+"), " ")
        .trim().replace(Regex("\\s+"), " ")

    fun labelKey(text: String): String = normalize(text)

    private fun score(query: String, alias: String): Int {
        val q = normalize(query); val a = normalize(alias)
        if (q.isBlank() || a.isBlank()) return 0
        if (q == a) return 100
        if (q.startsWith(a) || q.endsWith(a)) return 90
        if (a.length >= 4 && q.contains(a)) return 82
        val qWords = q.split(' ').filter { it.length >= 3 }.toSet()
        val aWords = a.split(' ').filter { it.length >= 3 }.toSet()
        if (qWords.isNotEmpty() && qWords.all { a.contains(it) }) return 76
        if (aWords.isNotEmpty() && aWords.all { q.contains(it) }) return 68
        return 0
    }

    fun capabilityId(query: String, catalog: List<CapabilityDef>, rules: RoutingRules = RoutingRules()): String? {
        catalog.firstOrNull { it.id.equals(query.trim(), ignoreCase = true) }?.id?.let { return it }
        val q = normalize(query)
        rules.aliases.entries.firstOrNull { normalize(it.key) == q }?.value?.let { return it }
        val best = catalog.flatMap { def -> def.aliases.map { alias -> def.id to score(query, alias) } }
            .maxByOrNull { it.second }
        return if (best != null && best.second >= 68) best.first else null
    }

    fun missingParams(target: CapabilityTarget, values: Map<String, String>): List<String> =
        target.params.filter { it.required && values[it.name].isNullOrBlank() }.map { it.name }

    /** Заполняет только объявленные параметры; null — не хватает данных или остался неизвестный placeholder. */
    fun renderUri(target: CapabilityTarget, values: Map<String, String>): String? {
        val template = target.uriTemplate ?: return target.deepLink
        if (missingParams(target, values).isNotEmpty()) return null
        var uri = template
        target.params.forEach { param ->
            val raw = values[param.name] ?: param.default
            if (raw != null) {
                val encoded = if (param.encode) {
                    java.net.URLEncoder.encode(raw, "UTF-8").replace("+", "%20")
                } else raw
                uri = uri.replace("{${param.name}}", encoded)
            }
        }
        return uri.takeIf { rendered -> rendered.none { it == '{' || it == '}' } }
    }

    private data class Candidate(val target: CapabilityTarget, val packageName: String)

    private fun openTarget(
        id: String,
        candidate: Candidate,
        values: Map<String, String>
    ): CapabilityResolution {
        val target = candidate.target
        if (!target.verified || target.risk == CapabilityRisk.IRREVERSIBLE) {
            return CapabilityResolution.MainApp(id, candidate.packageName)
        }
        if (target.uriTemplate != null) {
            val missing = missingParams(target, values)
            if (missing.isNotEmpty()) return CapabilityResolution.NeedsParams(id, missing)
        }
        val uri = renderUri(target, values)
            ?: return CapabilityResolution.MainApp(id, candidate.packageName)
        return CapabilityResolution.DeepLink(id, candidate.packageName, uri, target.risk)
    }

    fun resolve(
        query: String,
        installedPackages: Set<String>,
        catalog: List<CapabilityDef>,
        rules: RoutingRules = RoutingRules(),
        installedLabels: Map<String, String> = emptyMap(),
        usageCounts: Map<String, Int> = emptyMap(),
        params: Map<String, String> = emptyMap()
    ): CapabilityResolution {
        val id = capabilityId(query, catalog, rules) ?: return CapabilityResolution.NotFound(query)
        val def = catalog.firstOrNull { it.id == id } ?: return CapabilityResolution.NotFound(query)
        val excluded = rules.excluded[id].orEmpty()
        val candidates = def.targets.mapNotNull { target ->
            val pkg = when {
                target.packageName.isNotBlank() -> target.packageName.takeIf { it in installedPackages }
                !target.label.isNullOrBlank() -> installedLabels[labelKey(target.label)]
                else -> null
            }
            pkg?.takeIf { it !in excluded }?.let { Candidate(target, it) }
        }
        rules.preferred[id]?.let { preferred ->
            val candidate = candidates.firstOrNull { it.packageName == preferred }
                ?: return CapabilityResolution.NotFound(query)
            return openTarget(id, candidate, params)
        }
        if (candidates.isEmpty()) return CapabilityResolution.NotFound(query)
        val scoredTargets = candidates.map { candidate ->
            val hasLink = !candidate.target.deepLink.isNullOrBlank() || !candidate.target.uriTemplate.isNullOrBlank()
            val linkScore = if (candidate.target.verified && hasLink &&
                candidate.target.risk != CapabilityRisk.IRREVERSIBLE) 1000 else 0
            candidate to linkScore + (usageCounts[candidate.packageName] ?: 0).coerceAtMost(100)
        }
        val bestScore = scoredTargets.maxOf { it.second }
        val best = scoredTargets.filter { it.second == bestScore }.map { it.first }
        if (best.size > 1) return CapabilityResolution.Ambiguous(id, best.map { it.packageName })
        val candidate = best.single()
        return openTarget(id, candidate, params)
    }
}

/** Загрузка встроенного каталога и пользовательских правил. */
object CapabilityStore {
    private fun parse(raw: String): List<CapabilityDef> =
        runCatching { CapabilityRouter.parseCatalog(raw) }.getOrDefault(emptyList())

    private fun asset(ctx: Context, name: String): List<CapabilityDef> = runCatching {
        ctx.assets.open(name).bufferedReader().use { it.readText() }
    }.getOrDefault("[]").let(::parse)

    fun discoveredFile(ctx: Context): java.io.File =
        java.io.File(ctx.filesDir, "discovered-capabilities.json")

    fun loadDiscovered(ctx: Context): List<CapabilityDef> = runCatching {
        discoveredFile(ctx).takeIf { it.isFile }?.readText()?.let(::parse)
    }.getOrNull() ?: emptyList()

    fun saveDiscovered(ctx: Context, defs: List<CapabilityDef>) {
        val json = org.json.JSONArray()
        defs.forEach { def ->
            val targets = org.json.JSONArray()
            def.targets.forEach { t ->
                targets.put(org.json.JSONObject()
                    .put("package", t.packageName)
                    .put("uriTemplate", t.uriTemplate)
                    .put("risk", t.risk.name)
                    .put("verified", t.verified)
                    .put("source", t.source)
                    .put("params", org.json.JSONArray().apply {
                        t.params.forEach { p ->
                            put(org.json.JSONObject().put("name", p.name)
                                .put("required", p.required).put("encode", p.encode)
                                .put("default", p.default))
                        }
                    }))
            }
            json.put(org.json.JSONObject().put("id", def.id)
                .put("aliases", org.json.JSONArray().apply { def.aliases.forEach { put(it) } })
                .put("targets", targets))
        }
        discoveredFile(ctx).writeText(json.toString())
    }

    /** builtin → deep-actions → discovered; при одинаковом URI приоритет у раннего (более доверенного). */
    fun merge(vararg catalogs: List<CapabilityDef>): List<CapabilityDef> {
        val out = LinkedHashMap<String, CapabilityDef>()
        catalogs.forEach { catalog ->
            catalog.forEach { def ->
                val old = out[def.id]
                if (old == null) {
                    out[def.id] = def
                } else {
                    val merged = (old.targets + def.targets).groupBy {
                        it.packageName + "|" + it.label + "|" + it.deepLink + "|" + it.uriTemplate
                    }.values.map { variants -> variants.firstOrNull { it.verified } ?: variants.first() }
                    out[def.id] = old.copy(aliases = (old.aliases + def.aliases).distinct(), targets = merged)
                }
            }
        }
        return out.values.toList()
    }

    fun loadCatalog(ctx: Context): List<CapabilityDef> {
        val prefs = ctx.getSharedPreferences(Prefs.NAME, Context.MODE_PRIVATE)
        return CapabilityEditor.applyManual(
            merge(
                asset(ctx, "capabilities.json"),
                asset(ctx, "deep-actions.json"),
                loadDiscovered(ctx)
            ),
            CapabilityEditor.loadManual(prefs)
        )
    }

    fun loadDeepTemplates(ctx: Context): List<CapabilityDef> = asset(ctx, "deep-actions.json")

    fun loadRules(prefs: android.content.SharedPreferences): RoutingRules =
        CapabilityRouter.parseRules(prefs.getString(Prefs.KEY_CAPABILITY_RULES, null))

    fun saveRules(prefs: android.content.SharedPreferences, rules: RoutingRules) {
        prefs.edit().putString(Prefs.KEY_CAPABILITY_RULES, CapabilityRouter.rulesToJson(rules)).apply()
    }
}
