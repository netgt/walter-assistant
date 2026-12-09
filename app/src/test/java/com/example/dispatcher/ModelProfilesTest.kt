package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ModelProfilesTest {
    @Test
    fun codecRoundTripPreservesEveryField() {
        val profiles = listOf(
            ModelProfile(1L, "Основной", "https://one.example/v1", "secret-1", "model-a", "high"),
            ModelProfile(8L, "Кавычки: \" и \\", "https://two.example", "", "модель\n2", "low")
        )
        assertEquals(profiles, ModelProfiles.fromJson(ModelProfiles.toJson(profiles)))
    }

    @Test
    fun codecIsNullSafeAndSkipsNonObjectEntries() {
        assertEquals(emptyList<ModelProfile>(), ModelProfiles.fromJson(null))
        assertEquals(emptyList<ModelProfile>(), ModelProfiles.fromJson(""))
        assertEquals(emptyList<ModelProfile>(), ModelProfiles.fromJson("not-json"))

        val decoded = ModelProfiles.fromJson(
            """[null,17,{"id":7,"name":null,"url":null,"key":null,"model":null,"effort":null}]"""
        )
        assertEquals(listOf(ModelProfile(id = 7L)), decoded)
    }

    @Test
    fun addAppendsBlankProfileWithFreshId() {
        val original = ModelProfile(4L, "One", "url", "key", "model", "low")
        val updated = ModelProfiles.add(listOf(original))

        assertEquals(2, updated.size)
        assertEquals(original, updated.first())
        assertEquals(ModelProfile(id = 5L), updated.last())
    }

    @Test
    fun removeAllowsDeletingLastProfile() {
        val first = ModelProfile(1L, "One")
        val second = ModelProfile(2L, "Two")
        val two = listOf(first, second)

        assertEquals(listOf(second), ModelProfiles.remove(two, 1L))
        assertEquals(two, ModelProfiles.remove(two, 99L))
        assertEquals(emptyList<ModelProfile>(), ModelProfiles.remove(listOf(first), 1L))
        assertEquals(emptyList<ModelProfile>(), ModelProfiles.remove(emptyList(), 1L))
    }

    @Test
    fun updateReplacesOnlyMatchingId() {
        val first = ModelProfile(1L, "One")
        val second = ModelProfile(2L, "Two")
        val replacement = second.copy(name = "Updated", key = "new-key")

        assertEquals(
            listOf(first, replacement),
            ModelProfiles.update(listOf(first, second), replacement)
        )
        assertEquals(
            listOf(first, second),
            ModelProfiles.update(listOf(first, second), replacement.copy(id = 99L))
        )
    }

    @Test
    fun activeFallsBackToFirstProfile() {
        val first = ModelProfile(1L, "One")
        val second = ModelProfile(2L, "Two")

        assertEquals(second, ModelProfiles.active(listOf(first, second), 2L))
        assertEquals(first, ModelProfiles.active(listOf(first, second), 99L))
        assertNull(ModelProfiles.active(emptyList(), 1L))
    }
}
