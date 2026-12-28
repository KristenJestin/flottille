package org.flottille.app

import android.content.Context
import org.flottille.core.Ask
import org.flottille.core.ListedProject
import org.json.JSONObject

/**
 * A passage of a document typed and not `Done`: its [words], in the place [place] of the text [from], which
 * they are written in, whatever the document says since. [agent] handed the document.
 */
data class Typed(val machine: String, val agent: String, val document: String, val title: String, val from: String, val place: Int, val words: String) {
    val key: String get() = "$machine\n$document"
}

/**
 * The words the user wrote and did not send (a message, the first one of a new session, an answer),
 * kept on the phone until they are: an update ends the app, as Android does when it wants. Its
 * quotes are kept as text, its pictures are not, and what was left for a month goes, but what was typed in a
 * document, which is said first ([Typed]).
 */
class Drafts(context: Context, private val now: () -> Long = System::currentTimeMillis) {
    private val prefs = context.getSharedPreferences("drafts", Context.MODE_PRIVATE)

    init {
        val old = prefs.all.filter { (key, kept) -> !key.startsWith("document") && now() - (kept.toString().substringBefore('\n').toLongOrNull() ?: 0) > KEPT_MS }
        if (old.isNotEmpty()) prefs.edit().apply { old.keys.forEach(::remove) }.apply()
    }

    operator fun get(key: String): String = prefs.getString(key, null)?.substringAfter('\n').orEmpty()

    operator fun set(key: String, words: String) =
        prefs.edit().apply { if (words.isEmpty()) remove(key) else putString(key, "${now()}\n$words") }.apply()

    /** The answer to [ask] is sent: nothing written of it stays. */
    fun answered(ask: Ask) = ask.questions.indices.forEach { this[answer(ask, it)] = "" }

    /** What was typed in the document [document] of [machine] and is not `Done`. */
    fun typed(machine: String, document: String): Typed? = typed("$machine\n$document")

    /** All of it, of every document. */
    fun typed(): List<Typed> = prefs.all.keys.filter { it.startsWith(DOCUMENT) }.mapNotNull { typed(it.removePrefix(DOCUMENT)) }

    /** The text a passage is typed in, whole and once: its words come after ([type]), at each pause. */
    fun open(typed: Typed) {
        this[DOCUMENT_TEXT + typed.key] = typed.from
    }

    /** The words of a passage, whose text [open] kept. */
    fun type(typed: Typed) {
        val kept = JSONObject().put("machine", typed.machine).put("agent", typed.agent).put("document", typed.document)
            .put("title", typed.title).put("place", typed.place).put("words", typed.words)
        this[DOCUMENT + typed.key] = kept.toString()
    }

    /** It is the core's now, or the user let it go. */
    fun untype(machine: String, document: String) {
        this[DOCUMENT + "$machine\n$document"] = ""
        this[DOCUMENT_TEXT + "$machine\n$document"] = ""
    }

    private fun typed(key: String): Typed? = this[DOCUMENT + key].takeIf { it.isNotEmpty() }?.let(::JSONObject)?.let {
        Typed(it.getString("machine"), it.getString("agent"), it.getString("document"), it.getString("title"), this[DOCUMENT_TEXT + key], it.getInt("place"), it.getString("words"))
    }

    /** What was written is on the disk as this returns. */
    fun flush() {
        prefs.edit().commit()
    }

    /** The phone left its hub: nothing of its conversations stays. */
    fun clear() = prefs.edit().clear().apply()

    companion object {
        const val KEPT_MS = 30L * 24 * 60 * 60 * 1000

        private const val DOCUMENT = "document\n"
        private const val DOCUMENT_TEXT = "document-text\n"

        fun message(key: SessionKey) = "message\n${key.machine}\n${key.agent}"

        fun start(project: ListedProject) = "start\n${project.machine}\n${project.name}"

        fun answer(ask: Ask, question: Int) = answer(ask.machine, ask.agent, ask.asked, question)

        fun answer(machine: String, agent: String, asked: Long, question: Int) = "answer\n$machine\n$agent\n$asked\n$question"
    }
}
