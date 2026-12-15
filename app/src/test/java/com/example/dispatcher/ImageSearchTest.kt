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
        assertEquals("Wikimedia Commons", images[0].source)
    }

    @Test
    fun parsesYandexImageCards() {
        val raw = "&quot;thumb&quot;:{&quot;url&quot;:&quot;//avatars.mds.yandex.net/cat.jpg&quot;},&quot;img_href&quot;:&quot;https://example.com/cat.jpg&quot;"
        val images = ImageSearch.parseYandex(raw, 4)
        assertEquals(1, images.size)
        assertEquals("https://avatars.mds.yandex.net/cat.jpg", images[0].path)
        assertEquals("https://example.com/cat.jpg", images[0].url)
        assertEquals("Yandex Images", images[0].source)
    }

    @Test
    fun parsesAdvancedXmlImageCards() {
        val xml = """<yandexsearch><results><grouping><group><doc><url>https://example.com/cat</url><domain>example.com</domain><image-properties><thumbnail-link>http://img.example/cat.jpg</thumbnail-link><html-link>https://example.com/page</html-link><image-link>https://img.example/full.jpg</image-link></image-properties></doc></group></grouping></results></yandexsearch>"""
        val images = ImageSearch.parseAdvancedXml(xml, 4)
        assertEquals(1, images.size)
        assertEquals("https://img.example/full.jpg", images[0].path)
        assertEquals("https://example.com/page", images[0].url)
        assertEquals("Yandex Advanced", images[0].source)
    }

    @Test
    fun parsesRequestedImageCount() {
        assertEquals(3, ImageSearch.requestedLimit("найди 3 картинки котов"))
        assertEquals(3, ImageSearch.requestedLimit("show three cats"))
        assertEquals(8, ImageSearch.requestedLimit("покажи картинки"))
    }
}
