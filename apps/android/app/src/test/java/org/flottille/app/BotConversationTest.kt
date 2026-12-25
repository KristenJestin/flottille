package org.flottille.app

import android.os.Build
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.unit.dp
import java.time.Instant
import java.time.ZoneOffset
import kotlin.math.absoluteValue
import kotlinx.coroutines.CompletableDeferred
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.GivenLine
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
import org.robolectric.util.ReflectionHelpers

/**
 * A bot's page on the phone reads as a conversation, as the window's does (#2344). The words are the
 * window's, written here: the core's own tests say when a time stands and what led to a message.
 */
// The legacy graphics, for a long press: see [QuotesTest].
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class BotConversationTest {
    @get:Rule
    val rule = createComposeRule()

    private val menus = RecordedMenus()
    private val now = Instant.parse("2026-12-23T10:00:00Z").toEpochMilli()

    private val given = listOf(
        GivenLine("part", "Its own memory"),
        GivenLine("memory", "Report in three lines", "memo · 2026-12-20"),
        GivenLine("more", "… and 6 more"),
    )

    private fun entries() = listOf(
        Entry(1, "user", "Ship the export", at = 100),
        Entry(2, "thought", "The user wants the export.", work = true, ledTo = 4, at = 110),
        Entry(3, "tool", "run", work = true, ledTo = 4, at = 120),
        Entry(4, "agent", "On it.", at = 130),
        Entry(5, "delivery", "The checks ended.", delivery = "woken by", summary = "checks of #12 ended", work = true, ledTo = 7, at = 140),
        Entry(6, "agent", "Reading the checks.", work = true, ledTo = 7, at = 150),
        Entry(7, "agent", "Merged.", at = 9_000),
        Entry(8, "agent", "Anything else?", at = 9_010),
    )

    private fun phone(entries: List<Entry> = entries(), showWork: Boolean = false, more: Boolean = false): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now)),
                projects = listOf(Project("app", listOf(SessionRow("server", "a1", "Fix the login", "idle", 5)))),
                bots = listOf(Bot("server", "b1", "Ada", colour = "#4f8cf7", showWork = showWork)),
            ),
        )
        phone.pages["b1"] = Conversation(
            "server", "b1", "Ada", "ask", false, child = false, ended = false, more = more,
            entries = entries, children = emptyList(), bot = true, tasksRead = true,
        )
        phone.pages["a1"] = Conversation("server", "a1", "Fix the login", "auto", false, false, false, false, entries, emptyList())
        return phone
    }

    private fun start(phone: FakePhone, agent: String = "b1") {
        rule.setContent {
            CompositionLocalProvider(LocalMenuPresenter provides menus) {
                FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = SessionKey("server", agent))
            }
        }
        rule.waitForIdle()
    }

    /** A long press on the message [seq], as [QuotesTest] plays it. */
    private fun press(seq: Long, text: String) {
        val sdk = Build.VERSION.SDK_INT
        ReflectionHelpers.setStaticField(Build.VERSION::class.java, "SDK_INT", Build.VERSION_CODES.O_MR1)
        try {
            rule.onNode(hasText(text) and hasAnyAncestor(hasTestTag("entry:$seq"))).performTouchInput { longClick(Offset(1f, centerY)) }
            rule.waitForIdle()
        } finally {
            ReflectionHelpers.setStaticField(Build.VERSION::class.java, "SDK_INT", sdk)
        }
    }

    private fun choose(title: String) {
        menus.choose(title)
        rule.waitForIdle()
    }

    private fun shown(tag: String) = rule.onNodeWithTag(tag).assertIsDisplayed()

    private fun hidden(tag: String) = rule.onNodeWithTag(tag).assertDoesNotExist()

    private fun top(tag: String) = rule.onNodeWithTag(tag).getUnclippedBoundsInRoot().top

    @Test
    fun the_phone_says_the_time_above_each_message_a_bot_told() {
        val phone = phone()
        phone.said += mapOf(130L to "Yesterday 18:40", 9_000L to "16:12", 9_010L to "16:13")
        // Long after the one before: the bot's message has its own time, and no other.
        phone.times[130L to 9_000L] = "centred"
        start(phone)
        for ((seq, said) in listOf(4 to "Yesterday 18:40", 7 to "16:12", 8 to "16:13")) {
            val time = rule.onNodeWithTag("told-at:$seq").assertIsDisplayed().assertTextEquals(said).getUnclippedBoundsInRoot()
            val line = rule.onNodeWithTag("line:m:$seq").getUnclippedBoundsInRoot()
            val message = rule.onNodeWithTag("entry:$seq").getUnclippedBoundsInRoot()
            assertTrue("at its left", (time.left - message.left).value.absoluteValue <= 1f)
            assertTrue("nearer to its message", message.top - time.bottom < time.top - line.top)
            assertTrue("above it", time.bottom <= message.top)
        }
        rule.onNodeWithText("centred").assertDoesNotExist()
        // The user's has none, close to the one before.
        hidden("told-at:1")
    }

    @Test
    fun a_time_stands_over_a_message_of_the_user_said_long_after_the_one_before() {
        val phone = phone(entries() + Entry(9, "user", "Thanks.", at = 99_000))
        phone.times[9_010L to 99_000L] = "17:05"
        start(phone)
        val time = rule.onNodeWithText("17:05").assertIsDisplayed().getUnclippedBoundsInRoot()
        assertTrue(top("line:m:8") < time.top && time.bottom <= top("line:m:9"))
        listOf("line:t-m:4", "line:t-m:7", "line:t-m:8").forEach(::hidden)
    }

    @Test
    fun a_session_s_page_has_no_time_between_its_messages() {
        val phone = phone()
        phone.times[130L to 9_000L] = "Yesterday 18:40"
        phone.said[9_000L] = "16:12"
        start(phone, "a1")
        shown("line:m:7")
        rule.onNodeWithText("Yesterday 18:40").assertDoesNotExist()
        rule.onNodeWithText("16:12").assertDoesNotExist()
    }

    @Test
    fun see_its_work_unfolds_what_led_to_a_message_and_folds_it_again() {
        start(phone())
        val led = listOf("line:d:5", "line:m:6")
        (led + "line:s:2").forEach(::hidden)
        press(7, "Merged.")
        assertEquals(listOf("Copy", "Quote", "See its work", "Select all"), menus.titles)
        choose("See its work")
        led.forEach(::shown)
        assertTrue(top("line:m:4") < top("line:d:5") && top("line:m:6") < top("line:m:7"))
        // That stretch alone.
        hidden("line:s:2")

        press(7, "Merged.")
        choose("Hide its work")
        led.forEach(::hidden)
        shown("line:m:7")
    }

    @Test
    fun a_message_that_no_work_led_to_offers_none() {
        start(phone())
        press(8, "Anything else?")
        assertEquals(listOf("Copy", "Quote", "Select all"), menus.titles)
    }

    @Test
    fun with_show_its_work_on_no_message_offers_it() {
        start(phone(showWork = true))
        shown("line:m:6")
        press(7, "Merged.")
        assertEquals(listOf("Copy", "Quote", "Select all"), menus.titles)
    }

    @Test
    fun work_that_starts_out_of_sight_is_gone_to_once_unfolded() {
        val work = (10L..80L).map { Entry(it, "agent", "Work $it.", work = true, ledTo = 81) }
        // A message higher than the page: what it follows is above the top.
        val told = (1..60).joinToString("\n\n") { "Part $it." } + "\n\nMerged."
        start(phone(listOf(Entry(1, "user", "Ship the export")) + work + Entry(81, "agent", told)))
        hidden("line:m:1")
        press(81, "Merged.")
        choose("See its work")
        shown("line:m:10")
    }

    @Test
    fun the_composer_of_a_bot_says_its_name() {
        start(phone())
        rule.onNodeWithText("Write to Ada…").assertIsDisplayed()
        rule.onNodeWithText("Write to the agent").assertDoesNotExist()
    }

    @Test
    fun the_composer_of_a_session_says_the_agent() {
        start(phone(), "a1")
        rule.onNodeWithText("Write to the agent").assertIsDisplayed()
    }

    /** The memory's line, which says [said], unfolds to the list. */
    private fun reads(said: String) {
        rule.onNodeWithText(said).assertIsDisplayed()
        rule.onNodeWithTag("delivery:1").performClick()
        rule.waitForIdle()
        val body = hasAnyAncestor(hasTestTag("delivery-body:1"))
        rule.onNode(hasText("Its own memory") and body).assertIsDisplayed()
        rule.onNode(hasText("Report in three lines", substring = true) and body).assertTextContains("memo · 2026-12-20", substring = true)
        rule.onNode(hasText("… and 6 more") and body).assertIsDisplayed()
        rule.onNodeWithText("flottille_memory", substring = true).assertDoesNotExist()
    }

    private fun memory(said: String, work: Boolean) =
        listOf(Entry(1, "delivery", "as text", delivery = "memory", summary = said, work = work, given = given), Entry(2, "agent", "Hello."))

    @Test
    fun the_memory_a_bot_was_given_unfolds_to_a_list() {
        start(phone(memory("Its memory, as it was given", work = true), showWork = true))
        reads("Its memory, as it was given")
    }

    @Test
    fun the_memory_a_session_was_given_unfolds_to_a_list() {
        start(phone(memory("Memory: 1 line", work = false)), "a1")
        reads("Memory: 1 line")
    }

    /** A long page of messages, and the one before it. */
    private fun long(): FakePhone {
        fun told(from: Long, to: Long) = (from..to).map { Entry(it, "agent", "Told $it.") }
        val phone = phone(told(100, 160), more = true)
        phone.earlier["b1"] = phone.pages.getValue("b1").copy(entries = told(1, 160))
        return phone
    }

    private fun scrollUp() {
        rule.onNodeWithTag("conversation").performTouchInput { swipeDown() }
        rule.waitForIdle()
    }

    @Test
    fun earlier_messages_come_by_themselves_near_the_top() {
        val phone = long()
        phone.holding = CompletableDeferred()
        start(phone)
        assertEquals("nothing is asked at its end", 0, phone.olders.size)
        // To its very top, where it says they come.
        repeat(6) { scrollUp() }
        assertEquals(listOf("server" to "b1"), phone.olders)
        shown("earlier-loading")
        val reading = top("line:m:102")

        phone.holding!!.complete(Unit)
        rule.waitForIdle()
        // What the user reads stays where it is, and none more is asked.
        assertTrue("$reading, then ${top("line:m:102")}", (top("line:m:102") - reading).value.absoluteValue <= 1f)
        assertEquals(1, phone.olders.size)
        // A short, slow drag: what is just above comes in sight.
        rule.onNodeWithTag("conversation").performTouchInput { swipeDown(startY = 200f, endY = 500f, durationMillis = 1_000) }
        rule.waitForIdle()
        shown("line:m:99")
    }

    @Test
    fun earlier_messages_that_did_not_come_leave_the_quiet_button() {
        val phone = long()
        phone.refusals["older"] = "server is offline"
        start(phone)
        repeat(6) { scrollUp() }
        assertEquals("it does not ask again by itself", 1, phone.olders.size)
        val button = rule.onNodeWithTag("earlier").assertIsDisplayed().getUnclippedBoundsInRoot()
        assertTrue("as wide as its words", button.right - button.left < 200.dp)

        phone.refusals.clear()
        rule.onNodeWithTag("earlier").performClick()
        rule.waitForIdle()
        assertEquals(2, phone.olders.size)
        // A short, slow drag: what is just above comes in sight.
        rule.onNodeWithTag("conversation").performTouchInput { swipeDown(startY = 200f, endY = 500f, durationMillis = 1_000) }
        rule.waitForIdle()
        shown("line:m:99")
    }
}
