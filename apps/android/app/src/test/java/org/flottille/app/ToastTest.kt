package org.flottille.app

import android.accessibilityservice.AccessibilityServiceInfo
import android.content.res.Configuration
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityManager
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteractionsProvider
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.text.TextLayoutResult
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.app.ui.FillColour
import org.flottille.app.ui.Palette
import org.flottille.core.Bot
import org.flottille.core.BotSettings
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.Machine
import org.flottille.core.MachineState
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
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The toast says [words], in the red of a failure or in the quiet look of a card. */
internal fun SemanticsNodeInteractionsProvider.assertToast(words: String, palette: Palette, failed: Boolean) {
    val said = onNode(hasText(words) and hasAnyAncestor(hasTestTag("toast")), useUnmergedTree = true).fetchSemanticsNode()
    val layouts = mutableListOf<TextLayoutResult>()
    said.config[SemanticsActions.GetTextLayoutResult].action?.invoke(layouts)
    assertEquals("the ink of “$words”", if (failed) palette.fail else palette.text, layouts.single().layoutInput.style.color)
    val fill = onNodeWithTag("toast", useUnmergedTree = true).fetchSemanticsNode().config.getOrNull(FillColour)
    assertEquals("the fill of “$words”", if (failed) palette.failBg else palette.card, fill)
}

/** Has a screen reader on, before the app starts. */
internal fun readerOn() {
    val reader = shadowOf(RuntimeEnvironment.getApplication().getSystemService(AccessibilityManager::class.java))
    reader.setEnabled(true)
    reader.setEnabledAccessibilityServiceList(listOf(AccessibilityServiceInfo()))
}

/**
 * The words the app, whose view this is, asks a screen reader to say from now on, in order: those that
 * are [ours], as another element may change its description too. Compose finds what is in sight with a
 * real `Region`: `GraphicsMode.NATIVE`, or nothing is said.
 */
internal fun View.heard(ours: (String) -> Boolean): List<String> {
    val said = mutableListOf<String>()
    (parent as View).accessibilityDelegate = object : View.AccessibilityDelegate() {
        override fun onRequestSendAccessibilityEvent(host: ViewGroup, child: View, event: AccessibilityEvent): Boolean {
            if (event.contentChangeTypes == AccessibilityEvent.CONTENT_CHANGE_TYPE_CONTENT_DESCRIPTION) {
                event.contentDescription?.toString()?.let { if (ours(it)) said += it }
            }
            return super.onRequestSendAccessibilityEvent(host, child, event)
        }
    }
    return said
}

/** What a screen reader is to say now, and how: by the app's one region, there before any words. */
internal fun SemanticsNodeInteractionsProvider.assertSaid(words: String?, mode: LiveRegionMode) {
    val region = onNode(SemanticsMatcher.keyIsDefined(SemanticsProperties.LiveRegion), useUnmergedTree = true).fetchSemanticsNode()
    assertEquals(words, region.config.getOrNull(SemanticsProperties.ContentDescription)?.single())
    assertEquals("how “$words” is said", mode, region.config[SemanticsProperties.LiveRegion])
    assertTrue("it has a size", region.size.width > 0 && region.size.height > 0)
}

