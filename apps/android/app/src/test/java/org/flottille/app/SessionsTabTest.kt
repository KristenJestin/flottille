package org.flottille.app

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.SessionRow
import org.flottille.core.Subject
import org.flottille.app.ui.Palette
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The Sessions tab as decided (`docs/remote.md`, "The Android app"; #1441, #1522): the window's
 * sidebar, sessions by project with their machine as a mark, in one list that never jumps, a
 * session an agent launched under its launcher on any machine, the ended ones in a group of their
 * own by project. One test for each scenario.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class SessionsTabTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-11-21T22:30:00Z").toEpochMilli()

    private fun start(phone: FakePhone) {
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now })
        }
        // The app opens on Needs you (#1443): these are the Sessions tab's.
        rule.waitForIdle()
        rule.onNodeWithTag("tab:sessions").performClick()
    }

    private fun session(
        agent: String,
        created: Long,
        machine: String = "server",
        state: String = "idle",
        last: Long = created,
        waiting: Boolean = false,
        pilot: String = "",
        pilotMachine: String = if (pilot.isEmpty()) "" else machine,
        subject: Subject? = null,
        renamed: Boolean = false,
        pinned: Boolean = false,
    ) = SessionRow(
        machine, agent, "Session $agent", state, last, waiting,
        created = created, pilot = pilot, pilotMachine = pilotMachine, subject = subject, renamed = renamed, pinned = pinned,
    )

    private fun joined(vararg projects: Project) = PhoneView(
        role = "controller",
        name = "pixel",
        machines = listOf(Machine("server", MachineState.Online, now)),
        projects = projects.toList(),
    )

    /** Two online runners, the laptop and the server. */
    private fun joinedTwo(vararg projects: Project) = joined(*projects).copy(
        machines = listOf(Machine("laptop", MachineState.Online, now), Machine("server", MachineState.Online, now)),
    )

    private fun tagged(prefix: String) =
        SemanticsMatcher("its tag starts with $prefix") {
            it.config.getOrNull(SemanticsProperties.TestTag)?.startsWith(prefix) == true
        }

    /** The tags of the session rows on screen, from the top of the list down. */
    private fun rows(): List<String> =
        rule.onAllNodes(tagged("session:"))
            .fetchSemanticsNodes()
            .sortedBy { it.positionInRoot.y }
            .map { it.config[SemanticsProperties.TestTag] }

    private fun exists(tag: String) = rule.onAllNodes(SemanticsMatcher.expectValue(SemanticsProperties.TestTag, tag))
        .fetchSemanticsNodes().isNotEmpty()

    @Test
    fun an_ended_session_is_not_in_the_sessions_list() {
        val phone = FakePhone(
            joined(Project("alpha", listOf(session("a2", 200), session("a1", 100, state = "ended")))),
        )
        start(phone)
        rule.waitForIdle()

        // Not among the live ones: one folded group below every project says how many ended.
        assertEquals(listOf("session:server:a2"), rows())
        rule.onNodeWithTag("ended").assertTextContains("Ended", substring = true)
        rule.onNodeWithTag("ended").assertTextContains("1", substring = true)

        // Unfolded, the group lists it, its row saying whose it is.
        rule.onNodeWithTag("ended").performClick()
        rule.waitForIdle()
        assertEquals(listOf("session:server:a2", "session:server:a1"), rows())
        // Under its project's name, in the group.
        rule.onNodeWithTag("ended-project:alpha").assertTextContains("alpha")
        val group = rule.onNodeWithTag("ended").fetchSemanticsNode().positionInRoot.y
        val ended = rule.onNodeWithTag("session:server:a1").fetchSemanticsNode().positionInRoot.y
        assertTrue("the ended row is in its group: $group, then $ended", ended > group)
    }

    @Test
    fun a_session_that_reports_keeps_its_place() {
        val phone = FakePhone(
            joined(Project("alpha", listOf(session("a3", 300), session("a2", 200), session("a1", 100)))),
        )
        start(phone)
        rule.waitForIdle()
        assertEquals(listOf("session:server:a3", "session:server:a2", "session:server:a1"), rows())

        // The oldest reports and waits for the user: its mark changes, its place does not, even
        // when the list it comes in puts it first.
        phone.state.value = joined(
            Project(
                "alpha",
                listOf(
                    session("a1", 100, state = "working", last = 900, waiting = true),
                    session("a3", 300),
                    session("a2", 200),
                ),
            ),
        )
        rule.waitForIdle()
        assertEquals(listOf("session:server:a3", "session:server:a2", "session:server:a1"), rows())
        rule.onNodeWithTag("mark:server:a1", useUnmergedTree = true).assert(hasContentDescription("Needs you", substring = true))
    }

    @Test
    fun the_sessions_keep_their_order_across_refreshes() {
        // Two sessions started in the same millisecond, on two machines and on one: what breaks
        // their tie never changes, whatever order the view lists them in.
        fun view(sessions: List<SessionRow>) = joinedTwo(Project("alpha", sessions))
        val sessions = listOf(
            session("a2", 200, machine = "server"),
            session("a1", 200, machine = "server"),
            session("b1", 200, machine = "laptop"),
            session("a0", 100, machine = "server"),
        )
        val phone = FakePhone(view(sessions))
        start(phone)
        rule.waitForIdle()
        val first = rows()
        assertEquals(4, first.size)

        // The view comes again as the sessions report, its rows in another order each time.
        listOf(sessions.reversed(), sessions.drop(1) + sessions.take(1), sessions.drop(2) + sessions.take(2)).forEachIndexed { refresh, listed ->
            phone.state.value = view(listed.map { it.copy(last = it.created + refresh + 1) })
            rule.waitForIdle()
            assertEquals(first, rows())
        }
    }

    @Test
    fun a_project_folds_and_stays_folded() {
        val phone = FakePhone(
            joined(
                Project("alpha", listOf(session("a1", 100))),
                Project("beta", listOf(session("b1", 50))),
            ),
        )
        start(phone)
        rule.waitForIdle()
        // The machine is a mark on each row, never a group above the projects.
        assertTrue(!exists("machine:server"))
        rule.onNodeWithTag("on:server:a1", useUnmergedTree = true).assert(hasContentDescription("server, online", substring = true))
        rule.onNodeWithTag("project:alpha").assertIsDisplayed()
        assertEquals(listOf("session:server:a1", "session:server:b1"), rows())

        rule.onNodeWithTag("project:alpha").performClick()
        rule.waitForIdle()
        assertEquals(listOf("session:server:b1"), rows())

        // Folded it stays: when its sessions report, and when the tab is left and come back to.
        phone.state.value = joined(
            Project("alpha", listOf(session("a1", 100, state = "working", last = 900), session("a0", 150))),
            Project("beta", listOf(session("b1", 50))),
        )
        rule.waitForIdle()
        assertEquals(listOf("session:server:b1"), rows())
        rule.onNodeWithTag("tab:machines").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("tab:sessions").performClick()
        rule.waitForIdle()
        assertEquals(listOf("session:server:b1"), rows())

        rule.onNodeWithTag("project:alpha").performClick()
        rule.waitForIdle()
        assertEquals(listOf("session:server:a0", "session:server:a1", "session:server:b1"), rows())
    }

    @Test
    fun a_led_session_is_under_its_pilot_folded_by_default() {
        val phone = FakePhone(
            joined(
                Project(
                    "alpha",
                    listOf(
                        session("l2", 400, state = "working", waiting = true, pilot = "p1"),
                        session("u1", 300),
                        session("l1", 200, pilot = "p1"),
                        session("p1", 100),
                    ),
                ),
            ),
        )
        start(phone)
        rule.waitForIdle()

        // Folded: the pilot's row says how many it leads and how many of them wait, and its mark
        // is the most urgent of its own and theirs.
        assertEquals(listOf("session:server:u1", "session:server:p1"), rows())
        rule.onNodeWithTag("session:server:p1").assertTextContains("2 child sessions · 1 waiting")
        rule.onNodeWithTag("mark:server:p1", useUnmergedTree = true).assert(hasContentDescription("Needs you", substring = true))
        assertTrue(!exists("session:server:l1"))

        // Unfolded: its led sessions under it, indented, newest first.
        rule.onNodeWithTag("fold:server:p1").performClick()
        rule.waitForIdle()
        assertEquals(
            listOf("session:server:u1", "session:server:p1", "session:server:l2", "session:server:l1"),
            rows(),
        )
        val pilot = rule.onNodeWithTag("session:server:p1").fetchSemanticsNode().positionInRoot.x
        val led = rule.onNodeWithTag("session:server:l1").fetchSemanticsNode().positionInRoot.x
        assertTrue("indented under its pilot: $pilot, then $led", led > pilot)
    }

    @Test
    fun the_sessions_are_by_project_with_the_machine_as_a_mark_on_each_row() {
        val phone = FakePhone(
            joinedTwo(
                Project(
                    "alpha",
                    listOf(session("a2", 300, machine = "server"), session("a1", 200, machine = "laptop")),
                ),
                Project("beta", listOf(session("b1", 100, machine = "server"))),
            ),
        )
        start(phone)
        rule.waitForIdle()

        // One group per project, the machines of its sessions mixed in it, newest first.
        assertTrue(!exists("machine:laptop") && !exists("machine:server"))
        assertEquals(listOf("session:server:a2", "session:laptop:a1", "session:server:b1"), rows())
        rule.onNodeWithTag("project:alpha").assertTextContains("2", substring = true)
        rule.onNodeWithTag("project:beta").assertTextContains("1", substring = true)
        // Each row says its machine with its mark.
        rule.onNodeWithTag("on:server:a2", useUnmergedTree = true).assert(hasContentDescription("server, online", substring = true))
        rule.onNodeWithTag("on:laptop:a1", useUnmergedTree = true).assert(hasContentDescription("laptop, online", substring = true))
    }

    @Test
    fun a_session_launched_on_another_machine_is_under_its_launcher() {
        val phone = FakePhone(
            joinedTwo(
                Project(
                    "atlas",
                    listOf(
                        session("s2", 400, machine = "server", waiting = true, pilot = "r1", pilotMachine = "laptop"),
                        session("u1", 300, machine = "server"),
                        session("s1", 200, machine = "server", pilot = "r1", pilotMachine = "laptop"),
                        session("r1", 100, machine = "laptop"),
                    ),
                ),
            ),
        )
        start(phone)
        rule.waitForIdle()

        // One project group; the lead on the laptop says what it leads on the server, folded.
        assertEquals(listOf("session:server:u1", "session:laptop:r1"), rows())
        rule.onNodeWithTag("session:laptop:r1").assertTextContains("2 child sessions · 1 waiting")
        rule.onNodeWithTag("mark:laptop:r1", useUnmergedTree = true).assert(hasContentDescription("Needs you", substring = true))

        // Unfolded: its sessions of the server under it, each with its machine's mark.
        rule.onNodeWithTag("fold:laptop:r1").performClick()
        rule.waitForIdle()
        assertEquals(
            listOf("session:server:u1", "session:laptop:r1", "session:server:s2", "session:server:s1"),
            rows(),
        )
        rule.onNodeWithTag("on:server:s1", useUnmergedTree = true).assert(hasContentDescription("server, online", substring = true))
        rule.onNodeWithTag("on:laptop:r1", useUnmergedTree = true).assert(hasContentDescription("laptop, online", substring = true))
        val pilot = rule.onNodeWithTag("session:laptop:r1").fetchSemanticsNode().positionInRoot.x
        val led = rule.onNodeWithTag("session:server:s1").fetchSemanticsNode().positionInRoot.x
        assertTrue("indented under its launcher: $pilot, then $led", led > pilot)
    }

    @Test
    fun a_launched_session_under_a_launcher_of_a_launcher_is_under_the_first() {
        val phone = FakePhone(
            joinedTwo(
                Project(
                    "atlas",
                    listOf(
                        session("s1", 300, machine = "server", pilot = "r1", pilotMachine = "laptop"),
                        session("r1", 200, machine = "laptop", pilot = "r0", pilotMachine = "server"),
                        session("r0", 100, machine = "server"),
                    ),
                ),
            ),
        )
        start(phone)
        rule.waitForIdle()

        // r0 is the user's own: what it launched, and what that launched, is under it, never lost.
        assertEquals(listOf("session:server:r0"), rows())
        rule.onNodeWithTag("session:server:r0").assertTextContains("2 child sessions")
        rule.onNodeWithTag("fold:server:r0").performClick()
        rule.waitForIdle()
        assertEquals(listOf("session:server:r0", "session:server:s1", "session:laptop:r1"), rows())
    }

    @Test
    fun a_session_whose_launcher_is_not_listed_keeps_its_row() {
        val phone = FakePhone(
            joinedTwo(
                Project(
                    "atlas",
                    listOf(
                        session("s1", 200, machine = "server", pilot = "r9", pilotMachine = "laptop"),
                        session("u1", 100, machine = "laptop"),
                    ),
                ),
            ),
        )
        start(phone)
        rule.waitForIdle()

        assertEquals(listOf("session:server:s1", "session:laptop:u1"), rows())
    }

    @Test
    fun a_session_launched_from_another_project_is_under_its_launcher() {
        val phone = FakePhone(
            joinedTwo(
                Project("atlas", listOf(session("r1", 100, machine = "laptop"))),
                Project("docs", listOf(session("s1", 200, machine = "server", pilot = "r1", pilotMachine = "laptop"))),
            ),
        )
        start(phone)
        rule.waitForIdle()

        // As the window's Agents panel: the pilot of atlas launched it in docs, which lists nothing
        // of its own: it has no row but under its launcher.
        assertEquals(listOf("session:laptop:r1"), rows())
        rule.onNodeWithTag("session:laptop:r1").assertTextContains("1 child session")
        assertTrue(!exists("project:docs"))
        rule.onNodeWithTag("fold:laptop:r1").performClick()
        rule.waitForIdle()
        assertEquals(listOf("session:laptop:r1", "session:server:s1"), rows())
    }

    @Test
    fun an_ended_session_a_live_lead_launched_is_under_its_lead_and_not_in_ended() {
        val phone = FakePhone(
            joined(
                Project(
                    "atlas",
                    listOf(
                        session("r1", 100),
                        session("old", 50, state = "ended", last = 60, pilot = "r1"),
                        session("l1", 80, pilot = "r1"),
                    ),
                ),
            ),
        )
        start(phone)
        rule.waitForIdle()

        // The window's "Ended" holds nothing of it, so the phone's holds nothing either: its lead
        // says what it leads, the ended one among them.
        assertEquals(listOf("session:server:r1"), rows())
        rule.onNodeWithTag("session:server:r1").assertTextContains("2 child sessions")
        assertTrue(!exists("ended"))
        rule.onNodeWithTag("fold:server:r1").performClick()
        rule.waitForIdle()
        assertEquals(listOf("session:server:r1", "session:server:l1", "session:server:old"), rows())
    }

    @Test
    fun a_live_session_an_ended_launcher_launched_is_under_its_launcher_in_ended() {
        val phone = FakePhone(
            joinedTwo(
                Project("atlas", listOf(session("r1", 100, machine = "laptop", state = "ended", last = 150))),
                Project("docs", listOf(session("s1", 200, machine = "server", pilot = "r1", pilotMachine = "laptop"))),
            ),
        )
        start(phone)
        rule.waitForIdle()

        // Hidden in the window, so no row of its own on the phone: its launcher's, in "Ended".
        assertEquals(emptyList<String>(), rows())
        rule.onNodeWithTag("ended").assertTextContains("1", substring = true)
        rule.onNodeWithTag("ended").performClick()
        rule.waitForIdle()
        assertEquals(listOf("session:laptop:r1"), rows())
        rule.onNodeWithTag("session:laptop:r1").assertTextContains("1 child session")
    }

    @Test
    fun the_ended_sessions_are_grouped_by_project_with_their_machine_mark() {
        val phone = FakePhone(
            joinedTwo(
                Project(
                    "alpha",
                    listOf(
                        session("a1", 100, machine = "laptop", state = "ended", last = 300),
                        session("a2", 200, machine = "server", state = "ended", last = 400),
                    ),
                ),
                Project("beta", listOf(session("b1", 50, machine = "server", state = "ended", last = 100))),
            ),
        )
        start(phone)
        rule.waitForIdle()
        rule.onNodeWithTag("ended").assertTextContains("3", substring = true)
        rule.onNodeWithTag("ended").performClick()
        rule.waitForIdle()

        // Each project's name, then its ended sessions newest first; the project is not said again on a row.
        val shown = rule.onAllNodes(tagged("session:") or tagged("ended-project:"))
            .fetchSemanticsNodes()
            .sortedBy { it.positionInRoot.y }
            .map { it.config[SemanticsProperties.TestTag] }
        assertEquals(
            listOf("ended-project:alpha", "session:server:a2", "session:laptop:a1", "ended-project:beta", "session:server:b1"),
            shown,
        )
        rule.onNodeWithTag("on:laptop:a1", useUnmergedTree = true).assert(hasContentDescription("laptop, online", substring = true))
    }

    private val ticket = Subject("SHOP-60", "Refunds in the export")

    private fun words(text: String) = rule.onAllNodes(hasText(text), useUnmergedTree = true).fetchSemanticsNodes()

    private fun node(tag: String) = rule.onNodeWithTag(tag, useUnmergedTree = true).fetchSemanticsNode()

    /** The style the text tagged [tag] is drawn in. */
    private fun style(tag: String): TextStyle {
        val layouts = mutableListOf<TextLayoutResult>()
        node(tag).config[SemanticsActions.GetTextLayoutResult].action!!.invoke(layouts)
        return layouts.single().layoutInput.style
    }

    /** The ink the text tagged [tag] is drawn in. */
    private fun ink(tag: String): Color = style(tag).color

    /** The words of the text tagged [tag]. */
    private fun text(tag: String): String =
        node(tag).config[SemanticsProperties.Text].joinToString("") { it.text }

    @Test
    fun a_row_says_the_ticket_its_session_is_about() {
        val phone = FakePhone(joined(Project("alpha", listOf(session("a2", 200, subject = ticket), session("a1", 100)))))
        start(phone)
        rule.waitForIdle()

        rule.onNodeWithTag("session:server:a2").assertTextContains("SHOP-60").assertTextContains("Refunds in the export")
        // The session's own title gives way to what it is about; a session that never held
        // anything keeps it.
        assertTrue(words("Session a2").isEmpty())
        rule.onNodeWithTag("session:server:a1").assertTextContains("Session a1")
    }

    @Test
    fun a_session_about_a_ticket_shows_no_key_chip_in_its_phone_row() {
        val phone = FakePhone(joined(Project("alpha", listOf(session("a2", 200, subject = ticket), session("a1", 100)))))
        start(phone)
        rule.waitForIdle()

        // As the window's row (#1513): the key never goes before the words, where it would push
        // them; it is the mono word of the second line, under them.
        val key = node("key:server:a2")
        val about = node("about:server:a2")
        assertTrue("the key is under the words", key.positionInRoot.y >= about.positionInRoot.y + about.size.height)
        assertEquals("the words start where a row with no key starts its own", node("about:server:a1").positionInRoot.x, about.positionInRoot.x)
        assertEquals("the key starts the second line, a mono word", FontFamily.Monospace, style("key:server:a2").fontFamily)
    }

    @Test
    fun the_phone_s_row_and_the_window_s_row_of_the_same_session_say_the_same_words() {
        val phone = FakePhone(
            joined(
                Project(
                    "alpha",
                    listOf(
                        session("p1", 300, subject = ticket),
                        session("l1", 200, pilot = "p1", subject = Subject("SHOP-61", "Export by month")),
                        session("a1", 100, subject = Subject("#12", "Fix the totals")),
                    ),
                ),
            ),
        )
        start(phone)
        rule.waitForIdle()
        rule.onNodeWithTag("fold:server:p1").performClick()
        rule.waitForIdle()

        // A session about a ticket: its words on the first line, its key alone on the second.
        assertEquals("Fix the totals", text("about:server:a1"))
        assertEquals("#12", text("key:server:a1"))
        // A led session is a line of its pilot's Agents in the window, which says its own title.
        assertEquals("Session l1", text("about:server:l1"))
        assertTrue(!exists("key:server:l1"))
        assertTrue(words("Export by month").isEmpty())
        // A pilot that leads keeps its own title, and its second line sums up what it leads: no key.
        assertEquals("Session p1", text("about:server:p1"))
        assertTrue(!exists("key:server:p1"))
        assertTrue(words("Refunds in the export").isEmpty())
    }

    @Test
    fun a_pilot_whose_launched_sessions_all_ended_shows_its_subject_and_key() {
        val phone = FakePhone(
            joined(Project("alpha", listOf(session("p1", 300, subject = ticket), session("l1", 200, state = "ended", pilot = "p1")))),
        )
        start(phone)
        rule.waitForIdle()

        // It leads no live session: the window's row says what it is about, its key under it.
        assertEquals("Refunds in the export", text("about:server:p1"))
        assertEquals("SHOP-60", text("key:server:p1"))
    }

    @Test
    fun a_free_session_says_it_holds_nothing() {
        val free = Subject("", "Free · nothing in hand", free = true)
        val phone = FakePhone(joined(Project("alpha", listOf(session("a2", 200, subject = free), session("a1", 100)))))
        start(phone)
        rule.waitForIdle()

        rule.onNodeWithTag("session:server:a2").assertTextContains("Free · nothing in hand")
        assertTrue(!exists("key:server:a2"))
        assertEquals(Palette.Light.faint, ink("about:server:a2"))
        assertEquals(Palette.Light.text, ink("about:server:a1"))
    }

    @Test
    fun a_renamed_session_keeps_its_title_and_shows_the_key_on_its_second_line() {
        val phone = FakePhone(joined(Project("alpha", listOf(session("a1", 100, subject = ticket, renamed = true)))))
        start(phone)
        rule.waitForIdle()

        rule.onNodeWithTag("session:server:a1").assertTextContains("Session a1").assertTextContains("SHOP-60")
        assertTrue(words("Refunds in the export").isEmpty())
        val title = node("about:server:a1")
        val key = node("key:server:a1")
        assertTrue("the key is under the title", key.positionInRoot.y >= title.positionInRoot.y + title.size.height)
    }

    @Test
    fun a_row_whose_subject_changes_fades_to_the_new_line() {
        fun view(subject: Subject) = joined(Project("alpha", listOf(session("a1", 100, subject = subject))))
        val phone = FakePhone(view(ticket))
        start(phone)
        rule.waitForIdle()

        rule.mainClock.autoAdvance = false
        phone.state.value = view(Subject("SHOP-61", "Export by month"))
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(60)
        // Mid-way, the old line and the new are both drawn: it fades, it does not jump.
        assertEquals(1, words("Refunds in the export").size)
        assertEquals(1, words("Export by month").size)
        assertEquals(1, words("SHOP-60").size)
        assertEquals(1, words("SHOP-61").size)
        rule.mainClock.advanceTimeBy(1000)
        assertTrue(words("Refunds in the export").isEmpty())
        assertTrue(words("SHOP-60").isEmpty())
        assertEquals(1, words("Export by month").size)
        assertEquals(1, words("SHOP-61").size)
    }

    @Test
    fun a_pinned_row_shows_the_mark_and_unpinning_removes_it() {
        fun pin(agent: String) = rule.onAllNodes(hasTestTag("pinned:server:$agent"), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
        fun view(pinned: Boolean) = joined(Project("alpha", listOf(session("a2", 200), session("a1", 100, pinned = pinned))))
        val phone = FakePhone(view(pinned = true))
        start(phone)
        rule.waitForIdle()
        // The pin follows the pinned row's words, said to a screen reader; the other row has none.
        assertTrue(pin("a1"))
        assertTrue(!pin("a2"))
        rule.onNodeWithTag("pinned:server:a1", useUnmergedTree = true)
            .assert(hasContentDescription("Stays open: never closed for inactivity"))

        // Unpinned: the pin folds away and fades out, it does not vanish at once.
        rule.mainClock.autoAdvance = false
        phone.state.value = view(pinned = false)
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(60)
        assertTrue(pin("a1"))
        rule.mainClock.advanceTimeBy(1000)
        assertTrue(!pin("a1"))

        // Pinned again: it unfolds and fades in.
        phone.state.value = view(pinned = true)
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(1000)
        assertTrue(pin("a1"))
    }
}
