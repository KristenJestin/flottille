package org.flottille.app

import android.content.Context
import org.flottille.core.Ask
import org.flottille.core.ListedProject

/**
 * The words the user wrote and did not send (a message, the first one of a new session, an answer),
 * kept on the phone until they are: an update ends the app, as Android does when it wants. Its
 * pictures and its quotes are not kept, and what was left for a month goes.
 */
class Drafts(context: Context, private val now: () -> Long = System::currentTimeMillis) {
    private val prefs = context.getSharedPreferences("drafts", Context.MODE_PRIVATE)

    init {
        val old = prefs.all.filterValues { now() - (it.toString().substringBefore('\n').toLongOrNull() ?: 0) > KEPT_MS }
        if (old.isNotEmpty()) prefs.edit().apply { old.keys.forEach(::remove) }.apply()
    }

    operator fun get(key: String): String = prefs.getString(key, null)?.substringAfter('\n').orEmpty()

    operator fun set(key: String, words: String) =
        prefs.edit().apply { if (words.isEmpty()) remove(key) else putString(key, "${now()}\n$words") }.apply()

    /** The answer to [ask] is sent: nothing written of it stays. */
    fun answered(ask: Ask) = ask.questions.indices.forEach { this[answer(ask, it)] = "" }

    /** What was written is on the disk as this returns. */
    fun flush() {
        prefs.edit().commit()
    }

    /** The phone left its hub: nothing of its conversations stays. */
    fun clear() = prefs.edit().clear().apply()

    companion object {
        const val KEPT_MS = 30L * 24 * 60 * 60 * 1000

        fun message(key: SessionKey) = "message\n${key.machine}\n${key.agent}"

        fun start(project: ListedProject) = "start\n${project.machine}\n${project.name}"

        fun answer(ask: Ask, question: Int) = answer(ask.machine, ask.agent, ask.asked, question)

        fun answer(machine: String, agent: String, asked: Long, question: Int) = "answer\n$machine\n$agent\n$asked\n$question"
    }
}
