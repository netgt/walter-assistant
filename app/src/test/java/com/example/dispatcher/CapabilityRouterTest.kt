package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class CapabilityRouterTest {
    private val catalog = CapabilityRouter.parseCatalog(
        """
        [
          {"id":"health.calories","aliases":["счетчик калорий","калории","дневник питания"],"targets":[
            {"package":"app.one"},
            {"package":"app.two"}
          ]},
          {"id":"navigation.route","aliases":["маршрут"],"targets":[
            {"package":"maps.one","deepLink":"app://route","verified":true},
            {"package":"maps.two"}
          ]}
        ]
        """.trimIndent()
    )

    @Test
    fun naturalAliasFindsMainAppOnlyWhenUnambiguous() {
        val result = CapabilityRouter.resolve("где счетчик калорий", setOf("app.one"), catalog)
        assertEquals(CapabilityResolution.MainApp("health.calories", "app.one"), result)
    }

    @Test
    fun multipleCandidatesReturnAmbiguousNotRandomChoice() {
        val result = CapabilityRouter.resolve("дневник питания", setOf("app.one", "app.two"), catalog)
        assertEquals(CapabilityResolution.Ambiguous("health.calories", listOf("app.one", "app.two")), result)
    }

    @Test
    fun verifiedDeepLinkWinsOverMainApp() {
        val result = CapabilityRouter.resolve("маршрут", setOf("maps.one", "maps.two"), catalog)
        assertEquals(CapabilityResolution.DeepLink("navigation.route", "maps.one", "app://route"), result)
    }

    @Test
    fun userPreferenceAndExclusionAreApplied() {
        val preferred = RoutingRules(preferred = mapOf("health.calories" to "app.two"))
        assertEquals("health.calories", CapabilityRouter.capabilityId("калории", catalog, preferred))
        assertEquals("health.calories", CapabilityRouter.capabilityId("калории", catalog, preferred))
        assertEquals(
            CapabilityResolution.MainApp("health.calories", "app.two"),
            CapabilityRouter.resolve("калории", setOf("app.one", "app.two"), catalog, preferred)
        )
        val excluded = RoutingRules(excluded = mapOf("health.calories" to setOf("app.two")))
        assertEquals(
            CapabilityResolution.MainApp("health.calories", "app.one"),
            CapabilityRouter.resolve("калории", setOf("app.one", "app.two"), catalog, excluded)
        )
    }

    @Test
    fun customAliasAndRulesRoundtripWork() {
        val rules = RoutingRules(aliases = mapOf("моя еда" to "health.calories"))
        assertEquals("health.calories", CapabilityRouter.capabilityId("моя еда", catalog, rules))
        val restored = CapabilityRouter.parseRules(CapabilityRouter.rulesToJson(rules))
        assertEquals(rules, restored)
    }

    @Test
    fun usageCountBreaksTieBetweenCandidates() {
        val result = CapabilityRouter.resolve(
            "калории", setOf("app.one", "app.two"), catalog,
            usageCounts = mapOf("app.two" to 12, "app.one" to 1)
        )
        assertEquals(CapabilityResolution.MainApp("health.calories", "app.two"), result)
    }

    @Test
    fun labelTargetResolvesToInstalledPackage() {
        val labeled = CapabilityRouter.parseCatalog(
            """[{"id":"mail.inbox","aliases":["почта"],"targets":[{"label":"Яндекс Почта"}]}]"""
        )
        val result = CapabilityRouter.resolve(
            "почта", emptySet(), labeled,
            installedLabels = mapOf(CapabilityRouter.labelKey("Яндекс Почта") to "ru.yandex.mail")
        )
        assertEquals(CapabilityResolution.MainApp("mail.inbox", "ru.yandex.mail"), result)
    }

    @Test
    fun notFoundIsHonest() {
        assertTrue(CapabilityRouter.resolve("неизвестная функция", setOf("app.one"), catalog)
            is CapabilityResolution.NotFound)
        assertTrue(CapabilityRouter.resolve("калории", emptySet(), catalog)
            is CapabilityResolution.NotFound)
    }

    @Test
    fun parameterizedDeepLinkIsRenderedAndEncoded() {
        val deep = CapabilityRouter.parseCatalog(
            """[{"id":"maps.search","aliases":["найди на карте"],"targets":[{"package":"maps.one","uriTemplate":"app://search?text={query}","params":[{"name":"query"}],"verified":true}]}]"""
        )
        val result = CapabilityRouter.resolve(
            "maps.search", setOf("maps.one"), deep,
            params = mapOf("query" to "Красная площадь")
        )
        assertEquals(
            CapabilityResolution.DeepLink("maps.search", "maps.one", "app://search?text=%D0%9A%D1%80%D0%B0%D1%81%D0%BD%D0%B0%D1%8F%20%D0%BF%D0%BB%D0%BE%D1%89%D0%B0%D0%B4%D1%8C"),
            result
        )
    }

    @Test
    fun missingParamsNeverLaunchesPartialUri() {
        val deep = CapabilityRouter.parseCatalog(
            """[{"id":"maps.point","aliases":["точка"],"targets":[{"package":"maps.one","uriTemplate":"app://point/{lat}/{lon}","params":[{"name":"lat","encode":false},{"name":"lon","encode":false}],"verified":true}]}]"""
        )
        val result = CapabilityRouter.resolve("точка", setOf("maps.one"), deep)
        assertEquals(CapabilityResolution.NeedsParams("maps.point", listOf("lat", "lon")), result)
    }

    @Test
    fun optionalParamsUseDefaults() {
        val target = CapabilityTarget(
            packageName = "mail.one",
            uriTemplate = "mailto:{to}?subject={subject}&body={body}",
            params = listOf(
                CapabilityParam("to", encode = false),
                CapabilityParam("subject", required = false, default = ""),
                CapabilityParam("body", required = false, default = "")
            ),
            verified = true
        )
        assertEquals("mailto:a@b.ru?subject=&body=", CapabilityRouter.renderUri(target, mapOf("to" to "a@b.ru")))
    }

    @Test
    fun unverifiedAndIrreversibleTargetsFallBackToMainApp() {
        val unverified = CapabilityDef("x", listOf("x"), listOf(
            CapabilityTarget(packageName = "app.one", uriTemplate = "app://x/{q}", params = listOf(CapabilityParam("q")), verified = false)
        ))
        assertEquals(
            CapabilityResolution.MainApp("x", "app.one"),
            CapabilityRouter.resolve("x", setOf("app.one"), listOf(unverified), params = mapOf("q" to "1"))
        )
        val dangerous = unverified.copy(targets = listOf(unverified.targets.single().copy(verified = true, risk = CapabilityRisk.IRREVERSIBLE)))
        assertEquals(
            CapabilityResolution.MainApp("x", "app.one"),
            CapabilityRouter.resolve("x", setOf("app.one"), listOf(dangerous), params = mapOf("q" to "1"))
        )
    }

    @Test
    fun verifiedDiscoveredOverrideWinsMerge() {
        val base = CapabilityDef("maps.search", listOf("карта"), listOf(
            CapabilityTarget(packageName = "maps.one", uriTemplate = "app://{q}", verified = false)
        ))
        val verified = base.copy(targets = listOf(base.targets.single().copy(verified = true, source = "verified")))
        val merged = CapabilityStore.merge(listOf(base), listOf(verified))
        assertTrue(merged.single().targets.single().verified)
    }
}
