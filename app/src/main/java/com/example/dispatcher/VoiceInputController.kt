package com.example.dispatcher

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.core.content.ContextCompat

object VoiceTiming {
    const val MIN_INPUT_MS = 30_000L
    const val COMPLETE_SILENCE_MS = 4_000L
    const val POSSIBLY_COMPLETE_SILENCE_MS = 6_000L
}

/** Чистые текстовые операции голосового ввода, тестируются на JVM. */
object VoiceText {
    fun merge(base: String, recognized: String): String {
        val left = base.trim()
        val right = recognized.trim()
        return when {
            left.isEmpty() -> right
            right.isEmpty() -> left
            else -> "$left $right"
        }
    }

    /** Нормализация RMS SpeechRecognizer к уровню 0..1 для эквалайзера. */
    fun level(rms: Float): Float = ((rms + 2f) / 12f).coerceIn(0f, 1f)

    fun errorMessage(code: Int): String = when (code) {
        SpeechRecognizer.ERROR_AUDIO -> "Не удалось записать аудио"
        SpeechRecognizer.ERROR_CLIENT -> "Запись голоса прервана"
        SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> "Нужно разрешение на микрофон"
        SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT ->
            "Сервис распознавания недоступен по сети"
        SpeechRecognizer.ERROR_NO_MATCH -> "Речь не распознана — попробуй ещё раз"
        SpeechRecognizer.ERROR_RECOGNIZER_BUSY -> "Сервис распознавания занят"
        SpeechRecognizer.ERROR_SERVER -> "Ошибка сервиса распознавания"
        SpeechRecognizer.ERROR_SPEECH_TIMEOUT -> "Не услышал речь — попробуй ещё раз"
        13, 14 -> "Русский язык не поддерживается сервисом распознавания"
        else -> "Ошибка распознавания речи ($code)"
    }
}

/** Управляет одной сессией SpeechRecognizer; аудио не сохраняется. */
class VoiceInputController(
    private val context: Context,
    private val callbacks: Callbacks
) {
    enum class State { IDLE, LISTENING, PROCESSING }

    interface Callbacks {
        fun onNeedPermission()
        fun onState(state: State)
        fun onPartial(text: String)
        fun onLevel(rms: Float)
        fun onResult(text: String)
        fun onError(message: String)
    }

    private var recognizer: SpeechRecognizer? = null
    private var cancelled = false
    private var allowOnDevice = true
    private var usingOnDevice = false

    private fun notifyState(state: State) {
        DebugLog.log("voice", "state=$state")
        callbacks.onState(state)
    }

    fun start() {
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            callbacks.onNeedPermission()
            return
        }
        startInternal()
    }

    fun startAfterPermission() {
        if (!cancelled) startInternal()
    }

    private fun startInternal() {
        if (recognizer != null) return
        if (!SpeechRecognizer.isRecognitionAvailable(context)) {
            callbacks.onError("Распознавание речи недоступно на этом устройстве")
            return
        }
        cancelled = false
        DebugLog.log("voice", "startInternal: recognition available")
        val created = runCatching {
            if (allowOnDevice && Build.VERSION.SDK_INT >= 31 && SpeechRecognizer.isOnDeviceRecognitionAvailable(context)) {
                usingOnDevice = true
                SpeechRecognizer.createOnDeviceSpeechRecognizer(context)
            } else {
                usingOnDevice = false
                SpeechRecognizer.createSpeechRecognizer(context)
            }
        }.getOrElse {
            usingOnDevice = false
            runCatching { SpeechRecognizer.createSpeechRecognizer(context) }.getOrNull()
        } ?: run {
            DebugLog.log("voice", "createSpeechRecognizer failed")
            callbacks.onError("Не удалось запустить распознавание речи")
            return
        }
        recognizer = created
        created.setRecognitionListener(object : RecognitionListener {
            override fun onReadyForSpeech(params: Bundle?) = Unit
            override fun onBeginningOfSpeech() = Unit
            override fun onRmsChanged(rmsdB: Float) {
                callbacks.onLevel(rmsdB)
            }
            override fun onBufferReceived(buffer: ByteArray?) = Unit

            override fun onEndOfSpeech() {
                notifyState(State.PROCESSING)
            }

            override fun onError(error: Int) {
                DebugLog.log("voice", "onError=$error ${VoiceText.errorMessage(error)} onDevice=$usingOnDevice")
                val controller = recognizer
                recognizer = null
                controller?.destroy()
                if (usingOnDevice && (error == 13 || error == 14)) {
                    // Офлайн-сервис есть, но ru-RU не поддержан: пробуем штатный Android-сервис.
                    usingOnDevice = false
                    allowOnDevice = false
                    startInternal()
                    return
                }
                notifyState(State.IDLE)
                callbacks.onError(VoiceText.errorMessage(error))
            }

            override fun onResults(results: Bundle?) {
                val text = results
                    ?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                    ?.firstOrNull().orEmpty()
                val controller = recognizer
                recognizer = null
                controller?.destroy()
                notifyState(State.IDLE)
                if (text.isBlank()) callbacks.onError(VoiceText.errorMessage(SpeechRecognizer.ERROR_NO_MATCH))
                else callbacks.onResult(text)
            }

            override fun onPartialResults(partialResults: Bundle?) {
                val text = partialResults
                    ?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                    ?.firstOrNull().orEmpty()
                if (text.isNotBlank()) callbacks.onPartial(text)
            }

            override fun onEvent(eventType: Int, params: Bundle?) = Unit
        })
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(RecognizerIntent.EXTRA_LANGUAGE, "ru-RU")
            putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
            putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
            putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_MINIMUM_LENGTH_MILLIS, VoiceTiming.MIN_INPUT_MS)
            putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_COMPLETE_SILENCE_LENGTH_MILLIS, VoiceTiming.COMPLETE_SILENCE_MS)
            putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_POSSIBLY_COMPLETE_SILENCE_LENGTH_MILLIS, VoiceTiming.POSSIBLY_COMPLETE_SILENCE_MS)
            // Если офлайн-пакета нет, Android использует штатный доступный сервис.
            putExtra("android.speech.extra.PREFER_OFFLINE", true)
        }
        notifyState(State.LISTENING)
        runCatching { created.startListening(intent) }.onFailure {
            recognizer = null
            created.destroy()
            notifyState(State.IDLE)
            callbacks.onError("Не удалось начать запись: ${it.message ?: it.javaClass.simpleName}")
        }
    }

    /** Пользователь отпустил кнопку: дослушать и получить результат. */
    fun finish() {
        val current = recognizer
        if (current == null) {
            cancelled = true
            notifyState(State.IDLE)
        } else {
            notifyState(State.PROCESSING)
            current.stopListening()
        }
    }

    fun destroy() {
        cancelled = true
        recognizer?.cancel()
        recognizer?.destroy()
        recognizer = null
        notifyState(State.IDLE)
    }
}
