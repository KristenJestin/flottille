package org.flottille.app

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.app.ui.Palette
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.Listen
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * What a bot listens to, in its rail on the phone (#2550, `docs/bots.md`, "What it listens to"), its
 * words the core's own. One test for each scenario of the issue.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class BotListensTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-27T14:00:00Z").toEpochMilli()

    private fun event(name: String, minutes: Long, value: String? = null, held: String? = null, count: Int = 1, machine: String? = null) =
        JSONObject().put("name", name).put("data", "").put("at", now - minutes * 60_000).put("count", count)
            .put("value", value ?: JSONObject.NULL).put("held", held ?: JSONObject.NULL).put("machine", machine ?: JSONObject.NULL)

    private fun listen(
        id: Long,
        title: String,
        program: String,
        event: String? = null,
        condition: Pair<String, String>? = null,
        note: String = "",
        paused: Boolean = false,
        last: List<JSONObject> = emptyList(),
        more: JSONObject.() -> Unit = {},
    ): Listen {
        val said = JSONObject().put("id", id).put("title", title).put("program", program).put("note", note).put("paused", paused)
            .put("last", JSONArray(last))
        if (event != null) said.put("events", JSONArray(listOf(event)))
        if (condition != null) said.put("condition", JSONObject().put("field", condition.first)).put("only_when", condition.second)
        return Listen(id, title, paused, said.apply(more).toString())
    }

    private val practice = listen(
        1, "Practice under 60", "app.timer", "Finished", "score" to "score < 60", "Read the mistakes with `timer show`.",
        last = listOf(event("Finished", 120, "51"), event("Finished", 1_500, "78", held = "condition"), event("Finished", 1_600, "44", machine = "laptop")),
    )
    private val backup = listen(2, "Backup failed", "app.backup", "Failed")
    private val prints = listen(3, "Every print", "app.printer", last = listOf(event("Progress", 5, held = "too_many", count = 41))) {
        put("too_many", JSONObject().put("held_back", 41).put("since", now - 30 * 60_000).put("woken", 6))
        put("lost", JSONObject().put("count", 9).put("since", now - 10 * 60_000))
    }
    private val photos = listen(4, "New photos", "app.photos", "Imported", paused = true, last = listOf(event("Imported", 4_400)))

    private fun phone(listens: List<Listen>, role: String = "controller", deaf: String? = null): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = role,
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now)),
                bots = listOf(Bot("server", "b1", "Ada", colour = "#4f8cf7", state = "at_rest", default = true)),
            ),
        )
        phone.pages["b1"] = Conversation(
            "server", "b1", "Ada", "ask", false, child = false, ended = false, more = false,
            entries = listOf(Entry(1, "user", "Tell yourself when I finish a practice"), Entry(2, "agent", "Done.")),
            children = emptyList(), bot = true, tasksRead = true, listens = listens, deaf = deaf,
        )
        return phone
    }

    /** The rail of Ada, open. */
    private fun rail(phone: FakePhone): FakePhone {
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = SessionKey("server", "b1"))
        }
        rule.waitForIdle()
        tap("open-rail")
        return phone
    }

    private fun tap(tag: String) {
        rule.onNodeWithTag(tag).performClick()
        rule.waitForIdle()
    }

    private fun says(tag: String, text: String) = rule.onNodeWithTag(tag, useUnmergedTree = true).assertTextContains(text)

    private fun tagged(id: Int, tag: String) =
        rule.onNode(hasText(tag) and hasAnyAncestor(hasTestTag("listen-tag:$id")), useUnmergedTree = true).assertExists()

    /** What a screen reader says of the first one's Pause or Resume. */
    private fun state(said: String) =
        assertEquals(said, rule.onNodeWithTag("listen-pause:1").fetchSemanticsNode().config.getOrNull(SemanticsProperties.StateDescription))

    private fun relisten(phone: FakePhone, listens: List<Listen>) {
        rule.runOnIdle { phone.state.value = phone.state.value.let { it.copy(conversation = it.conversation!!.copy(listens = listens)) } }
        rule.waitForIdle()
    }

    @Test
    fun the_phone_lists_what_a_bot_listens_to_each_one_folded() {
        rail(phone(listOf(practice, backup, prints, photos), deaf = "server hears no program itself."))
        // Beside Tasks and Agents, under them, open, with its count.
        rule.onNodeWithText("LISTENS TO", useUnmergedTree = true).assertIsDisplayed()
        says("rail-listens-count", "4")
        assertTrue(rule.onNodeWithTag("rail-agents").getBoundsInRoot().top < rule.onNodeWithTag("rail-listens").getBoundsInRoot().top)
        // Each one folded, its title and its last sign on its row, in the order it was made.
        rule.onNodeWithText("Practice under 60", useUnmergedTree = true).assertIsDisplayed()
        says("listen-sign:1", "2 h ago")
        says("listen-sign:2", "Nothing heard yet")
        tagged(3, "Too many")
        says("listen-sign:3", "5 min ago")
        tagged(4, "Paused")
        rule.onNodeWithTag("listen-sign:4", useUnmergedTree = true).assertDoesNotExist()
        val tops = (1..4).map { rule.onNodeWithTag("listen-line:$it").getBoundsInRoot().top.value }
        assertEquals(tops.sorted(), tops)
        (1..4).forEach { rule.onNodeWithTag("listen-body:$it").assertDoesNotExist() }
        says("listens-deaf", "server hears no program itself.")

        // Unfolded: what it listens to and its condition, the bot's note, its last events.
        tap("listen-line:1")
        says("listen-what:1", "app.timer · Finished")
        says("listen-when:1", "only when score < 60")
        says("listen-note:1", "Read the mistakes with timer show.")
        val heard = rule.onAllNodesWithTag("listen-heard:1")
        heard[0].assertTextContains("score 51").assertTextContains("2 h ago")
        heard[1].assertTextContains("score 78, held back").assertTextContains("yesterday")
        heard[2].assertTextContains("on laptop · yesterday")
        rule.onNodeWithTag("listen-remove:1").assertContentDescriptionEquals("Remove Practice under 60")
        tap("listen-line:1")
        rule.onNodeWithTag("listen-body:1").assertDoesNotExist()

        // What the limit held back, and what was lost.
        tap("listen-line:3")
        says("listen-what:3", "app.printer · all its events")
        says("listen-flood:3", "41 held back in an hour: Ada was woken 6 times.")
        says("listen-lost:3", "9 more were lost since 1:50 PM: too many at once, or not readable.")
        rule.onNodeWithTag("listen-when:3", useUnmergedTree = true).assertDoesNotExist()
        rule.onNodeWithTag("listen-note:3", useUnmergedTree = true).assertDoesNotExist()
    }

    @Test
    fun the_phone_pauses_and_removes_what_a_bot_listens_to() {
        val phone = rail(phone(listOf(practice)))
        tap("listen-line:1")
        rule.onNodeWithTag("listen-pause:1").performScrollTo()
        tap("listen-pause:1")
        assertEquals(listOf("server:1" to true), phone.listenPauses)
        tagged(1, "Paused")
        // The row and the button say it, to a screen reader too: no toast does.
        rule.onNodeWithTag("toast").assertDoesNotExist()
        state("Paused")
        rule.onNodeWithTag("listen-pause:1").assertContentDescriptionEquals("Resume Practice under 60")
        tap("listen-pause:1")
        assertEquals("server:1" to false, phone.listenPauses.last())
        rule.onNodeWithTag("toast").assertDoesNotExist()
        state("Listening")
        says("listen-sign:1", "2 h ago")

        // Refused, it is said, and the row stays as it was.
        phone.refusals["pauseListen"] = "server is not reachable"
        tap("listen-pause:1")
        rule.assertToast("Not paused: server is not reachable", Palette.Light, failed = true)
        state("Listening")

        // Remove asks first, and Cancel removes nothing.
        rule.onNodeWithTag("listen-remove:1").performScrollTo()
        tap("listen-remove:1")
        rule.onNodeWithText("Stop listening?").assertIsDisplayed()
        rule.onNodeWithText("Ada is no longer woken by “Practice under 60”. It can listen to it again if you ask.").assertIsDisplayed()
        rule.onNodeWithText("Cancel").performClick()
        rule.waitForIdle()
        rule.onNodeWithText("Stop listening?").assertDoesNotExist()
        assertTrue(phone.listensRemoved.isEmpty())

        // Refused, it is said, and it stays.
        phone.refusals["removeListen"] = "server is not reachable"
        tap("listen-remove:1")
        tap("confirm")
        rule.onNodeWithText("Not removed: server is not reachable", useUnmergedTree = true).assertExists()
        rule.assertToast("Not removed: server is not reachable", Palette.Light, failed = true)
        rule.onNodeWithTag("listen-line:1").assertExists()

        // Removed, the last one takes the part with it.
        phone.refusals.clear()
        tap("listen-remove:1")
        tap("confirm")
        assertEquals(listOf("server:1"), phone.listensRemoved)
        rule.assertToast("Removed", Palette.Light, failed = false)
        rule.onNodeWithTag("listen-line:1").assertDoesNotExist()
        rule.onNodeWithTag("rail-listens").assertDoesNotExist()
        rule.onNodeWithTag("bot-rail-sheet").assertIsDisplayed()
    }

    @Test
    fun a_daemon_of_before_shows_no_such_part() {
        rail(phone(emptyList()))
        rule.onNodeWithTag("rail-tasks").assertIsDisplayed()
        rule.onNodeWithTag("rail-agents").assertIsDisplayed()
        rule.onNodeWithTag("rail-listens").assertDoesNotExist()
        rule.onNodeWithTag("rail-listens-body").assertDoesNotExist()
    }

    @Test
    fun what_it_hears_and_what_it_starts_to_listen_to_show_while_the_rail_is_open() {
        val phone = rail(phone(emptyList()))
        // The first subscription brings the part, unfolding a little each frame.
        rule.mainClock.autoAdvance = false
        phone.state.value = phone.state.value.let { it.copy(conversation = it.conversation!!.copy(listens = listOf(backup))) }
        val heights = List(40) {
            rule.mainClock.advanceTimeByFrame()
            val body = rule.onAllNodesWithTag("rail-listens-body").fetchSemanticsNodes().singleOrNull()
            body?.size?.height ?: 0
        }
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        assertTrue("$heights", heights.distinct().size > 4)
        tap("listen-line:2")
        rule.onNodeWithText("Nothing yet", useUnmergedTree = true).assertIsDisplayed()

        // Two events, the last one held back by the condition: over the one before.
        fun heard(last: List<JSONObject>) = listen(2, "Backup failed", "app.backup", "Failed", "size" to "size > 5", last = last)
        val first = event("Failed", 3, "9")
        relisten(phone, listOf(heard(listOf(first))))
        relisten(phone, listOf(heard(listOf(event("Failed", 0, "2", held = "condition"), first))))
        says("listen-sign:2", "Now, held back by its condition")
        rule.onNodeWithText("Nothing yet", useUnmergedTree = true).assertDoesNotExist()
        val rows = rule.onAllNodesWithTag("listen-heard:2")
        rows[0].assertTextContains("size 2, held back").assertTextContains("now")
        rows[1].assertTextContains("size 9").assertTextContains("3 min ago")
    }

    @Test
    fun a_viewer_reads_what_a_bot_listens_to_and_changes_nothing() {
        rail(phone(listOf(practice), role = "viewer"))
        tap("listen-line:1")
        rule.onNodeWithTag("listen-what:1", useUnmergedTree = true).assertExists()
        rule.onNodeWithTag("listen-pause:1").assertDoesNotExist()
        rule.onNodeWithTag("listen-remove:1").assertDoesNotExist()
    }

    @Test
    @Config(fontScale = 2f)
    fun with_the_largest_text_every_word_of_a_subscription_is_reached() {
        rail(phone(listOf(practice, prints)))
        rule.onNodeWithTag("listen-line:1").performScrollTo()
        tap("listen-line:1")
        rule.onAllNodesWithTag("listen-heard:1")[2].performScrollTo().assertIsDisplayed()
        rule.onNodeWithTag("listen-remove:1").performScrollTo().assertIsDisplayed()
        val body = rule.onNodeWithTag("listen-body:1").getBoundsInRoot()
        val remove = rule.onNodeWithTag("listen-remove:1").getBoundsInRoot()
        assertTrue("$remove in $body", remove.right <= body.right)
    }
}
