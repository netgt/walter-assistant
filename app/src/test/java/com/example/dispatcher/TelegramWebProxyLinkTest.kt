package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TelegramWebProxyLinkTest {
    private val secret = "dd0123456789abcdef0123456789abcdef"

    @Test
    fun parsesFullTelegramLink() {
        val cfg = TelegramWebProxyLink.parse("https://t.me/proxy?server=proxy.example.com&port=443&secret=$secret&path=relay")
        assertEquals("proxy.example.com", cfg.server)
        assertEquals(443, cfg.port)
        assertEquals("relay", cfg.path)
        assertTrue(cfg.toTdProxy().type is org.drinkless.tdlib.TdApi.ProxyTypeMtproto)
    }

    @Test
    fun parsesWebProxyLink() {
        val cfg = TelegramWebProxyLink.parse("https://t.me/webproxy?server=proxy.example.com&secret=$secret&path=relay")
        assertEquals(443, cfg.port)
        assertEquals("relay", cfg.path)
        assertTrue(cfg.toTdProxy().type is org.drinkless.tdlib.TdApi.ProxyTypeWeb)
    }

    @Test
    fun acceptsRawQueryAndEmptyPath() {
        val cfg = TelegramWebProxyLink.parse("server=proxy.example.com&port=8443&secret=$secret")
        assertEquals(8443, cfg.port)
        assertEquals("", cfg.path)
    }

    @Test
    fun rejectsBadSecret() {
        val result = runCatching {
            TelegramWebProxyLink.parse("https://t.me/proxy?server=proxy.example.com&port=443&secret=bad")
        }
        assertTrue(result.isFailure)
    }
}
