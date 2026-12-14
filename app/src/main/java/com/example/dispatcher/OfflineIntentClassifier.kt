package com.example.dispatcher

import kotlin.math.exp
import kotlin.math.ln

enum class OfflineIntent {
    OPEN_APP, READ_PUSHES, READ_SMS, READ_MAIL, READ_DIRS, READ_DIR, READ_FILES,
    FIND_FILES, READ_FILE, ALERT_LIST, ALERT_ENABLE, CAPABILITY_LIST,
    CAPABILITY_VERIFY, READ_CALENDAR, SEARCH_HISTORY, SELECTED_EVENT, UNSUPPORTED
}

data class OfflineClassification(
    val intent: OfflineIntent,
    val confidence: Double,
    val summary: Boolean
)

/** Маленький обучаемый Naive Bayes classifier; примеры можно дополнять без изменения алгоритма. */
object OfflineIntentClassifier {
    private data class Example(val intent: OfflineIntent, val text: String)

    private val examples = listOf(
        Example(OfflineIntent.OPEN_APP, "открой max"), Example(OfflineIntent.OPEN_APP, "запусти приложение"),
        Example(OfflineIntent.OPEN_APP, "открой мессенджер"), Example(OfflineIntent.OPEN_APP, "запусти max"),
        Example(OfflineIntent.OPEN_APP, "открой приложение из пуша"), Example(OfflineIntent.OPEN_APP, "перейди в приложение"),
        Example(OfflineIntent.READ_PUSHES, "покажи пуши"), Example(OfflineIntent.READ_PUSHES, "что мне прилетело"),
        Example(OfflineIntent.READ_PUSHES, "посмотри последние уведомления"), Example(OfflineIntent.READ_PUSHES, "что там в уведомлениях"),
        Example(OfflineIntent.READ_PUSHES, "посмотри последние пуши и скажи вкратце"), Example(OfflineIntent.READ_PUSHES, "прочитай пуши"),
        Example(OfflineIntent.READ_PUSHES, "что там в пушах"), Example(OfflineIntent.READ_PUSHES, "покажи дайджест по пушам"),
        Example(OfflineIntent.READ_PUSHES, "что нового в уведомлениях"), Example(OfflineIntent.READ_PUSHES, "глянь уведомления"),
        Example(OfflineIntent.READ_SMS, "покажи смс"), Example(OfflineIntent.READ_SMS, "покажи сообщения"),
        Example(OfflineIntent.READ_SMS, "прочитай последние sms"), Example(OfflineIntent.READ_SMS, "что в сообщениях"),
        Example(OfflineIntent.READ_SMS, "покажи смс от банка"), Example(OfflineIntent.READ_SMS, "прочитай текстовые сообщения"),
        Example(OfflineIntent.READ_SMS, "что там в смс"), Example(OfflineIntent.READ_SMS, "покажи дайджест по смс"),
        Example(OfflineIntent.READ_SMS, "что нового в сообщениях"), Example(OfflineIntent.READ_SMS, "глянь сообщения"),
        Example(OfflineIntent.READ_MAIL, "покажи почту"), Example(OfflineIntent.READ_MAIL, "проверь письма"),
        Example(OfflineIntent.READ_MAIL, "что в сохранённой почте"), Example(OfflineIntent.READ_MAIL, "покажи последние письма"),
        Example(OfflineIntent.READ_MAIL, "прочитай письмо"), Example(OfflineIntent.READ_MAIL, "что пришло на email"),
        Example(OfflineIntent.READ_DIRS, "покажи папки"), Example(OfflineIntent.READ_DIRS, "список папок"),
        Example(OfflineIntent.READ_DIRS, "какие есть директории"), Example(OfflineIntent.READ_DIRS, "покажи все папки"),
        Example(OfflineIntent.READ_DIR, "покажи файлы в download"), Example(OfflineIntent.READ_DIR, "что в загрузках"),
        Example(OfflineIntent.READ_DIR, "покажи содержимое папки"), Example(OfflineIntent.READ_DIR, "глянь что там в загрузках"),
        Example(OfflineIntent.READ_DIR, "список файлов в documents"), Example(OfflineIntent.READ_DIR, "что лежит в папке"),
        Example(OfflineIntent.READ_DIR, "что нового в загрузках"), Example(OfflineIntent.READ_DIR, "что там в загрузках"),
        Example(OfflineIntent.READ_FILE, "что в последнем pdf"), Example(OfflineIntent.READ_FILE, "о чём последний документ"),
        Example(OfflineIntent.READ_FILES, "покажи последние файлы"), Example(OfflineIntent.READ_FILES, "какие файлы скачаны"),
        Example(OfflineIntent.READ_FILES, "покажи документы на устройстве"), Example(OfflineIntent.READ_FILES, "последние загруженные файлы"),
        Example(OfflineIntent.FIND_FILES, "найди документ с отчётом"), Example(OfflineIntent.FIND_FILES, "найди файл"),
        Example(OfflineIntent.FIND_FILES, "поищи pdf"), Example(OfflineIntent.FIND_FILES, "найди документ"),
        Example(OfflineIntent.READ_FILE, "прочитай файл /tmp/test.txt"), Example(OfflineIntent.READ_FILE, "покажи содержимое файла"),
        Example(OfflineIntent.READ_FILE, "что написано в документе"), Example(OfflineIntent.READ_FILE, "прочитай документ по пути"),
        Example(OfflineIntent.ALERT_LIST, "покажи алерты"), Example(OfflineIntent.ALERT_LIST, "список оповещений"),
        Example(OfflineIntent.ALERT_LIST, "какие алерты активны"), Example(OfflineIntent.ALERT_LIST, "покажи мои оповещения"),
        Example(OfflineIntent.ALERT_ENABLE, "выключи алерт почта"), Example(OfflineIntent.ALERT_ENABLE, "включи оповещение"),
        Example(OfflineIntent.ALERT_ENABLE, "отключи алерт"), Example(OfflineIntent.ALERT_ENABLE, "активируй оповещение"),
        Example(OfflineIntent.CAPABILITY_LIST, "какие capability доступны"), Example(OfflineIntent.CAPABILITY_LIST, "покажи capabilities"),
        Example(OfflineIntent.CAPABILITY_LIST, "список возможностей устройства"), Example(OfflineIntent.CAPABILITY_LIST, "покажи настройки capability"),
        Example(OfflineIntent.CAPABILITY_VERIFY, "проверь capability"), Example(OfflineIntent.CAPABILITY_VERIFY, "проверь возможность"),
        Example(OfflineIntent.CAPABILITY_VERIFY, "работает ли capability"), Example(OfflineIntent.CAPABILITY_VERIFY, "проверь открытие приложения"),
        Example(OfflineIntent.READ_CALENDAR, "что в календаре"), Example(OfflineIntent.READ_CALENDAR, "покажи события"),
        Example(OfflineIntent.READ_CALENDAR, "что у меня сегодня"), Example(OfflineIntent.READ_CALENDAR, "календарь на неделю"),
        Example(OfflineIntent.SEARCH_HISTORY, "что ты помнишь обо мне"), Example(OfflineIntent.SEARCH_HISTORY, "найди в истории"),
        Example(OfflineIntent.SEARCH_HISTORY, "что сохранено в памяти"), Example(OfflineIntent.SEARCH_HISTORY, "что я говорил раньше"),
        Example(OfflineIntent.UNSUPPORTED, "покажи процессы на компьютере"), Example(OfflineIntent.UNSUPPORTED, "отправь письмо"),
        Example(OfflineIntent.UNSUPPORTED, "удали файл"), Example(OfflineIntent.UNSUPPORTED, "удали письмо"),
        Example(OfflineIntent.UNSUPPORTED, "отправь сообщение в telegram"), Example(OfflineIntent.UNSUPPORTED, "найди в интернете"),
        Example(OfflineIntent.UNSUPPORTED, "расскажи анекдот"), Example(OfflineIntent.UNSUPPORTED, "что такое квантовая физика"),
        Example(OfflineIntent.UNSUPPORTED, "сделай сложный анализ документов"), Example(OfflineIntent.UNSUPPORTED, "отправь задание на компьютер")
    )

