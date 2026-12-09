package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SearchProvidersTest {
    @Test
    fun endpointsNormalizeLegacyUrls() {
        assertEquals(SearchProviders.YANDEX_V2, SearchProviders.normalizeYandexUrl("https://yandex.ru/search/xml"))
        assertEquals("https://api.deepseek.com/v1/tools/search", SearchProviders.basicEndpoint("https://api.deepseek.com/v1/tools"))
        assertEquals(SearchProviders.ADVANCED_DEFAULT, SearchProviders.advancedEndpoint("https://api.deepseek.com/v1/tools/search"))
        assertEquals(SearchProviders.ADVANCED_DEFAULT, SearchProviders.advancedEndpoint("https://api.deepseek.com/anthropic/v1"))
    }

    @Test
    fun basicResultsUseSnippetOrSummary() {
        val hits = SearchProviders.parseBasic("""{"results":[{"url":"https://a.example","title":"A","snippet":"one"},{"url":"https://b.example","title":"B","summary":"two"}]}""")
        assertEquals(2, hits.size)
        assertEquals("one", hits[0].snippet)
        assertEquals("two", hits[1].snippet)
        assertEquals("DeepSeek Basic", hits[0].sources.single())
    }

    @Test
    fun advancedUsesSearchResultsAndCitations() {
        val raw = """{"content":[
            {"type":"text","citations":[{"url":"https://a.example","cited_text":"cited"}]},
            {"type":"web_search_tool_result","content":[{"url":"https://a.example","title":"A"},{"url":"https://a.example","title":"duplicate"}]}
        ]}"""
        val hits = SearchProviders.parseAdvanced(raw)
        assertEquals(1, hits.size)
        assertEquals("cited", hits.single().snippet)
        assertEquals("DeepSeek Advanced", hits.single().sources.single())
    }

    @Test
    fun mergeCombinesSourcesWithoutDroppingProviders() {
        val merged = SearchProviders.merge(listOf(
            SearchHit("A", "https://a.example/", "", listOf("Yandex")),
            SearchHit("A2", "https://a.example", "snippet", listOf("DeepSeek Basic")),
            SearchHit("A3", "https://a.example", "", listOf("DeepSeek Advanced"))
        ))
        assertEquals(1, merged.size)
        assertEquals(listOf("Yandex", "DeepSeek Basic", "DeepSeek Advanced"), merged.single().sources)
        assertEquals("snippet", merged.single().snippet)
    }

    @Test
    fun reportListsUnavailableSources() {
        val text = SearchProviders.format("q", emptyList(), listOf("Yandex (нет ключа)", "DeepSeek Basic (HTTP 401)"))
        assertTrue(text.contains("Недоступные источники"))
        assertTrue(text.contains("HTTP 401"))
    }
}
