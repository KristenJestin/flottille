package org.flottille.app

import android.content.Context
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.text.AnnotatedString
import androidx.test.core.app.ApplicationProvider
import java.time.ZoneOffset
import kotlinx.coroutines.CompletableDeferred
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
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The update as the screens say it (#2384): its line on the first page, its card in Settings. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class UpdateCardTest {
    @get:Rule
    val rule = createComposeRule()

    private val context: Context = ApplicationProvider.getApplicationContext()
    private val fake = FakeUpdate(context)
    private val model = fake.model()
    private val old = "server runs Flottille 0.6.1 (protocol 1), this machine 0.7.5 (protocol 2): update one of them (flottille update)"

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
                FlottilleApp(phone = phone, zone = ZoneOffset.UTC, updates = updates)
            }
        }
        rule.runOnIdle { updates?.inFront() }
        return phone
    }

    private fun title() = rule.onNodeWithTag("update-title")

    private fun said(words: String) = rule.onNodeWithTag("update-said").assertTextEquals(words)

    @Test
    fun the_first_page_says_it_on_one_line_that_leads_to_its_card() {
        start()
        rule.onNode(hasText("Flottille 0.7.5-beta.2 is out") and hasAnyAncestor(hasTestTag("update-line"))).assertIsDisplayed()
        // On the first page only.
        rule.onNodeWithTag("tab:machines").performClick()
        rule.onNodeWithTag("update-line").assertDoesNotExist()
        rule.onNodeWithTag("tab:needs-you").performClick()

        rule.onNodeWithTag("update-see").performClick()
        title().assertTextEquals("Flottille 0.7.5-beta.2 is out")
        // What is new, folded until it is asked.
        rule.onNodeWithTag("update-notes").assertDoesNotExist()
        rule.onNodeWithTag("update-notes-fold").performClick()
        rule.onNodeWithText("The phone updates itself.").assertIsDisplayed()
        rule.onNodeWithText("#12", substring = true).assertDoesNotExist()
    }

    @Test
    fun the_cross_hides_the_line_and_the_card() {
        start()
        rule.onNodeWithTag("update-line-hide").performClick()
        rule.onNodeWithTag("update-line").assertDoesNotExist()
        rule.onNodeWithTag("open-settings").performClick()
        title().assertTextEquals("Flottille 0.7.5-beta.1")
        rule.onNodeWithTag("update-action").assertDoesNotExist()
        // Asked, it is there again; and its own cross hides it.
        rule.onNodeWithTag("update-check").performClick()
        title().assertTextEquals("Flottille 0.7.5-beta.2 is out")
        rule.onNodeWithTag("update-hide").performClick()
        title().assertTextEquals("Flottille 0.7.5-beta.1")
    }

    @Test
    fun the_card_says_each_step_and_what_went_wrong() {
        fake.allowed = false
        start()
        rule.onNodeWithTag("update-see").performClick()
        rule.onNodeWithTag("update-action").assertTextContains("Update").performClick()
        said("Android asks once whether Flottille may install apps: that is how it installs its own update.")
        rule.onNodeWithTag("update-action").assertTextContains("Allow")

        fake.allowed = true
        fake.archive = null
        rule.runOnIdle { model.inFront() }
        said(NOT_FLOTTILLE)
        rule.onNodeWithTag("update-action").assertDoesNotExist()

        fake.archive = FakeUpdate.identity(FakeUpdate.CODE + 1)
        rule.onNodeWithTag("update-check").assertIsEnabled().performClick()
        rule.onNodeWithTag("update-action").performClick()
        title().assertTextEquals("Installing Flottille 0.7.5-beta.2")
        rule.onNodeWithTag("update-check").assertIsNotEnabled()
        var opened = 0
        rule.runOnIdle { model.asks(fake.session) { opened++ } }
        rule.onNodeWithTag("update-action").assertTextContains("Continue").performClick()
        rule.runOnIdle { assertEquals(2, opened) }
        rule.runOnIdle { model.outcome(fake.session, Outcome.Failed) }
        said(NOT_INSTALLED)
        rule.onNodeWithTag("update-action").assertTextContains("Try again")

        fake.listing = null
        rule.onNodeWithTag("update-check").performClick()
        said(UNREACHABLE)
        fake.listing = "[]"
        rule.onNodeWithTag("update-check").performClick()
        said("This is the newest version.")
    }

    @Test
    fun what_goes_together_is_said_before_the_update() {
        start(MachineState.NeedsUpdate, old)
        rule.onNodeWithTag("update-see").performClick()
        rule.onNodeWithTag("update-together").assertIsDisplayed()
        rule.onNodeWithText("server: needs an update").assertIsDisplayed()
        rule.onNodeWithText(old).assertIsDisplayed()
        rule.onNodeWithText("laptop: ", substring = true).assertDoesNotExist()
        rule.onNodeWithTag("update-action").assertTextContains("Update")
    }

    @Test
    fun a_phone_whose_machines_all_speak_with_it_says_nothing_of_them() {
        start()
        rule.onNodeWithTag("update-see").performClick()
        rule.onNodeWithTag("update-together").assertDoesNotExist()
    }

    @Test
    fun a_build_that_looks_for_nothing_says_nothing_of_updates() {
        start(updates = null)
        rule.onNodeWithTag("update-line").assertDoesNotExist()
        rule.onNodeWithTag("open-settings").performClick()
        rule.onNodeWithTag("this-device").assertIsDisplayed()
        rule.onNodeWithTag("update-card").assertDoesNotExist()
    }

    @Test
    fun the_versions_followed_are_a_choice_and_github_is_the_way_out() {
        fake.listing = FakeUpdate.listing(FakeUpdate.release("0.7.5-beta.2"), FakeUpdate.release("0.7.4"))
        val opened = mutableListOf<String>()
        start(browser = object : UriHandler {
            override fun openUri(uri: String) {
                opened += uri
            }
        })
        rule.onNodeWithTag("update-see").performClick()
        said("1 MB to download.")
        rule.onNodeWithTag("update-beta").assertIsSelected()
        rule.onNodeWithTag("update-page").performClick()
        rule.onNodeWithTag("update-stable").performClick().assertIsSelected()
        title().assertTextEquals("Flottille 0.7.5-beta.1")
        said("No release is newer than this beta yet.")
        rule.onNodeWithTag("update-page").performClick()
        assertEquals(listOf(Published.page(AppVersion(0, 7, 5, "beta", 2)), Published.PAGES), opened)
    }

    private fun session() {
        rule.onNodeWithTag("tab:sessions").performClick()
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

    /** Update, tapped in Settings. */
    private fun update() {
        rule.onNodeWithTag("open-settings").performClick()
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
        title().assertTextEquals("Flottille 0.7.5-beta.2 is ready")
        said("It installs by itself once your message is sent.")
        rule.onNodeWithTag("update-action").assertDoesNotExist()
        rule.runOnIdle { assertEquals(0, fake.installed.size) }
        rule.runOnIdle { going.complete(Unit) }
        said("Flottille closes while it installs.")
        rule.runOnIdle { assertEquals(listOf(1, 1), listOf(phone.sent.size, fake.installed.size)) }
    }

    @Test
    fun an_update_waits_for_an_answer_that_goes() {
        val phone = start()
        val going = CompletableDeferred<Unit>()
        phone.sending = going
        phone.state.value = phone.state.value.copy(asks = listOf(Ask("laptop", "a1", 8, "Why?", listOf(AskQuestion("Why?", listOf(AskOption("Shorter", "")), false)))))
        rule.onNodeWithTag("option:0:Shorter").performClick()
        rule.onNodeWithTag("ask-answer").performClick()
        update()
        said("It installs by itself once your answer is given.")
        rule.runOnIdle { going.complete(Unit) }
        said("Flottille closes while it installs.")
    }

    @Test
    fun an_update_waits_for_what_is_being_written_and_for_what_is_not_kept() {
        val phone = start()
        phone.state.value = phone.state.value.copy(asks = listOf(Ask("laptop", "a1", 8, "Why?", listOf(AskQuestion("Why?", listOf(AskOption("Shorter", "")), false)))))
        // Words that are kept: as long as they come.
        rule.onNodeWithTag("other:0").performClick()
        rule.onNodeWithTag("ask-words").performTextInput("It is")
        update()
        said("It installs by itself once you are done writing.")
        rule.mainClock.advanceTimeBy(WRITING_MS)
        said("Flottille closes while it installs.")
        rule.runOnIdle { model.outcome(fake.session, Outcome.Cancelled) }
        rule.onNodeWithTag("settings-back").performClick()

        // A note is not kept: as long as it is there.
        rule.onNodeWithTag("option:0:Shorter").performClick()
        rule.onNodeWithTag("ask-note-add").performClick()
        rule.onNodeWithTag("ask-note").performTextInput("and clearer")
        update()
        rule.mainClock.advanceTimeBy(WRITING_MS)
        said("It installs by itself once you are done writing.")
        rule.onNodeWithTag("settings-back").performClick()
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
        rule.onNodeWithText("Remove this device").performScrollTo().performClick()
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
        rule.onNodeWithTag("ask-words").performTextInput("Harbour")
        assertEquals("Harbour", Drafts(context)[Drafts.answer(ask, 0)])

        rule.onNodeWithTag("tab:sessions").performClick()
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
        // The answer is there still, on the first page.
        rule.onNodeWithTag("page-back").performClick()
        rule.onNodeWithTag("tab:needs-you").performClick()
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
