package org.flottille.app

import android.content.Context

/**
 * The words written in a conversation's composer and not sent, kept on the phone until they are: an
 * update ends the app, as Android does when it wants. Its pictures and its quotes are not kept.
 */
class Drafts(context: Context) {
    private val prefs = context.getSharedPreferences("drafts", Context.MODE_PRIVATE)

    operator fun get(key: SessionKey): String = prefs.getString(name(key), null).orEmpty()

    operator fun set(key: SessionKey, words: String) =
        prefs.edit().apply { if (words.isEmpty()) remove(name(key)) else putString(name(key), words) }.apply()

    /** The phone left its hub: nothing of its conversations stays. */
    fun clear() = prefs.edit().clear().apply()

    private fun name(key: SessionKey) = "${key.machine}\n${key.agent}"
}
