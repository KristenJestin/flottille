package org.flottille.app

import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.app.face.FaceExpressionKey
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.FaceLook
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * A message to a bot is never queued (#2118, `docs/bots.md`): sent from the phone while the bot is
 * in a step, it reads as being sent, with no queue controls, until the bot's conversation shows it;
 * the bot's face listens from the moment it is sent.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class BotNoQueueTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-21T10:00:00Z").toEpochMilli()

    private val ada = Bot("server", "b1", "Ada", state = "at_rest", face = FaceLook("dome", "teal"), default = true)

    private fun page(entries: List<Entry>, working: Boolean) = Conversation(
        "server", "b1", "Ada", "ask", working, child = false, ended = false, more = false,
        entries = entries, children = emptyList(), bot = true, tasksRead = true,
    )

    private fun start(bot: Bot, working: Boolean): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now)),
                bots = listOf(bot),
            ),
        )
        phone.pages["b1"] = page(listOf(Entry(1, "user", "Ship the export"), Entry(2, "agent", "On it.")), working)
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now })
        }
        rule.waitForIdle()
        return phone
    }

    private fun face(): String? =
        rule.onNode(hasTestTag("bot-face:b1") and hasAnyAncestor(hasTestTag("top-bar")), useUnmergedTree = true)
            .fetchSemanticsNode().config.getOrNull(FaceExpressionKey)

    private fun send(text: String) {
        rule.onNodeWithTag("composer").performTextInput(text)
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
    }

    @Test
    fun a_message_to_a_bot_in_a_step_reads_as_being_sent_with_no_queue_controls() {
        val phone = start(ada.copy(state = "working"), working = true)

        send("And the tests")

        assertEquals(listOf(FakePhone.Sent("server", "b1", "And the tests", emptyList())), phone.sentToBots)
        rule.onNodeWithTag("sending:0").assertIsDisplayed()
        for (said in listOf("And the tests", "Sending…")) {
            rule.onNode(hasText(said) and hasAnyAncestor(hasTestTag("sending:0"))).assertIsDisplayed()
        }
        for (control in listOf("Send now", "Edit", "Cancel")) rule.onNodeWithText(control).assertDoesNotExist()
        rule.onNodeWithText("Queued", substring = true).assertDoesNotExist()

        // The bot read it: it is a message of the conversation, and the line folds away.
        phone.state.value = phone.state.value.copy(
            conversation = page(
                listOf(Entry(1, "user", "Ship the export"), Entry(2, "agent", "On it."), Entry(3, "user", "And the tests")),
                working = true,
            ),
        )
        rule.waitForIdle()
        rule.onNodeWithTag("sending:0").assertDoesNotExist()
        rule.onNodeWithText("Sending…").assertDoesNotExist()
    }

    @Test
    fun messages_sent_stay_in_the_order_they_were_sent() {
        val phone = start(ada.copy(state = "working"), working = true)
        send("And the tests")
        send("And the docs")
        val top = { tag: String -> rule.onNodeWithTag(tag).fetchSemanticsNode().boundsInRoot.top }
        assertTrue(top("sending:0") < top("sending:1"))

        // The first is read: the second stays, being sent.
        val before = listOf(Entry(1, "user", "Ship the export"), Entry(2, "agent", "On it."), Entry(3, "user", "And the tests"))
        phone.state.value = phone.state.value.copy(conversation = page(before, working = true))
        rule.waitForIdle()
        rule.onNodeWithTag("sending:0").assertDoesNotExist()
        rule.onNodeWithTag("sending:1").assertIsDisplayed()

        phone.state.value = phone.state.value.copy(conversation = page(before + Entry(4, "user", "And the docs"), working = true))
        rule.waitForIdle()
        rule.onNodeWithTag("sending:1").assertDoesNotExist()
    }

    @Test
    fun the_composer_says_that_the_bot_tidies_its_memory_while_it_does() {
        val phone = start(ada, working = false)
        val resting = page(listOf(Entry(1, "user", "Ship the export"), Entry(2, "agent", "On it.")), working = false)
        val status = hasAnyAncestor(hasTestTag("composer-status"))
        rule.onNodeWithTag("composer-status").assertDoesNotExist()

        phone.state.value = phone.state.value.copy(
            conversation = resting.copy(tidying = "Tidying its memory…", waits = "Tidying its memory, reads this right after"),
        )
        rule.waitForIdle()
        rule.onNode(hasText("Tidying its memory…") and status).assertIsDisplayed()
        rule.onNodeWithTag("stop").assertDoesNotExist()
        assertEquals("awake", face())

        send("Status?")
        rule.onNode(hasText("Tidying its memory, reads this right after") and hasAnyAncestor(hasTestTag("sending:0"))).assertIsDisplayed()
        rule.onNodeWithText("Sending…").assertDoesNotExist()

        phone.state.value = phone.state.value.copy(conversation = resting)
        rule.waitForIdle()
        rule.onNodeWithTag("composer-status").assertDoesNotExist()
        rule.onNode(hasText("Sending…") and hasAnyAncestor(hasTestTag("sending:0"))).assertIsDisplayed()
    }

    @Test
    fun the_bot_s_face_listens_as_soon_as_a_message_is_taken() {
        val phone = start(ada, working = false)
        assertEquals("awake", face())

        send("Status?")
        assertEquals("Busy", face())

        // Read and answered, the bot at rest again: awake.
        phone.state.value = phone.state.value.copy(
            conversation = page(
                listOf(Entry(1, "user", "Ship the export"), Entry(2, "agent", "On it."), Entry(3, "user", "Status?"), Entry(4, "agent", "All green.")),
                working = false,
            ),
        )
        rule.waitForIdle()
        assertEquals("awake", face())
    }
}
