package com.example.dispatcher

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Шифрование секретов на Android Keystore (AES-256-GCM). Ключ не извлекается с устройства;
 * зашифрованные значения хранятся в тех же настройках с префиксом "enc:".
 * Чтение легаси-значения прозрачно шифрует его на месте.
 */
object SecurePrefs {
    const val PREFIX = "enc:"
    private const val KEYSTORE = "AndroidKeyStore"
    private const val ALIAS = "walter_secret_master"
    private const val TRANSFORMATION = "AES/GCM/NoPadding"
    private const val IV_LENGTH = 12
    private const val TAG_BITS = 128

    fun isEncrypted(stored: String?): Boolean = stored?.startsWith(PREFIX) == true

    fun encrypt(context: Context, plain: String): String {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKey())
        val iv = cipher.iv
        val bytes = cipher.doFinal(plain.toByteArray(Charsets.UTF_8))
        return PREFIX + Base64.encodeToString(iv, Base64.NO_WRAP) + ":" +
            Base64.encodeToString(bytes, Base64.NO_WRAP)
    }

    fun decrypt(context: Context, stored: String): String {
        if (!stored.startsWith(PREFIX)) return stored
        val parts = stored.removePrefix(PREFIX).split(':', limit = 2)
        if (parts.size != 2) throw IllegalArgumentException("Некорректное зашифрованное значение")
        val iv = Base64.decode(parts[0], Base64.NO_WRAP)
        val payload = Base64.decode(parts[1], Base64.NO_WRAP)
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, getOrCreateKey(), GCMParameterSpec(TAG_BITS, iv))
        return String(cipher.doFinal(payload), Charsets.UTF_8)
    }

    /** Чтение с прозрачной миграцией легаси-значения в зашифрованное. */
    fun read(context: Context, prefs: SharedPreferences, key: String, default: String): String {
        val stored = prefs.getString(key, null) ?: return default
        val plain = runCatching { decrypt(context, stored) }.getOrElse {
            if (stored.startsWith(PREFIX)) {
                prefs.edit().remove(key).apply()
                return default
            }
            stored
        }
        if (!stored.startsWith(PREFIX) && plain.isNotEmpty()) {
            write(context, prefs, key, plain)
        }
        return plain
    }

    fun write(context: Context, prefs: SharedPreferences, key: String, value: String) {
        if (value.isEmpty()) prefs.edit().remove(key).apply()
        else prefs.edit().putString(key, encrypt(context, value)).apply()
    }

    private fun getOrCreateKey(): SecretKey {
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
                .build()
        )
        return generator.generateKey()
    }
}
