package com.example.dispatcher

import androidx.biometric.BiometricPrompt
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class BiometricGateTest {
    @Test
    fun describeErrorIsHumanReadable() {
        assertTrue(BiometricGate.describeError(BiometricPrompt.ERROR_USER_CANCELED, "x").contains("отменена", ignoreCase = true))
        assertTrue(BiometricGate.describeError(BiometricPrompt.ERROR_LOCKOUT, "x").contains("PIN"))
        assertTrue(BiometricGate.describeError(BiometricPrompt.ERROR_NO_BIOMETRICS, "x").contains("не настроена"))
        assertEquals("Ошибка биометрии (999)", BiometricGate.describeError(999, ""))
        assertEquals("кастомная", BiometricGate.describeError(42, "кастомная"))
    }

    @Test
    fun repeatedTextConfirmationIsDetectedButSuccessIsNot() {
        assertTrue(BiometricGate.isRepeatedTextRequest("Пожалуйста, подтвердите отправку"))
        assertTrue(BiometricGate.isRepeatedTextRequest("Требуется текстовое подтверждение"))
        assertFalseForSuccess()
    }

    private fun assertFalseForSuccess() {
        org.junit.Assert.assertFalse(BiometricGate.isRepeatedTextRequest("Сообщение отправлено после биометрического подтверждения"))
        org.junit.Assert.assertFalse(BiometricGate.isRepeatedTextRequest("Подтверждение получено, действие выполнено"))
        org.junit.Assert.assertFalse(BiometricGate.isRepeatedTextRequest("Я подтвердил выполнение"))
    }
}
