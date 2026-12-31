package org.flottille.app

import androidx.compose.foundation.clickable
import androidx.compose.foundation.text.BasicText
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.filterToOne
import androidx.compose.ui.test.onChildren
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.core.HubCard
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Member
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
 * The screens of the app (`docs/remote.md`, "The Android app", "Pairing") against a fake core: what
 * the core says is what is drawn, what the user does reaches the core as the screens ask it. One
 * test for each scenario of #825, named after it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class AppScreensTest {
    @get:Rule
    val rule = createComposeRule()

    private fun at(iso: String) = Instant.parse(iso).toEpochMilli()

    private val now = at("2026-11-21T22:30:00Z")
    private val since = at("2026-11-21T22:14:00Z")
    private val opened = mutableListOf<Pair<String, String>>()

    private fun start(phone: FakePhone) {
        rule.setContent {
            FlottilleApp(
                phone = phone,
                deviceName = "pixel",
                zone = ZoneOffset.UTC,
                now = { now },
                scanner = { onCode ->
                    BasicText("Scan the fake code", Modifier.clickable { onCode("CODE-1") })
                },
                onOpenSession = { machine, agent -> opened += machine to agent },
            )
        }
    }

    private fun machine(name: String, state: MachineState = MachineState.Online, why: String = "") =
        Machine(name, state, since, why)

    private fun session(
        machine: String,
        agent: String,
        title: String = "Session $agent",
        state: String = "idle",
        last: Long = 0,
        waiting: Boolean = false,
        created: Long = last,
    ) = SessionRow(machine, agent, title, state, last, waiting, created = created)

    private fun joined(
        machines: List<Machine> = emptyList(),
        projects: List<Project> = emptyList(),
        members: List<Member> = emptyList(),
        hub: String = "",
    ) = PhoneView(
        role = "controller",
        name = "pixel",
        hub = hub,
        machines = machines,
        projects = projects,
        members = members,
    )

    private fun tagged(prefix: String) =
        SemanticsMatcher("its tag starts with $prefix") {
            it.config.getOrNull(SemanticsProperties.TestTag)?.startsWith(prefix) == true
        }

    /** The tags of the session rows, from the top of the list down. */
    private fun listed(): List<String> =
        rule.onAllNodes(tagged("session:"))
            .fetchSemanticsNodes()
            .sortedBy { it.positionInRoot.y }
            .map { it.config[SemanticsProperties.TestTag] }

    private fun top(tag: String): Float = rule.onNodeWithTag(tag).fetchSemanticsNode().positionInRoot.y

    @Test
    fun joining_by_qr_shows_the_hub_s_card_then_the_machines() {
        val phone = FakePhone()
        phone.afterJoin = joined(machines = listOf(machine("server")))
        start(phone)

        rule.onNodeWithText("Connect to your hub").assertIsDisplayed()
        rule.onNodeWithText("Scan the fake code").performClick()
        // The hub's card, before anything is sent: its address and its key's fingerprint.
        rule.onNodeWithText("https://hub.example.net").assertIsDisplayed()
        rule.onNodeWithText("SHA256:q1w2e3r4").assertIsDisplayed()
        assertTrue(phone.joins.isEmpty())

        rule.onNodeWithText("Join").performClick()
        assertEquals(listOf(FakePhone.Joined("CODE-1", "pixel", "controller")), phone.joins)
        // The result, said: the role the hub gave.
        rule.onNodeWithText("made this phone a controller", substring = true).assertIsDisplayed()

        rule.onNodeWithText("Continue").performClick()
        rule.onNodeWithTag("open-machines").performClick()
        rule.onNodeWithTag("machine:server").assertIsDisplayed()
    }

    @Test
    fun the_hub_s_card_warns_when_its_link_is_in_clear() {
        val phone = FakePhone()
        phone.cards["CODE-HTTP"] = HubCard("http://192.0.2.7:8080", "SHA256:a1b2c3d4")
        start(phone)

        // A hub reached by https says nothing; one reached by http says its link is in clear.
        rule.onNodeWithTag("code-field").performTextInput("CODE-1")
        rule.onNodeWithText("Use this code").performClick()
        rule.onNodeWithTag("clear-warning").assertDoesNotExist()
        rule.onNodeWithText("Back").performClick()

        rule.onNodeWithTag("code-field").performTextInput("CODE-HTTP")
        rule.onNodeWithText("Use this code").performClick()
        rule.onNodeWithText("http://192.0.2.7:8080").assertIsDisplayed()
        rule.onNodeWithTag("clear-warning").assertIsDisplayed()
        rule.onNodeWithText("in clear", substring = true).assertIsDisplayed()
    }

    @Test
    fun a_pasted_code_is_read_like_a_scanned_one_and_a_refused_one_says_why() {
        val phone = FakePhone()
        start(phone)

        rule.onNodeWithTag("code-field").performTextInput("garbage")
        rule.onNodeWithText("Use this code").performClick()
        rule.onNodeWithText("this is not a Flottille pair code").assertIsDisplayed()
        rule.onNodeWithText("SHA256:q1w2e3r4").assertDoesNotExist()

        rule.onNodeWithTag("code-field").performTextReplacement("CODE-1")
        rule.onNodeWithText("Use this code").performClick()
        rule.onNodeWithText("https://hub.example.net").assertIsDisplayed()
    }

    @Test
    fun a_viewer_joins_as_a_viewer_under_the_name_the_user_confirmed() {
        val phone = FakePhone()
        start(phone)
        rule.onNodeWithText("Scan the fake code").performClick()

        rule.onNodeWithTag("device-name").assertTextContains("pixel")
        rule.onNodeWithTag("device-name").performTextReplacement("tablet")
        rule.onNodeWithText("View only").performClick()
        rule.onNodeWithText("Join").performClick()

        assertEquals(listOf(FakePhone.Joined("CODE-1", "tablet", "viewer")), phone.joins)
        rule.onNodeWithText("made this phone a viewer", substring = true).assertIsDisplayed()
    }

    @Test
    fun a_machine_s_state_is_said_offline_since_or_needs_an_update() {
        val tried = "laptop is unreachable: tried 192.0.2.10:7421 from pixel, no answer in 10 s"
        val update = "old runs Flottille 9.9.9 (protocol 99), this machine 0.4.1 (protocol 8): update one of them (flottille update)"
        val phone = FakePhone(
            joined(
                machines = listOf(
                    machine("server"),
                    machine("laptop", MachineState.Offline, tried),
                    machine("old", MachineState.NeedsUpdate, update),
                ),
            ),
        )
        start(phone)
        rule.onNodeWithTag("open-machines").performClick()

        rule.onNodeWithTag("machine-state:server", useUnmergedTree = true).onChildren().filterToOne(hasText("On")).assertExists()
        // Offline says since when (the time of day), and which address was tried, in what its "…" opens.
        rule.onNodeWithTag("machine-more:laptop").performClick()
        rule.onNodeWithTag("machine-since").assertTextContains("Offline since 22:14")
        rule.onNodeWithTag("machine-why").assertTextContains(tried, substring = true)
        rule.onNode(hasContentDescription("Close")).performClick()
        // A machine that needs an update is never said offline.
        rule.onNodeWithTag("machine-more:old").performClick()
        rule.onNodeWithTag("machine-since").assertTextContains("Needs an update")
        rule.onNodeWithTag("machine-why").assertTextContains(update, substring = true)
        rule.onNode(hasContentDescription("Close")).performClick()

        // The hub's own state is there while it is out of reach.
        rule.onNodeWithTag("hub").assertDoesNotExist()
        phone.state.value = phone.state.value.copy(
            hub = "the hub at hub.example.net is unreachable since 22:20: Connection refused",
        )
        rule.onNodeWithTag("hub").assertTextContains("unreachable since 22:20", substring = true)
    }

    /** #2481: what a machine of a released version cannot give is said where the user is, once. */
    @Test
    fun what_a_machine_cannot_give_is_said_once_as_a_toast() {
        val missing = "server: Some sessions are not shown: the Flottille of that machine is too old to give them all. Update it there to see them."
        val phone = FakePhone(joined(machines = listOf(machine("server"))))
        start(phone)
        rule.onNodeWithText(missing).assertDoesNotExist()

        phone.state.value = phone.state.value.copy(said = listOf(missing))
        rule.onNodeWithText(missing).assertIsDisplayed()

        // Another sentence comes alone, over the first, which is not said again.
        phone.state.value = phone.state.value.copy(said = listOf(missing, "server refused to send its events: busy"))
        rule.onNodeWithText("server refused to send its events: busy").assertIsDisplayed()
        rule.onNodeWithText(missing).assertIsDisplayed()
    }

    @Test
    fun the_hub_dialled_again_says_reconnecting_with_the_last_reason_under_it() {
        val lost = "the session to the hub at hub.example.net:443 ended: software caused connection abort (os error 103)"
        val phone = FakePhone(joined())
        start(phone)
        rule.onNodeWithTag("open-settings").performClick()

        // The session ended and the core dials again: said so, the reason still readable under it.
        phone.state.value = phone.state.value.copy(hub = lost, reconnecting = true)
        rule.onNodeWithTag("hub").assertTextContains("Reconnecting to your hub…")
        rule.onNodeWithTag("hub").assertTextContains(lost)

        // Back: reachable, the reason gone.
        phone.state.value = phone.state.value.copy(hub = "", reconnecting = false)
        rule.onNodeWithTag("hub").assertTextContains("Connected")
        rule.onNode(hasTestTag("hub") and hasText("Reconnecting", substring = true)).assertDoesNotExist()

        // A hub that refused the phone is said as it is, not as a reconnection.
        val refused = "the hub at hub.example.net refused: this device is not one of this hub's members"
        phone.state.value = phone.state.value.copy(hub = refused, reconnecting = false)
        rule.onNodeWithTag("hub").assertTextContains(refused)
        rule.onNode(hasTestTag("hub") and hasText("Reconnecting", substring = true)).assertDoesNotExist()
    }

    @Test
    fun the_sessions_are_one_list_with_their_project_and_their_machine() {
        val phone = FakePhone(
            joined(
                machines = listOf(machine("laptop"), machine("server")),
                projects = listOf(
                    Project(
                        "alpha",
                        listOf(
                            session("server", "a2", last = 300, created = 30),
                            session("laptop", "a1", state = "working", last = 100, created = 20),
                            session("laptop", "a3", last = 50, created = 10, waiting = true),
                        ),
                    ),
                    Project("beta", listOf(session("server", "b1", last = 10, created = 5))),
                ),
            ),
        )
        start(phone)

        // The sessions of every project and machine, newest first, whatever waits for the user.
        assertEquals(
            listOf(
                "session:server:a2",
                "session:laptop:a1",
                "session:laptop:a3",
                "session:server:b1",
            ),
            listed(),
        )
        rule.onNodeWithTag("on:laptop:a1", useUnmergedTree = true).assert(hasContentDescription("laptop, online", substring = true))
        rule.onNodeWithTag("project-of:laptop:a1", useUnmergedTree = true).assertTextContains("alpha")
    }

    @Test
    fun a_session_of_a_machine_offline_is_greyed_and_not_opened() {
        val phone = FakePhone(
            joined(
                machines = listOf(machine("server"), machine("laptop", MachineState.Offline, "laptop is offline")),
                projects = listOf(
                    Project("alpha", listOf(session("server", "s1", last = 2), session("laptop", "l1", last = 1))),
                ),
            ),
        )
        start(phone)

        // An offline machine's rows are greyed, their mark a hollow ring, and are not opened.
        rule.waitForIdle()
        rule.onNodeWithTag("on:laptop:l1", useUnmergedTree = true).assert(hasContentDescription("laptop, offline", substring = true))
        rule.onNodeWithTag("session:laptop:l1").assertIsNotEnabled()
        rule.onNodeWithTag("session:laptop:l1").assert(
            SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Machine offline"),
        )
        rule.onNodeWithTag("session:laptop:l1").performClick()
        assertTrue(opened.isEmpty())

        rule.onNodeWithTag("session:server:s1").assertIsEnabled()
        rule.onNodeWithTag("session:server:s1").performClick()
        assertEquals(listOf("server" to "s1"), opened)
    }

    @Test
    fun a_session_added_or_ended_animates_in_the_list() {
        val phone = FakePhone(
            joined(
                machines = listOf(machine("server")),
                projects = listOf(Project("alpha", listOf(session("server", "a1", last = 100), session("server", "a2", last = 50)))),
            ),
        )
        start(phone)
        rule.waitForIdle()
        rule.mainClock.autoAdvance = false

        // Added: a newer session joins above the others, which slide down to make room instead of
        // jumping.
        val before = top("session:server:a1")
        phone.state.value = phone.state.value.copy(
            projects = listOf(
                Project(
                    "alpha",
                    listOf(session("server", "a0", last = 200), session("server", "a1", last = 100), session("server", "a2", last = 50)),
                ),
            ),
        )
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(60)
        val during = top("session:server:a1")
        rule.mainClock.advanceTimeBy(1000)
        val after = top("session:server:a1")
        assertTrue("a1 slides down: $before, then $during, then $after", before < during && during < after)
        rule.onNodeWithTag("session:server:a0").assertIsDisplayed()

        // Ended: it leaves for the folded "Ended" group, and the row below it slides up to its place.
        val a2Before = top("session:server:a2")
        phone.state.value = phone.state.value.copy(
            projects = listOf(
                Project(
                    "alpha",
                    listOf(session("server", "a0", last = 200), session("server", "a1", state = "ended", last = 300), session("server", "a2", last = 50)),
                ),
            ),
        )
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(60)
        val a2During = top("session:server:a2")
        rule.mainClock.advanceTimeBy(1000)
        val a2After = top("session:server:a2")
        assertTrue("a2 slides up: $a2Before, then $a2During, then $a2After", a2Before > a2During && a2During > a2After)
        assertEquals(
            listOf("session:server:a0", "session:server:a2"),
            listed(),
        )
    }

    @Test
    fun remove_this_device_asks_once() {
        val phone = FakePhone(
            joined(
                members = listOf(
                    Member("server", "runner", "server", "teal", you = false, addedBy = "the hub"),
                    Member("pixel", "controller", "phone", "blue", you = true, addedBy = "the hub"),
                ),
            ),
        )
        start(phone)
        rule.onNodeWithTag("open-settings").performClick()

        // This device's name and role; no way to add a device from a phone.
        rule.onNodeWithTag("phone-role").assertTextContains("What pixel may do").assertTextContains("Control")
        rule.onNodeWithText("Add a device").assertDoesNotExist()

        // Asked once: nothing is removed until the question is answered, and Cancel keeps it.
        rule.onNodeWithText("Remove this phone").performClick()
        rule.onNodeWithText("Remove this phone?").assertIsDisplayed()
        assertEquals(0, phone.leaves)
        rule.onNodeWithText("Cancel").performClick()
        rule.onNodeWithText("Remove this phone?").assertDoesNotExist()
        assertEquals(0, phone.leaves)

        rule.onNodeWithText("Remove this phone").performClick()
        rule.onNodeWithText("Remove").performClick()
        assertEquals(1, phone.leaves)
        // The phone is no member any more: it offers to join again, and says why.
        rule.onNodeWithText("Connect to your hub").assertIsDisplayed()
        rule.onNodeWithText("this phone was removed from the user's hub: pair it again").assertIsDisplayed()
    }

    @Test
    fun settings_is_a_gear_and_back_an_icon_each_with_its_description() {
        start(FakePhone(joined(members = listOf(Member("pixel", "controller", "phone", "blue", you = true, addedBy = "the hub")))))

        // The tab's Settings entry is a gear, not a word; its description is for a screen reader.
        rule.onNodeWithTag("open-settings").assert(hasContentDescription("Settings"))
        rule.onAllNodesWithText("Settings").assertCountEquals(0)
        rule.onNodeWithTag("open-settings").performClick()

        // The page's Back is an arrow, not a word.
        rule.onNodeWithTag("settings-back").assert(hasContentDescription("Back"))
        rule.onAllNodesWithText("Back").assertCountEquals(0)
        rule.onNodeWithTag("settings-back").performClick()
        rule.onNodeWithTag("settings").assertDoesNotExist()
    }
}
