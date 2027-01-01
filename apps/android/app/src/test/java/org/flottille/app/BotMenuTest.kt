package org.flottille.app

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.app.ui.Palette
import org.flottille.core.Bot
import org.flottille.core.BotAccount
import org.flottille.core.BotChanges
import org.flottille.core.BotSettings
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.ListedProject
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.MemoryEntry
import org.flottille.core.PhoneView
import org.flottille.core.Task
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * A bot's ⋯ on the phone (#2068): the entries of the window's bot menu, each through the window's
 * method, and the line of a task that does not move. One test for each scenario of the issue.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class BotMenuTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-17T10:00:00Z").toEpochMilli()

    private val ada = Bot("server", "b1", "Ada", colour = "#4f8cf7", state = "at_rest")

    private val settings = BotSettings(
        name = "Ada",
        role = "Review what I name.",
        mode = "ask",
        allProjects = false,
        scope = listOf("app"),
        staleDays = 3,
        ceiling = 120_000,
        botModel = "opus",
        machine = "server",
    )

    private fun phone(tasks: List<Task> = emptyList(), role: String = "controller"): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = role,
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now)),
                bots = listOf(ada),
                listed = listOf(ListedProject("server", "app"), ListedProject("server", "site")),
            ),
        )
        phone.pages["b1"] = Conversation(
            "server", "b1", "Ada", "ask", false, child = false, ended = false, more = false,
            entries = listOf(Entry(1, "user", "Ship the export")), children = emptyList(), bot = true,
            tasks = tasks, tasksRead = true,
        )
        phone.botSettings["b1"] = settings
        return phone
    }

    private fun start(phone: FakePhone) {
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = SessionKey("server", "b1"))
        }
        rule.waitForIdle()
    }

    private fun openMenu() {
        rule.onNodeWithTag("open-bot-menu").performClick()
        rule.waitForIdle()
    }

    private fun choose(entry: String) {
        openMenu()
        rule.onNodeWithTag("bot-menu:$entry").performClick()
        rule.waitForIdle()
    }

    @Test
    fun a_bot_s_page_shows_the_menu_with_its_entries() {
        start(phone())
        rule.onNodeWithTag("open-bot-menu").assertIsDisplayed()
        // A bot's page has no session menu: its own is the bot's.
        rule.onNodeWithTag("open-session-menu").assertDoesNotExist()
        openMenu()
        rule.onNodeWithTag("bot-menu").assertIsDisplayed()
        val entries = listOf(
            "settings" to "Settings…",
            "notebook" to "Notebook",
            "memory" to "Memory",
            "work" to "Show its work",
            "default" to "Mark as default",
            "remove" to "Remove bot…",
        )
        for ((tag, words) in entries) {
            rule.onNodeWithTag("bot-menu:$tag", useUnmergedTree = false).assertIsDisplayed().assertTextContains(words)
        }
        // A tap outside closes it.
        rule.onNode(hasContentDescription("Close") and hasAnyAncestor(hasTestTag("bot-menu"))).performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("bot-menu").assertDoesNotExist()
    }

    @Test
    fun a_viewer_has_no_bot_menu() {
        start(phone(role = "viewer"))
        rule.onNodeWithTag("open-bot-menu").assertDoesNotExist()
    }

    @Test
    fun settings_reads_the_bot_with_bot_show_and_saves_with_bot_set() {
        val phone = phone()
        start(phone)
        choose("settings")
        assertEquals(listOf("server:b1"), phone.botSettingsAsked)
        rule.onNodeWithTag("bot-settings").assertIsDisplayed()
        rule.onNodeWithTag("bot-settings-name").assertTextContains("Ada")
        rule.onNodeWithTag("bot-settings-role").assertTextContains("Review what I name.")
        // What the phone does not change is read there all the same.
        rule.onNodeWithTag("bot-settings-models").performScrollTo().assertTextContains("opus", substring = true)
        rule.onNodeWithTag("bot-settings-machine").performScrollTo().assertTextContains("server", substring = true)

        rule.onNodeWithTag("bot-settings-name").performScrollTo().performTextClearance()
        rule.onNodeWithTag("bot-settings-name").performTextInput("Ada Two")
        rule.onNode(hasText("site") and hasAnyAncestor(hasTestTag("bot-settings-scope"))).performScrollTo().performClick()
        rule.onNode(hasText("Auto") and hasAnyAncestor(hasTestTag("bot-settings-mode"))).performScrollTo().performClick()
        rule.onNode(hasText("7 days") and hasAnyAncestor(hasTestTag("bot-settings-stale-days"))).performScrollTo().performClick()
        rule.onNode(hasText("60,000 tokens") and hasAnyAncestor(hasTestTag("bot-settings-ceiling"))).performScrollTo().performClick()
        rule.onNode(hasText("Set apart") and hasAnyAncestor(hasTestTag("bot-settings-others"))).performScrollTo().performClick()
        rule.onNodeWithTag("bot-settings-save").performScrollTo().performClick()
        rule.waitForIdle()

        assertEquals(
            listOf(
                FakePhone.BotSet(
                    "server",
                    "b1",
                    BotChanges(name = "Ada Two", mode = "auto", scope = listOf("app", "site"), staleDays = 7, ceiling = 60_000, apart = true),
                ),
            ),
            phone.botSets,
        )
        rule.onNodeWithTag("bot-settings").assertDoesNotExist()
        rule.onNodeWithText("Bot saved").assertIsDisplayed()
        rule.assertToast("Bot saved", Palette.Light, failed = false)
    }

    @Test
    fun settings_choose_the_bot_s_account_among_those_of_its_machine() {
        val phone = phone()
        start(phone)
        choose("settings")
        // One account: nothing to choose.
        rule.onNodeWithTag("bot-settings-account").assertDoesNotExist()
        rule.onNodeWithTag("bot-settings-save").performScrollTo().performClick()
        rule.waitForIdle()

        phone.botSettings["b1"] = settings.copy(
            accounts = listOf(
                BotAccount("", "The default one", "First account · 100% used", chosen = true),
                BotAccount("Default", "First account", "100% used"),
                BotAccount("work", "work", "38% used"),
            ),
        )
        choose("settings")
        fun account(said: String) = rule.onNode(hasText(said) and hasAnyAncestor(hasTestTag("bot-settings-account")))
        account("The default one · First account · 100% used").performScrollTo().assertIsDisplayed()
        account("work · 38% used").performScrollTo().performClick()
        rule.onNodeWithTag("bot-settings-save").performScrollTo().performClick()
        rule.waitForIdle()

        assertEquals(listOf(FakePhone.BotSet("server", "b1", BotChanges(account = "work"))), phone.botSets)
    }

    @Test
    fun settings_with_all_projects_covers_every_project() {
        val phone = phone()
        start(phone)
        choose("settings")
        rule.onNode(hasTestTag("project:app") and hasAnyAncestor(hasTestTag("bot-settings-scope")), useUnmergedTree = true).assertExists()
        rule.onNode(hasText("All projects") and hasAnyAncestor(hasTestTag("bot-settings-scope"))).performScrollTo().performClick()
        rule.onNodeWithTag("bot-settings-save").performScrollTo().performClick()
        rule.waitForIdle()
        assertEquals(listOf(BotChanges(allProjects = true)), phone.botSets.map { it.changes })
    }

    @Test
    fun settings_refused_says_why_and_stays_open() {
        val phone = phone()
        phone.refusals["setBot"] = "there is no project nowhere"
        start(phone)
        choose("settings")
        rule.onNode(hasText("Auto") and hasAnyAncestor(hasTestTag("bot-settings-mode"))).performScrollTo().performClick()
        rule.onNodeWithTag("bot-settings-save").performScrollTo().performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("bot-settings").assertIsDisplayed()
        rule.onNodeWithText("there is no project nowhere").assertExists()
    }

    @Test
    fun notebook_reads_the_bot_s_notebook_with_bot_notebook() {
        val phone = phone()
        phone.notebooks["b1"] = "The export waits on a review."
        start(phone)
        choose("notebook")
        assertEquals(listOf("server:b1"), phone.notebooksAsked)
        rule.onNodeWithTag("bot-notebook").assertIsDisplayed()
        rule.onNodeWithText("Ada's notebook").assertIsDisplayed()
        rule.onNodeWithTag("bot-notebook-text").assertTextContains("The export waits on a review.")
    }

    @Test
    fun memory_lists_the_bot_s_own_memory_and_removes_an_entry() {
        val phone = phone()
        phone.memories["b1"] = listOf(
            MemoryEntry("m1", "decision", "Reviews go to the author", "Never to the channel.", now),
            MemoryEntry("m2", "fact", "The export is weekly", "", now),
        )
        start(phone)
        choose("memory")
        assertEquals(listOf("server:b1"), phone.memoriesAsked)
        rule.onNodeWithText("Ada's memory").assertIsDisplayed()
        rule.onNodeWithTag("memory:m1").assertTextContains("Reviews go to the author", substring = true)
        rule.onNodeWithTag("memory:m2").assertIsDisplayed()

        // Remove asks first, in the window's words.
        rule.onNodeWithTag("memory-remove:m1").performClick()
        rule.waitForIdle()
        rule.onNodeWithText("Remove the entry Reviews go to the author?").assertIsDisplayed()
        rule.onNodeWithText("Remove entry").performClick()
        rule.waitForIdle()
        assertEquals(listOf("server:m1"), phone.memoryRemoved)
        rule.onNodeWithTag("memory:m1").assertDoesNotExist()
        rule.onNodeWithTag("memory:m2").assertIsDisplayed()
    }

    @Test
    fun show_its_work_turns_on_with_bot_set() {
        val phone = phone()
        start(phone)
        openMenu()
        val switch = rule.onNodeWithTag("bot-menu:work")
        assertEquals(ToggleableState.Off, switch.fetchSemanticsNode().config.getOrNull(SemanticsProperties.ToggleableState))
        switch.performClick()
        rule.waitForIdle()
        assertEquals(listOf(BotChanges(showWork = true)), phone.botSets.map { it.changes })
        assertEquals(
            ToggleableState.On,
            rule.onNodeWithTag("bot-menu:work").fetchSemanticsNode().config.getOrNull(SemanticsProperties.ToggleableState),
        )
    }

    @Test
    fun mark_as_default_marks_the_bot_with_bot_set() {
        val phone = phone()
        start(phone)
        choose("default")
        assertEquals(listOf(FakePhone.BotSet("server", "b1", BotChanges(default = true))), phone.botSets)
        assertTrue(phone.state.value.bots.single().default)
    }

    @Test
    fun remove_bot_asks_first_then_removes_it_with_bot_remove() {
        val phone = phone()
        start(phone)
        choose("remove")
        rule.onNodeWithText("Remove the bot Ada?").assertIsDisplayed()
        rule.onNodeWithText("Cancel").performClick()
        rule.waitForIdle()
        assertTrue(phone.botsRemoved.isEmpty())

        choose("remove")
        rule.onNodeWithText("Remove bot").performClick()
        rule.waitForIdle()
        assertEquals(listOf("server:b1"), phone.botsRemoved)
        rule.onNodeWithText("Bot removed").assertIsDisplayed()
        rule.assertToast("Bot removed", Palette.Light, failed = false)
        // Its page gives way, as the window's does.
        rule.onNodeWithTag("open-bot-menu").assertDoesNotExist()
    }

    @Test
    fun a_stale_task_s_line_in_the_rail_says_stuck_for_4_days() {
        val stale = Task(1, "Ship the export", "in_progress", "In progress", open = true, stuckDays = 4)
        val moving = Task(2, "Fix the login", "to_do", "To do", open = true)
        val one = Task(3, "Tidy the docs", "to_do", "To do", open = true, stuckDays = 1)
        start(phone(tasks = listOf(stale, moving, one)))
        rule.onNodeWithTag("open-rail").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("task-state:1", useUnmergedTree = true).assertTextContains("Stuck 4 days")
        rule.onNodeWithTag("task-state:2", useUnmergedTree = true).assertTextContains("To do")
        rule.onNodeWithTag("task-state:3", useUnmergedTree = true).assertTextContains("Stuck 1 day")
    }
}
