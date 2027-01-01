package org.flottille.app

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasAnyDescendant
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.core.ListedProject
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Member
import org.flottille.core.NewSession
import org.flottille.core.PhoneView
import org.flottille.core.StartAgent
import org.flottille.core.StartChoices
import org.flottille.core.StartLimit
import org.flottille.core.StartPlace
import org.flottille.core.StartRepository
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * A new session from the phone (#1768): Sessions' **New session** opens a sheet, a project of any
 * machine first (searchable, each with its machine's mark, the most recent first), then what the
 * window's composer asks with its defaults; the session starts through the window's method on the
 * project's machine, and opens. One test for each scenario.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class NewSessionTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-13T10:30:00Z").toEpochMilli()

    private fun joined(
        role: String = "controller",
        server: MachineState = MachineState.Online,
        listed: List<ListedProject> = listOf(ListedProject("laptop", "shop", 900), ListedProject("server", "atlas")),
    ) = PhoneView(
        role = role,
        name = "pixel",
        machines = listOf(
            Machine("laptop", MachineState.Online, now),
            Machine("server", server, Instant.parse("2026-12-13T09:14:00Z").toEpochMilli()),
        ),
        members = listOf(
            Member("laptop", "runner", "laptop", "blue", false, "the hub"),
            Member("server", "runner", "server", "green", false, "the hub"),
            Member("pixel", role, "phone", "violet", true, "the hub"),
        ),
        listed = listed,
    )

    private fun start(phone: FakePhone) {
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now })
        }
        rule.waitForIdle()
        rule.waitForIdle()
    }

    /** The block [tag] says [text]: its words are a label inside it. */
    private fun says(tag: String, text: String) {
        rule.onNode(hasTestTag(tag) and hasAnyDescendant(hasText(text, substring = true))).assertExists()
    }

    /** Taps [tag], scrolled into the sheet first: the form may be taller than it. */
    private fun tap(tag: String) {
        rule.onNodeWithTag(tag).performScrollTo().performClick()
    }

    private fun exists(tag: String) = rule.onAllNodes(hasTestTag(tag)).fetchSemanticsNodes().isNotEmpty()

    private fun tagged(prefix: String) =
        SemanticsMatcher("its tag starts with $prefix") {
            it.config.getOrNull(SemanticsProperties.TestTag)?.startsWith(prefix) == true
        }

    /** The projects the sheet lists, from the top down. */
    private fun listedRows(): List<String> =
        rule.onAllNodes(tagged("listed:"))
            .fetchSemanticsNodes()
            .sortedBy { it.positionInRoot.y }
            .map { it.config[SemanticsProperties.TestTag] }

    /** New session, then the project [machine]:[project]. */
    private fun pick(machine: String, project: String) {
        rule.onNodeWithTag("new-session").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("listed:$machine:$project").performClick()
        rule.waitForIdle()
    }

    @Test
    fun a_project_and_a_program_have_their_picture_in_their_choice_and_are_said_once() {
        val phone = FakePhone(joined())
        phone.choices["server:atlas"] = StartChoices(
            agents = listOf(StartAgent("claude", "Claude"), StartAgent("other", "Another one")),
            agent = "claude",
            mode = "auto",
        )
        start(phone)
        rule.onNodeWithTag("new-session").performClick()
        rule.waitForIdle()
        fun within(row: String, picture: String) =
            rule.onNode(hasTestTag(picture) and hasAnyAncestor(hasTestTag(row)), useUnmergedTree = true)
        within("listed:server:atlas", "project:atlas").assertExists()
        rule.onNodeWithTag("listed:server:atlas").performClick()
        rule.waitForIdle()
        within("agent:claude", "brand:claude").assertExists()
        // One with no logo is its name alone, in its place.
        within("agent:other", "brand:other").assertDoesNotExist()
        rule.onNodeWithTag("agent:claude").assertTextEquals("Claude")
        val said = rule.onNodeWithTag("agent:claude").fetchSemanticsNode().config
        assertEquals(null, said.getOrNull(SemanticsProperties.ContentDescription))
    }

    @Test
    fun the_phone_starts_a_session_in_a_project_with_no_session_yet_on_this_machine_and_on_another() {
        val phone = FakePhone(joined())
        phone.choices["server:atlas"] = StartChoices(
            agents = listOf(StartAgent("claude", "Claude", model = "sonnet"), StartAgent("codex", "Codex", "gpt-5", "high")),
            agent = "claude",
            mode = "auto",
        )
        phone.choices["laptop:shop"] = StartChoices(
            agents = listOf(StartAgent("claude", "Claude"), StartAgent("codex", "Codex", "gpt-5", "high")),
            agent = "claude",
            mode = "auto",
            places = listOf(StartPlace("checkout", true), StartPlace("export", false)),
        )
        start(phone)

        // The window's defaults: the agent and the mode the machine says, in the project's folder.
        pick("server", "atlas")
        assertEquals(listOf("server:atlas"), phone.choicesAsked)
        says("new-session-project", "atlas")
        rule.onNodeWithTag("agent:claude").assert(SemanticsMatcher.expectValue(SemanticsProperties.Selected, true))
        rule.onNodeWithTag("start-mode:auto").assert(SemanticsMatcher.expectValue(SemanticsProperties.Selected, true))
        rule.onNodeWithTag("place:main").assert(SemanticsMatcher.expectValue(SemanticsProperties.Selected, true))
        rule.onNodeWithTag("new-session-start").assertIsNotEnabled()
        rule.onNodeWithTag("new-session-message").performTextInput("Fix the login")
        rule.onNodeWithTag("new-session-start").performClick()
        rule.waitForIdle()
        assertEquals(
            listOf(NewSession("server", "atlas", null, "claude", "sonnet", null, "auto", "Fix the login")),
            phone.started,
        )

        // On another machine, in a workspace, on another agent, in Ask.
        rule.onNodeWithTag("page-back").performClick()
        rule.waitForIdle()
        pick("laptop", "shop")
        // A workspace still prepared takes no session.
        rule.onNodeWithTag("place:export").assertIsNotEnabled()
        rule.onNodeWithTag("place:checkout").performClick()
        rule.onNodeWithTag("agent:codex").performClick()
        rule.onNodeWithTag("start-mode:ask").performClick()
        rule.onNodeWithTag("new-session-message").performTextInput("Refunds")
        rule.onNodeWithTag("new-session-start").performClick()
        rule.waitForIdle()
        assertEquals(
            NewSession("laptop", "shop", "checkout", "codex", "gpt-5", "high", "ask", "Refunds"),
            phone.started.last(),
        )
    }

    @Test
    fun the_project_list_is_searchable_and_shows_each_project_s_machine() {
        val phone = FakePhone(
            joined(
                listed = listOf(
                    ListedProject("server", "beta", 900),
                    ListedProject("laptop", "atlas", 500),
                    ListedProject("server", "atlas"),
                ),
            ),
        )
        start(phone)
        rule.onNodeWithTag("new-session").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("new-session-sheet").assertIsDisplayed()

        // Every project of every machine, the most recent first, as the core orders them.
        assertEquals(listOf("listed:server:beta", "listed:laptop:atlas", "listed:server:atlas"), listedRows())
        // Each with its machine: its mark, and its name.
        rule.onNodeWithTag("listed:laptop:atlas").assertTextContains("laptop", substring = true)
        rule.onNodeWithTag("listed:server:atlas").assertTextContains("server", substring = true)
        assertTrue(
            rule.onAllNodes(hasContentDescription("server, online", substring = true), useUnmergedTree = true)
                .fetchSemanticsNodes().isNotEmpty(),
        )

        rule.onNodeWithTag("new-session-search").performTextInput("atl")
        rule.waitForIdle()
        assertEquals(listOf("listed:laptop:atlas", "listed:server:atlas"), listedRows())
    }

    @Test
    fun the_project_list_finds_a_project_by_its_machine() {
        val phone = FakePhone(joined())
        start(phone)
        rule.onNodeWithTag("new-session").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("new-session-search").performTextInput("lapt")
        rule.waitForIdle()
        assertEquals(listOf("listed:laptop:shop"), listedRows())
        rule.onNodeWithTag("new-session-search").performTextInput("zzz")
        rule.waitForIdle()
        assertEquals(emptyList<String>(), listedRows())
        rule.onNodeWithTag("new-session-none").assertIsDisplayed()
    }

    @Test
    fun the_new_session_opens_and_appears_with_its_project() {
        val phone = FakePhone(joined())
        start(phone)
        pick("server", "atlas")
        rule.onNodeWithTag("new-session-message").performTextInput("Fix the login")
        rule.onNodeWithTag("new-session-start").performClick()
        rule.waitForIdle()

        // Its page opens, followed; the sheet is gone.
        rule.onNodeWithTag("page").assertIsDisplayed()
        assertEquals(listOf("server" to "new1"), phone.follows)
        assertTrue(!exists("new-session-sheet"))
        // Back on the first page, it is in the list, with its project.
        rule.onNodeWithTag("page-back").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("session:server:new1").assertIsDisplayed().assertTextContains("atlas")
    }

    @Test
    fun a_viewer_device_has_no_new_session() {
        val phone = FakePhone(joined(role = "viewer"))
        start(phone)
        assertTrue("a viewer has no New session", !exists("new-session"))
    }

    @Test
    fun a_machine_off_says_so_and_starts_nothing() {
        val phone = FakePhone(joined(server = MachineState.Offline))
        start(phone)
        pick("server", "atlas")

        // In the window's words, and nothing asked of the machine.
        says("new-session-error", "server is offline since 09:14: pick another machine, or wait for it.")
        assertEquals(emptyList<String>(), phone.choicesAsked)
        rule.onNodeWithTag("new-session-start").assertIsNotEnabled()
        rule.onNodeWithTag("new-session-message").performTextInput("Fix the login")
        rule.onNodeWithTag("new-session-start").performClick()
        rule.waitForIdle()
        assertEquals(emptyList<NewSession>(), phone.started)
    }

    @Test
    fun an_agent_not_signed_in_is_said_in_the_sheet() {
        val phone = FakePhone(joined())
        phone.choices["server:atlas"] = StartChoices(
            agents = listOf(StartAgent("codex", "Codex", warnings = listOf("Codex's login expired: sign in again (run codex login)"))),
            agent = "codex",
            mode = "auto",
        )
        phone.refusals["start"] = "provider `codex` is not ready: Codex is not signed in (run codex login)"
        start(phone)
        pick("server", "atlas")
        // What the window says under its pickers, before anything is sent.
        says("new-session-warning", "Codex's login expired: sign in again (run codex login)")
        rule.onNodeWithTag("new-session-message").performTextInput("Fix the login")
        rule.onNodeWithTag("new-session-start").performClick()
        rule.waitForIdle()

        // The machine's refusal, in its words, in the sheet that stays, the message kept.
        says("new-session-error", "provider `codex` is not ready: Codex is not signed in (run codex login)")
        rule.onNodeWithTag("new-session-sheet").assertIsDisplayed()
        rule.onNodeWithTag("new-session-message").assertTextContains("Fix the login")
        assertTrue(!exists("page"))
    }

    @Test
    fun codexs_usage_windows_are_said_in_the_sheet_and_an_agent_that_gives_none_says_none() {
        val phone = FakePhone(joined())
        // Far ahead, so that its day is said whatever the day of the test.
        val reset = 4_102_491_600_000
        phone.choices["server:atlas"] = StartChoices(
            agents = listOf(
                StartAgent("codex", "Codex", limits = listOf(StartLimit("5-hour limit: 67% used"), StartLimit("Weekly limit: 11% used", reset))),
                StartAgent("claude", "Claude"),
            ),
            agent = "codex",
            mode = "auto",
        )
        start(phone)
        pick("server", "atlas")
        says("new-session-limits", "5-hour limit: 67% used · Weekly limit: 11% used, resets on ")

        tap("agent:claude")
        rule.waitForIdle()
        assertTrue(!exists("new-session-limits"))
    }

    @Test
    fun an_account_s_limits_are_said_in_the_user_s_time_the_day_too_when_it_is_not_today() {
        val zone = java.time.ZoneId.of("Europe/Paris")
        // 22 December 2026, 10:00 in Paris.
        val now = 1_797_930_000_000
        assertEquals(
            "5-hour limit: 67% used, resets at 13:00 · Weekly limit: 11% used, resets on 28 Dec 2026, 09:00",
            limitsLine(
                listOf(
                    StartLimit("5-hour limit: 67% used", now + 3 * 3_600_000),
                    StartLimit("Weekly limit: 11% used", now + 143 * 3_600_000),
                ),
                now,
                zone,
            ),
        )
        assertEquals(null, limitsLine(emptyList(), now, zone))
        // A window that has reset since is left out.
        assertEquals(
            "Weekly limit: 11% used",
            limitsLine(listOf(StartLimit("5-hour limit: 67% used", now), StartLimit("Weekly limit: 11% used")), now, zone),
        )
    }

    @Test
    fun no_agent_that_can_start_a_session_says_why() {
        val phone = FakePhone(joined())
        phone.choices["server:atlas"] = StartChoices(
            agents = emptyList(),
            agent = "",
            mode = "auto",
            whyNone = listOf("claude is not signed in (run claude)"),
        )
        start(phone)
        pick("server", "atlas")
        says("new-session-error", "claude is not signed in (run claude)")
        rule.onNodeWithTag("new-session-message").performTextInput("Fix the login")
        rule.onNodeWithTag("new-session-start").assertIsNotEnabled()
    }

    private fun selected(tag: String) =
        rule.onNodeWithTag(tag).assert(SemanticsMatcher.expectValue(SemanticsProperties.Selected, true))

    @Test
    fun a_new_workspace_is_made_from_the_sheet_and_the_session_starts_there_once_it_is_ready() {
        val phone = FakePhone(joined())
        phone.choices["server:atlas"] = StartChoices(
            agents = listOf(StartAgent("claude", "Claude")),
            agent = "claude",
            mode = "auto",
            repositories = listOf(
                StartRepository("api", "api", "base: main, else master"),
                StartRepository("web", "web", "base: the project's rule"),
            ),
        )
        start(phone)
        pick("server", "atlas")

        // As the window's place menu: "New workspace…" is no place, it opens the form.
        tap("place:new")
        rule.waitForIdle()
        says("new-workspace", "base: main, else master")
        says("new-workspace", "base: the project's rule")
        // Nothing is made without a name.
        rule.onNodeWithTag("new-workspace-create").assertIsNotEnabled()
        rule.onNodeWithTag("new-workspace-name").performTextInput("login-fix")
        rule.onNodeWithTag("new-workspace-base:api").performTextInput("release")
        tap("new-workspace-create")
        rule.waitForIdle()
        assertEquals(listOf(FakePhone.Made("server", "atlas", "login-fix", null, mapOf("api" to "release"))), phone.made)

        // It is the place now, and Start waits for it, in the window's words.
        selected("place:login-fix")
        assertTrue("the form folded away", !exists("new-workspace-name"))
        says("new-session-error", "login-fix is not ready: a session starts there once it is prepared")
        rule.onNodeWithTag("new-session-message").performTextInput("Fix the login")
        rule.onNodeWithTag("new-session-start").assertIsNotEnabled()

        phone.workspaceReady("server", "atlas", "login-fix")
        rule.waitForIdle()
        assertTrue("nothing said once it is ready", !exists("new-session-error"))
        rule.onNodeWithTag("new-session-start").performScrollTo().assertIsEnabled().performClick()
        rule.waitForIdle()
        assertEquals("login-fix", phone.started.single().workspace)
    }

    @Test
    fun a_workspace_the_machine_refuses_is_said_in_its_form() {
        val phone = FakePhone(joined())
        phone.refusals["createWorkspace"] = "the project has a workspace named login-fix"
        start(phone)
        pick("server", "atlas")
        tap("place:new")
        rule.waitForIdle()
        rule.onNodeWithTag("new-workspace-name").performTextInput("login-fix")
        rule.onNodeWithTag("new-workspace-branch").performTextInput("feat/login")
        tap("new-workspace-create")
        rule.waitForIdle()
        says("new-workspace-error", "the project has a workspace named login-fix")
        // The form stays, with what was typed; the place is still the project's folder.
        rule.onNodeWithTag("new-workspace-name").assertTextContains("login-fix")
        selected("place:main")
    }

    @Test
    fun a_failed_answer_for_the_choices_stays_said_and_can_be_asked_again() {
        val phone = FakePhone(joined())
        phone.refusals["startChoices"] = "the link to server ended before it answered"
        start(phone)
        pick("server", "atlas")
        says("new-session-error", "the link to server ended before it answered")

        // Typing the message does not hide why nothing can be chosen.
        rule.onNodeWithTag("new-session-message").performTextInput("Fix the login")
        rule.waitForIdle()
        says("new-session-error", "the link to server ended before it answered")
        rule.onNodeWithTag("new-session-start").assertIsNotEnabled()

        phone.refusals.remove("startChoices")
        rule.onNodeWithTag("new-session-retry").performClick()
        rule.waitForIdle()
        assertEquals(listOf("server:atlas", "server:atlas"), phone.choicesAsked)
        assertTrue("said no more", !exists("new-session-error"))
        selected("agent:claude")
        rule.onNodeWithTag("new-session-start").assertIsEnabled()
    }

    @Test
    fun a_late_answer_for_one_project_never_lands_in_another_s_form() {
        val phone = FakePhone(joined())
        phone.held["server:atlas"] = kotlinx.coroutines.CompletableDeferred()
        phone.choices["server:atlas"] = StartChoices(listOf(StartAgent("claude", "Claude")), agent = "claude", mode = "full")
        phone.choices["laptop:shop"] = StartChoices(listOf(StartAgent("codex", "Codex")), agent = "codex", mode = "ask")
        start(phone)
        pick("server", "atlas")
        // Back to the projects before atlas's machine answered, then shop; atlas's answer comes
        // while its form still slides out.
        rule.mainClock.autoAdvance = false
        rule.onNodeWithTag("new-session-projects").performClick()
        rule.mainClock.advanceTimeBy(100)
        rule.onNodeWithTag("listed:laptop:shop").performClick()
        rule.mainClock.advanceTimeBy(32)
        phone.answerChoices("server:atlas")
        rule.mainClock.advanceTimeBy(32)
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        assertTrue("atlas's agents are not shop's", !exists("agent:claude"))
        selected("agent:codex")
        selected("start-mode:ask")
    }
}
