package com.example.dispatcher

import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceTimingTest {
    @Test
    fun voiceWindowIsLongerThanDefault() {
        assertTrue(VoiceTiming.MIN_INPUT_MS >= 30_000L)
        assertTrue(VoiceTiming.COMPLETE_SILENCE_MS >= 4_000L)
        assertTrue(VoiceTiming.POSSIBLY_COMPLETE_SILENCE_MS >= 6_000L)
    }
}
