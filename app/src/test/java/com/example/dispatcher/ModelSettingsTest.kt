package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Test

class ModelSettingsTest {
    @Test
    fun modelsEndpointSupportsDeepSeekAndOpenAiPaths() {
        assertEquals(
            "https://api.deepseek.com/models",
            ModelSettings.modelsEndpoint("https://api.deepseek.com/chat/completions")
        )
        assertEquals(
            "https://api.openai.com/v1/models",
            ModelSettings.modelsEndpoint("https://api.openai.com/v1/chat/completions")
        )
    }

    @Test
    fun modelsEndpointSupportsBaseHostAndCustomPrefix() {
        assertEquals("https://host.local/models", ModelSettings.modelsEndpoint("https://host.local"))
        assertEquals("https://host.local/v1/models", ModelSettings.modelsEndpoint("https://host.local/v1/"))
        assertEquals(
            "https://host.local/v1/models",
            ModelSettings.modelsEndpoint("https://host.local/v1/chat/completions?ignored=1")
        )
    }

    @Test
    fun modelsEndpointDoesNotDuplicateModelsPath() {
        assertEquals("https://host.local/v1/models", ModelSettings.modelsEndpoint("https://host.local/v1/models"))
    }

    @Test
    fun parseModelsReadsIdsSortedAndDistinct() {
        val raw = """
            {"data":[{"id":"z-model"},{"id":"a-model"},{"id":"z-model"},{},{"id":"  "}]}
        """.trimIndent()
        assertEquals(listOf("a-model", "z-model"), ModelSettings.parseModels(raw))
    }

    @Test
    fun parseModelsWithoutDataReturnsEmpty() {
        assertEquals(emptyList<String>(), ModelSettings.parseModels("{}"))
    }

    @Test
    fun nullContentIsEmptyNotLiteralNull() {
        assertEquals("", ModelSettings.contentText(org.json.JSONObject("{\"content\":null}")))
        assertEquals("текст", ModelSettings.contentText(org.json.JSONObject("{\"content\":\"текст\"}")))
        assertEquals("", ModelSettings.contentText(org.json.JSONObject("{}")))
    }

    @Test
    fun nullReasoningIsEmptyNotLiteralNull() {
        assertEquals("", ModelSettings.reasoningText(null))
        assertEquals("", ModelSettings.reasoningText(org.json.JSONObject("{\"reasoning_content\":null}")))
        assertEquals("", ModelSettings.reasoningText(org.json.JSONObject("{\"reasoning\":null,\"thinking\":null}")))
        assertEquals("", ModelSettings.reasoningText(org.json.JSONObject("{\"reasoning_content\":\"null\"}")))
        assertEquals("мысль", ModelSettings.reasoningText(org.json.JSONObject("{\"reasoning_content\":\"мысль\"}")))
        assertEquals("мысль", ModelSettings.reasoningText(org.json.JSONObject("{\"reasoning_content\":null,\"reasoning\":\"мысль\"}")))
    }

    @Test
    fun defaultOmitsReasoningAndOtherLevelsAreExplicit() {
        ModelSettings.EFFORT_LEVELS.filter { it != ModelSettings.DEFAULT_EFFORT }.forEach { level ->
            val body = ModelSettings.withReasoningEffort(org.json.JSONObject(), level)
            assertEquals(level, body.getString("reasoning_effort"))
        }
        val defaultBody = ModelSettings.withReasoningEffort(org.json.JSONObject(), "default")
        org.junit.Assert.assertFalse(defaultBody.has("reasoning_effort"))
        val emptyBody = ModelSettings.withReasoningEffort(org.json.JSONObject(), "")
        org.junit.Assert.assertFalse(emptyBody.has("reasoning_effort"))
        val invalidBody = ModelSettings.withReasoningEffort(org.json.JSONObject(), "ultra")
        org.junit.Assert.assertFalse(invalidBody.has("reasoning_effort"))
    }
}
