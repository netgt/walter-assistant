package com.example.dispatcher

import android.speech.SpeechRecognizer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceTextTest {
    @Test
    fun mergePreservesTypedText() {
        assertEquals("старый текст новая речь", VoiceText.merge("старый текст", "новая речь"))
        assertEquals("новая речь", VoiceText.merge("", "новая речь"))
        assertEquals("старый текст", VoiceText.merge("старый текст", ""))
        assertEquals("один два", VoiceText.merge("  один  ", "  два  "))
    }

    @Test
    fun rmsIsNormalizedForEqualizer() {
        assertEquals(0f, VoiceText.level(-10f))
        assertEquals(1f, VoiceText.level(20f))
        assertEquals(0.5f, VoiceText.level(4f))
    }

    @Test
    fun speechErrorsAreHumanReadable() {
        assertTrue(VoiceText.errorMessage(SpeechRecognizer.ERROR_NO_MATCH).contains("не распознана"))
        assertTrue(VoiceText.errorMessage(SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS).contains("микрофон"))
        assertTrue(VoiceText.errorMessage(SpeechRecognizer.ERROR_SPEECH_TIMEOUT).contains("Не услышал"))
    }
}
