package org.flottille.app

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.SessionRow
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * A project's Routines group on the Sessions tab (#1893), as the window's sidebar has it: what its
 * routines hold at the bottom of its sessions while one runs or has a result not opened, gone
 * once nothing does. The core keeps a routine's run out of the rows; the screen draws its words.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class RoutinesGroupTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-11-21T22:30:00Z").toEpochMilli()

    private fun view(routines: String, sessions: List<SessionRow> = listOf(session("a1"))) = PhoneView(
        role = "controller",
        name = "pixel",
        machines = listOf(Machine("server", MachineState.Online, now)),
        projects = listOf(Project("alpha", sessions, routines)),
    )

    private fun session(agent: String) = SessionRow("server", agent, "Session $agent", "idle", 100, created = 100)

    private fun start(phone: FakePhone) {
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now })
        }
        rule.waitForIdle()
        rule.onNodeWithTag("tab:sessions").performClick()
        rule.waitForIdle()
    }

    private fun exists(tag: String) = rule.onAllNodes(SemanticsMatcher.expectValue(SemanticsProperties.TestTag, tag), useUnmergedTree = true)
        .fetchSemanticsNodes().isNotEmpty()

    @Test
    fun a_project_shows_its_routines_group_while_it_holds_something() {
        val phone = FakePhone(view("Routines · 1 running · 1 result"))
        start(phone)
        rule.onNodeWithTag("routines:alpha").assertTextContains("Routines · 1 running · 1 result")

        phone.state.value = view("")
        rule.mainClock.advanceTimeBy(1000)
        rule.waitForIdle()
        assertFalse("nothing runs and every result was opened: no group", exists("routines:alpha"))
    }

    @Test
    fun a_project_with_only_its_routines_group_is_listed() {
        start(FakePhone(view("Routines · 1 result", sessions = emptyList())))
        assertTrue(exists("project:alpha"))
        rule.onNodeWithTag("routines:alpha").assertTextContains("Routines · 1 result")
    }
}
