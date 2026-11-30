package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OcrPagesTest {
    @Test
    fun defaultIsFirstFive() {
        val selection = OcrPages.select("", 12)
        assertEquals(listOf(1, 2, 3, 4, 5), selection.pages)
        assertTrue(selection.truncated)
    }

    @Test
    fun rangesAndSinglePagesAreMerged() {
        val selection = OcrPages.select("1-3,7,2", 10)
        assertEquals(listOf(1, 2, 3, 7), selection.pages)
        assertFalse(selection.truncated)
    }

    @Test
    fun allIsBounded() {
        val selection = OcrPages.select("all", 80)
        assertEquals(50, selection.pages.size)
        assertEquals(50, selection.pages.last())
        assertTrue(selection.truncated)
    }

    @Test
    fun shortDocumentIsNotTruncated() {
        val selection = OcrPages.select("", 3)
        assertEquals(listOf(1, 2, 3), selection.pages)
        assertFalse(selection.truncated)
    }

    @Test(expected = IllegalArgumentException::class)
    fun invalidRangeFailsClearly() {
        OcrPages.select("8-2", 10)
    }
}
