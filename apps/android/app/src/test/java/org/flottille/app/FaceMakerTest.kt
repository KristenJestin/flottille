package org.flottille.app

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.app.face.FaceLookKey
import org.flottille.core.Bot
import org.flottille.core.BotChanges
import org.flottille.core.BotSettings
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.FaceChange
import org.flottille.core.FaceLook
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** A bot's face chosen in its settings on the phone (`docs/bots.md`, "Choosing a face"), with the rules and the words of the window. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class FaceMakerTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-18T10:00:00Z").toEpochMilli()
    private val dome = FaceLook("dome", "teal", true, "round", "none", "none", "calm")
    private val cat = FaceLook("cloud", "purple", true, "lashes", "cat", "freckles", "shy")

    /** The settings of the bot of [machine] open: Ada is on `server`, Cleo on `laptop`. */
    private fun open(machine: String, role: String = "", before: Boolean = false): FakePhone {
        val bots = listOf(Bot("server", "b1", "Ada", face = dome), Bot("laptop", "b2", "Cleo", face = cat))
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf("server", "laptop").map { Machine(it, MachineState.Online, now) },
                bots = bots,
            ),
        )
        if (before) phone.before += machine
        for (bot in bots) {
            phone.pages[bot.bot] = Conversation(
                bot.machine, bot.bot, bot.name, "ask", false, child = false, ended = false, more = false,
                entries = listOf(Entry(1, "user", "Ship the export")), children = emptyList(), bot = true, tasksRead = true,
            )
            phone.botSettings[bot.bot] = BotSettings(bot.name, role, "ask", allProjects = true, scope = emptyList(), staleDays = 3, ceiling = 120_000, machine = bot.machine, face = bot.face)
        }
        val page = SessionKey(machine, bots.first { it.machine == machine }.bot)
        rule.setContent { FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = page) }
        rule.waitForIdle()
        settings()
        return phone
    }

    private fun settings() {
        rule.onNodeWithTag("open-bot-menu").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("bot-menu:settings").performClick()
        rule.waitForIdle()
    }

    private fun large(): FaceLook = rule.onNodeWithTag("face-large", useUnmergedTree = true).fetchSemanticsNode().config[FaceLookKey]

    private fun family(key: String) {
        rule.onNodeWithTag("face-row:$key").performScrollTo().performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("face-page:$key").assertIsDisplayed()
    }

    private fun choose(name: String) {
        rule.onNodeWithTag("face-grid").performScrollToNode(hasTestTag("face-option:$name"))
        rule.onNodeWithTag("face-option:$name").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("face-option:$name").assertIsSelected()
    }

    private fun back() {
        rule.onNodeWithTag("face-back").performClick()
        rule.waitForIdle()
    }

    private fun save() {
        rule.onNodeWithTag("bot-settings-save").performScrollTo().performClick()
        rule.waitForIdle()
    }

    private fun chosen(machine: String, bot: String, had: FaceLook) {
        val phone = open(machine)
        assertEquals(had, large())
        family("top")
        choose("wizard")
        rule.onNode(hasText("Wizard") and hasAnyAncestor(hasTestTag("face-chosen")), useUnmergedTree = true).assertExists()
        back()
        assertEquals("the large face shows it at once", had.copy(top = "wizard"), large())
        family("eyes")
        choose("iris")
        back()
        rule.onNodeWithTag("face-mouth").performScrollTo().assertIsOn().performClick()
        rule.waitForIdle()
        assertTrue("nothing is kept before Save", phone.botSets.isEmpty())
        save()
        val face = had.copy(mouth = false, eyes = "iris", top = "wizard")
        assertEquals(listOf(FakePhone.BotSet(machine, bot, BotChanges(face = FaceChange(had, face)))), phone.botSets)
        rule.onNodeWithText("Bot saved").assertIsDisplayed()
        assertEquals(face, phone.view.bots.first { it.bot == bot }.face)
    }

    @Test
    fun a_face_is_chosen_on_the_phone() = chosen("server", "b1", dome)

    @Test
    fun a_face_is_chosen_on_the_phone_for_a_bot_of_another_machine() = chosen("laptop", "b2", cat)

    @Test
    fun surprise_me_keeps_what_is_locked_on_the_phone() {
        open("laptop")
        // The head and the colour, by which the bot is known, are locked from the start.
        rule.onNodeWithTag("face-lock:head", useUnmergedTree = true).performScrollTo().assertIsOn()
        rule.onNodeWithTag("face-lock:colour", useUnmergedTree = true).assertIsOn()
        rule.onNodeWithTag("face-lock:eyes", useUnmergedTree = true).assertIsOff().performClick()
        rule.waitForIdle()
        rule.onNodeWithText("Keeps what is locked: head, colour, eyes.").assertExists()
        val seen = mutableSetOf(large())
        repeat(5) {
            rule.onNodeWithTag("face-surprise").performScrollTo().performClick()
            rule.waitForIdle()
            val look = large()
            assertEquals(listOf(cat.head, cat.colour, cat.eyes, cat.mouth), listOf(look.head, look.colour, look.eyes, look.mouth))
            assertTrue("another face each time", seen.add(look))
        }
        // An open padlock lets it change.
        rule.onNodeWithTag("face-lock:head", useUnmergedTree = true).performScrollTo().performClick()
        repeat(6) { rule.onNodeWithTag("face-surprise").performScrollTo().performClick() }
        rule.waitForIdle()
        assertNotEquals(cat, large())
    }

    @Test
    fun a_choice_by_hand_locks_itself_and_nothing_new_left_is_said() {
        open("server")
        for (key in listOf("top", "eyes", "mark", "temper")) {
            rule.onNodeWithTag("face-lock:$key", useUnmergedTree = true).performScrollTo().assertIsOff()
            family(key)
            choose(mapOf("top" to "cat", "eyes" to "tall", "mark" to "freckles", "temper" to "proud").getValue(key))
            back()
            rule.onNodeWithTag("face-lock:$key", useUnmergedTree = true).assertIsOn()
        }
        val look = large()
        rule.onNodeWithTag("face-surprise").performScrollTo().performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("face-nothing-left").assertTextEquals("Nothing new is left with what is locked. Open a padlock.")
        assertEquals(look, large())
        rule.onNodeWithTag("face-lock:top", useUnmergedTree = true).performScrollTo().performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("face-nothing-left").assertDoesNotExist()
    }

    @Test
    fun the_hat_of_the_role_is_the_first_and_is_never_put_on_by_itself() {
        open("server", role = "Cook the recipes of the week")
        assertEquals("none", large().top)
        family("top")
        val at = { name: String -> rule.onNodeWithTag("face-option:$name").fetchSemanticsNode().boundsInRoot }
        assertTrue("the first of the grid", at("cook").left < at("none").left && at("cook").top == at("none").top)
        rule.onNodeWithText("Suggested", useUnmergedTree = true).assertIsDisplayed()
        // Each option says its name to a screen reader.
        rule.onNode(hasTestTag("face-option:cook") and hasContentDescription("Cook")).assertExists()
    }

    @Test
    fun a_machine_of_before_is_said_to_need_an_update_for_the_rest_of_the_face() {
        open("server", before = true)
        family("top")
        choose("cat")
        back()
        save()
        rule.onNodeWithText("Ada has a part of its face only. Update Flottille on server to keep the rest of it.").assertIsDisplayed()
    }

    @Test
    fun a_bot_that_is_no_face_is_changed_in_the_window() {
        val phone = open("server")
        phone.botSettings["b1"] = phone.botSettings.getValue("b1").copy(face = null)
        rule.onNode(hasContentDescription("Close") and hasAnyAncestor(hasTestTag("bot-settings"))).performClick()
        rule.waitForIdle()
        settings()
        rule.onNodeWithTag("face-large", useUnmergedTree = true).assertDoesNotExist()
        rule.onNodeWithText("Its look changes in the window.").assertExists()
    }
}
