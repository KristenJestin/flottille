package org.flottille.app

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.core.Bot
import org.flottille.core.Child
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.flottille.core.Task
import org.flottille.core.TaskSession
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * A bot's rail on the phone (#2124, `docs/bots.md`, "Its rail"): the window's rail as a sheet from
 * the bot's page's header, its open tasks then its agents, each section folded under its heading
 * and its count; a task unfolds to its sessions, one opens its page; nothing of its tasks is above
 * its conversation, and its ⋯ has no Tasks. One test for each scenario of the issue.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class BotRailTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-21T10:00:00Z").toEpochMilli()

    private val ada = Bot("server", "b1", "Ada", colour = "#4f8cf7", state = "at_rest", default = true)

    private val export = Task(
        3, "Add the export", "in_progress", "In progress", open = true,
        sessions = listOf(TaskSession("server", "s1", "Export", "working", "working · pull request #7 open")),
        line = "Sessions · 1 launched · 1 running",
        tickets = listOf("ABC-12"),
        pulls = listOf("#409"),
        watches = listOf("ticket ABC-12 of api"),
    )
    private val colours = Task(4, "Pick the colours", "waiting_for_you", "Waiting for you", open = true)
    private val docs = Task(5, "Write the docs", "to_do", "To do", open = true, stuckDays = 3)
    private val login = Task(6, "Fix the login", "to_do", "To do", open = true)
    private val done = Task(7, "Ship the form", "done", "Done", open = false, proof = "#5")

    private val reader = Child("c1", "Read the open pull requests", "working", "worker", 1, parent = "b1")
    private val ended = Child("c2", "Find the CSV writer", "ended", "worker", 1, parent = "b1")

    private fun page(tasks: List<Task>, children: List<Child> = emptyList()) = Conversation(
        "server", "b1", "Ada", "ask", false, child = false, ended = false, more = false,
        entries = listOf(Entry(1, "user", "Ship the export"), Entry(2, "agent", "On it.")),
        children = children, bot = true, tasks = tasks, tasksRead = true,
    )

    private fun phone(page: Conversation): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now)),
                bots = listOf(ada),
            ),
        )
        phone.pages["b1"] = page
        phone.pages["s1"] = Conversation("server", "s1", "Export", "auto", true, false, false, false, emptyList(), emptyList())
        return phone
    }

    private fun start(phone: FakePhone) {
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = SessionKey("server", "b1"))
        }
        rule.waitForIdle()
    }

    private fun tap(tag: String) {
        rule.onNodeWithTag(tag).performClick()
        rule.waitForIdle()
    }

    @Test
    fun the_rail_is_a_sheet_from_the_header_with_tasks_then_agents_folded_with_their_counts() {
        start(phone(page(listOf(export, login, done), listOf(reader, ended))))
        rule.onNodeWithTag("bot-rail-sheet").assertDoesNotExist()

        tap("open-rail")
        rule.onNodeWithTag("bot-rail-sheet").assertIsDisplayed()
        rule.onNodeWithText("Tasks and agents").assertIsDisplayed()
        // Tasks, then Agents, each saying its count: the done task and the ended agent are not counted.
        rule.onNodeWithTag("rail-tasks-count", useUnmergedTree = true).assertTextContains("2")
        rule.onNodeWithTag("rail-agents-count", useUnmergedTree = true).assertTextContains("1")
        val tasks = rule.onNodeWithTag("rail-tasks").getBoundsInRoot()
        val agents = rule.onNodeWithTag("rail-agents").getBoundsInRoot()
        assertTrue("$tasks above $agents", tasks.top < agents.top)
        // Everything folded: the headings alone.
        rule.onNodeWithTag("rail-tasks-body").assertDoesNotExist()
        rule.onNodeWithTag("rail-agents-body").assertDoesNotExist()

        tap("rail-agents")
        rule.onNodeWithTag("rail-agent:c1").assertIsDisplayed()
        rule.onNodeWithText("Read the open pull requests", useUnmergedTree = true).assertIsDisplayed()
        // An agent that ended has left the list.
        rule.onNodeWithTag("rail-agent:c2").assertDoesNotExist()
    }

    @Test
    fun a_task_unfolds_to_its_sessions_and_a_tap_on_one_opens_it() {
        val phone = phone(page(listOf(export)))
        start(phone)
        tap("open-rail")
        tap("rail-tasks")
        rule.onNodeWithTag("task:3").assertIsDisplayed()
        rule.onNodeWithTag("task-state:3", useUnmergedTree = true).assertTextContains("In progress")
        // Its ticket and its pull request, each a label of its own.
        rule.onNodeWithTag("task-ref:3:ABC-12", useUnmergedTree = true).assertIsDisplayed()
        rule.onNodeWithTag("task-ref:3:#409", useUnmergedTree = true).assertIsDisplayed()
        // Its sessions are folded under it.
        rule.onNodeWithTag("task-sessions:3").assertDoesNotExist()
        tap("task:3")
        rule.onNodeWithTag("task-session:3:s1").assertIsDisplayed()
        // What it watches, under its sessions.
        rule.onNodeWithTag("task-watch:3:ticket ABC-12 of api", useUnmergedTree = true)
            .assertTextContains("Watching ticket ABC-12 of api")

        tap("task-session:3:s1")
        assertEquals("server" to "s1", phone.follows.last())
        rule.onNodeWithTag("bot-rail-sheet").assertDoesNotExist()
    }

    @Test
    fun the_tasks_are_ordered_waiting_stuck_in_progress_then_to_do_and_done_ones_are_absent() {
        start(phone(page(listOf(login, export, docs, done, colours))))
        tap("open-rail")
        tap("rail-tasks")
        rule.onNodeWithTag("task-state:4", useUnmergedTree = true).assertTextContains("Waiting for you")
        rule.onNodeWithTag("task-state:5", useUnmergedTree = true).assertTextContains("Stuck 3 days")
        rule.onNodeWithTag("task-state:3", useUnmergedTree = true).assertTextContains("In progress")
        rule.onNodeWithTag("task-state:6", useUnmergedTree = true).assertTextContains("To do")
        val tops = listOf(4L, 5L, 3L, 6L).map { rule.onNodeWithTag("task:$it").getBoundsInRoot().top }
        assertEquals(tops.sortedBy { it.value }, tops)
        rule.onNodeWithTag("task:7").assertDoesNotExist()
    }

    @Test
    fun nothing_of_the_tasks_is_above_the_conversation_and_the_menu_has_no_tasks() {
        start(phone(page(listOf(export))))
        // Its task is in the rail alone.
        rule.onNodeWithTag("bot-tasks").assertDoesNotExist()
        rule.onNodeWithTag("task:3").assertDoesNotExist()
        tap("open-bot-menu")
        rule.onNodeWithTag("bot-menu:notebook").assertIsDisplayed()
        rule.onNodeWithTag("bot-menu:tasks").assertDoesNotExist()
    }

    @Test
    fun the_rail_button_says_its_counts_beside_its_icon() {
        start(phone(page(listOf(export, login), listOf(reader))))
        rule.onNodeWithTag("open-rail-tasks", useUnmergedTree = true).assertTextContains("2")
        rule.onNodeWithTag("open-rail-agents", useUnmergedTree = true).assertTextContains("1")
    }

    @Test
    fun a_session_the_bot_leads_and_its_sub_agents_are_none_of_its_agents() {
        // As the daemon stores them: a session it leads is a root, its agent at depth 1.
        val led = Child("s1", "Login", "working", "worker", 0, led = true, parent = "b1")
        val under = Child("s2", "Its tests", "working", "worker", 1, parent = "s1")
        start(phone(page(listOf(export), listOf(reader, led, under))))
        rule.onNodeWithTag("open-rail-agents", useUnmergedTree = true).assertTextContains("1")
        tap("open-rail")
        rule.onNodeWithTag("rail-agents-count", useUnmergedTree = true).assertTextContains("1")
        tap("rail-agents")
        rule.onNodeWithTag("rail-agent:c1").assertIsDisplayed()
        rule.onNodeWithTag("rail-agent:s1").assertDoesNotExist()
        rule.onNodeWithTag("rail-agent:s2").assertDoesNotExist()
    }
}
