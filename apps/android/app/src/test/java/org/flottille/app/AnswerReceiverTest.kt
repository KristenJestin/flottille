package org.flottille.app

import android.app.NotificationManager
import android.content.Context
import androidx.test.core.app.ApplicationProvider
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Notice
import org.flottille.core.PhoneView
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** An answer from a notification, while the app's update is being installed (#2455). */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class AnswerReceiverTest {
    private val context: Context = ApplicationProvider.getApplicationContext()
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val phone = FakePhone(PhoneView(role = "controller", name = "pixel", machines = listOf(Machine("laptop", MachineState.Online, 0))))
    private val uncut = Uncut(settleMs = 0)
    private val drafts = Drafts(context)
    private val draft = Drafts.message(SessionKey("laptop", "b1"))
    private val report = Notice("laptop", 4, "report", "b1", "Dora", "The build is green", 0)

    private fun TestScope.reply(words: String) = launch {
        AnswerReceiver.answer(phone, Notices(context), uncut, drafts, report, AnswerReceiver.WRITE, null, words)
    }

    @Test
    fun a_reply_from_a_notification_waits_for_an_update_with_its_words_kept() = runTest {
        drafts[draft] = "begun in the app"
        uncut.close {}
        val sending = reply("and the tests")
        // Longer than an answer is waited for: the update is no machine out of reach.
        testScheduler.advanceTimeBy(15_000)
        assertEquals(emptyList<String>(), phone.replied)
        assertEquals("ended now, the next version has them", "begun in the app\nand the tests", drafts[draft])
        assertEquals("nothing is said to have failed", 0, manager.activeNotifications.size)
        uncut.reopen()
        sending.join()
        assertEquals(listOf("and the tests"), phone.replied)
        assertEquals("begun in the app", drafts[draft])
    }

    @Test
    fun a_reply_that_is_not_sent_is_a_draft_of_its_session() = runTest {
        phone.refusals["reply"] = "the link to laptop ended"
        reply("and the tests").join()
        assertEquals("and the tests", drafts[draft])
        assertEquals(1, manager.activeNotifications.size)
    }
}
