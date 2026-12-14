package com.example.dispatcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class OfflineIntentClassifierTest {
    @Test
    fun recognizesOfflineIntentsWithoutExactCommands() {
        assertEquals(OfflineIntent.READ_PUSHES, OfflineIntentClassifier.classify("покажи пуши").intent)
        assertEquals(OfflineIntent.READ_PUSHES, OfflineIntentClassifier.classify("что там в пушах").intent)
        assertEquals(OfflineIntent.READ_SMS, OfflineIntentClassifier.classify("что там в смс").intent)
        assertEquals(OfflineIntent.READ_FILE, OfflineIntentClassifier.classify("что в последнем pdf").intent)
        assertEquals(OfflineIntent.READ_PUSHES, OfflineIntentClassifier.classify("посмотри последние пуши и скажи вкратце").intent)
        assertEquals(OfflineIntent.READ_DIR, OfflineIntentClassifier.classify("глянь, что там в загрузках").intent)
        assertEquals(OfflineIntent.READ_SMS, OfflineIntentClassifier.classify("покажи смс").intent)
        assertEquals(OfflineIntent.ALERT_LIST, OfflineIntentClassifier.classify("покажи алерты").intent)
        assertEquals(OfflineIntent.OPEN_APP, OfflineIntentClassifier.classify("открой MAX").intent)
    }

    @Test
    fun rejectsNetworkAndUnknownRequests() {
        assertEquals(OfflineIntent.UNSUPPORTED, OfflineIntentClassifier.classify("покажи процессы на компьютере").intent)
        assertEquals(OfflineIntent.UNSUPPORTED, OfflineIntentClassifier.classify("расскажи анекдот").intent)
    }

    @Test
    fun selectedEventHasDedicatedPath() {
        assertEquals(OfflineIntent.SELECTED_EVENT,
            OfflineIntentClassifier.classify("Что важного?\n\nВыбранное событие: push / Mail").intent)
    }
}
