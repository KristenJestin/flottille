package org.flottille.app

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.core.app.RemoteInput
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import org.flottille.core.MachineState
import org.flottille.core.Notice
import org.flottille.core.Phone
import org.flottille.core.PhoneException
import org.flottille.core.Reply

/**
 * An answer from a notification (Allow or Deny, a question's choice, the user's own words), with the
 * app killed and the phone asleep (`docs/remote.md`, "Notifications"): the connection is held while
 * the answer goes, the machine is waited for until it is linked, and the answer is signed and sent
 * within the seconds Android gives a receiver. Not exported: only the app's own notifications reach
 * it.
 */
class AnswerReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val notice = noticeOf(intent) ?: return
        val what = intent.getStringExtra(EXTRA_WHAT) ?: return
        val choice = intent.getStringExtra(EXTRA_CHOICE)
        val written = RemoteInput.getResultsFromIntent(intent)?.getCharSequence(WRITTEN)?.toString().orEmpty()
        if (what == WRITE && written.isBlank()) return
        val app = context.applicationContext as FlottilleApplication
        val phone = app.phone
        val decides = what == "allow" || what == "deny"
        val toBot = !decides && notice.question == 0L
        // The service comes back with the process, and keeps the phone reachable after the answer.
        HubService.start(context)
        val uncut = app.updates?.uncut ?: Uncut()
        val pending = goAsync()
        CoroutineScope(Dispatchers.Default).launch {
            val hold = phone.keepConnected()
            var asked = false
            try {
                // The answer within the wait too: past the seconds Android gives, the process may go.
                withTimeout(ANSWER_WAIT) {
                    uncut.going(Until.Answered) {
                        phone.views().first { view -> view.machines.any { it.name == notice.machine && it.state == MachineState.Online } }
                        asked = true
                        when {
                            decides -> phone.answer(notice.machine, notice.request, what == "allow", notice.words)
                            toBot -> phone.reply(notice.machine, notice.session, written, "user-" + UUID.randomUUID().toString().replace("-", ""))
                            else -> phone.answerAsk(notice.machine, notice.session, notice.question, listOf(Reply(listOfNotNull(choice), written)))
                        }
                    }
                }
                if (what == WRITE) app.notices.written(notice, phone.view) else app.notices.handled(notice.machine, notice.notification)
                if (toBot) read(phone, notice)
            } catch (refused: PhoneException) {
                // Decided already, elsewhere: nothing waits any more. An answer to a question was not
                // taken then: it is said.
                if (decides && refused.gone) app.notices.handled(notice.machine, notice.notification) else app.notices.failed(notice, refused.why, phone.view, refused.unanswered, written)
            } catch (late: TimeoutCancellationException) {
                val why = if (asked) "${notice.machine} does not answer" else "${notice.machine} could not be reached"
                app.notices.failed(notice, why, phone.view, unsure = asked, written)
            } finally {
                hold.close()
                pending.finish()
            }
        }
    }

    /** The bot's message the user answered is read, everywhere; it was sent whether or not this is known. */
    private suspend fun read(phone: Phone, notice: Notice) {
        try {
            withTimeoutOrNull(READ_WAIT) { phone.readNotice(notice.machine, notice.notification) }
        } catch (refused: PhoneException) {
            // It stays unread, as one never opened.
        }
    }

    companion object {
        /** Less than the ten seconds Android gives a receiver that went on in the background, both. */
        private const val ANSWER_WAIT = 8_000L
        private const val READ_WAIT = 1_000L

        /** The answer that is the user's own words, and where Android puts them. */
        const val WRITE = "write"
        const val WRITTEN = "org.flottille.app.ANSWER_WRITTEN"
        private const val ACTION_ANSWER = "org.flottille.app.ANSWER"
        private const val EXTRA_WHAT = "org.flottille.app.ANSWER_WHAT"
        private const val EXTRA_CHOICE = "org.flottille.app.ANSWER_CHOICE"
        private const val EXTRA_MACHINE = "org.flottille.app.ANSWER_MACHINE"
        private const val EXTRA_NOTIFICATION = "org.flottille.app.ANSWER_NOTIFICATION"
        private const val EXTRA_KIND = "org.flottille.app.ANSWER_KIND"
        private const val EXTRA_SESSION = "org.flottille.app.ANSWER_SESSION"
        private const val EXTRA_TITLE = "org.flottille.app.ANSWER_TITLE"
        private const val EXTRA_REQUEST = "org.flottille.app.ANSWER_NUMBER"
        private const val EXTRA_WORDS = "org.flottille.app.ANSWER_WORDS"
        private const val EXTRA_QUESTION = "org.flottille.app.ANSWER_QUESTION"

        /** The intent of the answer [what] to [notice]: `allow`, `deny`, a [choice]'s or [WRITE]. */
        fun pending(context: Context, notice: Notice, what: String, choice: String? = null): PendingIntent =
            PendingIntent.getBroadcast(
                context,
                0,
                Intent(context, AnswerReceiver::class.java)
                    .setAction(ACTION_ANSWER)
                    .setData(noticeUri(notice, what))
                    .putExtra(EXTRA_WHAT, what)
                    .putExtra(EXTRA_CHOICE, choice)
                    .putExtra(EXTRA_MACHINE, notice.machine)
                    .putExtra(EXTRA_NOTIFICATION, notice.notification)
                    .putExtra(EXTRA_KIND, notice.kind)
                    .putExtra(EXTRA_SESSION, notice.session)
                    .putExtra(EXTRA_TITLE, notice.title)
                    .putExtra(EXTRA_REQUEST, notice.request)
                    .putExtra(EXTRA_WORDS, notice.words)
                    .putExtra(EXTRA_QUESTION, notice.question),
                // Android adds what the user wrote to the intent: that one alone can be changed.
                (if (what == WRITE) PendingIntent.FLAG_MUTABLE else PendingIntent.FLAG_IMMUTABLE) or PendingIntent.FLAG_UPDATE_CURRENT,
            )

        /** What an answer needs of its notice, which a process that was killed no longer holds. */
        private fun noticeOf(intent: Intent): Notice? {
            fun said(name: String) = intent.getStringExtra(name).orEmpty()
            return Notice(
                machine = intent.getStringExtra(EXTRA_MACHINE) ?: return null,
                notification = intent.getLongExtra(EXTRA_NOTIFICATION, 0),
                kind = said(EXTRA_KIND),
                session = said(EXTRA_SESSION),
                title = said(EXTRA_TITLE),
                excerpt = "",
                request = intent.getLongExtra(EXTRA_REQUEST, 0),
                words = said(EXTRA_WORDS),
                question = intent.getLongExtra(EXTRA_QUESTION, 0),
            )
        }
    }
}
