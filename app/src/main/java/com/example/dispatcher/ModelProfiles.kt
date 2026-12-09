package com.example.dispatcher

import android.content.Context
import android.content.SharedPreferences
import org.json.JSONArray
import org.json.JSONObject

/** Именованный профиль любого OpenAI-совместимого провайдера. */
data class ModelProfile(
    val id: Long,
    val name: String = "",
    val url: String = "",
    val key: String = "",
    val model: String = "",
    val effort: String = ModelSettings.DEFAULT_EFFORT
)

/**
 * Профили модели. Весь JSON, включая API-ключи, хранится через [SecurePrefs].
 * Старые одиночные настройки остаются синхронизированными для текущих вызовов модели.
 */
object ModelProfiles {
    const val KEY_PROFILES = "model_profiles"
    const val KEY_ACTIVE = "model_profile_active"

    fun toJson(profiles: List<ModelProfile>): String = JSONArray().apply {
        profiles.forEach { profile ->
            put(JSONObject()
                .put("id", profile.id)
                .put("name", profile.name)
                .put("url", profile.url)
                .put("key", profile.key)
                .put("model", profile.model)
                .put("effort", profile.effort))
        }
    }.toString()

    fun fromJson(raw: String?): List<ModelProfile> {
        if (raw.isNullOrBlank()) return emptyList()
        return runCatching {
            val array = JSONArray(raw)
            (0 until array.length()).mapNotNull { index ->
                val o = array.optJSONObject(index) ?: return@mapNotNull null
                ModelProfile(
                    id = o.optLong("id"),
                    name = optText(o, "name"),
                    url = optText(o, "url"),
                    key = optText(o, "key"),
                    model = optText(o, "model"),
                    effort = optText(o, "effort").ifBlank { ModelSettings.DEFAULT_EFFORT }
                )
            }
        }.getOrDefault(emptyList())
    }

    /** При первом чтении переносит прежние одиночные настройки в профиль «Основной». */
    fun load(context: Context, prefs: SharedPreferences): List<ModelProfile> {
        val storedRaw = SecurePrefs.read(context, prefs, KEY_PROFILES, "")
        if (storedRaw.isNotBlank()) {
            val stored = fromJson(storedRaw)
            val normalized = stored.map { if (it.effort.isBlank()) it.copy(effort = ModelSettings.DEFAULT_EFFORT) else it }
            if (normalized != stored) {
                save(context, prefs, normalized)
                normalized.firstOrNull { it.id == prefs.getLong(KEY_ACTIVE, 0L) }?.let {
                    applyActive(context, prefs, it)
                }
            }
            return normalized
        }

        val profile = ModelProfile(
            id = 1L,
            name = "Основной",
            url = prefs.getString(Prefs.KEY_BASE_URL, "").orEmpty(),
            key = SecurePrefs.read(context, prefs, Prefs.KEY_API, ""),
            model = prefs.getString(Prefs.KEY_MODEL, ModelSettings.DEFAULT_MODEL).orEmpty(),
            effort = prefs.getString(Prefs.KEY_REASONING_EFFORT, ModelSettings.DEFAULT_EFFORT).orEmpty()
                .ifBlank { ModelSettings.DEFAULT_EFFORT }
        )
        return listOf(profile).also {
            save(context, prefs, it)
            prefs.edit().putLong(KEY_ACTIVE, profile.id).apply()
            applyActive(context, prefs, profile)
        }
    }

    /** Активный профиль; при повреждённом id выбирает первый и восстанавливает настройку. */
    fun active(context: Context, prefs: SharedPreferences): ModelProfile {
        val profiles = load(context, prefs)
        val activeId = prefs.getLong(KEY_ACTIVE, 0L)
        val profile = active(profiles, activeId)
            ?: return ModelProfile(0L) // пустое состояние после удаления последнего профиля
        return if (profile.id == activeId) profile
        else select(context, prefs, profile.id) ?: profile
    }

    fun active(profiles: List<ModelProfile>, activeId: Long): ModelProfile? =
        profiles.firstOrNull { it.id == activeId } ?: profiles.firstOrNull()

    fun save(context: Context, prefs: SharedPreferences, profiles: List<ModelProfile>) {
        SecurePrefs.write(context, prefs, KEY_PROFILES, toJson(profiles))
    }

    /** Выбирает профиль и применяет его к прежним ключам настроек. */
    fun select(context: Context, prefs: SharedPreferences, id: Long): ModelProfile? {
        val profile = load(context, prefs).firstOrNull { it.id == id } ?: return null
        prefs.edit().putLong(KEY_ACTIVE, id).apply()
        applyActive(context, prefs, profile)
        return profile
    }

    fun applyActive(context: Context, prefs: SharedPreferences, profile: ModelProfile) {
        prefs.edit()
            .putString(Prefs.KEY_BASE_URL, profile.url)
            .putString(Prefs.KEY_MODEL, profile.model)
            .putString(Prefs.KEY_REASONING_EFFORT, profile.effort)
            .apply()
        SecurePrefs.write(context, prefs, Prefs.KEY_API, profile.key)
    }

    /** Добавляет пустой профиль, не меняя активный. */
    fun add(profiles: List<ModelProfile>): List<ModelProfile> {
        val id = (profiles.maxOfOrNull { it.id } ?: 0L) + 1L
        return profiles + ModelProfile(id = id)
    }

    fun add(context: Context, prefs: SharedPreferences): ModelProfile {
        val updated = add(load(context, prefs))
        save(context, prefs, updated)
        return updated.last()
    }

    /** Удаление допускает пустой список: пользователь затем добавляет новый профиль. */
    fun remove(profiles: List<ModelProfile>, id: Long): List<ModelProfile> =
        profiles.filterNot { it.id == id }

    fun remove(context: Context, prefs: SharedPreferences, id: Long): List<ModelProfile> {
        val profiles = load(context, prefs)
        val updated = remove(profiles, id)
        if (updated.size == profiles.size) return profiles
        save(context, prefs, updated)
        val activeId = prefs.getLong(KEY_ACTIVE, 0L)
        if (updated.isEmpty()) {
            prefs.edit().putLong(KEY_ACTIVE, 0L)
                .putString(Prefs.KEY_BASE_URL, "")
                .putString(Prefs.KEY_MODEL, "")
                .putString(Prefs.KEY_REASONING_EFFORT, "")
                .apply()
            SecurePrefs.write(context, prefs, Prefs.KEY_API, "")
        } else if (updated.none { it.id == activeId }) {
            select(context, prefs, updated.first().id)
        }
        return updated
    }

    fun update(profiles: List<ModelProfile>, profile: ModelProfile): List<ModelProfile> =
        profiles.map { if (it.id == profile.id) profile else it }

    fun update(context: Context, prefs: SharedPreferences, profile: ModelProfile): List<ModelProfile> {
        val profiles = load(context, prefs)
        if (profiles.none { it.id == profile.id }) return profiles
        val updated = update(profiles, profile)
        save(context, prefs, updated)
        if (prefs.getLong(KEY_ACTIVE, 0L) == profile.id) applyActive(context, prefs, profile)
        return updated
    }

    private fun optText(o: JSONObject, key: String): String =
        if (!o.has(key) || o.isNull(key)) "" else o.optString(key, "")
}