/**
 * The phone's toasts: a failure alone is red, in both themes (#2570), and none covers a control nor
 * says what a control in sight says (#2576); a screen reader says each as it comes (#2594). What each
 * other screen says is checked beside its own scenarios, by [assertToast].
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class ToastTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-27T10:00:00Z").toEpochMilli()
    private val refusal = "the link to server ended"
    private val session = SessionKey("server", "a1")
    private val ada = SessionKey("server", "b1")
    private var dark by mutableStateOf(false)
    private var open by mutableStateOf<SessionKey?>(null)
    private lateinit var view: View

    /** A session and a bot, the page of [at] open, if any. */
    private fun start(at: SessionKey? = session, requests: List<Request> = emptyList()): FakePhone {
        open = at
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now)),
                bots = listOf(Bot("server", "b1", "Ada", colour = "#4f8cf7", state = "at_rest")),
                projects = listOf(Project("app", listOf(SessionRow("server", "a1", "Fix the login", "idle", 5)))),
                requests = requests,
            ),
        )
        val said = List(20) { Entry(it + 1L, if (it % 2 == 0) "user" else "agent", "Message ${it + 1}") }
        phone.pages["a1"] = Conversation("server", "a1", "Fix the login", "auto", false, child = false, ended = false, more = false, entries = said, children = emptyList())
        phone.pages["b1"] = Conversation("server", "b1", "Ada", "ask", false, child = false, ended = false, more = false, entries = said, children = emptyList(), bot = true)
        phone.botSettings["b1"] = BotSettings(
            name = "Ada", role = "Review what I name.", mode = "ask", allProjects = false, scope = listOf("app"),
            staleDays = 3, ceiling = 120_000, botModel = "opus", machine = "server",
        )
        rule.setContent {
            view = LocalView.current
            val night = if (dark) Configuration.UI_MODE_NIGHT_YES else Configuration.UI_MODE_NIGHT_NO
            val themed = Configuration(LocalConfiguration.current).apply {
                uiMode = (uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or night
            }
            CompositionLocalProvider(LocalConfiguration provides themed) {
                FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = open)
            }
        }
        rule.waitForIdle()
        return phone
    }

    private fun tap(tag: String) {
        rule.onNodeWithTag(tag).performClick()
        rule.waitForIdle()
    }

    private fun actions() {
        rule.onNodeWithContentDescription("Session actions").performClick()
        rule.waitForIdle()
    }

    /** Refuses [method] from now on, or no longer. */
    private fun FakePhone.refuses(method: String, refused: Boolean) {
        if (refused) refusals[method] = refusal else refusals.remove(method)
    }

    /** The core says [words] by itself, whatever is open. */
    private fun says(phone: FakePhone, words: String) {
        rule.runOnIdle { phone.state.value = phone.state.value.let { it.copy(said = it.said + words) } }
        rule.waitForIdle()
    }

    private fun bounds(tag: String): Rect = rule.onNodeWithTag(tag, useUnmergedTree = true).fetchSemanticsNode().run {
        Rect(positionInRoot.x, positionInRoot.y, positionInRoot.x + size.width, positionInRoot.y + size.height)
    }

    /** The toast as it is drawn: its tag is on what its padding holds, 12 dp a side. */
    private fun toast(): Rect = bounds("toast").inflate(24f)

    /** The toast is whole on the screen and over the sheet [sheet], whose Close is in sight. */
    private fun assertOver(sheet: String) {
        val toast = toast()
        assertTrue("on the screen: $toast", toast.top >= 0f && toast.height > 0f)
        assertTrue("over the sheet: $toast, ${bounds(sheet)}", toast.bottom <= bounds(sheet).top)
        rule.onNodeWithContentDescription("Close").assertIsDisplayed()
    }

    /** The menu of Ada open, its work asked to be shown and refused: the menu stays. */
    private fun work(phone: FakePhone) {
        phone.refuses("setBot", true)
        rule.onNodeWithTag("bot-menu:work").performClick()
    }

    /** Ada marked as the default from its menu, which closes. */
    private fun default(phone: FakePhone) {
        phone.refuses("setBot", false)
        rule.onNodeWithTag("bot-menu:default").performClick()
    }

    private val unshown = "Its work could not be shown: $refusal"

    /** Waits, frame by frame, for the toast on screen to start folding away. */
    private fun startsToLeave() {
        val height = { rule.onNodeWithTag("toast", useUnmergedTree = true).fetchSemanticsNode().boundsInRoot.height }
        val whole = height()
        rule.mainClock.autoAdvance = false
        var frames = 0
        while (height() == whole && frames++ < 600) rule.mainClock.advanceTimeByFrame()
        assertTrue("it folds away", height() < whole)
    }

    @Test
    fun what_went_well_is_not_said_in_the_ink_of_a_failure() {
        val phone = start(ada)
        for (theme in listOf(Palette.Light, Palette.Dark)) {
            dark = theme == Palette.Dark
            tap("open-bot-menu")
            work(phone)
            rule.waitForIdle()
            rule.assertToast(unshown, theme, failed = true)
            default(phone)
            rule.waitForIdle()
            rule.assertToast("Bot saved", theme, failed = false)
        }
    }

    @Test
    fun a_success_that_follows_a_failure_going_out_does_not_keep_its_red() {
        val phone = start(ada)
        tap("open-bot-menu")
        work(phone)
        rule.waitForIdle()
        startsToLeave()
        // On its way out it is still what it was.
        rule.assertToast(unshown, Palette.Light, failed = true)
        default(phone)
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        rule.assertToast("Bot saved", Palette.Light, failed = false)
    }

    @Test
    fun a_failure_that_follows_a_success_going_out_is_red() {
        val phone = start(ada)
        tap("open-bot-menu")
        default(phone)
        rule.waitForIdle()
        tap("open-bot-menu")
        startsToLeave()
        rule.assertToast("Bot saved", Palette.Light, failed = false)
        work(phone)
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        rule.assertToast(unshown, Palette.Light, failed = true)
    }

    @Test
    fun a_toast_covers_no_control_of_an_open_sheet() {
        val phone = start()
        actions()
        phone.refuses("pin", true)
        tap("pin")
        rule.assertToast(refusal, Palette.Light, failed = true)
        assertOver("session-menu")
        rule.onNodeWithTag("pin").assertIsDisplayed()
    }

    @Test
    @Config(fontScale = 2f)
    fun a_toast_covers_no_control_of_an_open_sheet_at_twice_the_text_size() = a_toast_covers_no_control_of_an_open_sheet()

    @Test
    @Config(qualifiers = "w360dp-h560dp-xhdpi")
    fun a_sheet_that_fills_the_screen_gives_the_toast_its_room() {
        val phone = start(ada)
        tap("open-bot-menu")
        tap("bot-menu:settings")
        val whole = bounds("bot-settings").height
        says(phone, "The sessions of laptop could not be read whole")
        assertOver("bot-settings")
        // Gone, the sheet has its height again.
        rule.mainClock.advanceTimeBy(6_000)
        rule.waitForIdle()
        rule.onNodeWithTag("toast").assertDoesNotExist()
        assertEquals(whole, bounds("bot-settings").height)
    }

    @Test
    @Config(qualifiers = "w360dp-h560dp-xhdpi", fontScale = 2f)
    fun a_sheet_that_fills_the_screen_gives_the_toast_its_room_at_twice_the_text_size() = a_sheet_that_fills_the_screen_gives_the_toast_its_room()

    @Test
    fun a_switch_that_moved_says_it_alone_and_a_refusal_is_a_toast() {
        val phone = start()
        actions()
        tap("pin")
        rule.onNodeWithTag("pin").assertIsOn()
        rule.onNodeWithTag("toast").assertDoesNotExist()
        phone.refuses("pin", true)
        tap("pin")
        rule.onNodeWithTag("pin").assertIsOn()
        rule.assertToast(refusal, Palette.Light, failed = true)
        assertOver("session-menu")
        rule.mainClock.advanceTimeBy(6_000)

        // A bot's, in its menu.
        rule.runOnIdle { open = ada }
        rule.waitForIdle()
        tap("open-bot-menu")
        tap("bot-menu:work")
        rule.onNodeWithTag("bot-menu:work").assertIsOn()
        rule.onNodeWithTag("toast").assertDoesNotExist()
        work(phone)
        rule.waitForIdle()
        rule.onNodeWithTag("bot-menu:work").assertIsOn()
        rule.assertToast(unshown, Palette.Light, failed = true)
        assertTrue("under the switch", toast().top >= bounds("bot-menu:work").bottom)
    }

    @Test
    @Config(fontScale = 2f)
    fun a_switch_that_moved_says_it_alone_and_a_refusal_is_a_toast_at_twice_the_text_size() = a_switch_that_moved_says_it_alone_and_a_refusal_is_a_toast()

    @Test
    fun a_toast_covers_neither_send_nor_the_request_just_answered_keyboard_open_included() {
        val asked = Request(
            "server", 4, "a1", "run", "call", "rm -rf build", false, "", "It deletes files.", "", "asked by the conversation · #4", emptyList(),
        )
        // Over Sessions: Needs you, under the page, has the same card.
        val phone = start(at = null, requests = listOf(asked))
        tap("tab:sessions")
        rule.runOnIdle { open = session }
        rule.waitForIdle()
        phone.refuses("answer", true)
        tap("allow:4")
        rule.assertToast(refusal, Palette.Light, failed = true)
        fun between() {
            val toast = toast()
            assertTrue("over the composer: $toast", toast.bottom <= minOf(bounds("composer-bar").top, bounds("send").top))
            assertTrue("under Allow: $toast, ${bounds("allow:4")}", toast.top >= bounds("allow:4").bottom)
            rule.onNodeWithTag("allow:4").assertIsDisplayed()
        }
        between()
        val before = bounds("toast").top
        val keyboard = WindowInsetsCompat.Builder()
            .setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, 600))
            .setVisible(WindowInsetsCompat.Type.ime(), true)
            .build()
        rule.runOnUiThread { ViewCompat.dispatchApplyWindowInsets(view, keyboard) }
        rule.waitForIdle()
        between()
        assertTrue("over the keyboard", bounds("toast").top <= before - 599f)
    }

    @Test
    fun a_toast_moves_with_the_sheet_that_opens_and_closes_under_it() {
        val phone = start()
        says(phone, "The sessions of laptop could not be read whole")
        val resting = bounds("toast").top
        rule.mainClock.autoAdvance = false
        fun tops() = List(40) {
            rule.mainClock.advanceTimeByFrame()
            bounds("toast").top
        }
        rule.onNodeWithContentDescription("Session actions").performClick()
        val up = tops()
        assertTrue("it rises, frame by frame: $up", up.zipWithNext().all { (a, b) -> b <= a + 1f } && up.toSet().size > 5)
        assertOver("session-menu")
        rule.onNodeWithContentDescription("Close").performClick()
        val down = tops()
        assertTrue("it comes down, frame by frame: $down", down.zipWithNext().all { (a, b) -> b >= a - 1f } && down.toSet().size > 5)
        assertEquals(resting, down.last(), 1f)
    }

    /** [start] with a screen reader on, and what the app has it say of a toast. */
    private fun listening(at: SessionKey?): Pair<FakePhone, List<String>> {
        readerOn()
        val phone = start(at)
        return phone to view.heard { it in listOf(refusal, unshown, "Bot saved") }
    }

    private fun assertSaid(words: String?, mode: LiveRegionMode) = rule.assertSaid(words, mode)

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun a_refusal_is_said_as_it_comes() {
        val (phone, said) = listening(session)
        actions()
        assertSaid(null, LiveRegionMode.Polite)
        phone.refuses("pin", true)
        tap("pin")
        assertSaid(refusal, LiveRegionMode.Assertive)
        assertEquals(listOf(refusal), said)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun a_success_waits_its_turn() {
        val (phone, said) = listening(ada)
        tap("open-bot-menu")
        assertSaid(null, LiveRegionMode.Polite)
        default(phone)
        rule.waitForIdle()
        assertSaid("Bot saved", LiveRegionMode.Polite)
        assertEquals(listOf("Bot saved"), said)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun a_toast_is_said_once_as_it_replaces_another_moves_and_folds_away() {
        val (phone, said) = listening(ada)
        tap("open-bot-menu")
        work(phone)
        rule.waitForIdle()
        // In its place, from the red of a failure to a card, and down as the menu closes.
        default(phone)
        rule.waitForIdle()
        assertEquals(listOf(unshown, "Bot saved"), said)
        startsToLeave()
        assertSaid(null, LiveRegionMode.Polite)
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        rule.onNodeWithTag("toast").assertDoesNotExist()
        assertEquals(listOf(unshown, "Bot saved"), said)
        // The same words again are a toast that comes.
        tap("open-bot-menu")
        work(phone)
        rule.waitForIdle()
        assertEquals(listOf(unshown, "Bot saved", unshown), said)
    }
}
