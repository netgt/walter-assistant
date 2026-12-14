package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Test

class ImageSearchTest {
    @Test
    fun parsesWikimediaImageCards() {
        val raw = """{"query":{"pages":{"1":{"title":"File:Cat.jpg","imageinfo":[{"thumburl":"https://img.example/cat.jpg","descriptionurl":"https://commons.example/cat"}]}}}}"""
        val images = ImageSearch.parse(raw, 4)
        assertEquals(1, images.size)
        assertEquals("image", images[0].kind)
        assertEquals("https://img.example/cat.jpg", images[0].path)
        assertEquals("https://commons.example/cat", images[0].url)
    }
}
