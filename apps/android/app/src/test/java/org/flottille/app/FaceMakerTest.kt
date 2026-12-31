package org.flottille.app

import androidx.activity.OnBackPressedDispatcher
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import java.time.Instant
import java.time.ZoneOffset
import kotlinx.coroutines.CompletableDeferred
import org.flottille.app.face.FaceLookKey
import org.flottille.app.ui.Palette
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
        restoration.setContent {
            back = LocalOnBackPressedDispatcherOwner.current!!.onBackPressedDispatcher
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = page.takeIf { !opened }, onOpened = { opened = true })
        }
        rule.waitForIdle()
        settings()
        return phone
    }

    /** Android makes the activity again (a rotation, a change of theme), or the process (its state is all that is left). */
    private val restoration = StateRestorationTester(rule)
    private lateinit var back: OnBackPressedDispatcher
    private var opened = false

    private fun pressBack() {
        rule.runOnUiThread { back.onBackPressed() }
        rule.waitForIdle()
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

    private fun tagged(prefix: String) =
        SemanticsMatcher("its tag starts with $prefix") { it.config.getOrNull(SemanticsProperties.TestTag)?.startsWith(prefix) == true }

    /** The sheet of a family closes, and gives its place back to the form. */
    private fun back() {
        rule.onNode(hasContentDescription("Close") and hasAnyAncestor(tagged("face-page:"))).performClick()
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
        rule.onNode(hasTestTag("face-option:cook") and hasContentDescription("Cook, Suggested")).assertExists()
    }

    @Test
    fun a_machine_of_before_is_said_to_need_an_update_for_the_rest_of_the_face() {
        open("server", before = true)
        family("top")
        choose("cat")
        back()
        save()
        rule.onNodeWithText("Ada has a part of its face only. Update Flottille on server to keep the rest of it.").assertIsDisplayed()
        // Something was not kept: that is no success.
        rule.assertToast("Ada has a part of its face only. Update Flottille on server to keep the rest of it.", Palette.Light, failed = true)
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

    @Test
    fun a_tap_on_a_family_s_sheet_never_falls_to_what_is_under_it() {
        open("server")
        family("top")
        choose("wizard")
        // On the large face, on the title, and beside the grid: nothing there takes a tap.
        val page = rule.onNodeWithTag("face-page:top")
        page.performTouchInput { click(Offset(centerX, 130.dp.toPx())) }
        rule.waitForIdle()
        page.performTouchInput { click(Offset(90.dp.toPx(), 28.dp.toPx())) }
        rule.waitForIdle()
        page.performTouchInput { click(Offset(2.dp.toPx(), height / 2f)) }
        rule.waitForIdle()
        page.assertIsDisplayed()
        back()
        rule.onNodeWithTag("bot-settings").assertIsDisplayed()
        assertEquals("wizard", large().top)
    }

    @Test
    fun the_next_opening_shows_no_family_of_the_last() {
        val phone = open("server")
        family("eyes")
        choose("iris")
        back()
        rule.onNode(hasContentDescription("Close") and hasAnyAncestor(hasTestTag("bot-settings"))).performClick()
        rule.waitForIdle()
        settings()
        rule.onNodeWithTag("face-page:eyes").assertDoesNotExist()
        assertEquals("read again, what was not saved is gone", dome, large())
        assertTrue(phone.botSets.isEmpty())
    }

    @Test
    fun what_is_being_changed_outlives_a_rotation() {
        val phone = open("laptop", role = "Review what I name.")
        rule.onNodeWithTag("bot-settings-name").performTextReplacement("Cleo Two")
        rule.onNodeWithTag("bot-settings-role").performScrollTo().performTextReplacement("Cook")
        rule.onNode(hasText("Auto") and hasAnyAncestor(hasTestTag("bot-settings-mode"))).performScrollTo().performClick()
        rule.onNode(hasText("7 days") and hasAnyAncestor(hasTestTag("bot-settings-stale-days"))).performScrollTo().performClick()
        rule.onNode(hasText("60,000 tokens") and hasAnyAncestor(hasTestTag("bot-settings-ceiling"))).performScrollTo().performClick()
        rule.onNode(hasText("Set apart") and hasAnyAncestor(hasTestTag("bot-settings-others"))).performScrollTo().performClick()
        rule.onNodeWithTag("face-lock:head", useUnmergedTree = true).performScrollTo().performClick()
        family("mark")
        choose("jersey")
        val asked = phone.botSettingsAsked.size

        restoration.emulateSavedInstanceStateRestore()
        rule.waitForIdle()

        rule.onNodeWithTag("face-page:mark").assertIsDisplayed()
        rule.onNodeWithTag("face-option:jersey").assertIsSelected()
        back()
        assertEquals(cat.copy(mark = "jersey"), large())
        rule.onNodeWithTag("face-lock:head", useUnmergedTree = true).performScrollTo().assertIsOff()
        rule.onNodeWithTag("face-lock:mark", useUnmergedTree = true).assertIsOn()
        assertEquals("not read again over what was changed", asked, phone.botSettingsAsked.size)
        save()
        val changes = BotChanges(
            name = "Cleo Two", role = "Cook", mode = "auto", staleDays = 7, ceiling = 60_000, apart = true,
            face = FaceChange(cat, cat.copy(mark = "jersey")),
        )
        assertEquals(listOf(FakePhone.BotSet("laptop", "b2", changes)), phone.botSets)
    }

    @Test
    fun back_goes_from_the_family_s_sheet_to_the_form_then_out_of_it_then_of_the_bot() {
        open("server")
        family("top")
        pressBack()
        rule.onNodeWithTag("face-page:top").assertDoesNotExist()
        rule.onNodeWithTag("bot-settings").assertIsDisplayed()
        pressBack()
        rule.onNodeWithTag("bot-settings").assertDoesNotExist()
        rule.onNodeWithTag("page").assertIsDisplayed()
        // The menu it opens from, and another sheet of the app.
        rule.onNodeWithTag("open-bot-menu").performClick()
        rule.waitForIdle()
        pressBack()
        rule.onNodeWithTag("bot-menu").assertDoesNotExist()
        rule.onNodeWithTag("open-bot-menu").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("bot-menu:notebook").performClick()
        rule.waitForIdle()
        pressBack()
        rule.onNodeWithTag("bot-notebook").assertDoesNotExist()
        rule.onNodeWithTag("page").assertIsDisplayed()
        pressBack()
        rule.onNodeWithTag("page").assertDoesNotExist()
    }

    @Test
    fun a_late_answer_to_save_closes_only_the_settings_it_was_asked_from() {
        val phone = open("server")
        family("top")
        choose("wizard")
        back()
        val answer = CompletableDeferred<Unit>()
        phone.setting = answer
        save()
        // While it is saved, the form is not edited.
        rule.onNodeWithTag("face-surprise").performScrollTo().assertIsNotEnabled()
        rule.onNodeWithTag("face-mouth").performScrollTo().assertIsNotEnabled()
        rule.onNodeWithTag("face-row:eyes").performScrollTo().assertIsNotEnabled()
        rule.onNodeWithTag("face-lock:eyes", useUnmergedTree = true).assertIsNotEnabled()
        rule.onNodeWithTag("bot-settings-name").performScrollTo().assertIsNotEnabled()
        rule.onNodeWithTag("bot-settings-save").performScrollTo().assertIsNotEnabled()

        pressBack()
        phone.setting = null
        settings()
        family("eyes")
        choose("iris")
        answer.complete(Unit)
        rule.waitForIdle()
        assertEquals(1, phone.botSets.size)
        rule.onNodeWithText("Bot saved").assertExists()
        rule.onNodeWithTag("face-page:eyes").assertIsDisplayed()
        back()
        assertEquals("iris", large().eyes)
        rule.onNodeWithTag("bot-settings-save").performScrollTo().assertIsEnabled()

        // A late refusal is said, and not in the form of another opening.
        val refused = CompletableDeferred<Unit>()
        phone.setting = refused
        save()
        pressBack()
        phone.refusals["setBot"] = "there is no bot b1"
        rule.onNodeWithTag("open-bot-menu").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("bot-menu:notebook").performClick()
        rule.waitForIdle()
        refused.complete(Unit)
        rule.waitForIdle()
        rule.onNodeWithTag("bot-notebook").assertIsDisplayed()
        rule.onNodeWithText("The bot was not changed: there is no bot b1").assertExists()
    }
}
