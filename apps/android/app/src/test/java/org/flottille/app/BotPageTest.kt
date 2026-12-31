package org.flottille.app

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.unit.dp
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.core.Ask
import org.flottille.core.AskQuestion
import org.flottille.core.Bot
import org.flottille.core.BotSettings
import org.flottille.core.Child
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.FaceLook
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.Request
import org.flottille.core.SessionRow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** A bot's page on the phone (#2714): who asks over its field, its machine off, and where it works. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w390dp-h1200dp-xhdpi", application = android.app.Application::class)
class BotPageTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-27T10:00:00Z").toEpochMilli()
    private val online = listOf(Machine("server", MachineState.Online, now), Machine("laptop", MachineState.Online, now))
    private val off = listOf(Machine("server", MachineState.Offline, now), Machine("laptop", MachineState.Online, now))

    private val asked = Request(
        "server", 4, "s1", "run", "call", "git push origin export", false, "", "", "", "asked by Remove the export · #4", emptyList(), at = 5,
        title = "Put this work online?", button = "Put it online", saysWho = "The session “Remove the export” says", said = "It is ready.", page = "b1",
    )

    private fun start(requests: List<Request> = emptyList(), asks: List<Ask> = emptyList(), machines: List<Machine> = online): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller", name = "pixel", machines = machines, requests = requests, asks = asks,
                bots = listOf(Bot("server", "b1", "Ada", face = FaceLook("dome", "teal"), scope = listOf("recipes", "shop"))),
                projects = listOf(Project("recipes", listOf(SessionRow("server", "s1", "Remove the export", "idle", now, bot = "b1", botMachine = "server")))),
            ),
        )
        phone.pages["b1"] = Conversation(
            "server", "b1", "Ada", "ask", working = false, child = false, ended = false, more = false,
            entries = listOf(Entry(1, "user", "Ship it"), Entry(2, "agent", "On it.")), children = listOf(Child("s1", "Remove the export", "idle", "", 0, led = true, parent = "b1")),
            bot = true, tasksRead = true,
        )
        phone.pages["s1"] = Conversation("server", "s1", "Remove the export", "ask", working = false, child = false, ended = false, more = false, entries = emptyList(), children = emptyList())
        phone.botSettings["b1"] = BotSettings("Ada", "", "ask", allProjects = false, scope = listOf("recipes", "shop"), staleDays = 3, ceiling = 120_000)
        rule.setContent { FlottilleApp(phone, "pixel", ZoneOffset.UTC, { now }, scanner = {}, open = SessionKey("server", "b1")) }
        rule.waitForIdle()
        return phone
    }

    private fun tap(tag: String) {
        rule.onNodeWithTag(tag).performClick()
        rule.waitForIdle()
    }

    private fun there(tag: String) = rule.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    private fun machines(phone: FakePhone, to: List<Machine>) {
        rule.runOnIdle { phone.state.value = phone.state.value.copy(machines = to) }
        rule.waitForIdle()
    }

    @Test
    fun the_card_names_who_asks_when_it_is_not_the_bot_and_the_name_opens_it() {
        val phone = start(requests = listOf(asked, asked.copy(number = 5, agent = "b1", session = "b1", saysWho = "The bot “Ada” says", at = 6)))
        rule.onNodeWithTag("request-asker:4").assertTextContains("The session “Remove the export” says")
        assertTrue("the oldest first", rule.onNodeWithTag("request:4").getBoundsInRoot().top < rule.onNodeWithTag("request:5").getBoundsInRoot().top)
        val field = rule.onNodeWithTag("composer-field").getBoundsInRoot().top
        assertTrue("over the field", rule.onNodeWithTag("over-field").getBoundsInRoot().bottom <= field)
        tap("request-asker:4")
        assertEquals("server" to "s1", phone.follows.last())
        rule.onNodeWithTag("page-title").assertTextContains("Remove the export")
    }

    @Test
    fun a_question_of_a_session_of_the_bot_names_it_and_the_name_opens_it() {
        val phone = start(asks = listOf(Ask("server", "s1", 7, "Which one?", listOf(AskQuestion("Which one?", emptyList(), false)), page = "b1", asker = "Remove the export")))
        rule.onNodeWithTag("ask-asker:7").assertTextContains("The session “Remove the export” asks you")
        tap("ask-asker:7")
        assertEquals("server" to "s1", phone.follows.last())
    }

    @Test
    fun the_card_stays_with_grey_buttons_and_its_line_while_that_machine_is_off() {
        val phone = start(requests = listOf(asked))
        rule.onNodeWithTag("allow:4").assertIsEnabled()
        machines(phone, off)
        rule.onNodeWithTag("allow:4").assertIsNotEnabled()
        rule.onNodeWithTag("deny:4").assertIsNotEnabled()
        rule.onNodeWithText("server is off. You can answer when it is back.").assertIsDisplayed()
        assertTrue(there("request-off:4:machines"))

        machines(phone, online)
        assertTrue(!there("request-off:4"))
        rule.onNodeWithText("server is back. Ada still waits for your answer.").assertIsDisplayed()
        tap("allow:4")
        assertEquals(listOf(Triple("server", 4L, true)), phone.allowed)
    }

    @Test
    fun a_message_to_a_machine_that_is_off_is_not_sent_and_its_text_stays_in_the_field() {
        val phone = start()
        rule.onNodeWithTag("composer").performTextInput("And the tests")
        machines(phone, off)
        rule.onNodeWithTag("send").assertIsNotEnabled()
        rule.onNodeWithTag("composer").assertIsNotEnabled().assertTextContains("And the tests")
        rule.onNodeWithTag("bot-machine-off").assertIsDisplayed()
        assertTrue(phone.sentToBots.isEmpty())
        machines(phone, online)
        assertTrue(!there("bot-machine-off"))
        tap("send")
        assertEquals("And the tests", phone.sentToBots.single().text)
    }

    @Test
    fun opened_while_its_machine_is_off_the_page_has_the_text_and_the_request() {
        start(machines = off, requests = listOf(asked))
        assertTrue(there("request-off:4") && there("composer"))
        assertTrue("said once", !there("bot-machine-off"))
        rule.onNodeWithTag("composer").assertIsNotEnabled()
    }

    @Test
    fun its_face_is_in_the_header_with_where_it_works_which_leads_to_its_settings() {
        start()
        val face = rule.onNode(hasTestTag("bot-face:b1") and hasAnyAncestor(hasTestTag("top-bar")), useUnmergedTree = true).fetchSemanticsNode().size
        assertEquals(with(rule.density) { 46.dp.roundToPx() }, face.width)
        rule.onNodeWithTag("page-title").assertTextContains("recipes, shop")
        tap("page-title")
        rule.onNodeWithTag("bot-places").assertIsDisplayed()
        tap("bot-places-change")
        rule.onNodeWithTag("bot-settings").assertIsDisplayed()
    }
}
