package org.flottille.app

import android.content.Context
import android.provider.Settings
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.text.TextLayoutResult
import androidx.test.core.app.ApplicationProvider
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.app.ui.Palette
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.LimitKept
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.SessionRow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A usage limit on the phone (#2575): the bar over a composer, the rows and the account's one line, in the core's words. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class LimitBarTest {
    @get:Rule
    val rule = createComposeRule()

    @Before
    fun counts_its_hours_by_twenty_four() {
        val app = ApplicationProvider.getApplicationContext<Context>()
        Settings.System.putString(app.contentResolver, Settings.System.TIME_12_24, "24")
    }

    /** Wednesday 23 December 2026, 10:42; the limit resets on Sunday at 13:00. */
    private var now = Instant.parse("2026-12-23T10:42:00Z").toEpochMilli()
    private val sunday = Instant.parse("2026-12-27T13:00:00Z").toEpochMilli()

    private fun limited(reset: Long? = sunday, resume: Boolean = reset != null, waiting: Int = 0, tries: Boolean = true, more: String = "\"limit\":\"Weekly\",\"account\":\"Claude\",") =
        """{"reset_at":$reset,"resume":$resume,"limited_at":1,$more"waiting":$waiting,"tries":$tries}"""

    private fun bar(wait: String) = """{"wait":$wait,"kept":$wait,"ran":false}"""

    private fun near(reset: Long = sunday) = """{"near":{"limit":"Weekly","used":92,"reset_at":$reset,"account":"Claude"},"ran":false}"""

    private fun entries(waits: String = "") = listOf(
        Entry(1, "user", "Fix the login"),
        Entry(2, "agent", "On it."),
        Entry(3, "limit", "", limit = LimitKept(at = 42)),
        Entry(4, "user", "And the tests?", waits = waits),
    )

    private fun page(agent: String, limit: String?, entries: List<Entry> = entries()) = Conversation(
        "server", agent, if (agent == "b1") "Ada" else "Fix the login", if (agent == "b1") "" else "auto", false, child = false, ended = false, more = false,
        entries = entries, children = emptyList(), bot = agent == "b1", limit = limit,
    )

    private fun start(
        limit: String? = null,
        open: String? = "a1",
        role: String = "controller",
        sessions: List<SessionRow> = listOf(row("a1")),
        ada: String? = null,
    ): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = role,
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now)),
                projects = listOf(Project("app", sessions)),
                bots = listOf(Bot("server", "b1", "Ada", limit = ada)),
            ),
        )
        if (open != null) phone.pages[open] = page(open, limit)
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = open?.let { SessionKey("server", it) })
        }
        rule.waitForIdle()
        if (open == null) rule.onNodeWithTag("tab:sessions").performClick()
        rule.waitForIdle()
        return phone
    }

    private fun row(agent: String, limit: String? = null) = SessionRow("server", agent, "Session $agent", "idle", 5, limit = limit)

    private fun update(phone: FakePhone, change: (Conversation) -> Conversation) {
        phone.state.value = phone.state.value.copy(conversation = change(phone.state.value.conversation!!))
        rule.waitForIdle()
    }

    private fun tagged(tag: String) = rule.onNodeWithTag(tag, useUnmergedTree = true)

    private fun exists(tag: String) = rule.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    /** What a screen reader says of the bar. */
    private fun said(words: String) = tagged("limit-said").assertContentDescriptionEquals(words)

    private fun assertButton(words: String) =
        rule.onNode(hasText(words) and hasAnyAncestor(hasTestTag("limit-act")), useUnmergedTree = true).assertExists()

    /** Every text under [tag] is drawn whole: no line cut, none wider or higher than its room. */
    private fun assertWhole(tag: String) {
        val texts = rule.onAllNodes(
            SemanticsMatcher.keyIsDefined(SemanticsActions.GetTextLayoutResult) and (hasAnyAncestor(hasTestTag(tag)) or hasTestTag(tag)),
            useUnmergedTree = true,
        ).fetchSemanticsNodes()
        assertTrue("$tag says something", texts.isNotEmpty())
        for (text in texts) {
            val layouts = mutableListOf<TextLayoutResult>()
            text.config[SemanticsActions.GetTextLayoutResult].action!!.invoke(layouts)
            val words = text.config.getOrNull(SemanticsProperties.Text).toString()
            val drawn = layouts.single()
            assertFalse("$words is cut", drawn.didOverflowHeight || (0 until drawn.lineCount).any { drawn.isLineEllipsized(it) || drawn.getLineRight(it) - drawn.getLineLeft(it) > drawn.size.width + 1 })
            assertEquals("$words is in its room", text.size.height.toFloat(), text.boundsInRoot.height, 1f)
            assertEquals("$words is in its room", text.size.width.toFloat(), text.boundsInRoot.width, 1f)
        }
    }

    @Test
    fun a_usage_limit_is_said_by_a_bar_over_the_composer() {
        val phone = start(bar(limited(waiting = 3)))
        said("Usage limit reached · Weekly · resumes Sunday 27 December, 13:00")
        assertButton("Don't resume")
        tagged("limit-waiting").assertTextEquals("3 things wait for it")
        // It stands on the composer.
        val bottom = tagged("limit-bar").fetchSemanticsNode().boundsInRoot.bottom
        assertTrue(bottom <= tagged("composer-bar").fetchSemanticsNode().boundsInRoot.top)

        // Over, it says so for a moment, with nothing to tap; then it goes.
        update(phone) { it.copy(limit = """{"kept":${limited()},"news":{"over":{"early":false,"resuming":true}},"ran":false}""") }
        said("The limit has reset · resuming")
        assertFalse(exists("limit-act"))
        assertFalse("what waited goes", exists("limit-waiting"))
        update(phone) { it.copy(limit = null) }
        assertFalse(exists("limit-bar"))
    }

    @Test
    fun a_usage_limit_is_said_by_a_bar_over_the_composer_of_a_bot() {
        val phone = start(bar(limited(waiting = 1)), open = "b1")
        said("Usage limit reached · Weekly · resumes Sunday 27 December, 13:00")
        tagged("limit-waiting").assertTextEquals("1 thing waits for Ada")
        tagged("limit-act").performClick()
        rule.waitForIdle()
        assertEquals(listOf("server:b1" to false), phone.quotaChoices)
    }

    @Test
    fun the_bar_unfolds_and_folds_away() {
        val phone = start()
        fun height() = if (exists("limit-fold")) tagged("limit-fold").fetchSemanticsNode().size.height else 0
        rule.mainClock.autoAdvance = false
        phone.state.value = phone.state.value.copy(conversation = page("a1", bar(limited())))
        rule.mainClock.advanceTimeBy(80)
        val midway = height()
        rule.mainClock.advanceTimeBy(1000)
        val whole = height()
        assertTrue("$midway of $whole", midway in 1 until whole)
        phone.state.value = phone.state.value.copy(conversation = page("a1", null))
        rule.mainClock.advanceTimeBy(100)
        assertTrue(height() in 1 until whole)
        // Its last words fold away with it.
        said("Usage limit reached · Weekly · resumes Sunday 27 December, 13:00")
        rule.mainClock.advanceTimeBy(1000)
        assertEquals(0, height())
    }

    @Test
    fun the_choice_for_the_reset_is_taken_from_the_phone() {
        val phone = start(bar(limited()))
        phone.nextLimits.add(bar(limited(resume = false)))
        phone.nextLimits.add(bar(limited()))
        tagged("limit-act").performClick()
        rule.waitForIdle()
        said("Usage limit reached · Weekly · resets Sunday 27 December, 13:00")
        assertButton("Resume at the reset")
        tagged("limit-act").performClick()
        rule.waitForIdle()
        assertButton("Don't resume")
        assertEquals(listOf("server:a1" to false, "server:a1" to true), phone.quotaChoices)

        // Refused, the phone says why, in red.
        phone.refusals["quotaResume"] = "The resume at the reset was not changed: the link to server ended"
        tagged("limit-act").performClick()
        rule.waitForIdle()
        rule.assertToast("The resume at the reset was not changed: the link to server ended", Palette.Light, failed = true)
    }

    @Test
    fun a_machine_that_is_off_takes_no_choice() {
        val phone = start(bar(limited()))
        phone.state.value = phone.state.value.copy(machines = listOf(Machine("server", MachineState.Offline, now)))
        rule.waitForIdle()
        said("Usage limit reached · Weekly · resumes Sunday 27 December, 13:00")
        tagged("limit-act").performClick()
        rule.waitForIdle()
        rule.assertToast("server is offline since 10:42", Palette.Light, failed = true)
        assertTrue(phone.quotaChoices.isEmpty())
    }

    @Test
    fun try_now_is_offered_when_the_reset_is_unknown() {
        // Neither the limit nor its account is always named.
        val unknown = limited(reset = null, more = "")
        val phone = start(bar(unknown))
        said("Usage limit reached · reset time unknown")
        assertButton("Try now")
        phone.nextLimits.add("""{"wait":$unknown,"kept":$unknown,"news":"trying","ran":false}""")
        tagged("limit-act").performClick()
        // The spinner turns: nothing is waited for until idle.
        rule.mainClock.advanceTimeBy(1000)
        said("Usage limit reached · trying…")
        tagged("limit-act").assertIsNotEnabled()
        assertEquals(listOf("server:a1"), phone.quotaTries)
        update(phone) { it.copy(limit = bar(unknown.replace("\"waiting\"", "\"tried_at\":$now,\"waiting\""))) }
        said("Usage limit reached · still reached at 10:42")
        tagged("limit-act").assertIsEnabled()
    }

    @Test
    fun a_machine_of_before_is_offered_no_try() {
        start(bar(limited(reset = null, tries = false, more = "")))
        said("Usage limit reached · reset time unknown")
        assertFalse(exists("limit-act"))
    }

    @Test
    fun what_the_provider_says_to_do_is_said_whole() {
        val says = "Your org is out of usage · add funds to continue"
        start(bar(limited(reset = null, more = "\"sentence\":\"$says\",")))
        said("Usage limit reached · $says")
        assertWhole("limit-bar")
    }

    @Test
    fun a_limit_near_is_closed_once() {
        val phone = start(near())
        said("92% of the weekly limit used · resets Sunday 27 December, 13:00")
        tagged("limit-close").assertHasClickAction().assertContentDescriptionEquals("Dismiss")
        phone.nextLimits.add(null)
        tagged("limit-close").performClick()
        rule.waitForIdle()
        assertFalse(exists("limit-bar"))
    }

    @Test
    fun a_viewer_reads_the_bar_and_chooses_nothing() {
        start(bar(limited()), role = "viewer")
        said("Usage limit reached · Weekly · resumes Sunday 27 December, 13:00")
        assertFalse(exists("limit-act"))
    }

    @Test
    fun a_message_refused_meanwhile_says_it_waits() {
        val phone = start(bar(limited()))
        assertFalse(exists("message-waits:4"))
        update(phone) { it.copy(entries = entries(waits = "Waits for the reset")) }
        tagged("message-waits:4").assertTextEquals("Waits for the reset")
        assertTrue(tagged("message-waits:4").fetchSemanticsNode().boundsInRoot.top >= tagged("entry:4").fetchSemanticsNode().boundsInRoot.bottom)
        update(phone) { it.copy(entries = entries()) }
        assertFalse(exists("message-waits:4"))
    }

    @Test
    fun the_line_of_the_conversation_is_in_its_middle() {
        start()
        val line = tagged("limit:3").fetchSemanticsNode().boundsInRoot
        val page = tagged("conversation").fetchSemanticsNode().boundsInRoot
        assertEquals(page.center.x, line.center.x, 2f)
    }

    @Test
    fun past_midnight_the_bar_says_its_day_again() {
        now = Instant.parse("2026-12-26T23:59:58Z").toEpochMilli()
        start(bar(limited()))
        said("Usage limit reached · Weekly · resumes tomorrow 13:00")
        now += 3_000
        rule.mainClock.advanceTimeBy(3_000)
        rule.waitForIdle()
        said("Usage limit reached · Weekly · resumes at 13:00")
    }

    @Test
    fun several_on_one_limit_have_one_line_in_the_list() {
        val phone = start(open = null, sessions = listOf(row("a1", limited()), row("a2", limited()), row("a3")), ada = limited())
        val line = "limit-line:Claude:Weekly:$sunday"
        rule.onNodeWithTag(line).assertTextContains("Claude · weekly limit")
            .assertTextContains("2 sessions and Ada resume").assertTextContains("Sunday 27 December, 13:00")
        // Its rows keep their mark alone, which says the whole to a screen reader.
        assertFalse(exists("waits:server:a1") || exists("bot-waits:b1"))
        val whole = "Usage limit reached · Weekly · resumes Sunday 27 December, 13:00"
        tagged("mark:server:a1").assertContentDescriptionEquals(whole)
        assertEquals("at rest · $whole", rule.onNodeWithTag("bot:server:b1").fetchSemanticsNode().config[SemanticsProperties.StateDescription])

        // Alone, the row says it.
        phone.state.value = phone.state.value.let { view ->
            view.copy(projects = listOf(Project("app", listOf(row("a1", limited()), row("a2"), row("a3")))), bots = view.bots.map { it.copy(limit = null) })
        }
        rule.waitForIdle()
        assertFalse(exists(line))
        tagged("waits:server:a1").assertTextEquals("resumes Sun 27 Dec, 13:00")
    }

    @Test
    fun a_bot_that_waits_alone_says_it_on_its_row() {
        start(open = null, ada = limited(resume = false))
        tagged("bot-waits:b1").assertTextEquals("limited until Sun 27 Dec, 13:00")
    }

    /** The tightest line, on a narrow phone: the button beside the title, or under the words once they need the room. */
    private fun assertNothingIsCut(beside: Boolean) {
        val phone = start(bar(limited(resume = false, waiting = 12)))
        assertButton("Resume at the reset")
        assertWhole("limit-bar")
        assertWhole("limit-waiting")
        val button = tagged("limit-act").fetchSemanticsNode()
        val title = tagged("limit-title").fetchSemanticsNode().boundsInRoot
        val detail = tagged("limit-detail").fetchSemanticsNode().boundsInRoot
        if (beside) {
            assertTrue("beside the title", button.boundsInRoot.left >= title.right && button.boundsInRoot.top < title.bottom)
        } else {
            assertTrue("under the words", button.boundsInRoot.top >= detail.bottom)
        }
        val density = button.layoutInfo.density.density
        assertTrue("a finger's width", button.touchBoundsInRoot.height >= 48 * density - 1 && button.touchBoundsInRoot.width >= 48 * density - 1)
        update(phone) { it.copy(limit = near()) }
        assertWhole("limit-bar")
    }

    @Test
    fun nothing_of_the_bar_is_cut() = assertNothingIsCut(beside = true)

    @Test
    @Config(fontScale = 1.4f)
    fun nothing_of_the_bar_is_cut_in_a_larger_text() = assertNothingIsCut(beside = false)

    @Test
    @Config(fontScale = 2f)
    fun nothing_of_the_bar_is_cut_at_twice_the_text() = assertNothingIsCut(beside = false)

    @Test
    @Config(fontScale = 2f)
    fun nothing_of_the_list_is_cut_at_twice_the_text() {
        val phone = start(open = null, sessions = listOf(row("a1", limited()), row("a2", limited())))
        assertWhole("limit-line:Claude:Weekly:$sunday")
        phone.state.value = phone.state.value.copy(projects = listOf(Project("app", listOf(row("a1", limited())))))
        rule.waitForIdle()
        assertWhole("waits:server:a1")
    }
}
