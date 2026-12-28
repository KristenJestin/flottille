package org.flottille.app

import android.graphics.Bitmap
import android.provider.Settings
import android.view.View
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.test.filterToOne
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import java.io.ByteArrayOutputStream
import java.time.Instant
import java.time.ZoneOffset
import kotlinx.coroutines.CompletableDeferred
import org.flottille.core.Ask
import org.flottille.core.AskOption
import org.flottille.core.AskQuestion
import org.flottille.core.Blocked
import org.flottille.core.Bot
import org.flottille.core.BotSettings
import org.flottille.core.Conversation
import org.flottille.core.Document
import org.flottille.core.DocumentPassage
import org.flottille.core.DocumentText
import org.flottille.core.Entry
import org.flottille.core.KnownDocument
import org.flottille.core.ListedProject
import org.flottille.core.Loss
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Part
import org.flottille.core.PhoneView
import org.flottille.core.Picture
import org.flottille.core.Project
import org.flottille.core.Request
import org.flottille.core.Run
import org.flottille.core.SessionRow
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * What a screen reader says of the screens as it comes, beside the toasts (#2601, `ToastTest`): why an
 * answer or a form did nothing, once; and nothing of what moves often.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class SaidTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-27T10:00:00Z").toEpochMilli()
    private val since = Instant.parse("2026-12-27T09:14:00Z").toEpochMilli()
    private val decided = "request #4 is decided already"
    private val answered = "that question does not wait for an answer"
    private val unsigned = "claude is not signed in (run claude)"
    private val offline = "server is offline since 09:14: pick another machine, or wait for it."
    private lateinit var view: View
    private lateinit var heard: List<String>

    private fun request(number: Long) = Request(
        "server", number, "a1", "run", "call", "rm -rf build", false, "", "It deletes files.", "", "asked by the conversation · #$number", emptyList(),
    )

    private fun phone(requests: List<Request> = emptyList(), asks: List<Ask> = emptyList()): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now)),
                bots = listOf(Bot("server", "b1", "Ada", colour = "#4f8cf7", state = "at_rest")),
                projects = listOf(Project("app", listOf(SessionRow("server", "a1", "Fix the login", "idle", 5)))),
                listed = listOf(ListedProject("server", "atlas")),
                requests = requests,
                asks = asks,
            ),
        )
        phone.pages["a1"] = Conversation(
            "server", "a1", "Fix the login", "auto", false, child = false, ended = false, more = false,
            entries = listOf(Entry(1, "user", "Start the app")), children = emptyList(), runs = listOf(Run("r1", "pnpm dev", "http://localhost:5173/app")),
        )
        phone.pages["b1"] = Conversation(
            "server", "b1", "Ada", "ask", false, child = false, ended = false, more = false, entries = emptyList(), children = emptyList(), bot = true,
        )
        phone.botSettings["b1"] = BotSettings(
            name = "Ada", role = "Review what I name.", mode = "ask", allProjects = false, scope = listOf("app"),
            staleDays = 3, ceiling = 120_000, botModel = "opus", machine = "server",
        )
        return phone
    }

    /** The app on [open], or on Needs you, a screen reader on: what it is to say of [ours] is [heard]. */
    private fun start(phone: FakePhone, vararg ours: String, open: String? = null, shared: List<Picture> = emptyList()) {
        readerOn()
        rule.setContent {
            view = LocalView.current
            FlottilleApp(
                phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, scanner = {},
                open = open?.let { SessionKey("server", it) }, shared = shared,
            )
        }
        rule.waitForIdle()
        heard = view.heard { said -> ours.any { it in said } }
    }

    private fun tap(tag: String) {
        rule.onNodeWithTag(tag).performClick()
        rule.waitForIdle()
    }

    private fun scrollAndTap(tag: String) {
        rule.onNodeWithTag(tag).performScrollTo()
        tap(tag)
    }

    private fun change(phone: FakePhone, to: (PhoneView) -> PhoneView) {
        rule.runOnIdle { phone.state.value = to(phone.state.value) }
        rule.waitForIdle()
    }

    private fun machine(phone: FakePhone, state: MachineState) = change(phone) { it.copy(machines = listOf(Machine("server", state, since))) }

    /** Long enough for a card to fold, and for the region to hold nothing more. */
    private fun later() {
        rule.mainClock.advanceTimeBy(8_000)
        rule.waitForIdle()
        rule.assertSaid(null, LiveRegionMode.Polite)
    }

    @Test
    fun a_refusal_on_a_card_is_said_as_it_comes() {
        val ask = Ask("server", "a1", 12, "1. Push?", listOf(AskQuestion("Push?", listOf(AskOption("Yes", ""), AskOption("No", "")), multiple = false)))
        val phone = phone(requests = listOf(request(4)), asks = listOf(ask))
        phone.refusals["answer"] = decided
        phone.refusals["answerAsk"] = answered
        phone.gone += listOf("answer", "answerAsk")
        start(phone, decided, answered)
        rule.assertSaid(null, LiveRegionMode.Polite)

        // On Needs you.
        tap("allow:4")
        rule.assertSaid(decided, LiveRegionMode.Assertive)
        assertEquals(listOf(decided), heard)
        // Its card says it: no toast does too.
        rule.onNodeWithTag("toast").assertDoesNotExist()
        later()
        rule.onNodeWithTag("request:4").assertDoesNotExist()
        assertEquals("nothing as it folds", listOf(decided), heard)

        // On the session's page, over the list that has the same card.
        tap("tab:sessions")
        tap("session:server:a1")
        tap("option:0:Yes")
        tap("ask-answer")
        rule.assertSaid(answered, LiveRegionMode.Assertive)
        later()
        assertEquals(listOf(decided, answered), heard)
    }

    @Test
    fun a_refusal_on_a_card_of_a_session_s_page_is_said_as_it_comes() {
        val phone = phone(requests = listOf(request(4)))
        phone.refusals["answer"] = decided
        phone.gone += "answer"
        start(phone, decided)
        tap("tab:sessions")
        tap("session:server:a1")
        tap("deny:4")
        rule.assertSaid(decided, LiveRegionMode.Assertive)
        later()
        assertEquals(listOf(decided), heard)
    }

    @Test
    fun the_rest_of_a_request_that_could_not_be_read_is_said() {
        val phone = phone(requests = listOf(request(4).copy(missing = "Show 14 more")))
        phone.refusals["wholeRequest"] = "the link to server ended"
        val unread = "It could not be read whole: the link to server ended"
        start(phone, unread)
        tap("request-all:4")
        rule.assertSaid(unread, LiveRegionMode.Assertive)
        later()
        assertEquals(listOf(unread), heard)
    }

    @Test
    fun a_request_that_says_something_else_under_its_confirmation_is_said() {
        val lost = listOf(Loss("Lost for good", "Not committed", listOf("notes.txt")))
        val removal = request(4).copy(tool = "workspace", kind = "action", says = listOf("Remove the workspace login"), losses = lost, allLosses = lost, words = "0ld0")
        val phone = phone(requests = listOf(removal))
        val reworded = "The request says something else now: read it before you answer."
        start(phone, reworded)
        tap("remove:4")
        rule.assertSaid(null, LiveRegionMode.Polite)
        change(phone) { it.copy(requests = listOf(removal.copy(words = "4e44"))) }
        rule.assertSaid(reworded, LiveRegionMode.Assertive)
        tap("removal-again")
        rule.assertSaid(null, LiveRegionMode.Polite)
        assertEquals(listOf(reworded), heard)
    }

    @Test
    fun the_error_of_a_form_is_said_as_it_comes() {
        val taken = "the project has a workspace named login-fix"
        val phone = phone()
        phone.refusals["start"] = unsigned
        phone.refusals["createWorkspace"] = taken
        start(phone, unsigned, taken, offline)
        tap("tab:sessions")
        tap("new-session")
        tap("listed:server:atlas")
        rule.onNodeWithTag("new-session-message").performTextInput("Fix the login")
        scrollAndTap("new-session-start")
        rule.assertSaid(unsigned, LiveRegionMode.Assertive)

        // It stays in the form, and is said once; refused again, it is said again.
        later()
        assertEquals(listOf(unsigned), heard)
        rule.onNodeWithTag("new-session-message").performTextReplacement("Fix the login page")
        rule.waitForIdle()
        scrollAndTap("new-session-start")
        assertEquals(listOf(unsigned, unsigned), heard)
        rule.onNodeWithTag("new-session-message").performTextReplacement("Fix it")
        rule.waitForIdle()

        // The workspace it would start in.
        scrollAndTap("place:new")
        rule.onNodeWithTag("new-workspace-name").performTextInput("login-fix")
        scrollAndTap("new-workspace-create")
        rule.assertSaid(taken, LiveRegionMode.Assertive)
        later()

        // Its machine goes by itself: after what is being said.
        machine(phone, MachineState.Offline)
        rule.assertSaid(offline, LiveRegionMode.Polite)
        assertEquals(listOf(unsigned, unsigned, taken, offline), heard)
    }

    @Test
    fun the_last_form_says_nothing_as_the_sheet_opens_again() {
        val phone = phone()
        start(phone, offline)
        machine(phone, MachineState.Offline)
        tap("tab:sessions")
        tap("new-session")
        tap("listed:server:atlas")
        assertEquals(listOf(offline), heard)
        rule.onNodeWithContentDescription("Close").performClick()
        rule.waitForIdle()
        tap("new-session")
        later()
        assertEquals(listOf(offline), heard)
    }

    @Test
    fun the_error_of_a_bot_s_settings_is_said_at_each_save_refused() {
        val nowhere = "there is no project nowhere"
        val phone = phone()
        phone.refusals["setBot"] = nowhere
        start(phone, nowhere, open = "b1")
        tap("open-bot-menu")
        tap("bot-menu:settings")
        rule.onNode(hasText("Auto") and hasAnyAncestor(hasTestTag("bot-settings-mode"))).performScrollTo().performClick()
        scrollAndTap("bot-settings-save")
        rule.assertSaid(nowhere, LiveRegionMode.Assertive)
        rule.onNodeWithTag("toast").assertDoesNotExist()
        later()
        assertEquals(listOf(nowhere), heard)

        val answer = CompletableDeferred<Unit>()
        phone.setting = answer
        scrollAndTap("bot-settings-save")
        rule.runOnIdle { answer.complete(Unit) }
        rule.waitForIdle()
        assertEquals(listOf(nowhere, nowhere), heard)
    }

    @Test
    fun the_join_screen_says_what_is_refused_and_why_the_phone_left() {
        val removed = "this phone was removed from the user's hub: pair it again"
        val garbage = "this is not a Flottille pair code"
        val phone = FakePhone()
        start(phone, removed, garbage)
        change(phone) { it.copy(said = listOf(removed)) }
        rule.assertSaid(removed, LiveRegionMode.Assertive)
        rule.onNodeWithTag("code-field").performTextInput("garbage")
        rule.onNodeWithText("Use this code").performScrollTo().performClick()
        rule.waitForIdle()
        rule.assertSaid(garbage, LiveRegionMode.Assertive)
        rule.onNodeWithTag("code-field").performTextReplacement("CODE-1")
        rule.onNodeWithText("Use this code").performScrollTo().performClick()
        rule.waitForIdle()
        // Back on the first step, which still shows it.
        rule.onNodeWithText("Back").performScrollTo().performClick()
        rule.waitForIdle()
        assertEquals(listOf(removed, garbage), heard)
    }

    @Test
    fun a_tunnel_s_page_that_ended_is_said_once() {
        val ended = "The tunnel ended: run r1 ended"
        val phone = phone()
        start(phone, ended, open = "a1")
        tap("run-open:r1")
        rule.runOnIdle { phone.tunnelEnds("t1", "run r1 ended") }
        rule.waitForIdle()
        rule.assertSaid(ended, LiveRegionMode.Assertive)
        later()
        assertEquals(listOf(ended), heard)
    }

    @Test
    fun a_shared_picture_s_banner_waits_its_turn() {
        start(phone(), shared = listOf(Picture("image/png", ByteArray(4), "map.png")))
        rule.assertSaid("Pick a session for the picture", LiveRegionMode.Polite)
        later()
    }

    /** A document of a closed session, and what it says. */
    private fun withDocument(): FakePhone {
        val phone = phone()
        phone.closed["app"] = listOf(KnownDocument("server", "gone", "Plan · Fix the login", Document("d1", "The week", "Plan", 1, byUser = false, at = since)))
        phone.documents["d1"] = DocumentText(
            "The week", "The agent", 1, byUser = false, at = since, text = "Eleven merged.\n",
            passages = listOf(DocumentPassage("text", markdown = "Eleven merged.", corrected = true, written = "Eleven merged.")),
        )
        phone.state.value = phone.state.value.let { it.copy(projects = it.projects.map { one -> one.copy(documents = 1) }) }
        return phone
    }

    @Test
    fun a_search_that_finds_nothing_is_said_once() {
        val nothing = "Nothing matches what is typed."
        start(phone(), nothing)
        tap("tab:sessions")
        listOf("nowhere", "nowhere else").forEach {
            rule.onNodeWithTag("search").performTextReplacement(it)
            rule.waitForIdle()
        }
        rule.assertSaid(nothing, LiveRegionMode.Polite)
        later()
        assertEquals(listOf(nothing), heard)
    }

    @Test
    fun why_a_document_cannot_be_removed_is_said_with_its_confirmation() {
        val phone = withDocument()
        val off = "server is offline since 09:14: it is removed there."
        start(phone, off)
        machine(phone, MachineState.Offline)
        tap("tab:sessions")
        tap("documents:app")
        tap("closed-document:server:d1")
        rule.assertSaid(null, LiveRegionMode.Polite)
        tap("document-more")
        tap("document-remove")
        rule.assertSaid(off, LiveRegionMode.Polite)
        later()
        assertEquals(listOf(off), heard)
    }

    @Test
    fun a_correction_saved_is_said() {
        val phone = withDocument()
        val settling = CompletableDeferred<Unit>()
        phone.settling = settling
        start(phone, "Saving…", "Saved")
        tap("tab:sessions")
        tap("documents:app")
        tap("closed-document:server:d1")
        rule.onAllNodesWithTag("passage").filterToOne(hasText("Eleven merged.")).performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("passage-field").performTextReplacement("Twelve merged.")
        tap("correct-done")
        rule.assertSaid("Saving…", LiveRegionMode.Polite)
        rule.runOnIdle { settling.complete(Unit) }
        rule.waitForIdle()
        rule.assertSaid("Saved", LiveRegionMode.Polite)
        later()
        assertEquals(listOf("Saving…", "Saved"), heard)
    }

    @Test
    fun a_usage_limit_and_what_is_chosen_for_it_are_said() {
        Settings.System.putString(RuntimeEnvironment.getApplication().contentResolver, Settings.System.TIME_12_24, "24")
        val reset = Instant.parse("2026-12-31T13:00:00Z").toEpochMilli()
        fun wait(resume: Boolean) = """{"reset_at":$reset,"resume":$resume,"limited_at":1,"limit":"Weekly","account":"Claude","waiting":0,"tries":true}"""
        fun bar(resume: Boolean) = wait(resume).let { """{"wait":$it,"kept":$it,"ran":false}""" }
        val phone = phone()
        start(phone, "limit", open = "a1")
        // Near it, a figure to read.
        change(phone) { it.copy(conversation = it.conversation?.copy(limit = """{"near":{"limit":"Weekly","used":92,"reset_at":$reset,"account":"Claude"},"ran":false}""")) }
        rule.onNodeWithTag("limit-bar", useUnmergedTree = true).assertExists()
        rule.assertSaid(null, LiveRegionMode.Polite)

        change(phone) { it.copy(conversation = it.conversation?.copy(limit = bar(resume = true))) }
        val reached = "Usage limit reached · Weekly · resumes Thursday 31 December, 13:00"
        rule.assertSaid(reached, LiveRegionMode.Polite)
        later()
        phone.nextLimits.add(bar(resume = false))
        rule.onNodeWithTag("limit-act", useUnmergedTree = true).performClick()
        rule.waitForIdle()
        rule.assertSaid("Usage limit reached · Weekly · resets Thursday 31 December, 13:00", LiveRegionMode.Polite)
        later()
    }

    @Test
    fun what_comes_while_a_picture_is_open_is_said() {
        val phone = phone()
        val unread = "The sessions of server could not be read whole"
        phone.pages["a1"] = phone.pages.getValue("a1").copy(
            entries = listOf(Entry(1, "user", "See [Image 1: map.png]", listOf("a-0.png"), parts = listOf(Part("See "), Part("", 1, picture = "a-0.png", name = "map.png")))),
        )
        phone.pictureBytes["a-0.png"] = ByteArrayOutputStream().also {
            Bitmap.createBitmap(64, 40, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, it)
        }.toByteArray()
        start(phone, unread, open = "a1")
        rule.onNodeWithTag("picture:a-0.png").performClick()
        rule.waitUntil(5_000) { rule.onAllNodesWithTag("picture-open").fetchSemanticsNodes().isNotEmpty() }
        rule.waitForIdle()
        change(phone) { it.copy(said = listOf(unread)) }
        rule.assertSaid(unread, LiveRegionMode.Assertive)
        assertEquals(listOf(unread), heard)
    }

    @Test
    fun what_moves_often_is_not_said() {
        val phone = phone()
        start(phone, "Working", "waits for you", "wait for you", "Maya", open = "a1")
        fun working(on: Boolean) = change(phone) { it.copy(conversation = it.conversation?.copy(working = on)) }
        fun nothing() = rule.assertSaid(null, LiveRegionMode.Polite)
        // It works and rests, asks once and twice.
        repeat(3) {
            working(true)
            rule.onNodeWithTag("composer-status").assertExists()
            nothing()
            change(phone) { it.copy(requests = listOf(request(4))) }
            nothing()
            change(phone) { it.copy(requests = listOf(request(4), request(5))) }
            nothing()
            change(phone) { it.copy(requests = emptyList()) }
            working(false)
            nothing()
        }
        // It waits for someone else, and its machine comes and goes.
        change(phone) { it.copy(projects = listOf(Project("app", listOf(SessionRow("server", "a1", "Fix the login", "idle", 5, blocked = Blocked(listOf("Maya"), "review of #12", since)))))) }
        rule.onNodeWithTag("blocked").assertExists()
        nothing()
        machine(phone, MachineState.Offline)
        nothing()
        change(phone) { it.copy(hub = "the hub did not answer", reconnecting = true) }
        nothing()
        machine(phone, MachineState.Online)
        nothing()
        assertEquals(emptyList<String>(), heard)
    }
}
