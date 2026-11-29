package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CapabilityListTest {
    private val catalog = listOf(
        CapabilityDef("health.calories", listOf("калории"), listOf(
            CapabilityTarget(packageName = "app.health", source = "builtin")
        )),
        CapabilityDef("maps.search", listOf("карта"), listOf(
            CapabilityTarget(
                packageName = "app.maps", uriTemplate = "maps://search?q={query}",
                verified = true, source = "builtin"
            ),
            CapabilityTarget(
                packageName = "app.other", uriTemplate = "other://search?q={query}",
                verified = false, source = "discovered"
            )
        )),
        CapabilityDef("mail.compose", listOf("письмо"), listOf(
            CapabilityTarget(
                packageName = "app.mail", uriTemplate = "mailto:{to}",
                risk = CapabilityRisk.CONFIRM, source = "verified"
            )
        ))
    )

    @Test
    fun allIncludesStaticAndDeepTargets() {
        val text = CapabilityList.format(catalog, "all")
        assertTrue(text.contains("health.calories"))
        assertTrue(text.contains("maps.search"))
        assertTrue(text.contains("mail.compose"))
        assertTrue(text.contains("действий=3"))
        assertTrue(text.contains("целей=4"))
    }

    @Test
    fun verifiedFilterKeepsOnlyVerifiedTargets() {
        val text = CapabilityList.format(catalog, "verified")
        assertTrue(text.contains("app.maps"))
        assertFalse(text.contains("app.other"))
        assertFalse(text.contains("health.calories"))
    }

    @Test
    fun discoveredFilterIncludesDiscoveredAndVerifiedOverride() {
        val text = CapabilityList.format(catalog, "discovered")
        assertTrue(text.contains("app.other"))
        assertTrue(text.contains("app.mail"))
        assertFalse(text.contains("app.maps"))
    }

    @Test
    fun openAndConfirmAreSeparated() {
        val open = CapabilityList.format(catalog, "open")
        val confirm = CapabilityList.format(catalog, "confirm")
        assertTrue(open.contains("maps.search"))
        assertFalse(open.contains("mail.compose"))
        assertTrue(confirm.contains("mail.compose"))
        assertFalse(confirm.contains("maps.search"))
    }

    @Test
    fun invalidFilterIsExplained() {
        assertTrue(CapabilityList.format(catalog, "unknown").contains("Неизвестный фильтр"))
    }
}
