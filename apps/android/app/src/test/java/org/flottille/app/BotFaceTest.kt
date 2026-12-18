package org.flottille.app

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.Entry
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
 * A bot's face on the phone (#2027, `docs/bots.md`, "Its face"): the window's face, in its list
 * row and on its page, its expression following its state.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class BotFaceTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-18T10:00:00Z").toEpochMilli()

    private val ada = Bot("server", "b1", "Ada", state = "at_rest", faceHead = "dome", faceColour = "teal")
    private val bea = Bot("server", "b2", "Bea", colour = "#4f8cf7", state = "at_rest")

    private fun start(bots: List<Bot>): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now)),
                bots = bots,
            ),
        )
        phone.pages["b1"] = Conversation(
            "server", "b1", "Ada", "ask", false, child = false, ended = false, more = false,
            entries = listOf(Entry(1, "user", "Ship the export")), children = emptyList(), bot = true, tasksRead = true,
        )
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now })
        }
        rule.waitForIdle()
        rule.onNodeWithTag("tab:sessions").performClick()
        rule.waitForIdle()
        return phone
    }

    /** The face of Ada, once on screen, saying [said]; what was found when it is not. */
    private fun face(said: String) {
        val found = rule.onAllNodesWithTag("bot-face:b1", useUnmergedTree = true).fetchSemanticsNodes()
        val descriptions = found.map { it.config.getOrNull(SemanticsProperties.ContentDescription) }
        assertEquals("one face of Ada, saying $said: $descriptions", 1, found.size)
        assertEquals(listOf(said), descriptions.single())
        val node = found.single()
        assertTrue(
            "Ada's face saying $said is on screen: placed ${node.layoutInfo.isPlaced}, at ${node.boundsInRoot}, " +
                "in ${node.layoutInfo.coordinates.findRootCoordinates().size}",
            node.layoutInfo.isPlaced && node.boundsInRoot.width > 0f && node.boundsInRoot.height > 0f,
        )
    }

    @Test
    fun a_bot_with_a_face_shows_it_in_its_row_and_on_its_page() {
        start(listOf(ada, bea))
        face("Asleep")
        // A bot of another look keeps its avatar.
        rule.onNodeWithTag("bot-face:b2", useUnmergedTree = true).assertDoesNotExist()
        rule.onNodeWithTag("bot-avatar:b2", useUnmergedTree = true).assertIsDisplayed()

        rule.onNodeWithTag("bot:server:b1").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("page-title").assertIsDisplayed()
        face("Asleep")
    }

    @Test
    fun its_expression_follows_its_state_as_in_the_window() {
        val phone = start(listOf(ada))
        face("Asleep")
        for ((bot, said) in listOf(
            ada.copy(state = "working") to "Thinking",
            ada.copy(state = "working", waiting = 1) to "Asking a question",
            ada.copy(state = "at_rest", waiting = 1) to "Asking a question",
            ada.copy(state = "offline", waiting = 1) to "Offline",
            ada.copy(state = "unread") to "Loading",
            ada.copy(state = "at_rest") to "Asleep",
        )) {
            phone.state.value = phone.state.value.copy(bots = listOf(bot))
            rule.waitForIdle()
            face(said)
        }

        // On its page too.
        rule.onNodeWithTag("bot:server:b1").performClick()
        rule.waitForIdle()
        face("Asleep")
        phone.state.value = phone.state.value.copy(bots = listOf(ada.copy(state = "working")))
        rule.waitForIdle()
        face("Thinking")
    }

    @Test
    fun a_new_look_draws_its_face_or_its_avatar_again() {
        val phone = start(listOf(bea))
        rule.onNodeWithTag("bot-face:b2", useUnmergedTree = true).assertDoesNotExist()
        phone.state.value = phone.state.value.copy(bots = listOf(bea.copy(colour = "", faceHead = "cloud", faceColour = "purple")))
        rule.waitForIdle()
        rule.onNodeWithTag("bot-face:b2", useUnmergedTree = true).assertIsDisplayed()
        phone.state.value = phone.state.value.copy(bots = listOf(bea))
        rule.waitForIdle()
        rule.onNodeWithTag("bot-face:b2", useUnmergedTree = true).assertDoesNotExist()
    }
}
