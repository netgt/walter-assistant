package com.example.dispatcher

import android.content.SharedPreferences

enum class WorkMode { ONLINE, OFFLINE }

object WorkModeStore {
    private const val KEY = "work_mode"
    fun get(prefs: SharedPreferences): WorkMode =
        if (prefs.getString(KEY, WorkMode.ONLINE.name) == WorkMode.OFFLINE.name) WorkMode.OFFLINE else WorkMode.ONLINE

    fun set(prefs: SharedPreferences, mode: WorkMode): WorkMode {
        prefs.edit().putString(KEY, mode.name).apply()
        return mode
    }
}
