package com.example.dispatcher

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey

/**
 * Биометрический чекпоинт: подтверждение чувствительных действий через BiometricPrompt.
 * Крипто-привязка: действие открывается ключом Android Keystore, доступным только после
 * биометрии/PIN (setUserAuthenticationRequired). Опция отключена по умолчанию.
 */
object BiometricGate {
    const val KEY_ENABLED = "biometric_gate_enabled"
    const val CONFIRMED_TEXT = "Подтверждено биометрией"
    private const val KEYSTORE = "AndroidKeyStore"
    private const val ALIAS = "walter_biometric_gate"
    private const val TRANSFORMATION = "AES/GCM/NoPadding"

    fun isEnabled(prefs: SharedPreferences): Boolean = prefs.getBoolean(KEY_ENABLED, false)

    /** Модель иногда просит текстовое подтверждение даже после биометрии — это надо исправить в цикле. */
    fun isRepeatedTextRequest(text: String): Boolean = Regex(
        "(подтверди(?:те)?(?![a-zа-я])|напиши(?:те)?\\s+['«]?подтвержд|требуется\\s+(?:текстовое\\s+)?подтвержд|нужно\\s+(?:текстовое\\s+)?подтвержд)"
    ).containsMatchIn(text.lowercase())


    fun setEnabled(prefs: SharedPreferences, enabled: Boolean) {
        prefs.edit().putBoolean(KEY_ENABLED, enabled).apply()
    }

    /** Есть ли хотя бы один способ подтверждения: сильная биометрия или PIN/пароль. */
    fun canUse(context: Context): Boolean =
        BiometricManager.from(context).canAuthenticate(
            BiometricManager.Authenticators.BIOMETRIC_STRONG or
                BiometricManager.Authenticators.DEVICE_CREDENTIAL
        ) == BiometricManager.BIOMETRIC_SUCCESS

    fun prompt(
        activity: FragmentActivity,
        title: String,
        subtitle: String,
        onSuccess: () -> Unit,
        onFail: (String) -> Unit
    ) {
        val executor = ContextCompat.getMainExecutor(activity)
        val cipher = try {
            Cipher.getInstance(TRANSFORMATION).apply {
                init(Cipher.ENCRYPT_MODE, getOrCreateKey(activity))
            }
        } catch (t: Throwable) {
            onFail("Биометрия недоступна: ${t.message ?: t.javaClass.simpleName}")
            return
        }
        val prompt = BiometricPrompt(activity, executor, object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                onSuccess()
            }

            override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
                onFail(describeError(errorCode, errString))
            }
        })
        val info = BiometricPrompt.PromptInfo.Builder()
            .setTitle(title)
            .setSubtitle(subtitle)
            .setAllowedAuthenticators(
                BiometricManager.Authenticators.BIOMETRIC_STRONG or
                    BiometricManager.Authenticators.DEVICE_CREDENTIAL
            )
            .build()
        prompt.authenticate(info, BiometricPrompt.CryptoObject(cipher))
    }

    /** Человекочитаемая причина неудачи (чистая функция — покрыта тестами). */
    fun describeError(code: Int, errString: CharSequence): String = when (code) {
        BiometricPrompt.ERROR_USER_CANCELED,
        BiometricPrompt.ERROR_NEGATIVE_BUTTON,
        BiometricPrompt.ERROR_CANCELED -> "Биометрия отменена"
        BiometricPrompt.ERROR_LOCKOUT -> "Слишком много неудачных попыток — разблокируй устройство PIN-кодом"
        BiometricPrompt.ERROR_LOCKOUT_PERMANENT -> "Сканер заблокирован — используй PIN устройства"
        BiometricPrompt.ERROR_NO_BIOMETRICS -> "Биометрия не настроена на устройстве"
        BiometricPrompt.ERROR_HW_UNAVAILABLE,
        BiometricPrompt.ERROR_HW_NOT_PRESENT -> "Сканер недоступен"
        else -> errString.toString().ifBlank { "Ошибка биометрии ($code)" }
    }

    private fun getOrCreateKey(context: Context): SecretKey {
        val keyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (keyStore.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(
                ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .setUserAuthenticationRequired(true)
                .setInvalidatedByBiometricEnrollment(true)
                .build()
        )
        return generator.generateKey()
    }
}
