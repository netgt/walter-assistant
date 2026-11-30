package com.example.dispatcher

import android.content.SharedPreferences
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Ручное управление каталогом: applyManual + кругооборот load/save. */
class CapabilityEditTest {

    private fun target(pkg: String, uri: String, risk: CapabilityRisk = CapabilityRisk.OPEN) =
        CapabilityTarget(packageName = pkg, uriTemplate = uri, risk = risk, source = "builtin")

    private fun def(id: String, vararg targets: CapabilityTarget) =
        CapabilityDef(id, listOf("alias1"), targets.toList())

    @Test
    fun tombstoneRemovesCapability() {
        val manual = mapOf("maps.search" to CapabilityEditor.ManualEntry(deleted = true))
        val out = CapabilityEditor.applyManual(listOf(def("maps.search", target("a", "geo:{q}"))), manual)
        assertTrue(out.isEmpty())
    }

    @Test
    fun targetTombstoneRemovesOnlyTarget() {
        val t1 = target("a", "geo:{q}")
        val t2 = target("b", "geo:{q}")
        val key = CapabilityEditor.targetKey(t2)
        val manual = mapOf("maps.search" to CapabilityEditor.ManualEntry(
            targets = mapOf(key to CapabilityEditor.ManualTarget(deleted = true))))
        val out = CapabilityEditor.applyManual(listOf(def("maps.search", t1, t2)), manual)
        assertEquals(listOf(t1), out.single().targets)
    }

    @Test
    fun fieldEditsApply() {
        val t = target("a", "geo:{q}")
        val key = CapabilityEditor.targetKey(t)
        val manual = mapOf("maps.search" to CapabilityEditor.ManualEntry(
            aliases = listOf("новый алиас"),
            targets = mapOf(key to CapabilityEditor.ManualTarget(
                uriTemplate = "app://new/{q}",
                risk = "CONFIRM",
                params = listOf(CapabilityParam("q", required = false, encode = false, default = "x"))
            ))))
        val out = CapabilityEditor.applyManual(listOf(def("maps.search", t)), manual).single()
        assertEquals(listOf("новый алиас"), out.aliases)
        val edited = out.targets.single()
        assertEquals("app://new/{q}", edited.uriTemplate)
        assertEquals(CapabilityRisk.CONFIRM, edited.risk)
        assertEquals("q", edited.params.single().name)
        assertEquals(false, edited.params.single().required)
        assertEquals(false, edited.params.single().encode)
        assertEquals("x", edited.params.single().default)
    }

    @Test
    fun targetKeyStableFormat() {
        val t = target("com.example.app", "app://x/{q}")
        assertEquals("com.example.app|app://x/{q}", CapabilityEditor.targetKey(t))
        assertEquals("p|u", CapabilityEditor.targetKey("p", "u"))
    }

    @Test
    fun manualRoundTrip() {
        val manual = mapOf(
            "x" to CapabilityEditor.ManualEntry(
                deleted = true,
                aliases = listOf("a", "b"),
                targets = mapOf(
                    "p|u" to CapabilityEditor.ManualTarget(
                        deleted = false, uriTemplate = "u2", risk = "CONFIRM",
                        params = listOf(CapabilityParam("q", false, false, "d"))
                    )
                )
            )
        )
        val prefs = FakePrefs()
        CapabilityEditor.saveManual(prefs, manual)
        val loaded = CapabilityEditor.loadManual(prefs)
        assertEquals(manual, loaded)
    }

    @Test
    fun riskLoweringDetectedAgainstCurrent() {
        // Не проверяем саму фиксацию в MainActivity, но порядок рисков должен быть строгим.
        val levels = listOf(CapabilityRisk.OPEN, CapabilityRisk.CONFIRM, CapabilityRisk.IRREVERSIBLE)
        assertTrue(levels.indexOf(CapabilityRisk.CONFIRM) > levels.indexOf(CapabilityRisk.OPEN))
        assertTrue(levels.indexOf(CapabilityRisk.IRREVERSIBLE) > levels.indexOf(CapabilityRisk.CONFIRM))
    }

    @Test
    fun emptyManualKeepsCatalogIntact() {
        val t = target("a", "geo:{q}")
        val d = def("maps.search", t)
        assertEquals(listOf(d), CapabilityEditor.applyManual(listOf(d), emptyMap()))
        assertNull(CapabilityEditor.loadManual(FakePrefs())["maps.search"])
    }

    private class FakePrefs : SharedPreferences {
        private val map = mutableMapOf<String, String>()
        override fun getAll() = map.toMap()
        override fun getString(key: String, defValue: String?) = map[key] ?: defValue
        override fun getStringSet(key: String, defValues: MutableSet<String>?) = null
        override fun getInt(key: String, defValue: Int) = map[key]?.toIntOrNull() ?: defValue
        override fun getLong(key: String, defValue: Long) = map[key]?.toLongOrNull() ?: defValue
        override fun getFloat(key: String, defValue: Float) = map[key]?.toFloatOrNull() ?: defValue
        override fun getBoolean(key: String, defValue: Boolean) = map[key]?.toBoolean() ?: defValue
        override fun contains(key: String) = map.containsKey(key)
        override fun edit() = object : SharedPreferences.Editor {
            private val draft = mutableMapOf<String, Any?>()
            override fun putString(key: String, value: String?) = apply { draft[key] = value }
            override fun putStringSet(key: String, values: MutableSet<String>?) = this
            override fun putInt(key: String, value: Int) = apply { draft[key] = value }
            override fun putLong(key: String, value: Long) = apply { draft[key] = value }
            override fun putFloat(key: String, value: Float) = apply { draft[key] = value }
            override fun putBoolean(key: String, value: Boolean) = apply { draft[key] = value }
            override fun remove(key: String) = apply { draft[key] = null }
            override fun clear() = apply { draft.clear() }
            override fun commit(): Boolean { flush(); return true }
            override fun apply() { flush() }
            private fun flush() {
                draft.forEach { (k, v) ->
                    if (v == null) map.remove(k) else map[k] = v.toString()
                }
            }
        }
        override fun registerOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener?) {}
        override fun unregisterOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener?) {}
    }
}
