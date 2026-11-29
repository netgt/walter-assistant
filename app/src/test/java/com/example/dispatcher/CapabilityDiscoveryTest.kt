package com.example.dispatcher

import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class CapabilityDiscoveryTest {
    @Test
    fun onlyParameterizedNonCallbackTemplatesAreEligible() {
        val def = CapabilityDef("x", listOf("x"), emptyList())
        assertTrue(CapabilityDiscovery.eligible(def, CapabilityTarget(uriTemplate = "app://open/{q}", params = listOf(CapabilityParam("q")))))
        assertFalse(CapabilityDiscovery.eligible(def, CapabilityTarget(deepLink = "app://open")))
        assertFalse(CapabilityDiscovery.eligible(def, CapabilityTarget(uriTemplate = "oauth://callback/{code}", params = listOf(CapabilityParam("code")))))
        assertFalse(CapabilityDiscovery.eligible(def, CapabilityTarget(uriTemplate = "bank://pay/{q}", params = listOf(CapabilityParam("q")), risk = CapabilityRisk.IRREVERSIBLE)))
    }

    @Test
    fun everyCuratedTemplateHasSafeSampleValues() {
        val raw = File("src/main/assets/deep-actions.json").readText()
        val defs = CapabilityRouter.parseCatalog(raw)
        assertTrue(defs.size >= 20)
        defs.forEach { def ->
            assertTrue(def.targets.isNotEmpty())
            def.targets.forEach { target ->
                assertTrue("root-only target ${def.id}", !target.uriTemplate.isNullOrBlank())
                assertTrue("not eligible ${def.id}", CapabilityDiscovery.eligible(def, target))
                val uri = CapabilityRouter.renderUri(target, CapabilityDiscovery.sampleValues(def.id, target))
                assertNotNull("unresolved placeholder ${def.id}", uri)
            }
        }
    }
}
