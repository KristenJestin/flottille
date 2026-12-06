package org.flottille.app

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.text.TextLayoutResult
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.app.ui.Palette
import org.flottille.core.Blocked
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.SessionRow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * A session blocked by someone else (#1478), as the window shows it since #1530: it stays a row of
 * its project, at its foot, says who it waits for, and goes back to its place by itself. One test
 * for each scenario, on the fake core, with invented people.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class BlockedTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-11-21T22:30:00Z").toEpochMilli()
    private val today = Instant.parse("2026-11-21T14:02:00Z").toEpochMilli()
    private val yesterday = Instant.parse("2026-11-20T09:05:00Z").toEpochMilli()

    private val maya = Blocked(listOf("Maya"), "review of #12", today)

    private fun start(phone: FakePhone) {
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now })
        }
        rule.waitForIdle()
        rule.onNodeWithTag("tab:sessions").performClick()
        rule.waitForIdle()
    }

    private fun session(agent: String, created: Long, blocked: Blocked? = null, pilot: String = "", state: String = "idle") =
        SessionRow(
            "server", agent, "Session $agent", state, created,
            created = created, pilot = pilot, pilotMachine = if (pilot.isEmpty()) "" else "server", blocked = blocked,
        )

    private fun joined(vararg projects: Project) = PhoneView(
        role = "controller",
        name = "pixel",
        machines = listOf(Machine("server", MachineState.Online, now)),
        projects = projects.toList(),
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

    private fun exists(tag: String) = rule.onAllNodes(SemanticsMatcher.expectValue(SemanticsProperties.TestTag, tag), useUnmergedTree = true)
        .fetchSemanticsNodes().isNotEmpty()

    private fun node(tag: String) = rule.onNodeWithTag(tag, useUnmergedTree = true).fetchSemanticsNode()

    private fun y(tag: String) = node(tag).positionInRoot.y

    private fun words(text: String) = rule.onAllNodes(hasText(text, substring = true), useUnmergedTree = true).fetchSemanticsNodes()

    /** The ink the text tagged [tag] is drawn in. */
    private fun ink(tag: String): Color {
        val layouts = mutableListOf<TextLayoutResult>()
        node(tag).config[SemanticsActions.GetTextLayoutResult].action!!.invoke(layouts)
        return layouts.single().layoutInput.style.color
    }

    /** Issue: `a_blocked_root_moves_to_the_blocked_group`; since #1530 its group is the foot of its project. */
    @Test
    fun a_blocked_root_moves_to_the_foot_of_its_project() {
        fun view(blocked: Blocked?) = joined(Project("alpha", listOf(session("a3", 300), session("a2", 200, blocked), session("a1", 100))))
        val phone = FakePhone(view(null))
        start(phone)
        assertEquals(listOf("session:server:a3", "session:server:a2", "session:server:a1"), rows())
        val before = y("session:server:a2")

        rule.mainClock.autoAdvance = false
        phone.state.value = view(maya)
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(100)
        val midway = y("session:server:a2")
        rule.mainClock.advanceTimeBy(1000)
        val after = y("session:server:a2")

        // After the others, which keep their order; it slides there, it does not jump.
        assertEquals(listOf("session:server:a3", "session:server:a1", "session:server:a2"), rows())
        assertTrue("slides down: $before, then $midway, then $after", before < midway && midway < after)
        // Still a visible row of its project.
        assertTrue(exists("project:alpha"))
        assertTrue(y("project:alpha") < after)
    }

    /** Issue: `the_blocked_group_says_who_and_is_folded_by_default`; since #1530 its row says who, never folded. */
    @Test
    fun a_blocked_row_says_who_it_waits_for() {
        val both = Blocked(listOf("Maya", "Noor"), "ticket SHOP-12", today)
        val phone = FakePhone(joined(Project("alpha", listOf(session("a2", 200, maya), session("a1", 100, both)))))
        start(phone)

        rule.onNodeWithTag("session:server:a2").assertTextContains("waits for Maya · review of #12")
        rule.onNodeWithTag("session:server:a1").assertTextContains("waits for Maya and Noor · ticket SHOP-12")
        // The person's mark, in the window's `away` ink.
        rule.onNodeWithTag("mark:server:a2", useUnmergedTree = true)
            .assert(hasContentDescription("Blocked by Maya: review of #12"))
        assertEquals(Palette.Light.away, ink("waits:server:a2"))
    }

    /** Issue: `the_blocked_group_is_absent_while_empty`; since #1530 there is no such group at all. */
    @Test
    fun there_is_no_blocked_group_across_projects() {
        val phone = FakePhone(
            joined(
                Project("alpha", listOf(session("a2", 200, maya), session("a1", 100))),
                Project("beta", listOf(session("b2", 200, maya), session("b1", 100))),
            ),
        )
        start(phone)

        assertTrue(words("Blocked by others").isEmpty())
        assertTrue(!exists("blocked"))
        // Each blocked row stays under its own project, at its foot.
        assertEquals(
            listOf("session:server:a1", "session:server:a2", "session:server:b1", "session:server:b2"),
            rows(),
        )
        assertTrue(y("session:server:a2") < y("project:beta"))
        assertTrue(y("project:beta") < y("session:server:b1"))
    }

    @Test
    fun a_blocked_led_session_stays_under_its_pilot() {
        val phone = FakePhone(
            joined(Project("alpha", listOf(session("u1", 300), session("l1", 250, maya, pilot = "p1"), session("p1", 200)))),
        )
        start(phone)
        rule.onNodeWithTag("fold:server:p1").performClick()
        rule.waitForIdle()

        assertEquals(listOf("session:server:u1", "session:server:p1", "session:server:l1"), rows())
        rule.onNodeWithTag("session:server:l1").assertTextContains("waits for Maya · review of #12")
    }

    @Test
    fun a_blocked_pilot_stays_with_the_sessions_it_leads() {
        val phone = FakePhone(
            joined(
                Project(
                    "alpha",
                    listOf(session("u2", 300), session("l1", 250, pilot = "p1", state = "working"), session("p1", 200, maya), session("u0", 100)),
                ),
            ),
        )
        start(phone)

        // It keeps its place, its mark saying it is blocked.
        assertEquals(listOf("session:server:u2", "session:server:p1", "session:server:u0"), rows())
        rule.onNodeWithTag("fold:server:p1").performClick()
        rule.waitForIdle()
        assertEquals(listOf("session:server:u2", "session:server:p1", "session:server:l1", "session:server:u0"), rows())
        rule.onNodeWithTag("mark:server:p1", useUnmergedTree = true)
            .assert(hasContentDescription("Blocked by Maya: review of #12"))
    }

    @Test
    fun a_blocked_root_whose_launched_sessions_ended_sits_at_the_foot_and_says_whom_it_waits_for() {
        val phone = FakePhone(
            joined(
                Project(
                    "alpha",
                    listOf(session("u2", 300), session("l1", 250, pilot = "p1", state = "ended"), session("p1", 200, maya), session("u0", 100)),
                ),
            ),
        )
        start(phone)

        // It leads no live session: at the foot, its second line the wait, as the window's.
        assertEquals(listOf("session:server:u2", "session:server:u0", "session:server:p1"), rows())
        rule.onNodeWithTag("session:server:p1").assertTextContains("waits for Maya · review of #12")
        assertEquals(Palette.Light.away, ink("waits:server:p1"))
    }

    @Test
    fun a_blocked_pilot_of_a_live_session_says_whom_it_waits_for() {
        val phone = FakePhone(
            joined(
                Project(
                    "alpha",
                    listOf(session("u2", 300), session("l1", 250, pilot = "p1", state = "working"), session("p1", 200, maya), session("u0", 100)),
                ),
            ),
        )
        start(phone)

        // It keeps its place with the session it leads, and says whom it waits for.
        assertEquals(listOf("session:server:u2", "session:server:p1", "session:server:u0"), rows())
        rule.onNodeWithTag("session:server:p1").assertTextContains("waits for Maya · review of #12")
    }

    private fun opened(blocked: Blocked?): FakePhone {
        val phone = FakePhone(joined(Project("alpha", listOf(session("a1", 100, blocked)))))
        phone.pages["a1"] = Conversation("server", "a1", "Session a1", "auto", false, false, false, false, listOf(Entry(1, "user", "Fix the login")), emptyList())
        start(phone)
        rule.onNodeWithTag("session:server:a1").performClick()
        rule.waitForIdle()
        return phone
    }

    @Test
    fun a_blocked_session_s_screen_says_who_and_since_when() {
        val phone = opened(maya)

        rule.onNodeWithTag("blocked")
            .assertTextContains("Waits for Maya: review of #12 · since 14:02")
            .assertTextContains("It comes back by itself when Maya answers.")
        assertEquals(Palette.Light.away, ink("blocked-words"))

        // The day too when it is not today; two people are "they".
        phone.state.value = phone.state.value.copy(
            projects = listOf(Project("alpha", listOf(session("a1", 100, Blocked(listOf("Maya", "Noor"), "ticket SHOP-12", yesterday))))),
        )
        rule.waitForIdle()
        rule.onNodeWithTag("blocked")
            .assertTextContains("Waits for Maya and Noor: ticket SHOP-12 · since 20 Nov 2026, 09:05")
            .assertTextContains("It comes back by itself when they answer.")
    }

    @Test
    fun the_wait_on_the_session_s_screen_folds_away_when_it_ends() {
        val phone = opened(maya)
        val height = node("blocked-fold").size.height

        rule.mainClock.autoAdvance = false
        phone.state.value = phone.state.value.copy(projects = listOf(Project("alpha", listOf(session("a1", 100)))))
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(120)
        // Midway it folds: still there, smaller.
        val midway = node("blocked-fold").size.height
        assertTrue("folding: $height, then $midway", midway in 1 until height)
        rule.mainClock.advanceTimeBy(1000)
        assertTrue(!exists("blocked") && !exists("blocked-fold"))
    }

    @Test
    fun an_agent_blocked_event_moves_the_row_back() {
        fun view(blocked: Blocked?) = joined(Project("alpha", listOf(session("a3", 300), session("a2", 200, blocked), session("a1", 100))))
        val phone = FakePhone(view(maya))
        start(phone)
        assertEquals(listOf("session:server:a3", "session:server:a1", "session:server:a2"), rows())
        val before = y("session:server:a2")

        // The core read `agent.blocked` with `null`: the person answered.
        rule.mainClock.autoAdvance = false
        phone.state.value = view(null)
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(100)
        val midway = y("session:server:a2")
        rule.mainClock.advanceTimeBy(1000)
        val after = y("session:server:a2")

        assertEquals(listOf("session:server:a3", "session:server:a2", "session:server:a1"), rows())
        assertTrue("slides back up: $before, then $midway, then $after", before > midway && midway > after)
        assertTrue(words("waits for Maya").isEmpty())
    }
}