    private val summaryRx = Regex("вкратце|кратко|что там|что важного|суть|основное|дайджест|сводка|главное|о чем|о чём", RegexOption.IGNORE_CASE)

    private fun tokens(text: String): List<String> {
        val words = text.lowercase().replace('ё', 'е')
            .replace(Regex("[^a-zа-я0-9/._-]+"), " ")
            .trim().split(Regex("\\s+")).filter { it.isNotBlank() }
        val bigrams = words.zipWithNext { a, b -> "$a $b" }
        val trigrams = words.filter { it.length >= 4 }.flatMap { w ->
            (0..w.length - 3).map { i -> "~" + w.substring(i, i + 3) }
        }
        return words + bigrams + trigrams
    }

    private val model by lazy {
        val counts = mutableMapOf<OfflineIntent, MutableMap<String, Int>>()
        val totals = mutableMapOf<OfflineIntent, Int>()
        val vocab = mutableSetOf<String>()
        for (e in examples) {
            val bag = counts.getOrPut(e.intent) { mutableMapOf() }
            for (t in tokens(e.text)) {
                bag[t] = (bag[t] ?: 0) + 1
                totals[e.intent] = (totals[e.intent] ?: 0) + 1
                vocab += t
            }
        }
        Triple(counts, totals, vocab.size.coerceAtLeast(1))
    }

    fun classify(raw: String): OfflineClassification {
        val summary = summaryRx.containsMatchIn(raw)
        val normalized = raw.lowercase().replace('ё', 'е').trim().trim('.', '!', '?')
        examples.firstOrNull { it.text.equals(normalized, ignoreCase = true) }?.let {
            return OfflineClassification(it.intent, 1.0, summary)
        }
        if (raw.contains("Выбранное событие:", ignoreCase = true)) {
            return OfflineClassification(OfflineIntent.SELECTED_EVENT, 1.0, summary)
        }
        val (counts, totals, vocabSize) = model
        val input = tokens(raw)
        if (input.isEmpty()) return OfflineClassification(OfflineIntent.UNSUPPORTED, 1.0, summary)
        val scores = counts.keys.map { intent ->
            val bag = counts[intent].orEmpty()
            val denominator = (totals[intent] ?: 0) + vocabSize
            val score = input.sumOf { t -> ln(((bag[t] ?: 0) + 1).toDouble() / denominator) }
            intent to score
        }.sortedByDescending { it.second }
        val top = scores[0]; val second = scores[1]
        val topP = exp(top.second - scores.maxOf { it.second })
        val norm = scores.sumOf { exp(it.second - scores.maxOf { it.second }) }
        val probability = topP / norm
        val margin = top.second - second.second
        val uncertain = probability < 0.35 || (margin < 0.6 && top.first != OfflineIntent.UNSUPPORTED)
        return OfflineClassification(if (uncertain) OfflineIntent.UNSUPPORTED else top.first, probability, summary)
    }
}
