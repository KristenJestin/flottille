package org.flottille.app

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import java.time.Instant
import java.time.ZoneOffset
import kotlin.math.absoluteValue
import kotlinx.coroutines.CompletableDeferred
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * A bot's page on the phone hides its work unless "Show its work" is on (#2087): what is work is
 * the core's to say, as the window decides it. One test for each scenario of the issue.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class BotWorkTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-21T10:00:00Z").toEpochMilli()

    /** What the bot did: the user's message, its steps, what it told, its last text and what woke it. */
    private val entries = listOf(
        Entry(1, "user", "Ship the export"),
        Entry(2, "thought", "The user wants the export.", work = true),
        Entry(3, "tool", "tell", work = true),
        Entry(4, "agent", "On it."),
        Entry(5, "agent", "Launching a session.", work = true),
        Entry(6, "delivery", "The checks ended.", delivery = "woken by", summary = "checks of #12 ended", work = true),
        Entry(7, "task", "Add the export", task = 2),
    )

    /** The lines that are its work, and those that stay in sight. */
    private val work = listOf("line:s:2", "line:m:5", "line:d:6")
    private val kept = listOf("line:m:1", "line:m:4", "line:m:7")

    private fun phone(showWork: Boolean = false): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now)),
                bots = listOf(Bot("server", "b1", "Ada", colour = "#4f8cf7", state = "at_rest", showWork = showWork)),
            ),
        )
        phone.pages["b1"] = Conversation(
            "server", "b1", "Ada", "ask", false, child = false, ended = false, more = false,
            entries = entries, children = emptyList(), bot = true, tasksRead = true,
        )
        return phone
    }

    private fun start(phone: FakePhone) {
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = SessionKey("server", "b1"))
        }
        rule.waitForIdle()
    }

    private fun flip() {
        rule.onNodeWithTag("open-bot-menu").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("bot-menu:work").performClick()
        rule.waitForIdle()
    }

    private fun shown(tag: String) = rule.onNodeWithTag(tag).assertExists()

    private fun hidden(tag: String) = rule.onNodeWithTag(tag).assertDoesNotExist()

    @Test
    fun a_bot_s_work_is_hidden_by_default() {
        start(phone())
        rule.onNodeWithTag("line:m:4").assertIsDisplayed()
        kept.forEach(::shown)
        work.forEach(::hidden)
    }

    @Test
    fun its_work_is_shown_with_the_switch_on() {
        val phone = phone()
        start(phone)
        flip()
        (kept + work).forEach(::shown)
    }

    @Test
    fun its_work_is_hidden_again_with_the_switch_off() {
        val phone = phone()
        start(phone)
        flip()
        work.forEach(::shown)
        rule.onNodeWithTag("bot-menu:work").performClick()
        rule.waitForIdle()
        kept.forEach(::shown)
        work.forEach(::hidden)
    }

    /** Its conversation, whose last page is all work but for its last message, and the one before. */
    private fun allWork(): FakePhone {
        val phone = phone()
        val told = (1L..60L).map { Entry(it, "agent", "Told $it.") }
        val work = (100L..180L).map { Entry(it, "agent", "Work $it.", work = true) } + Entry(181, "agent", "The last one.")
        val page = phone.pages.getValue("b1")
        phone.pages["b1"] = page.copy(entries = work, more = true)
        phone.earlier["b1"] = page.copy(entries = told + work, more = true)
        return phone
    }

    @Test
    fun a_bot_s_page_opens_on_its_last_messages_when_its_last_events_are_all_work() {
        val phone = allWork()
        start(phone)
        rule.onNodeWithTag("line:m:60").assertIsDisplayed()
        rule.onNodeWithTag("line:m:181").assertIsDisplayed()
        // One page fills it: none more is asked.
        assertEquals(listOf("server" to "b1"), phone.olders)
    }

    @Test
    fun the_last_message_stays_at_the_bottom_while_earlier_ones_come() {
        val phone = allWork()
        phone.holding = CompletableDeferred()
        start(phone)
        rule.mainClock.advanceTimeBy(1_000)
        rule.waitForIdle()
        rule.onNodeWithTag("earlier-loading").assertIsDisplayed()
        val list = rule.onNodeWithTag("conversation").getUnclippedBoundsInRoot()
        val place = { rule.onNodeWithTag("line:m:181").getUnclippedBoundsInRoot().bottom }
        val bottom = place()
        assertTrue("$bottom of ${list.bottom}", list.bottom - bottom < 40.dp)

        rule.mainClock.autoAdvance = false
        phone.holding!!.complete(Unit)
        repeat(60) {
            rule.mainClock.advanceTimeByFrame()
            assertTrue("it was at $bottom, it is at ${place()}", (place() - bottom).value.absoluteValue <= 1f)
        }
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        rule.onNodeWithTag("line:m:60").assertIsDisplayed()
        rule.onNodeWithTag("earlier-loading").assertDoesNotExist()
    }

    @Test
    fun a_bot_whose_work_is_shown_opens_with_it() {
        start(phone(showWork = true))
        (kept + work).forEach(::shown)
    }
}
