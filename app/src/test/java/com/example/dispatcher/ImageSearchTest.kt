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

    @Test
    fun parsesYandexImageCards() {
        val raw = "&quot;thumb&quot;:{&quot;url&quot;:&quot;//avatars.mds.yandex.net/cat.jpg&quot;},&quot;img_href&quot;:&quot;https://example.com/cat.jpg&quot;"
        val images = ImageSearch.parseYandex(raw, 4)
        assertEquals(1, images.size)
        assertEquals("https://avatars.mds.yandex.net/cat.jpg", images[0].path)
        assertEquals("https://example.com/cat.jpg", images[0].url)
    }
}
