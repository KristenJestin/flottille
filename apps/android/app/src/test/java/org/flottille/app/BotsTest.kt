package org.flottille.app

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.core.Ask
import org.flottille.core.AskOption
import org.flottille.core.AskQuestion
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.FaceLook
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Member
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.Reply
import org.flottille.core.SessionRow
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
 * The bots on the phone (#1969, `docs/remote.md`, "The Android app"; `docs/bots.md`): the Bots
 * section heading Sessions, the app opening on the default bot's page, its conversation with its
 * task cards and its ask cards, its open tasks in its rail. One test for each scenario of the issue.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class BotsTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-17T10:00:00Z").toEpochMilli()

    private val ada = Bot("server", "b1", "Ada", colour = "#4f8cf7", state = "at_rest", default = true)
    private val bea = Bot("laptop", "b2", "Bea", icon = "rocket", state = "offline")

    private val export = Task(
        3, "Add the export", "in_progress", "In progress", open = true,
        sessions = listOf(TaskSession("server", "s1", "Export", "working", "working · pull request #7 open")),
        line = "Sessions · 1 launched · 1 running",
    )

    private fun adaPage(
        entries: List<Entry> = listOf(Entry(1, "user", "Ship the export"), Entry(2, "agent", "On it.")),
        tasks: List<Task> = emptyList(),
        read: Boolean = true,
        working: Boolean = false,
    ) = Conversation(
        "server", "b1", "Ada", "ask", working, child = false, ended = false, more = false, entries = entries,
        children = emptyList(), bot = true, tasks = tasks, tasksRead = read,
    )

    private fun phone(bots: List<Bot> = listOf(ada, bea), asks: List<Ask> = emptyList(), page: Conversation = adaPage()): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now), Machine("laptop", MachineState.Offline, now)),
                bots = bots,
                projects = listOf(Project("app", listOf(SessionRow("server", "s1", "Export", "working", now, created = now)))),
                asks = asks,
            ),
        )
        phone.pages["b1"] = page
        phone.pages["s1"] = Conversation("server", "s1", "Export", "auto", true, false, false, false, emptyList(), emptyList())
        return phone
    }

    private fun start(phone: FakePhone, open: SessionKey? = null) {
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = open)
        }
        rule.waitForIdle()
    }

    @Test
    fun the_sessions_destination_starts_with_the_bots_section() {
        val phone = phone(bots = listOf(ada.copy(default = false), bea))
        start(phone)
        rule.onNodeWithTag("tab:sessions").performClick()
        rule.waitForIdle()

        rule.onNodeWithTag("bots").assertIsDisplayed()
        rule.onNodeWithTag("bot:server:b1").assertIsDisplayed()
        // A bot whose machine is off is still listed, its ring saying so.
        rule.onNodeWithTag("bot:laptop:b2").assertIsDisplayed()
        rule.onNodeWithTag("bot-off:b2", useUnmergedTree = true).assertIsDisplayed()
        val bots = rule.onNodeWithTag("bots").getBoundsInRoot()
        val session = rule.onNodeWithTag("session:server:s1").getBoundsInRoot()
        assertTrue("the Bots section heads the list", bots.top < session.top)

        // Its state changes on its row: a question waiting is its dot.
        phone.state.value = phone.state.value.copy(bots = listOf(ada.copy(default = false, state = "working", waiting = 1), bea))
        rule.waitForIdle()
        rule.onNodeWithTag("bot-mark:b1", useUnmergedTree = true).assertContentDescriptionEquals("Needs you")

        // A tap opens its page.
        rule.onNodeWithTag("bot:server:b1").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("page-title").assertTextContains("Ada")
    }

    /** How many nodes of the screen, merged or not, carry [tag]. */
    private fun count(tag: String) = rule.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().size

    /** Its state said once (#2112): a face says it alone; the row's mark says what a face cannot. */
    @Test
    fun a_face_bot_s_state_is_said_by_its_face_its_row_s_dot_and_its_ring_only() {
        val face = ada.copy(default = false, colour = "", face = FaceLook("dome", "teal"))
        val phone = phone(bots = listOf(face.copy(state = "working")))
        start(phone)
        rule.onNodeWithTag("tab:sessions").performClick()
        rule.waitForIdle()

        // Working: no spinner and no words on its row.
        assertEquals("no state in words", 0, count("bot-state:b1"))
        assertEquals("no spinner", 0, count("bot-mark:b1"))

        // A question waits: the dot, once.
        phone.state.value = phone.state.value.copy(bots = listOf(face.copy(state = "working", waiting = 1)))
        rule.waitForIdle()
        assertEquals(1, count("bot-mark:b1"))
        rule.onNodeWithTag("bot-mark:b1", useUnmergedTree = true).assertContentDescriptionEquals("Needs you")

        // Its page's header says nothing of its state.
        rule.onNodeWithTag("bot:server:b1").performClick()
        rule.waitForIdle()
        assertEquals(0, count("bot-state"))
    }

    @Test
    fun a_colour_bot_working_has_the_spinner_once_and_no_word() {
        val phone = phone(bots = listOf(ada.copy(default = false, state = "working")))
        start(phone)
        rule.onNodeWithTag("tab:sessions").performClick()
        rule.waitForIdle()

        assertEquals("the spinner, once", 1, count("bot-mark:b1"))
        rule.onNodeWithTag("bot-mark:b1", useUnmergedTree = true).assertContentDescriptionEquals("Running")
        assertEquals("no state in words", 0, count("bot-state:b1"))
        rule.onNodeWithTag("bot:server:b1").performClick()
        rule.waitForIdle()
        assertEquals("nothing more in its header", 0, count("bot-state"))
    }

    /** Its machine, as a session's row has it (#2101): the phone runs nothing, so every bot's. */
    @Test
    fun a_bot_s_row_and_its_header_show_the_machine_it_runs_on() {
        val phone = phone(bots = listOf(ada.copy(default = false), bea))
        phone.state.value = phone.state.value.copy(
            members = listOf(
                Member("server", "runner", "server", "teal", you = false, addedBy = "the hub"),
                Member("laptop", "runner", "laptop", "blue", you = false, addedBy = "the hub"),
            ),
        )
        start(phone)
        rule.onNodeWithTag("tab:sessions").performClick()
        rule.waitForIdle()

        rule.onNodeWithTag("bot-machine:b1", useUnmergedTree = true).assertContentDescriptionEquals("server, online")
        rule.onNodeWithTag("bot-machine:b2", useUnmergedTree = true).assertContentDescriptionEquals("laptop, offline since 10:00")

        rule.onNodeWithTag("bot:server:b1").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("bot-page-machine", useUnmergedTree = true).assertContentDescriptionEquals("server, online")
    }

    @Test
    fun a_bot_whose_machine_is_off_says_it_once_by_its_header_s_mark() {
        val phone = phone(bots = listOf(bea))
        phone.state.value = phone.state.value.copy(
            members = listOf(Member("laptop", "runner", "laptop", "blue", you = false, addedBy = "the hub")),
        )
        phone.pages["b2"] = adaPage().copy(machine = "laptop", agent = "b2", title = "Bea")
        start(phone)
        rule.onNodeWithTag("tab:sessions").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("bot-off:b2", useUnmergedTree = true).assertIsDisplayed()
        assertEquals("no words on its row", 0, count("bot-state:b2"))

        rule.onNodeWithTag("bot:laptop:b2").performClick()
        rule.waitForIdle()
        // The header's mark says it, its badge and its description: no words besides (#2101).
        rule.onNodeWithTag("bot-page-machine", useUnmergedTree = true).assertContentDescriptionEquals("laptop, offline since 10:00")
        assertEquals(0, count("bot-state"))
    }

    @Test
    fun opening_the_app_with_a_default_bot_shows_its_page() {
        val phone = phone()
        start(phone)

        rule.onNodeWithTag("page-title").assertTextContains("Ada")
        rule.onNodeWithTag("bot-state").assertDoesNotExist()
        rule.onNodeWithTag("bot-avatar:b1").assertIsDisplayed()
        assertEquals(listOf("server" to "b1"), phone.follows)
        // A bot's page has no mode, no tree and no session menu: they are its settings' business.
        rule.onNodeWithTag("mode").assertDoesNotExist()
        rule.onNodeWithTag("open-tree").assertDoesNotExist()
        rule.onNodeWithTag("open-session-menu").assertDoesNotExist()
    }

    @Test
    fun opening_the_app_without_a_default_bot_shows_needs_you_as_today() {
        val phone = phone(bots = listOf(ada.copy(default = false)))
        start(phone)

        rule.onNodeWithTag("page").assertDoesNotExist()
        val selected = rule.onNodeWithTag("tab:needs-you").fetchSemanticsNode().config.getOrNull(SemanticsProperties.Selected)
        assertEquals(true, selected)
        assertTrue(phone.follows.isEmpty())
    }

    @Test
    fun a_message_sent_from_the_phone_reaches_the_bot_and_its_reply_streams_in() {
        val phone = phone()
        start(phone)

        rule.onNodeWithTag("composer").performTextInput("And the tests")
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
        assertEquals(listOf(FakePhone.Sent("server", "b1", "And the tests", emptyList())), phone.sentToBots)
        assertTrue("a bot is no session: never agent.send", phone.sent.isEmpty())

        // Its reply comes in pieces, as the core streams it.
        for (words in listOf("Running", "Running them now.")) {
            phone.state.value = phone.state.value.copy(
                conversation = adaPage(
                    entries = listOf(Entry(1, "user", "Ship the export"), Entry(2, "agent", "On it."), Entry(3, "user", "And the tests"), Entry(4, "agent", words)),
                    working = true,
                ),
            )
            rule.waitForIdle()
        }
        rule.onNodeWithText("Running them now.").assertIsDisplayed()
    }

    @Test
    fun an_ask_card_answered_on_the_phone_answers_the_bot_s_ask() {
        val ask = Ask(
            "server", "b1", 12, "Merge #7?",
            listOf(AskQuestion("Merge #7?", listOf(AskOption("Merge", ""), AskOption("Wait", "")), multiple = false)),
        )
        val phone = phone(asks = listOf(ask))
        start(phone)

        // Needs you, under the page, has the same card: this is the page's.
        fun onPage(tag: String) = rule.onNode(hasTestTag(tag) and hasAnyAncestor(hasTestTag("page")))
        onPage("ask:12").assertIsDisplayed()
        onPage("option:0:Merge").performClick()
        rule.waitForIdle()
        onPage("ask-answer").performClick()
        rule.waitForIdle()
        assertEquals(listOf(FakePhone.AskAnswered("server", "b1", 12, listOf(Reply(listOf("Merge"), "")))), phone.askAnswers)
    }

    @Test
    fun a_task_added_by_the_bot_appears_in_its_rail_its_sessions_folded_under_it() {
        val phone = phone()
        start(phone)
        // Nothing above the conversation: the rail is a sheet from the header.
        rule.onNodeWithTag("bot-tasks").assertDoesNotExist()

        phone.state.value = phone.state.value.copy(conversation = adaPage(tasks = listOf(export)))
        rule.waitForIdle()
        rule.onNodeWithTag("open-rail").performClick()
        rule.waitForIdle()
        rule.onNodeWithText("Add the export", useUnmergedTree = true).assertIsDisplayed()
        rule.onNodeWithTag("task-state:3", useUnmergedTree = true).assertTextContains("In progress")
        // Its sessions are folded under it; a tap unfolds them, and one opens its page.
        rule.onNodeWithTag("task-sessions:3").assertDoesNotExist()
        rule.onNodeWithTag("task:3").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("task-session:3:s1").assertIsDisplayed()
        rule.onNodeWithTag("task-session:3:s1").performClick()
        rule.waitForIdle()
        assertEquals("server" to "s1", phone.follows.last())
    }

    @Test
    fun a_task_done_leaves_the_list_and_its_card_updates_in_place() {
        val card = listOf(Entry(1, "user", "Ship the export"), Entry(5, "task", "Add the export", task = 3))
        val phone = phone(page = adaPage(entries = card, tasks = listOf(export), read = false))
        start(phone)
        // Until the tasks are read, its state is a skeleton.
        rule.onNodeWithTag("task-card:3").assertIsDisplayed()
        rule.onNodeWithTag("task-card-pending:3").assertIsDisplayed()

        phone.state.value = phone.state.value.copy(conversation = adaPage(entries = card, tasks = listOf(export)))
        rule.waitForIdle()
        rule.onNodeWithTag("task-card-state:3", useUnmergedTree = true).assertTextContains("In progress")
        rule.onNodeWithText("Sessions · 1 launched · 1 running").assertIsDisplayed()

        val done = export.copy(state = "done", said = "Done", open = false, proof = "https://forge.example.net/app/pull/7")
        phone.state.value = phone.state.value.copy(conversation = adaPage(entries = card, tasks = listOf(done)))
        rule.waitForIdle()
        rule.onNodeWithTag("task-card-state:3", useUnmergedTree = true).assertTextContains("Done")
        rule.onNodeWithTag("task-card-end:3", useUnmergedTree = true).assertTextContains("https://forge.example.net/app/pull/7")
        // Done, it leaves the rail.
        rule.onNodeWithTag("open-rail").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("task:3").assertDoesNotExist()
    }

    private val gone = export.copy(
        title = "SHOP-179 – Add the export", state = "dropped", said = "Dropped", open = false, tickets = listOf("SHOP-179"),
        putBack = "Put the task \"SHOP-179 – Add the export\" back in your tasks.",
    )
    private val goneLine = Entry(6, "dropped", "On hold until March, asked by Noor", summary = "Removed from the tasks: Add the export", task = 3)
    private val dropped = listOf(Entry(1, "user", "Ship the export"), goneLine)

    private fun stateOf(tag: String) = rule.onNodeWithTag(tag).fetchSemanticsNode().config.getOrNull(SemanticsProperties.StateDescription)

    @Test
    fun a_dropped_task_is_one_line_with_its_short_title_folded_at_first() {
        start(phone(page = adaPage(entries = dropped, tasks = listOf(gone))))
        rule.onNodeWithTag("dropped-line:3").assertContentDescriptionEquals("Removed from the tasks: Add the export")
        assertEquals("Folded", stateOf("dropped-line:3"))
        rule.onNodeWithTag("dropped-why:3").assertDoesNotExist()
        rule.onNodeWithTag("dropped-put-back:3").assertDoesNotExist()
    }

    @Test
    fun a_tap_unfolds_the_reason_and_the_references_of_a_dropped_task_and_a_second_folds_them() {
        start(phone(page = adaPage(entries = dropped, tasks = listOf(gone))))
        rule.onNodeWithTag("dropped-line:3").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("dropped-why:3").assertIsDisplayed()
        rule.onNodeWithText("On hold until March, asked by Noor").assertIsDisplayed()
        rule.onNodeWithTag("dropped-ref:3:SHOP-179").assertIsDisplayed()
        rule.onNodeWithTag("dropped-put-back:3").assertIsDisplayed()
        // Said by a screen reader with whether it is open.
        assertEquals("Unfolded", stateOf("dropped-line:3"))

        rule.onNodeWithTag("dropped-line:3").performClick()
        rule.waitForIdle()
        assertEquals("Folded", stateOf("dropped-line:3"))
        rule.mainClock.advanceTimeBy(1_000)
        rule.onNodeWithTag("dropped-put-back:3").assertDoesNotExist()
    }

    @Test
    fun put_it_back_sends_the_bot_the_message_once_a_double_tap_included() {
        val phone = phone(page = adaPage(entries = dropped, tasks = listOf(gone)))
        start(phone)
        rule.onNodeWithTag("dropped-line:3").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("dropped-put-back:3").performClick()
        rule.onNodeWithTag("dropped-put-back:3").performClick()
        rule.waitForIdle()
        assertEquals(
            listOf("Put the task \"SHOP-179 – Add the export\" back in your tasks."),
            phone.sentToBots.map { it.text },
        )
        assertEquals("server" to "b1", phone.sentToBots.single().machine to phone.sentToBots.single().agent)
    }

    @Test
    fun a_task_open_again_says_back_in_the_tasks_with_no_button_and_done_since_once_done() {
        val phone = phone(page = adaPage(entries = dropped, tasks = listOf(gone)))
        start(phone)
        rule.onNodeWithTag("dropped-line:3").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("dropped-put-back:3").assertIsDisplayed()

        val back = goneLine.copy(summary = "Back in the tasks: Add the export")
        phone.state.value = phone.state.value.copy(conversation = adaPage(entries = listOf(dropped[0], back), tasks = listOf(gone.copy(state = "to_do", said = "To do", open = true))))
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(1_000)
        rule.onNodeWithTag("dropped-line:3").assertContentDescriptionEquals("Back in the tasks: Add the export")
        rule.onNodeWithTag("dropped-put-back:3").assertDoesNotExist()

        val done = goneLine.copy(summary = "Done since: Add the export")
        phone.state.value = phone.state.value.copy(conversation = adaPage(entries = listOf(dropped[0], done), tasks = listOf(gone.copy(state = "done", said = "Done", open = false))))
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(1_000)
        rule.onNodeWithTag("dropped-line:3").assertContentDescriptionEquals("Done since: Add the export")
        rule.onNodeWithTag("dropped-put-back:3").assertDoesNotExist()
    }

    @Test
    fun put_it_back_folds_away_with_its_gap_once_the_task_is_open_again() {
        val phone = phone(page = adaPage(entries = dropped, tasks = listOf(gone)))
        start(phone)
        rule.onNodeWithTag("dropped-line:3").performClick()
        rule.waitForIdle()
        val with = height("dropped:3")

        rule.mainClock.autoAdvance = false
        val back = goneLine.copy(summary = "Back in the tasks: Add the export")
        phone.state.value = phone.state.value.copy(conversation = adaPage(entries = listOf(dropped[0], back), tasks = listOf(gone.copy(state = "to_do", said = "To do", open = true))))
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(100)
        val folding = height("dropped:3")
        rule.onNodeWithTag("dropped-put-back:3").assertExists()
        rule.mainClock.advanceTimeBy(1_000)
        rule.onNodeWithTag("dropped-put-back:3").assertDoesNotExist()
        val without = height("dropped:3")
        assertTrue("it folds away: $without < $folding < $with", without < folding && folding < with)
    }

    @Test
    fun a_dropped_task_no_longer_known_has_its_reason_and_no_button() {
        start(phone(page = adaPage(entries = dropped, tasks = emptyList())))
        rule.onNodeWithTag("dropped-line:3").performClick()
        rule.waitForIdle()
        rule.onNodeWithText("On hold until March, asked by Noor").assertIsDisplayed()
        rule.onNodeWithTag("dropped-put-back:3").assertDoesNotExist()
    }

    @Test
    fun a_notification_of_a_bot_s_question_opens_its_page() {
        // A notice names the bot by its machine and its id only (`OpenSession`'s two extras).
        val phone = phone(bots = listOf(ada.copy(default = false)))
        start(phone, open = SessionKey("server", "b1"))
        rule.onNodeWithTag("page-title").assertTextContains("Ada")
        assertEquals(listOf("server" to "b1"), phone.follows)
    }

    private fun height(tag: String) = rule.onNodeWithTag(tag).getBoundsInRoot().let { it.bottom - it.top }

    private fun titles() = rule.onAllNodesWithTag("page-title", useUnmergedTree = true).fetchSemanticsNodes()
        .map { node -> node.config.getOrNull(SemanticsProperties.Text).orEmpty().joinToString { it.text } }

    @Test
    fun switching_pages_cross_fades_the_page_leaving_staying_drawn() {
        val phone = phone(page = adaPage(tasks = listOf(export)))
        start(phone)
        // Its task in its rail, the sheet of its header (#2124).
        rule.onNodeWithTag("open-rail").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("task:3").performClick()
        rule.waitForIdle()

        // A session of its task opens in the bot's page's place.
        rule.mainClock.autoAdvance = false
        rule.onNodeWithTag("task-session:3:s1").performClick()
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(140)
        // Midway both are drawn: the bot's page, still as it was, under the session's fading in.
        assertEquals(2, rule.onAllNodesWithTag("page").fetchSemanticsNodes().size)
        assertTrue("${titles()}", titles().any { it.contains("Ada") })

        rule.mainClock.advanceTimeBy(1_000)
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        assertEquals(1, rule.onAllNodesWithTag("page").fetchSemanticsNodes().size)
        assertTrue("${titles()}", titles().none { it.contains("Ada") })
        // The page leaving let go before the new one followed: the session's conversation stays.
        assertEquals("server" to "s1", phone.follows.last())
        assertEquals("s1", phone.state.value.conversation?.agent)
    }

    @Test
    fun a_session_added_to_a_task_unfolds_in_and_one_removed_folds_away() {
        val card = listOf(Entry(1, "user", "Ship the export"), Entry(5, "task", "Add the export", task = 3))
        val docs = TaskSession("server", "s2", "Docs", "starting", "starting")
        val phone = phone(page = adaPage(entries = card, tasks = listOf(export)))
        start(phone)
        val one = height("task-card:3")

        rule.mainClock.autoAdvance = false
        phone.state.value = phone.state.value.copy(conversation = adaPage(entries = card, tasks = listOf(export.copy(sessions = export.sessions + docs))))
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(120)
        val unfolding = height("task-card:3")
        rule.mainClock.advanceTimeBy(1_000)
        val two = height("task-card:3")
        assertTrue("it unfolds: $one < $unfolding < $two", one < unfolding && unfolding < two)
        rule.onNodeWithTag("card-session:3:s2").assertIsDisplayed()

        phone.state.value = phone.state.value.copy(conversation = adaPage(entries = card, tasks = listOf(export)))
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(140)
        val folding = height("task-card:3")
        rule.onNodeWithTag("card-session:3:s2").assertExists()
        rule.mainClock.advanceTimeBy(1_000)
        rule.onNodeWithTag("card-session:3:s2").assertDoesNotExist()
        assertTrue("it folds away: $one < $folding < $two", one < folding && folding < two)
        assertEquals(one, height("task-card:3"))
    }
}
