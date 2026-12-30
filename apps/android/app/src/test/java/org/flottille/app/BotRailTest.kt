package org.flottille.app

import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertHasNoClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.unit.dp
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.core.Blocked
import org.flottille.core.Bot
import org.flottille.core.Child
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.FileLink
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
 * the bot's page's header, its open tasks then its agents, each section unfolded under its heading
 * and its count, all in sight at once (#2251); a task unfolds to its sessions, one opens its page;
 * nothing of its tasks is above its conversation, and its ⋯ has no Tasks. One test for each scenario of the issue.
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
    fun the_rail_is_a_sheet_from_the_header_with_its_sections_open_and_their_elements_folded() {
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
        // Both unfolded, each task folded under its line.
        rule.onNodeWithTag("task:3").assertIsDisplayed()
        rule.onNodeWithTag("task-sessions:3").assertDoesNotExist()
        rule.onNodeWithTag("rail-agent:c1").assertIsDisplayed()
        rule.onNodeWithText("Read the open pull requests", useUnmergedTree = true).assertIsDisplayed()
        // An agent that ended has left the list.
        rule.onNodeWithTag("rail-agent:c2").assertDoesNotExist()
    }

    @Test
    fun a_task_that_waits_for_someone_says_whom_and_not_in_progress() {
        val waits = Task(
            8, "Draw the logo", "in_progress", "Waits for Maya · review of #12", open = true,
            waitsFor = Blocked(listOf("Maya"), "review of #12", now),
        )
        // The user comes first when it waits for them too.
        val both = Task(
            9, "Pick the font", "waiting_for_you", "Waiting for you", open = true,
            waitsFor = Blocked(listOf("Noor"), "an answer", now),
        )
        start(phone(page(listOf(login, waits, export, both)).copy(entries = listOf(Entry(5, "task", "Draw the logo", task = 8)))))
        rule.onNodeWithTag("task-card-waits:8", useUnmergedTree = true).assertExists()
        rule.onNodeWithTag("task-card-state:8", useUnmergedTree = true).assertDoesNotExist()

        tap("open-rail")
        rule.onNodeWithTag("task-waits:8", useUnmergedTree = true).assertIsDisplayed()
        rule.onNodeWithTag("task-person:8", useUnmergedTree = true).assertIsDisplayed()
        rule.onNodeWithTag("task-state:8", useUnmergedTree = true).assertDoesNotExist()
        rule.onNodeWithTag("task-waits:9", useUnmergedTree = true).assertDoesNotExist()
        rule.onNodeWithTag("task-state:9", useUnmergedTree = true).assertTextContains("Waiting for you")
        val tops = listOf(9, 8, 3, 6).map { rule.onNodeWithTag("task:$it").getBoundsInRoot().top }
        assertEquals(tops.sorted(), tops)
    }

    @Test
    fun a_task_s_proof_opens_from_its_card_and_from_the_rail() {
        val logo = Task(8, "Draw the logo", "waiting_for_you", "Waiting for you", open = true, proof = "logo.svg", proofFile = FileLink("logo.svg", 12, "logo.svg", false))
        val report = Task(9, "Check the login", "done", "Done", open = false, proof = "Report of «Login»", proofFile = FileLink("Report of «Login»", 13, "report.txt", false))
        val phone = phone(page(listOf(logo, report)).copy(entries = listOf(Entry(1, "user", "Ship the export"), Entry(5, "task", "Check the login", task = 9))))
        // Neither file is there: what the machine answers names the one the tap asked for. A copy that
        // arrives opens as a path of a message does (`TunnelPageTest`), whose FileProvider keeps the
        // folder of the first test that uses it.
        start(phone)

        rule.onNodeWithTag("task-card-end:9", useUnmergedTree = true).assertTextContains("Report of «Login»").performClick()
        rule.waitForIdle()
        rule.onNodeWithText("Not opened: no file shown as 13", substring = true, useUnmergedTree = true).assertExists()

        tap("open-rail")
        rule.onNodeWithTag("task:8").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("task-proof:8", useUnmergedTree = true).assertTextContains("logo.svg").performClick()
        rule.waitForIdle()
        rule.onNodeWithText("Not opened: no file shown as 12", substring = true, useUnmergedTree = true).assertExists()
    }

    @Test
    fun a_task_s_pull_request_whose_page_is_known_is_a_link() {
        start(phone(page(listOf(export.copy(pages = mapOf("#409" to "https://github.com/acme/app/pull/409"))))))
        tap("open-rail")
        rule.onNodeWithTag("task-ref:3:#409", useUnmergedTree = true).assertHasClickAction()
        rule.onNodeWithTag("task-ref:3:ABC-12", useUnmergedTree = true).assertHasNoClickAction()
    }

    @Test
    fun a_task_unfolds_to_its_sessions_and_a_tap_on_one_opens_it() {
        val phone = phone(page(listOf(export)))
        start(phone)
        tap("open-rail")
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
    fun the_tasks_are_ordered_waiting_in_progress_then_to_do_and_done_ones_are_absent() {
        start(phone(page(listOf(login, export, docs, done, colours))))
        tap("open-rail")
        rule.onNodeWithTag("task-state:4", useUnmergedTree = true).assertTextContains("Waiting for you")
        rule.onNodeWithTag("task-state:5", useUnmergedTree = true).assertTextContains("Stuck 3 days")
        rule.onNodeWithTag("task-state:3", useUnmergedTree = true).assertTextContains("In progress")
        rule.onNodeWithTag("task-state:6", useUnmergedTree = true).assertTextContains("To do")
        val tops = listOf(4L, 3L, 6L, 5L).map { rule.onNodeWithTag("task:$it").getBoundsInRoot().top }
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
        rule.onNodeWithTag("rail-agent:c1").assertIsDisplayed()
        rule.onNodeWithTag("rail-agent:s1").assertDoesNotExist()
        rule.onNodeWithTag("rail-agent:s2").assertDoesNotExist()
    }

    private val many = page(
        (1L..20L).map { Task(it, "Task number $it", "to_do", "To do", open = true) },
        (1..10).map { Child("a$it", "Agent number $it", "working", "worker", 1, parent = "b1") },
    )

    @Test
    fun every_heading_is_in_sight_with_twenty_tasks_and_ten_agents() {
        start(phone(many))
        tap("open-rail")
        val sheet = rule.onNodeWithTag("bot-rail-sheet").getBoundsInRoot()
        val agents = rule.onNodeWithTag("rail-agents-body").getBoundsInRoot()
        rule.onNodeWithTag("rail-tasks").assertIsDisplayed()
        rule.onNodeWithTag("rail-agents").assertIsDisplayed()
        assertTrue("$agents in $sheet", agents.bottom <= sheet.bottom && agents.bottom - agents.top > 100.dp)
        // Each scrolls inside.
        rule.onNodeWithTag("task:20").performScrollTo().assertIsDisplayed()
        rule.onNodeWithTag("rail-agent:a10").performScrollTo().assertIsDisplayed()
        rule.onNodeWithTag("rail-tasks").assertIsDisplayed()
    }

    private fun tall(tag: String) = rule.onNodeWithTag(tag).getBoundsInRoot().let { (it.bottom - it.top).value }

    @Test
    fun a_short_section_leaves_its_room() {
        start(phone(many.copy(children = listOf(reader))))
        tap("open-rail")
        // The one agent takes its own height; the tasks have all the rest of the sheet.
        val agents = tall("rail-agents-body")
        assertEquals(tall("rail-agent:c1"), agents, 1f)
        assertTrue("${tall("rail-tasks-body")} over $agents", tall("rail-tasks-body") > 4 * agents)
        tap("rail-agents")
        rule.onNodeWithTag("rail-agents-body").assertDoesNotExist()
    }

    @Test
    fun the_heights_follow_a_task_that_unfolds_frame_by_frame() {
        val sessions = (1..2).map { TaskSession("server", "t$it", "Session $it", "working", "working") }
        start(phone(many.copy(tasks = listOf(export.copy(sessions = sessions)))))
        tap("open-rail")
        val before = tall("rail-agents-body")
        rule.mainClock.autoAdvance = false
        rule.onNodeWithTag("task:3").performClick()
        val heights = mutableListOf(before)
        repeat(40) {
            rule.mainClock.advanceTimeByFrame()
            heights += tall("rail-agents-body")
        }
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        val whole = before - tall("rail-agents-body")
        // The agents give the room the task takes, a little each frame, and never take it back.
        assertTrue("$heights", whole > 40f)
        heights.zipWithNext().forEach { (from, to) ->
            assertTrue("$from then $to of $heights", to <= from + 1f && from - to < whole * 0.6f)
        }
        assertTrue("$heights", heights.distinct().size > 4)
        assertEquals(before - whole, heights.last(), 1f)
    }

    @Test
    fun a_section_folded_stays_so_for_its_bot_after_a_restart_and_another_bot_keeps_its_own() {
        val phone = phone(page(listOf(export), listOf(reader)))
        phone.pages["b2"] = page(listOf(login)).copy(agent = "b2", title = "Bo")
        phone.state.value = phone.state.value.copy(bots = listOf(ada, Bot("server", "b2", "Bo", colour = "#f74f8c", state = "at_rest")))
        val shown = mutableStateOf(0 to "b1")
        rule.setContent {
            // Each number is the app started anew.
            key(shown.value) {
                FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = SessionKey("server", shown.value.second))
            }
        }
        rule.waitForIdle()
        tap("open-rail")
        tap("rail-tasks")
        rule.onNodeWithTag("rail-tasks-body").assertDoesNotExist()
        rule.onNodeWithTag("rail-tasks-count", useUnmergedTree = true).assertTextContains("1")

        shown.value = 1 to "b2"
        rule.waitForIdle()
        tap("open-rail")
        rule.onNodeWithTag("task:6").assertIsDisplayed()

        shown.value = 2 to "b1"
        rule.waitForIdle()
        tap("open-rail")
        rule.onNodeWithTag("rail-tasks-body").assertDoesNotExist()
        rule.onNodeWithTag("rail-agent:c1").assertIsDisplayed()
        tap("rail-tasks")
        rule.onNodeWithTag("task:3").assertIsDisplayed()
    }
}
