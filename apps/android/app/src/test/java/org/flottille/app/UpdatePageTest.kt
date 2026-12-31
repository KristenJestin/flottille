package org.flottille.app

import android.content.Context
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasProgressBarRangeInfo
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.text.AnnotatedString
import androidx.test.core.app.ApplicationProvider
import java.io.ByteArrayInputStream
import java.io.IOException
import java.io.InputStream
import java.time.ZoneId
import java.time.ZoneOffset
import java.util.concurrent.CountDownLatch
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import org.flottille.core.Ask
import org.flottille.core.AskOption
import org.flottille.core.AskQuestion
import org.flottille.core.Conversation
import org.flottille.core.ListedProject
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.SessionRow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The update as the screens say it (#2384): a row of the first page and one of Settings lead to its page. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class UpdatePageTest {
    @get:Rule
    val rule = createComposeRule()

    private val context: Context = ApplicationProvider.getApplicationContext()
    private val fake = FakeUpdate(context)
    private val model = fake.model()
    private val old = "server runs Flottille 0.6.1 (protocol 1), this machine 0.7.5 (protocol 2): update one of them (flottille update)"

    /** The session a notification that was tapped opens. */
    private var tapped by mutableStateOf<SessionKey?>(null)

    private fun start(state: MachineState = MachineState.Online, why: String = "", updates: UpdateModel? = model, browser: UriHandler? = null): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", state, 0, why), Machine("laptop", MachineState.Online, 0)),
                projects = listOf(Project("atlas", listOf(SessionRow("laptop", "a1", "Fix the login", "idle", 5)))),
            ),
        )
        phone.pages["a1"] = Conversation("laptop", "a1", "Fix the login", "auto", false, false, false, false, emptyList(), emptyList())
        rule.setContent {
            CompositionLocalProvider(LocalUriHandler provides (browser ?: LocalUriHandler.current)) {
                FlottilleApp(phone = phone, zone = ZoneOffset.UTC, updates = updates, open = tapped, onOpened = { tapped = null })
            }
        }
        rule.runOnIdle { updates?.inFront() }
        return phone
    }

    /** The words of [tag], without the joiners that keep a version whole. */
    private fun read(tag: String): String =
        rule.onNodeWithTag(tag).fetchSemanticsNode().config[SemanticsProperties.Text].joinToString(" ").replace("\u2060", "")

    private fun title(words: String) = assertEquals(words, read("update-title"))

    private fun said(words: String) = assertEquals(words, read("update-said"))

    private fun button(words: String?) {
        rule.waitForIdle()
        if (words == null) rule.onNodeWithTag("update-action").assertDoesNotExist() else rule.onNodeWithTag("update-action").assertTextEquals(words)
    }

    private fun there(tag: String, there: Boolean) {
        val node = rule.onNodeWithTag(tag)
        if (there) node.assertIsDisplayed() else node.assertDoesNotExist()
    }

    /** From Settings to the update's page. */
    private fun open() {
        rule.onNodeWithTag("open-settings").performClick()
        rule.onNodeWithTag("update-row").performClick()
    }

    private fun leave() {
        rule.onNodeWithTag("update-back").performClick()
        rule.onNodeWithTag("settings-back").performClick()
    }

    @Test
    fun the_first_page_and_settings_say_it_on_a_row_that_leads_to_its_page() {
        start()
        assertEquals("Flottille 0.7.5-beta.2 is out See what's new", read("update-line"))
        rule.onNodeWithTag("update-line").performClick()
        title("0.7.5-beta.2 is out")
        said("1 MB")
        rule.onNodeWithText("Remote").assertIsDisplayed()
        rule.onNodeWithText("The phone updates itself.").assertIsDisplayed()
        rule.onNodeWithText("#12", substring = true).assertDoesNotExist()
        rule.onNodeWithTag("update-back").performClick()
        there("update-page", false)

        rule.onNodeWithTag("open-settings").performClick()
        assertEquals("0.7.5-beta.2 is out 1 MB", read("update-row"))
        rule.onNodeWithTag("update-row").performClick()
        title("0.7.5-beta.2 is out")
        rule.onNodeWithTag("update-back").performClick()
        there("settings", true)
    }

    @Test
    fun skipping_a_version_is_on_its_page() {
        start()
        open()
        rule.onNodeWithTag("update-skip").performClick()
        title("0.7.5-beta.1")
        said("0.7.5-beta.2 skipped")
        there("update-skip", false)
        there("update-notes", false)
        // Asked, it is there again.
        button("Check")
        rule.onNodeWithTag("update-action").performClick()
        title("0.7.5-beta.2 is out")
        rule.onNodeWithTag("update-skip").performClick()
        leave()
        rule.onNodeWithTag("update-line").assertDoesNotExist()
    }

    @Test
    fun the_update_s_page_has_one_button_for_each_state() {
        fake.allowed = false
        start()
        open()
        button("Update")
        rule.onNodeWithTag("update-action").performClick()
        said("Android asks once")
        assertEquals("Allow Flottille to install apps: that is how it installs its own update.", read("update-note"))
        button("Allow")
        there("update-skip", true)

        fake.allowed = true
        fake.archive = null
        rule.runOnIdle { model.inFront() }
        said("Not installed")
        assertEquals("The file is not Flottille's. It was deleted.", read("update-note"))
        button(null)
        there("update-skip", false)

        // Looked for again, the version is offered.
        fake.archive = FakeUpdate.identity(FakeUpdate.CODE + 1)
        fake.apk = { ByteArrayInputStream(FakeUpdate.APK.copyOf(1000)) }
        rule.runOnIdle { model.check() }
        rule.onNodeWithTag("update-action").performClick()
        said("The download stopped")
        button("Try again")
        fake.apk = { ByteArrayInputStream(FakeUpdate.APK) }
        rule.onNodeWithTag("update-action").performClick()
        title("Installing 0.7.5-beta.2")
        said("Flottille closes for a moment")
        button(null)
        var opened = 0
        rule.runOnIdle { model.asks(fake.session) { opened++ } }
        said("Android asks you to confirm")
        button("Continue")
        rule.onNodeWithTag("update-action").performClick()
        rule.runOnIdle { assertEquals(2, opened) }
        rule.runOnIdle { model.outcome(fake.session, Outcome.Failed) }
        said("Android did not install it")
        button("Try again")

        fake.listing = null
        rule.runOnIdle { model.check() }
        title("0.7.5-beta.1")
        said("GitHub could not be reached")
        button("Check")
        fake.listing = "[]"
        rule.onNodeWithTag("update-action").performClick()
        said("The newest version")
        button("Check")
        fake.limited = fake.now + 3_600_000
        rule.onNodeWithTag("update-action").performClick()
        said("Look again after ${timeOfDay(fake.limited!!, ZoneId.systemDefault())}")
        assertEquals("GitHub was asked too much from this network.", read("update-note"))
        button(null)
    }

    @Test
    fun a_download_says_how_much_came_and_stops_on_its_page() {
        // It comes to two fifths, and waits there.
        val rest = CountDownLatch(1)
        val some = FakeUpdate.APK.size * 2 / 5
        fake.apk = {
            object : InputStream() {
                private var at = 0

                override fun read(): Int = throw IOException("read by blocks")

                override fun read(into: ByteArray, from: Int, count: Int): Int {
                    if (at == some) rest.await().also { throw IOException("connection reset") }
                    val part = minOf(count, some - at)
                    FakeUpdate.APK.copyInto(into, from, at, at + part)
                    at += part
                    return part
                }
            }
        }
        val slow = fake.model(io = Dispatchers.IO)
        start(updates = slow)
        rule.waitUntil(10_000) { slow.state is UpdateState.Offered }
        open()
        rule.onNodeWithTag("update-action").performClick()
        rule.waitUntil(10_000) { slow.progress >= 0.4f }
        fake.now += STOPPABLE_MS
        title("Downloading 0.7.5-beta.2")
        button("Stop")
        there("update-skip", false)
        rule.onNode(hasProgressBarRangeInfo(ProgressBarRangeInfo(slow.progress, 0f..1f)) and hasAnyAncestor(hasTestTag("update-page"))).assertExists()
        rule.onNodeWithTag("update-action").performClick()
        title("0.7.5-beta.2 is out")
        button("Update")
        rest.countDown()
    }

    @Test
    fun open_on_github_shows_only_where_nothing_else_is_left() {
        val opened = mutableListOf<String>()
        start(browser = object : UriHandler {
            override fun openUri(uri: String) {
                opened += uri
            }
        })
        open()
        there("update-github", false)
        fun left(words: String, change: () -> Unit, back: () -> Unit) {
            change()
            rule.onNodeWithTag("update-action").performClick()
            said(words)
            button(null)
            rule.onNodeWithTag("update-github").performClick()
            assertEquals(Published.page(AppVersion(0, 7, 5, "beta", 2)), opened.removeAt(0))
            back()
            rule.runOnIdle { model.check() }
            there("update-github", false)
        }
        left("Not installed", { fake.archive = null }, { fake.archive = FakeUpdate.identity(FakeUpdate.CODE + 1) })
        left("Not downloaded", { fake.redirect = "https://files.example.org/apk" }, { fake.redirect = FakeUpdate.STORED })
        left("No longer there", { fake.gone = true }, { fake.gone = false })
        // One not yet for phones: the user can look again too.
        fake.listing = FakeUpdate.listing(FakeUpdate.release("0.7.5-beta.3", apk = false))
        rule.runOnIdle { model.check() }
        said("0.7.5-beta.3 is out, not yet for phones")
        button("Check")
        rule.onNodeWithTag("update-github").performClick()
        assertEquals(listOf(Published.page(AppVersion(0, 7, 5, "beta", 3))), opened)
    }

    @Test
    fun the_newest_version_is_said_only_when_the_app_knows_it() {
        // Unasked, a look that failed is not said; nor is anything of the newest version.
        fake.listing = null
        start()
        open()
        title("0.7.5-beta.1")
        said("Not checked yet")
        button("Check")
        // One that is out, but not for phones.
        fake.listing = FakeUpdate.listing(FakeUpdate.release("0.7.5-beta.2", apk = false))
        fake.now += RETRY_MS
        rule.runOnIdle { model.inFront() }
        said("Checked just now")
        fake.listing = "[]"
        rule.onNodeWithTag("update-action").performClick()
        said("The newest version")
        // Later, GitHub out of reach: it may no longer be.
        fake.listing = null
        fake.now += LOOK_EVERY_MS
        rule.runOnIdle { model.inFront() }
        said("Checked 6 h ago")
        // Its limit passes: nothing more is known.
        fake.limited = fake.now + RETRY_MS
        rule.onNodeWithTag("update-action").performClick()
        fake.now += RETRY_MS
        fake.limited = null
        rule.runOnIdle { model.inFront() }
        said("Checked 6 h ago")
    }

    @Test
    fun an_update_that_waits_can_be_put_off_on_its_page() {
        start()
        open()
        there("update-later", false)
        val shared = model.uncut.hold(Until.Placed)
        rule.onNodeWithTag("update-action").performClick()
        said("Installs once your picture is placed")
        there("update-skip", false)
        rule.onNodeWithTag("update-later").performClick()
        title("0.7.5-beta.2 is out")
        said("Downloaded")
        button("Update")
        there("update-later", false)
        shared.close()
        rule.runOnIdle { assertEquals(0, fake.installed.size) }
    }

    @Test
    fun a_tapped_notification_opens_its_session_over_settings_and_the_update() {
        start()
        // Twice: the same session's next one opens it again.
        repeat(2) {
            open()
            rule.runOnIdle { tapped = SessionKey("laptop", "a1") }
            there("page", true)
            there("update-page", false)
            there("settings", false)
            rule.onNodeWithTag("page-back").performClick()
            there("page", false)
        }
    }

    @Test
    fun what_ends_while_nothing_is_drawn_lets_go() {
        val uncut = Uncut(settleMs = 0)
        var held by mutableStateOf(true)
        rule.setContent { CompositionLocalProvider(LocalUncut provides uncut) { Holding(Until.File) { held } } }
        rule.waitForIdle()
        var closed = false
        CoroutineScope(Dispatchers.Unconfined).launch {
            uncut.close {}
            closed = true
        }
        assertFalse(closed)
        // No frame, as in the background: a millisecond is less than one.
        rule.mainClock.autoAdvance = false
        rule.runOnUiThread {
            held = false
            Snapshot.sendApplyNotifications()
        }
        rule.mainClock.advanceTimeBy(1, ignoreFrameDuration = true)
        assertTrue(closed)
    }

    @Test
    fun what_goes_together_is_said_before_the_update() {
        start(MachineState.NeedsUpdate, old)
        open()
        there("update-together", true)
        rule.onNodeWithText("Runs 0.6.1: update it too, or your phone no longer reaches it.").assertIsDisplayed()
        rule.onNode(hasText("laptop") and hasAnyAncestor(hasTestTag("update-page"))).assertDoesNotExist()
        button("Update")
    }

    @Test
    fun a_phone_whose_machines_all_speak_with_it_says_nothing_of_them() {
        start()
        open()
        there("update-together", false)
    }

    @Test
    fun a_build_that_looks_for_nothing_says_nothing_of_updates() {
        start(updates = null)
        rule.onNodeWithTag("update-line").assertDoesNotExist()
        rule.onNodeWithTag("open-settings").performClick()
        there("settings", true)
        there("update-row", false)
        there("update-channel", false)
    }

    @Test
    fun the_channel_is_a_row_with_its_value_and_a_sheet_to_choose() {
        fake.listing = FakeUpdate.listing(FakeUpdate.release("0.7.5-beta.2"), FakeUpdate.release("0.7.4"))
        start()
        rule.onNodeWithTag("open-settings").performClick()
        assertEquals("Channel Beta", read("update-channel"))
        rule.onNodeWithTag("update-channel").performClick()
        rule.onNodeWithTag("update-beta").assertIsSelected()
        rule.onNodeWithTag("update-stable").performClick()
        there("update-channels", false)
        assertEquals("Channel Stable", read("update-channel"))
        assertEquals("0.7.5-beta.1 No release is newer than this beta yet", read("update-row"))
        // While a version is being installed, the channel it was found on stays.
        rule.runOnIdle { model.follow(betas = true) }
        rule.runOnIdle { model.update() }
        rule.onNodeWithTag("update-channel").performClick()
        rule.onNodeWithTag("update-stable").assertIsNotEnabled()
    }

    @Test
    fun the_new_version_says_it_with_a_check() {
        UpdateMemory(context).arrived = true
        fake.listing = "[]"
        start()
        open()
        title("0.7.5-beta.1")
        said("The newest version")
        // On Settings' row, and on the page.
        rule.onAllNodesWithTag("update-done", useUnmergedTree = true).assertCountEquals(2)
    }

    private fun session() {
        rule.onNodeWithTag("session:laptop:a1").performClick()
    }

    private fun composer(words: String) = 
        rule.onNodeWithTag("composer").assert(SemanticsMatcher.expectValue(SemanticsProperties.EditableText, AnnotatedString(words)))

    @Test
    fun a_message_not_sent_is_there_again_and_goes_once_sent() {
        val phone = start(updates = null)
        session()
        rule.onNodeWithTag("composer").performTextInput("and the tests")
        rule.onNodeWithTag("page-back").performClick()
        session()
        composer("and the tests")
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
        assertEquals("and the tests", phone.sent.single().text)
        rule.onNodeWithTag("page-back").performClick()
        session()
        composer("")
    }

    /** Update, tapped on its page. */
    private fun update() {
        open()
        rule.onNodeWithTag("update-action").performClick()
    }

    @Test
    fun an_update_waits_for_a_message_that_goes_and_goes_on_after() {
        val phone = start()
        val going = CompletableDeferred<Unit>()
        phone.sending = going
        session()
        rule.onNodeWithTag("composer").performTextInput("and the tests")
        rule.onNodeWithTag("send").performClick()
        rule.onNodeWithTag("page-back").performClick()
        update()
        title("0.7.5-beta.2 is ready")
        said("Installs once your message is sent")
        rule.onNodeWithTag("update-action").assertDoesNotExist()
        rule.runOnIdle { assertEquals(0, fake.installed.size) }
        rule.runOnIdle { going.complete(Unit) }
        said("Flottille closes for a moment")
        rule.runOnIdle { assertEquals(listOf(1, 1), listOf(phone.sent.size, fake.installed.size)) }
    }

    @Test
    fun an_update_says_a_file_that_goes_as_a_file() {
        start()
        open()
        val file = model.uncut.hold(Until.File)
        rule.onNodeWithTag("update-action").performClick()
        said("Installs once your file is sent")
        file.close()
        said("Flottille closes for a moment")
    }

    @Test
    fun an_update_waits_for_an_answer_that_goes() {
        val phone = start()
        val going = CompletableDeferred<Unit>()
        phone.sending = going
        phone.state.value = phone.state.value.copy(asks = listOf(Ask("laptop", "a1", 8, "Why?", listOf(AskQuestion("Why?", listOf(AskOption("Shorter", "")), false)))))
        session()
        rule.onNodeWithTag("option:0:Shorter").performClick()
        rule.onNodeWithTag("ask-answer").performClick()
        // Its page left, the answer goes on.
        rule.onNodeWithTag("page-back").performClick()
        update()
        said("Installs once your answer is sent")
        rule.runOnIdle { going.complete(Unit) }
        said("Flottille closes for a moment")
        rule.runOnIdle { assertEquals(1, phone.askAnswers.size) }
    }

    @Test
    fun an_update_waits_for_what_is_being_written_and_for_what_is_not_kept() {
        val phone = start()
        phone.state.value = phone.state.value.copy(asks = listOf(Ask("laptop", "a1", 8, "Why?", listOf(AskQuestion("Why?", listOf(AskOption("Shorter", "")), false)))))
        session()
        // Words that are kept: as long as they come.
        rule.onNodeWithTag("other:0").performClick()
        rule.onNodeWithTag("ask-words").performTextInput("It is")
        rule.runOnIdle { model.update() }
        rule.runOnIdle { assertEquals(0, fake.installed.size) }
        rule.mainClock.advanceTimeBy(WRITING_MS)
        rule.runOnIdle { assertEquals(1, fake.installed.size) }
        rule.runOnIdle { model.outcome(fake.session, Outcome.Cancelled) }

        // A note is not kept: as long as it is there.
        rule.onNodeWithTag("option:0:Shorter").performClick()
        rule.onNodeWithTag("ask-note-add").performClick()
        rule.onNodeWithTag("ask-note").performTextInput("and clearer")
        rule.runOnIdle { model.update() }
        rule.mainClock.advanceTimeBy(WRITING_MS)
        rule.runOnIdle { assertEquals(1, fake.installed.size) }
        rule.onNodeWithTag("ask-note").performTextClearance()
        rule.runOnIdle { assertEquals(2, fake.installed.size) }
    }

    @Test
    fun a_message_sent_as_android_installs_is_kept_until_it_goes() {
        val phone = start()
        session()
        rule.onNodeWithTag("composer").performTextInput("and the tests")
        rule.mainClock.advanceTimeBy(WRITING_MS)
        rule.runOnIdle { model.update() }
        rule.onNodeWithTag("send").performClick()
        rule.runOnIdle {
            assertEquals(0, phone.sent.size)
            assertEquals("there after the update", "and the tests", Drafts(context)[Drafts.message(SessionKey("laptop", "a1"))])
            model.outcome(fake.session, Outcome.Failed)
        }
        rule.runOnIdle {
            assertEquals("and the tests", phone.sent.single().text)
            assertEquals("", Drafts(context)[Drafts.message(SessionKey("laptop", "a1"))])
        }
    }

    @Test
    fun a_message_on_its_way_as_the_page_is_left_does_not_come_back_as_unsent() {
        val phone = start(updates = null)
        phone.sending = CompletableDeferred()
        session()
        rule.onNodeWithTag("composer").performTextInput("and the tests")
        rule.onNodeWithTag("send").performClick()
        rule.onNodeWithTag("page-back").performClick()
        session()
        composer("")
    }

    @Test
    fun a_message_refused_is_kept() {
        val phone = start(updates = null)
        phone.refusals["send"] = "laptop is busy"
        session()
        rule.onNodeWithTag("composer").performTextInput("and the tests")
        rule.onNodeWithTag("send").performClick()
        rule.onNodeWithTag("page-back").performClick()
        session()
        composer("and the tests")
    }

    @Test
    fun a_message_refused_once_its_page_is_left_is_put_back() {
        val phone = start(updates = null)
        val going = CompletableDeferred<Unit>()
        phone.sending = going
        phone.refusals["send"] = "the link to laptop ended"
        phone.unanswered += "send"
        session()
        rule.onNodeWithTag("composer").performTextInput("and the tests")
        rule.onNodeWithTag("send").performClick()
        rule.onNodeWithTag("page-back").performClick()
        rule.runOnIdle { going.complete(Unit) }
        rule.waitForIdle()
        rule.onNodeWithText("the link to laptop ended. It may have been sent: look at the conversation first.").assertIsDisplayed()
        session()
        composer("and the tests")
    }

    @Test
    fun an_answer_s_words_go_when_an_option_is_picked_and_once_it_is_sent() {
        val named = Ask("laptop", "a1", 7, "Which name?", listOf(AskQuestion("Which name?", listOf(AskOption("Harbour", "")), false)))
        val free = Ask("laptop", "a1", 8, "Why?", listOf(AskQuestion("Why?", emptyList(), false)))
        val phone = start(updates = null)
        phone.state.value = phone.state.value.copy(asks = listOf(named))
        session()
        rule.onNodeWithTag("other:0").performClick()
        rule.onNodeWithTag("ask-words").performTextInput("Quay")
        assertEquals("Quay", Drafts(context)[Drafts.answer(named, 0)])
        rule.onNodeWithTag("option:0:Harbour").performClick()
        assertEquals("", Drafts(context)[Drafts.answer(named, 0)])

        phone.state.value = phone.state.value.copy(asks = listOf(free))
        rule.waitForIdle()
        rule.onNodeWithTag("ask-words").performTextInput("It is shorter")
        assertEquals("It is shorter", Drafts(context)[Drafts.answer(free, 0)])
        rule.onNodeWithTag("ask-answer").performClick()
        rule.waitForIdle()
        assertEquals("", Drafts(context)[Drafts.answer(free, 0)])
    }

    @Test
    fun nothing_written_stays_once_the_phone_left_its_hub() {
        start(updates = null)
        session()
        rule.onNodeWithTag("composer").performTextInput("and the tests")
        rule.onNodeWithTag("page-back").performClick()
        rule.onNodeWithTag("open-settings").performClick()
        rule.onNodeWithText("Remove this phone").performScrollTo().performClick()
        rule.onNodeWithTag("confirm").performClick()
        rule.onNodeWithText("Connect to your hub").assertIsDisplayed()
        assertEquals("", Drafts(context)[Drafts.message(SessionKey("laptop", "a1"))])
    }

    @Test
    fun the_first_message_of_a_session_and_an_answer_are_kept_too() {
        val atlas = ListedProject("laptop", "atlas")
        val ask = Ask("laptop", "a1", 7, "Which name?", listOf(AskQuestion("Which name?", emptyList(), false)))
        val phone = start(updates = null)
        phone.state.value = phone.state.value.copy(listed = listOf(atlas), asks = listOf(ask))
        rule.onNodeWithTag("session:laptop:a1").performClick()
        rule.onNodeWithTag("ask-words").performTextInput("Harbour")
        assertEquals("Harbour", Drafts(context)[Drafts.answer(ask, 0)])
        rule.onNodeWithTag("page-back").performClick()

        rule.onNodeWithTag("new-session").performClick()
        rule.onNodeWithTag("listed:laptop:atlas").performClick()
        rule.onNodeWithTag("new-session-message").performTextInput("Write the notes")
        rule.onNodeWithTag("new-session-projects").performClick()
        rule.onNodeWithTag("listed:laptop:atlas").performClick()
        rule.onNodeWithTag("new-session-message").assertTextContains("Write the notes")
        rule.onNodeWithTag("new-session-start").performClick()
        rule.waitForIdle()
        assertEquals("Write the notes", phone.started.single().message)
        assertEquals("", Drafts(context)[Drafts.start(atlas)])
        // The answer is there still, on its page.
        rule.onNodeWithTag("page-back").performClick()
        rule.onNodeWithTag("session:laptop:a1").performClick()
        rule.onNodeWithTag("ask-words").assertTextContains("Harbour")
    }

    @Test
    fun what_was_written_a_month_ago_goes() {
        var now = 1_800_000_000_000L
        Drafts(context) { now }["old"] = "forgotten"
        now += Drafts.KEPT_MS
        Drafts(context) { now }["new"] = "two\nlines"
        now += 1
        val drafts = Drafts(context) { now }
        assertEquals("", drafts["old"])
        assertEquals("two\nlines", drafts["new"])
    }
}
