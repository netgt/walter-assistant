package com.example.dispatcher

import android.content.Context
import android.content.SharedPreferences
import org.json.JSONArray
import org.json.JSONObject

/**
 * Ручное управление каталогом capabilities поверх встроенных активов и discovered-файла.
 * Хранится в prefs (cap_manual):
 * {"<id>": {"deleted": bool, "aliases": [...], "targets": {"<pkg|uriTemplate>": {deleted, uriTemplate, risk, params}}}}
 * Сброс discovered/verified выполняется по discovered-capabilities.json (verified-оверрайды живут там же).
 */
object CapabilityEditor {
    const val KEY_MANUAL = "cap_manual"

    data class ManualTarget(
        val deleted: Boolean = false,
        val uriTemplate: String? = null,
        val risk: String? = null,
        val params: List<CapabilityParam>? = null
    )

    data class ManualEntry(
        val deleted: Boolean = false,
        val aliases: List<String>? = null,
        val targets: Map<String, ManualTarget> = emptyMap()
    )

    fun targetKey(target: CapabilityTarget): String =
        "${target.packageName}|${target.uriTemplate.orEmpty()}"

    fun targetKey(pkg: String, uriTemplate: String): String = "$pkg|$uriTemplate"

    fun loadManual(prefs: SharedPreferences): Map<String, ManualEntry> {
        val raw = prefs.getString(KEY_MANUAL, null) ?: return emptyMap()
        return runCatching {
            val o = JSONObject(raw)
            buildMap {
                o.keys().forEach { id ->
                    val e = o.getJSONObject(id)
                    val targetsObj = e.optJSONObject("targets")
                    val targets = buildMap<String, ManualTarget> {
                        targetsObj?.keys()?.forEach { key ->
                            val t = targetsObj.getJSONObject(key)
                            put(key, ManualTarget(
                                deleted = t.optBoolean("deleted", false),
                                uriTemplate = t.optString("uriTemplate").takeIf { it.isNotBlank() },
                                risk = t.optString("risk").takeIf { it.isNotBlank() },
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
                                }
                            ))
                        }
                    }
                    put(id, ManualEntry(
                        deleted = e.optBoolean("deleted", false),
                        aliases = e.optJSONArray("aliases")?.let { arr ->
                            (0 until arr.length()).map { arr.getString(it) }
                        },
                        targets = targets
                    ))
                }
            }
        }.getOrDefault(emptyMap())
    }

    fun saveManual(prefs: SharedPreferences, manual: Map<String, ManualEntry>) {
        val o = JSONObject()
        manual.forEach { (id, e) ->
            val eo = JSONObject().put("deleted", e.deleted)
            e.aliases?.let { list -> eo.put("aliases", JSONArray().apply { list.forEach { put(it) } }) }
            if (e.targets.isNotEmpty()) {
                val to = JSONObject()
                e.targets.forEach { (key, t) ->
                    val tj = JSONObject().put("deleted", t.deleted)
                    t.uriTemplate?.let { tj.put("uriTemplate", it) }
                    t.risk?.let { tj.put("risk", it) }
                    t.params?.let { list ->
                        tj.put("params", JSONArray().apply {
                            list.forEach { p ->
                                put(JSONObject().put("name", p.name)
                                    .put("required", p.required).put("encode", p.encode)
                                    .put("default", p.default))
                            }
                        })
                    }
                    to.put(key, tj)
                }
                eo.put("targets", to)
            }
            o.put(id, eo)
        }
        prefs.edit().putString(KEY_MANUAL, o.toString()).apply()
    }

    /** Применяет ручные правки к объединённому каталогу. */
    fun applyManual(defs: List<CapabilityDef>, manual: Map<String, ManualEntry>): List<CapabilityDef> =
        defs.mapNotNull { def ->
            val entry = manual[def.id] ?: return@mapNotNull def
            if (entry.deleted) return@mapNotNull null
            val targets = def.targets.mapNotNull { t ->
                val mt = entry.targets[targetKey(t)] ?: return@mapNotNull t
                if (mt.deleted) return@mapNotNull null
                var out = t
                mt.uriTemplate?.let { out = out.copy(uriTemplate = it) }
                mt.risk?.let {
                    runCatching { CapabilityRisk.valueOf(it.uppercase()) }.getOrNull()
                        ?.let { r -> out = out.copy(risk = r) }
                }
                mt.params?.let { out = out.copy(params = it) }
                out
            }
            def.copy(aliases = entry.aliases ?: def.aliases, targets = targets)
        }

    /** Удаляет все discovered/verified-записи capability из discovered-файла. */
    fun resetDiscovered(ctx: Context, id: String): Boolean {
        val current = CapabilityStore.loadDiscovered(ctx)
        val pruned = current.filterNot { it.id == id }
        if (pruned.size == current.size) return false
        CapabilityStore.saveDiscovered(ctx, pruned)
        return true
    }
}
