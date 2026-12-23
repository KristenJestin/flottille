package org.flottille.app

import android.content.Context
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ApplicationProvider
import java.time.ZoneOffset
import org.flottille.core.Conversation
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

    private fun start(state: MachineState = MachineState.Online, why: String = "", updates: UpdateModel? = model): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", state, 0, why), Machine("laptop", MachineState.Online, 0)),
                projects = listOf(Project("atlas", listOf(SessionRow("laptop", "a1", "Fix the login", "idle", 5)))),
            ),
        )
        phone.pages["a1"] = Conversation("laptop", "a1", "Fix the login", "auto", false, false, false, false, emptyList(), emptyList())
        rule.setContent { FlottilleApp(phone = phone, zone = ZoneOffset.UTC, updates = updates) }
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
    fun a_message_not_sent_is_kept_until_it_is() {
        val phone = start(updates = null)
        val key = SessionKey("laptop", "a1")
        rule.onNodeWithTag("tab:sessions").performClick()
        rule.onNodeWithTag("session:laptop:a1").performClick()
        rule.onNodeWithTag("composer").performTextInput("and the tests")
        assertEquals("and the tests", Drafts(context)[key])
        rule.onNodeWithTag("send").performClick()
        rule.runOnIdle { assertEquals("", Drafts(context)[key]) }
        assertEquals(1, phone.sent.size)
    }
}
