package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LocalToolPolicyTest {
    @Test
    fun localPolicyAllowsUserInitiatedLocalActions() {
        listOf("chat", "open_app", "read_sms", "read_file", "write_file", "ocr_image", "search_history", "location_now", "add_event")
            .forEach { assertTrue("$it должно быть доступно", LocalToolPolicy.allows(it)) }
    }

    @Test
    fun localPolicyRejectsBackgroundAndInternetTools() {
        listOf(
            "read_pushes", "event_filter", "alert_list", "alert_create", "alert_edit",
            "read_mail", "mail_send", "tg_history", "tg_send", "web_search", "fetch_url",
            "disk_list", "disk_upload", "read_calendar", "geocode", "route_info", "navigate",
            "open_capability", "capability_verify"
        ).forEach { assertFalse("$it должно быть запрещено", LocalToolPolicy.allows(it)) }
    }

    @Test
    fun modelModeHasOnlyCloudAndLocal() {
        assertEquals(listOf("Облачная модель", "Локальная модель"), ModelMode.entries.map { it.label })
    }
}
