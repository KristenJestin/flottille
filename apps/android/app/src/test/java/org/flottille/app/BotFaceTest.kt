package org.flottille.app

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.app.face.FaceExpressionKey
import org.flottille.app.face.FaceMouthKey
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.junit.Assert.assertEquals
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

    /**
     * Ada's face in [where] (its row, or its page's top bar), on screen, saying [said]; never to a
     * screen reader, which hears the state in words beside it.
     */
    private fun face(said: String, where: String = "bot:server:b1") {
        val face = rule.onNode(hasTestTag("bot-face:b1") and hasAnyAncestor(hasTestTag(where)), useUnmergedTree = true)
        face.assertIsDisplayed()
        val config = face.fetchSemanticsNode().config
        assertEquals(said, config.getOrNull(FaceExpressionKey))
        assertEquals("said once, by the words beside it", null, config.getOrNull(SemanticsProperties.ContentDescription))
    }

    @Test
    fun a_bot_with_a_face_shows_it_in_its_row_and_on_its_page() {
        start(listOf(ada, bea))
        face("Awake")
        // A bot of another look keeps its avatar.
        rule.onNodeWithTag("bot-face:b2", useUnmergedTree = true).assertDoesNotExist()
        rule.onNodeWithTag("bot-avatar:b2", useUnmergedTree = true).assertIsDisplayed()

        rule.onNodeWithTag("bot:server:b1").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("page-title").assertIsDisplayed()
        face("Awake", where = "top-bar")
    }

    @Test
    fun its_face_is_the_expression_its_machine_says() {
        val phone = start(listOf(ada))
        face("Awake")
        for ((bot, said) in listOf(
            ada.copy(state = "working", expression = "busy") to "Busy",
            ada.copy(state = "working", expression = "thinking") to "Thinking",
            // What the phone has no face of its own for yet: one it knows, never none.
            ada.copy(state = "at_rest", expression = "waiting") to "Busy",
            ada.copy(state = "at_rest", expression = "unread") to "Awake",
            ada.copy(state = "at_rest", expression = "asleep") to "Asleep",
            ada.copy(state = "at_rest", expression = "error") to "Error",
            ada.copy(state = "at_rest", expression = "blocked") to "Blocked",
            ada.copy(state = "working", waiting = 1, expression = "asking") to "Asking",
            ada.copy(state = "offline", expression = "offline") to "Offline",
            ada.copy(expression = "unknown") to "Loading",
            ada.copy(state = "at_rest", expression = "awake") to "Awake",
        )) {
            phone.state.value = phone.state.value.copy(bots = listOf(bot))
            rule.waitForIdle()
            face(said)
        }

        // On its page too.
        rule.onNodeWithTag("bot:server:b1").performClick()
        rule.waitForIdle()
        face("Awake", where = "top-bar")
        phone.state.value = phone.state.value.copy(bots = listOf(ada.copy(state = "working", expression = "busy")))
        rule.waitForIdle()
        face("Busy", where = "top-bar")
        phone.state.value = phone.state.value.copy(bots = listOf(ada.copy(state = "working", expression = "thinking")))
        rule.waitForIdle()
        face("Thinking", where = "top-bar")
    }

    @Test
    fun a_face_with_a_mouth_shows_it_and_a_new_look_turns_it_off() {
        val phone = start(listOf(ada.copy(faceMouth = true)))
        fun mouth() = rule.onNode(hasTestTag("bot-face:b1") and hasAnyAncestor(hasTestTag("bot:server:b1")), useUnmergedTree = true)
            .fetchSemanticsNode().config.getOrNull(FaceMouthKey)
        assertEquals(true, mouth())
        phone.state.value = phone.state.value.copy(bots = listOf(ada))
        rule.waitForIdle()
        assertEquals("a face has no mouth unless its look says so", false, mouth())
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
