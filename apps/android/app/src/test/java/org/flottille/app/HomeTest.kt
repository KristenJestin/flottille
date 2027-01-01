package org.flottille.app

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.filterToOne
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onChildren
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.core.Ask
import org.flottille.core.AskOption
import org.flottille.core.AskQuestion
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.FaceLook
import org.flottille.core.Loss
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Member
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

/**
 * The first page and what it opens (#2714): one list, what waits for the user on its line and on the page
 * it leads to, Search, Machines and This phone. A test for each scenario, named after it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w390dp-h1600dp-xhdpi", application = android.app.Application::class)
class HomeTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-27T10:00:00Z").toEpochMilli()
    private var open by mutableStateOf<SessionKey?>(null)

    private val ada = Bot("server", "b1", "Ada", face = FaceLook("dome", "teal"), scope = listOf("recipes"), lastSaid = "The export is ready.", lastAt = now - 60_000)
    private val bea = Bot("laptop", "b2", "Bea", colour = "#4f8cf7")

    private fun view() = PhoneView(
        role = "controller",
        name = "pixel",
        machines = listOf(Machine("server", MachineState.Online, now), Machine("laptop", MachineState.Online, now)),
        members = listOf(
            Member("server", "runner", "server", "teal", you = false, addedBy = "the hub"),
            Member("laptop", "runner", "laptop", "blue", you = false, addedBy = "the hub"),
            Member("pixel", "controller", "phone", "purple", you = true, addedBy = "the hub"),
        ),
        bots = listOf(ada, bea),
        projects = listOf(
            Project(
                "recipes",
                listOf(
                    SessionRow("server", "a1", "Fix the login", "idle", now, created = 30),
                    SessionRow("server", "a2", "Its tests", "idle", now, created = 20, pilot = "a1", pilotMachine = "server"),
                    SessionRow("server", "s1", "Remove the export", "idle", now, created = 10, bot = "b1", botMachine = "server"),
                    SessionRow("laptop", "s2", "Check the links", "idle", now, created = 5, bot = "b1", botMachine = "server"),
                ),
            ),
        ),
    )

    private fun request(agent: String = "a1", machine: String = "server") =
        Request(machine, 4, agent, "run", "call", "git push", false, "", "", "", "asked by $agent · #4", emptyList(), at = 5)

    private fun ask(agent: String, machine: String = "server") = Ask(
        machine, agent, 7, "Which one?", listOf(AskQuestion("Which one?", listOf(AskOption("This", ""), AskOption("That", "")), multiple = false)), at = 6,
    )

    private fun start(view: PhoneView): FakePhone {
        val phone = FakePhone(view)
        for ((agent, machine) in listOf("a1" to "server", "a2" to "server", "s1" to "server", "b1" to "server", "b2" to "laptop")) {
            phone.pages[agent] = Conversation(
                machine, agent, agent, "ask", working = false, child = false, ended = false, more = false, entries = emptyList(), children = emptyList(),
                bot = agent.startsWith("b"), tasksRead = true,
            )
        }
        rule.setContent {
            FlottilleApp(phone, "pixel", ZoneOffset.UTC, { now }, scanner = {}, open = open, onOpened = { open = null })
        }
        rule.waitForIdle()
        return phone
    }

    private fun tap(tag: String) {
        rule.onNodeWithTag(tag).performClick()
        rule.waitForIdle()
    }

    private fun there(tag: String) = rule.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    private fun change(phone: FakePhone, to: (PhoneView) -> PhoneView) {
        rule.runOnIdle { phone.state.value = to(phone.state.value) }
        rule.waitForIdle()
    }

    /** What can wait: its name, the session its notification names, its line of the first page, its mark there, its card. */
    private class Kind(val name: String, val told: SessionKey, val line: String, val mark: String, val card: String, val request: Request? = null, val ask: Ask? = null)

    private val kinds = listOf(
        Kind("a session's call", SessionKey("server", "a1"), "session:server:a1", "mark:server:a1", "request:4", request()),
        Kind("a base request", SessionKey("server", "a1"), "session:server:a1", "mark:server:a1", "request:4", request().copy(base = true, always = "It always asks.")),
        Kind(
            "a removal that loses something", SessionKey("server", "a1"), "session:server:a1", "mark:server:a1", "remove:4",
            request().copy(tool = "workspace", losses = listOf(Loss("Lost for good", "", listOf("2 files")))),
        ),
        Kind("a connection to write", SessionKey("server", "a1"), "session:server:a1", "mark:server:a1", "deny:4", request().copy(tool = "connections", kind = "action")),
        Kind("a child's", SessionKey("server", "a1"), "session:server:a1", "mark:server:a1", "request:4", request("c7").copy(session = "a1", child = "The tests", page = "a1")),
        Kind(
            "one asked on another machine", SessionKey("laptop", "a1@ffff"), "session:server:a1", "mark:server:a1", "request:4",
            request("a1@ffff", "laptop").copy(session = "a1", sessionMachine = "server", page = "a1", pageMachine = "server"),
        ),
        Kind("a bot's own", SessionKey("server", "b1"), "bot:server:b1", "bot-mark:b1", "request:4", request("b1")),
        Kind("a session's of a bot", SessionKey("server", "s1"), "bot:server:b1", "bot-mark:b1", "request:4", request("s1").copy(page = "b1")),
        Kind(
            "a session's of a bot of another machine", SessionKey("laptop", "s2"), "bot:server:b1", "bot-mark:b1", "request:4",
            request("s2", "laptop").copy(page = "b1", pageMachine = "server"),
        ),
        Kind(
            "one of a caller no machine lists", SessionKey("server", "f0@ffff"), "unlisted:server:f0@ffff", "unlisted:server:f0@ffff:mark", "request:4",
            request("f0@ffff").copy(session = "", page = "f0@ffff", pageMachine = "server"),
        ),
        Kind("a session's question", SessionKey("server", "a1"), "session:server:a1", "mark:server:a1", "ask:7", ask = ask("a1")),
        Kind("a bot's question", SessionKey("laptop", "b2"), "bot:laptop:b2", "bot-mark:b2", "ask:7", ask = ask("b2", "laptop")),
        Kind("a question of a bot's session", SessionKey("server", "s1"), "bot:server:b1", "bot-mark:b1", "ask:7", ask = ask("s1").copy(page = "b1", asker = "Remove the export")),
    )

    @Test
    fun a_request_of_each_kind_is_seen_from_home_and_opened_by_its_notification() {
        val phone = start(view())
        for (kind in kinds) {
            assertTrue("before ${kind.name}", !there(kind.card))
            change(phone) { it.copy(requests = listOfNotNull(kind.request), asks = listOfNotNull(kind.ask)) }
            val mark = rule.onNodeWithTag(kind.mark, useUnmergedTree = true).fetchSemanticsNode().config.getOrNull(SemanticsProperties.ContentDescription)?.single().orEmpty()
            assertTrue("${kind.name} is a dot of ${kind.line}: $mark", mark.startsWith("Needs you"))
            tap(kind.line)
            assertTrue("${kind.name} is on the page its line opens", there(kind.card))
            tap("page-back")

            rule.runOnIdle { open = kind.told }
            rule.waitForIdle()
            assertTrue("${kind.name} is on the page its notification opens", there(kind.card))
            tap("page-back")
            rule.onNodeWithTag("home").assertIsDisplayed()
            change(phone) { it.copy(requests = emptyList(), asks = emptyList()) }
        }
    }

    @Test
    fun what_waits_of_a_folded_launch_or_an_ended_launcher_is_seen_on_what_folds_it() {
        val phone = start(view().copy(requests = listOf(request("a2").copy(page = "a2"))))
        change(phone) { it.copy(projects = it.projects.map { p -> p.copy(sessions = p.sessions.map { row -> if (row.agent == "a2") row.copy(waiting = true) else row }) }) }
        fun mark(tag: String) = rule.onNodeWithTag(tag, useUnmergedTree = true).fetchSemanticsNode().config.getOrNull(SemanticsProperties.ContentDescription)?.single().orEmpty()
        assertTrue(mark("mark:server:a1").startsWith("Needs you"))
        tap("own")
        assertTrue(mark("own:mark").startsWith("Needs you"))
        change(phone) { it.copy(projects = it.projects.map { p -> p.copy(sessions = p.sessions.map { row -> if (row.agent == "a1") row.copy(state = "ended") else row }) }) }
        assertTrue(mark("ended:mark").startsWith("Needs you"))
    }

    @Test
    fun what_a_routine_asks_is_in_the_talk_of_the_bot_that_carries_it_never_a_line_of_home() {
        val run = SessionRow("server", "r1", "Check the dead links", "idle", now, waiting = true, created = 50, bot = "b1", botMachine = "server")
        val asked = request("r1").copy(source = "For its routine “Check the dead links” · asked by Check the dead links · #4", page = "b1")
        start(view().let { it.copy(projects = listOf(it.projects.single().copy(sessions = it.projects.single().sessions + run)), requests = listOf(asked), asks = listOf(ask("r1").copy(page = "b1", asker = "Check the dead links"))) })
        assertTrue("no line of its own", !there("session:server:r1") && !there("unlisted:server:r1"))
        rule.onNodeWithTag("own").assertTextContains("1")
        assertTrue(there("bot-mark:b1"))
        tap("bot:server:b1")
        rule.onNodeWithTag("request-source:4").assertTextContains("For its routine “Check the dead links”", substring = true)
        assertTrue(there("ask:7"))
    }

    @Test
    fun home_is_one_list_with_the_bots_first_and_no_bottom_bar() {
        start(view().copy(bots = listOf(ada.copy(unreadSince = now), bea)))
        for (gone in listOf("tab:needs-you", "tab:sessions", "tab:machines", "needs-you")) assertTrue(gone, !there(gone))
        val tops = listOf("bot:server:b1", "bot:laptop:b2", "own", "session:server:a1").map { rule.onNodeWithTag(it).getBoundsInRoot().top }
        assertEquals(tops.sorted(), tops)
        rule.onNodeWithTag("bot-words:b1", useUnmergedTree = true).assertTextContains("The export is ready.")
        rule.onNodeWithTag("bot-at:b1", useUnmergedTree = true).assertIsDisplayed()
        assertTrue("not seen, it asks nothing", there("bot-unread:b1") && !there("bot-mark:b1"))
        assertTrue("a bot's session is on its page", !there("session:server:s1"))
        tap("bot:server:b1")
        tap("open-rail")
        rule.onNodeWithTag("bot-session:0:s1").assertIsDisplayed().performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("page-title").assertTextContains("Remove the export")
    }

    @Test
    fun back_counts_the_other_lines_that_wait() {
        val phone = start(view().copy(requests = listOf(request()), asks = listOf(ask("b2", "laptop"))))
        tap("open-machines")
        rule.onNodeWithTag("back-waiting", useUnmergedTree = true).assertIsDisplayed()
        fun count() = rule.onNodeWithTag("machines-back").fetchSemanticsNode().config.getOrNull(SemanticsProperties.StateDescription)
        assertEquals("2 wait for you", count())
        tap("machines-back")
        tap("bot:laptop:b2")
        assertEquals("1 waits for you", rule.onNodeWithTag("page-back").fetchSemanticsNode().config.getOrNull(SemanticsProperties.StateDescription))
        change(phone) { it.copy(requests = emptyList()) }
        assertTrue(!there("back-waiting"))
    }

    @Test
    fun a_viewer_sees_what_waits_and_starts_nor_answers_anything() {
        start(view().copy(role = "viewer", requests = listOf(request("b1"))))
        assertTrue(!there("new-session") && there("bot-mark:b1"))
        tap("bot:server:b1")
        assertTrue(there("request:4"))
        assertTrue(!there("allow:4") && !there("deny:4") && !there("composer") && !there("open-bot-menu"))
        tap("page-title")
        assertTrue(there("bot-places") && !there("bot-places-change"))
    }

    @Test
    fun search_finds_a_bot_and_a_session_and_opens_it_in_its_place() {
        start(view())
        tap("open-search")
        for (found in listOf("found:server:b1", "found:laptop:b2", "found:server:a1", "found:server:s1")) assertTrue(found, there(found))
        rule.onNodeWithTag("search-field").performTextInput("login")
        rule.waitForIdle()
        assertTrue(there("found:server:a1") && !there("found:server:b1") && !there("found:server:s1"))
        tap("found:server:a1")
        rule.onNodeWithTag("page-title").assertTextContains("Fix the login")
        tap("page-back")
        rule.onNodeWithTag("home").assertIsDisplayed()
        tap("open-search")
        rule.onNodeWithTag("search-field").performTextInput("nobody")
        rule.waitForIdle()
        rule.onNodeWithTag("search-nothing").assertIsDisplayed()
    }

    @Test
    fun no_machine_is_said_on_home_and_on_machines() {
        start(PhoneView(role = "controller", name = "pixel"))
        rule.onNodeWithTag("no-bot").assertIsDisplayed()
        rule.mainClock.advanceTimeBy(6_000)
        assertTrue("none is not none that answers", !there("no-machine-answers"))
        tap("open-machines")
        rule.onNodeWithTag("no-machine").assertIsDisplayed()
    }

    @Test
    fun a_machine_to_update_has_a_dot_and_its_number_and_no_button() {
        val server = Machine("server", MachineState.Online, now, version = "0.7.9", toUpdate = true)
        val phone = start(view().copy(machines = listOf(server)))
        fun says(tag: String, words: String) = rule.onNodeWithTag(tag, useUnmergedTree = true).onChildren().filterToOne(hasText(words)).assertExists()
        assertTrue(there("machines-older"))
        tap("open-machines")
        says("machine-version:server", "0.7.9")
        rule.onNode(hasText("Update")).assertDoesNotExist()
        // Off, its number stays.
        change(phone) { it.copy(machines = listOf(server.copy(state = MachineState.Offline, toUpdate = false))) }
        says("machine-version:server", "0.7.9")
        // Of an older protocol, its menu says where it is updated.
        change(phone) { it.copy(machines = listOf(server.copy(state = MachineState.NeedsUpdate))) }
        says("machine-state:server", "Not linked")
        tap("machine-more:server")
        rule.onNodeWithTag("machine-why").assertTextContains("update it on the machine itself", substring = true)
        rule.onNodeWithTag("machine-still").assertTextContains("0.7.9", substring = true)
        rule.onNode(hasContentDescription("Close")).performClick()
        change(phone) { it.copy(machines = listOf(Machine("server", MachineState.Online, now))) }
        assertTrue(!there("machine-version:server"))
        tap("machines-back")
        assertTrue(!there("machines-older"))
    }

    @Test
    fun one_machine_off_is_off_alone_and_its_bot_opens() {
        start(view().copy(machines = listOf(Machine("server", MachineState.Online, now), Machine("laptop", MachineState.Offline, now)), bots = listOf(ada, bea.copy(state = "offline"))))
        rule.mainClock.advanceTimeBy(6_000)
        rule.waitForIdle()
        assertTrue(there("bot-off:b2") && !there("bot-off:b1") && !there("no-machine-answers"))
        tap("bot:laptop:b2")
        rule.onNodeWithTag("bot-machine-off").assertIsDisplayed()
        tap("bot-see-machines")
        rule.onNodeWithTag("machine:laptop").assertIsDisplayed()
    }

    @Test
    fun several_machines_none_answering_are_said_with_a_way_to_try_again() {
        val phone = start(view().copy(machines = listOf(Machine("server", MachineState.Offline, now), Machine("laptop", MachineState.Offline, now))))
        assertTrue("not as the app opens", !there("no-machine-answers"))
        rule.mainClock.advanceTimeBy(6_000)
        rule.waitForIdle()
        rule.onNodeWithTag("no-machine-answers").assertIsDisplayed()
        rule.onNodeWithTag("bot:server:b1").assertIsDisplayed()
        val before = phone.networkChanges
        tap("try-again")
        assertEquals(before + 1, phone.networkChanges)
        change(phone) { view() }
        assertTrue(!there("no-machine-answers"))
    }

    @Test
    fun a_session_whose_machine_is_off_opens_only_for_what_waits() {
        val off = view().copy(machines = listOf(Machine("server", MachineState.Offline, now), Machine("laptop", MachineState.Online, now)))
        val phone = start(off)
        tap("session:server:a1")
        rule.onNodeWithTag("home").assertIsDisplayed()
        change(phone) { it.copy(requests = listOf(request())) }
        tap("session:server:a1")
        assertTrue(there("request:4") && there("request-off:4"))
    }

    @Test
    fun one_pile_of_a_machine_is_spread_at_a_time() {
        val more = (1..5).map { Bot("server", "m$it", "Bot $it", colour = "#4f8cf7") }
        start(view().copy(bots = listOf(ada, bea) + more))
        tap("open-machines")
        assertEquals(listOf(true, true, true, false), (0..3).map { there("in-pile:bots:server:$it") })
        rule.onNodeWithTag("pile-more:bots:server", useUnmergedTree = true).assertTextContains("+3")
        tap("pile:bots:server")
        assertTrue((0..5).all { there("in-pile:bots:server:$it") } && !there("pile-more:bots:server"))
        fun state(tag: String) = rule.onNodeWithTag(tag).fetchSemanticsNode().config.getOrNull(SemanticsProperties.StateDescription)
        tap("pile:projects:server")
        assertEquals("Piled" to "Spread", state("pile:bots:server") to state("pile:projects:server"))
        tap("pile:projects:server")
        assertEquals("Piled", state("pile:projects:server"))
    }
}
