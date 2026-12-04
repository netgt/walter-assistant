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
    fun reasoningEffortIsOptionalAndExplicit() {
        val defaultBody = org.json.JSONObject()
        ModelSettings.withReasoningEffort(defaultBody, "")
        org.junit.Assert.assertFalse(defaultBody.has("reasoning_effort"))
        val highBody = ModelSettings.withReasoningEffort(org.json.JSONObject(), "high")
        assertEquals("high", highBody.getString("reasoning_effort"))
        val invalidBody = ModelSettings.withReasoningEffort(org.json.JSONObject(), "ultra")
        org.junit.Assert.assertFalse(invalidBody.has("reasoning_effort"))
    }
}
