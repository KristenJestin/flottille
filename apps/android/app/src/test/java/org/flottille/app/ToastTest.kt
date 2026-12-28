package org.flottille.app

import android.content.res.Configuration
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsNodeInteractionsProvider
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.text.TextLayoutResult
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.app.ui.FillColour
import org.flottille.app.ui.Palette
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

/** The toast says [words], in the red of a failure or in the quiet look of a card. */
internal fun SemanticsNodeInteractionsProvider.assertToast(words: String, palette: Palette, failed: Boolean) {
    val said = onNode(hasText(words) and hasAnyAncestor(hasTestTag("toast")), useUnmergedTree = true).fetchSemanticsNode()
    val layouts = mutableListOf<TextLayoutResult>()
    said.config[SemanticsActions.GetTextLayoutResult].action?.invoke(layouts)
    assertEquals("the ink of “$words”", if (failed) palette.fail else palette.text, layouts.single().layoutInput.style.color)
    val fill = onNodeWithTag("toast", useUnmergedTree = true).fetchSemanticsNode().config.getOrNull(FillColour)
    assertEquals("the fill of “$words”", if (failed) palette.failBg else palette.card, fill)
}

/**
 * The colours of the phone's toasts (#2570): a failure alone is red, in both themes. What each
 * other screen says is checked beside its own scenarios, by [assertToast].
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class ToastTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-27T10:00:00Z").toEpochMilli()
    private val refusal = "the link to server ended"
    private var dark by mutableStateOf(false)

    /** A session's page, its menu open on the switch that pins it. */
    private fun start(): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now)),
                projects = listOf(Project("app", listOf(SessionRow("server", "a1", "Fix the login", "idle", 5)))),
            ),
        )
        phone.pages["a1"] = Conversation(
            "server", "a1", "Fix the login", "auto", false, child = false, ended = false, more = false,
            entries = listOf(Entry(1, "user", "Fix the login"), Entry(2, "agent", "On it.")), children = emptyList(),
        )
        rule.setContent {
            val night = if (dark) Configuration.UI_MODE_NIGHT_YES else Configuration.UI_MODE_NIGHT_NO
            val themed = Configuration(LocalConfiguration.current).apply {
                uiMode = (uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or night
            }
            CompositionLocalProvider(LocalConfiguration provides themed) {
                FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = SessionKey("server", "a1"))
            }
        }
        rule.waitForIdle()
        rule.onNodeWithContentDescription("Session actions").performClick()
        rule.waitForIdle()
        return phone
    }

    /** Pins the session, or is refused. */
    private fun pin(phone: FakePhone, refused: Boolean) {
        if (refused) phone.refusals["pin"] = refusal else phone.refusals.remove("pin")
        rule.onNodeWithTag("pin").performClick()
    }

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
        val phone = start()
        for (theme in listOf(Palette.Light, Palette.Dark)) {
            dark = theme == Palette.Dark
            pin(phone, refused = true)
            rule.waitForIdle()
            rule.assertToast(refusal, theme, failed = true)
            pin(phone, refused = false)
            rule.waitForIdle()
            rule.assertToast(if (phone.pins.last().third) PINNED else UNPINNED, theme, failed = false)
        }
    }

    @Test
    fun a_success_that_follows_a_failure_going_out_does_not_keep_its_red() {
        val phone = start()
        pin(phone, refused = true)
        rule.waitForIdle()
        startsToLeave()
        // On its way out it is still what it was.
        rule.assertToast(refusal, Palette.Light, failed = true)
        pin(phone, refused = false)
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        rule.assertToast(PINNED, Palette.Light, failed = false)
    }

    @Test
    fun a_failure_that_follows_a_success_going_out_is_red() {
        val phone = start()
        pin(phone, refused = false)
        rule.waitForIdle()
        startsToLeave()
        rule.assertToast(PINNED, Palette.Light, failed = false)
        pin(phone, refused = true)
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        rule.assertToast(refusal, Palette.Light, failed = true)
    }
}
