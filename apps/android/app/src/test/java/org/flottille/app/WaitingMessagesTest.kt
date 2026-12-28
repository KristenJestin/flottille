package org.flottille.app

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.app.ui.Palette
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.DocumentAside
import org.flottille.core.Entry
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.MessageTakenBack
import org.flottille.core.PhoneView
import org.flottille.core.Picture
import org.flottille.core.Project
import org.flottille.core.Quote
import org.flottille.core.SessionRow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * A message to a session or a bot of a machine that is off (#2585, `docs/remote.md`, "The Android
 * app"): it waits on its page, says so in the window's words, and is taken back from there.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class WaitingMessagesTest {
    @get:Rule
    val rule = createComposeRule()

    private val since = Instant.parse("2026-12-28T22:14:00Z").toEpochMilli()
    private val on = listOf(Machine("server", MachineState.Online, since))
    private val off = listOf(Machine("server", MachineState.Offline, since))
    private val pictures = FakePictures()
    private lateinit var context: android.content.Context

    /** A picture of one pixel. */
    private val PNG = java.util.Base64.getDecoder().decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==")

    private fun page(vararg entries: Entry, agent: String = "a1") = Conversation(
        "server", agent, if (agent == "b1") "Ada" else "Fix the login", "ask", working = false, child = false, ended = false, more = false,
        entries = entries.toList(), children = emptyList(), bot = agent == "b1", tasksRead = true,
    )

    private val said = arrayOf(Entry(1, "user", "Fix the login"), Entry(2, "agent", "On it."))

    private fun start(agent: String, role: String = "controller", machines: List<Machine> = on, page: Conversation = page(*said, agent = agent)): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = role,
                name = "pixel",
                machines = machines,
                bots = if (agent == "b1") listOf(Bot("server", "b1", "Ada", default = true)) else emptyList(),
                projects = listOf(Project("app", listOf(SessionRow("server", "a1", "Fix the login", "idle", 5)))),
            ),
        )
        phone.pages[agent] = page
        rule.setContent {
            context = androidx.compose.ui.platform.LocalContext.current
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { since }, pictures = pictures, open = SessionKey("server", agent))
        }
        rule.waitForIdle()
        return phone
    }

    private fun turn(phone: FakePhone, machines: List<Machine>) {
        phone.state.value = phone.state.value.copy(machines = machines)
        rule.waitForIdle()
    }

    private fun send(text: String) {
        rule.onNodeWithTag("composer").performTextInput(text)
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
    }

    private fun typed() = rule.onNodeWithTag("composer").fetchSemanticsNode().config[SemanticsProperties.EditableText].text

    private fun waiting(id: Int, words: String) = rule.onNode(hasText(words) and hasAnyAncestor(hasTestTag("waiting:$id")))

    private fun top(tag: String) = rule.onNodeWithTag(tag).fetchSemanticsNode().boundsInRoot.top

    @Test
    fun a_message_to_a_machine_that_is_off_waits_and_is_read_once_it_is_back() {
        val phone = start("a1")
        turn(phone, off)
        send("Ship it.")
        send("Then sleep.")

        assertEquals(listOf("Ship it.", "Then sleep."), phone.sent.map { it.text })
        for ((id, words) in listOf(1 to "Ship it.", 2 to "Then sleep.")) {
            waiting(id, words).assertIsDisplayed()
            waiting(id, "Queued · server is offline since 22:14").assertIsDisplayed()
        }
        assertTrue(top("waiting:1") < top("waiting:2"))
        // The last one sent is in sight, however many wait.
        send("Good night.")
        send("Really.")
        waiting(4, "Really.").assertIsDisplayed()
        assertEquals("", typed())

        // Back, it is on its way, and taken back no more; then its machine has it.
        phone.state.value = phone.state.value.copy(messages = phone.state.value.messages.take(1))
        turn(phone, on)
        waiting(1, "Sending…").assertIsDisplayed()
        rule.onNodeWithTag("waiting-cancel:1").assertDoesNotExist()
        phone.state.value = phone.state.value.copy(messages = emptyList())
        rule.waitForIdle()
        rule.onNodeWithTag("waiting:1").assertDoesNotExist()
        rule.onNodeWithTag("sending:0").assertDoesNotExist()
    }

    @Test
    fun a_message_that_waits_is_taken_back() {
        val phone = start("a1", machines = off)
        send("Ship it.")
        send("Then sleep.")

        rule.onNodeWithTag("waiting-cancel:1").assertHasClickAction().performClick()
        rule.waitForIdle()
        assertEquals(listOf(1L), phone.takenBack)
        rule.onNodeWithTag("waiting:1").assertDoesNotExist()
        waiting(2, "Then sleep.").assertIsDisplayed()

        // Edit puts it in the composer, before what is typed there.
        rule.onNodeWithTag("composer").performTextInput("And rest.")
        rule.onNodeWithTag("waiting-edit:2").performClick()
        rule.waitForIdle()
        assertEquals(listOf(1L, 2L), phone.takenBack)
        rule.onNodeWithTag("composer").assertTextContains("Then sleep.\nAnd rest.")
        rule.onNodeWithTag("waiting:2").assertDoesNotExist()
    }

    @Test
    fun a_message_edited_leaves_once_what_is_quoted_in_the_composer() {
        val phone = start("a1", machines = off)
        send("Ship it.")
        // A passage quoted from the conversation, and what is typed with it.
        returned(phone, "Not now\n[Quote 1] done already", Quote("Run the migration first", "", "a1", 4))
        rule.onNodeWithTag("composer").performTextReplacement("Wait")
        rule.waitForIdle()

        rule.onNodeWithTag("waiting-edit:1").performClick()
        rule.waitForIdle()
        assertEquals("Ship it.\nWait", typed())
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
        assertEquals("Ship it.\nWait\n[Quote 1] done already", phone.sent.last().text)
        assertEquals(1, phone.sent.last().quotes.size)
    }

    /** A message that waits is edited: the composer has its quote. */
    private fun returned(phone: FakePhone, text: String, quote: Quote) {
        kotlinx.coroutines.runBlocking { phone.send("server", "a1", text, emptyList(), listOf(quote)) }
        rule.waitForIdle()
        rule.onNodeWithTag("waiting-edit:2").performClick()
        rule.waitForIdle()
    }

    @Test
    fun a_message_that_may_still_be_sent_is_not_said_taken_back() {
        val phone = start("a1", machines = off)
        send("Ship it.")
        val why = "Not taken back: laptop keeps it too and is off, so it may still be sent"
        phone.refusals["takeMessageBack"] = why

        rule.onNodeWithTag("waiting-edit:1").performClick()
        rule.waitForIdle()

        rule.assertToast(why, Palette.Light, failed = true)
        waiting(1, "Ship it.").assertIsDisplayed()
        rule.onNodeWithTag("waiting-edit:1").assertIsEnabled()
        assertEquals("", typed())
    }

    @Test
    fun a_message_taken_back_has_its_quotes_where_they_were() {
        val quotes = listOf(Quote("Run the migration first", "", "a1", 4), Quote("Then the tests", "", "", 0))
        val written = "Not now\n[Quote 1] done\n[Quote 2]"
        assertEquals("Not now" to listOf(quotes[0] to "done", quotes[1] to ""), typedOf(MessageTakenBack(written, quotes)))
        // A marker typed by hand is the words it was.
        assertEquals("[Quote 1] is wrong", typedOf(MessageTakenBack(typed("[Quote 1] is wrong"))).first)
    }

    @Test
    fun a_message_edited_as_its_page_is_left_loses_nothing() {
        val phone = start("a1", machines = off)
        val quotes = listOf(Quote("Run the migration first", "", "a1", 4))
        kotlinx.coroutines.runBlocking { phone.send("server", "a1", "Not now\n[Quote 1] done already", listOf(Picture("image/png", PNG)), quotes) }
        rule.waitForIdle()
        phone.takingBack = kotlinx.coroutines.CompletableDeferred()
        rule.onNodeWithTag("waiting-edit:1").performClick()
        rule.onNodeWithTag("page-back").performClick()
        rule.waitForIdle()
        phone.takingBack!!.complete(Unit)
        rule.waitForIdle()
        // The app gone now, all its words are in the draft.
        assertEquals("Not now\n[Quote 1] done already (whole)", Drafts(context)[Drafts.message(SessionKey("server", "a1"))])

        rule.onNodeWithTag("tab:sessions").performClick()
        rule.onNodeWithTag("session:server:a1").performClick()
        rule.waitForIdle()
        assertEquals("Not now", typed())
        rule.onNodeWithText("done already").assertIsDisplayed()
        rule.onNodeWithTag("attachments").assertIsDisplayed()
        assertEquals("Not now\n\n> Run the migration first\n\ndone already", Drafts(context)[Drafts.message(SessionKey("server", "a1"))])
    }

    @Test
    fun a_message_with_a_small_picture_waits_with_it_and_a_large_one_stays_in_the_composer() {
        val phone = start("a1", machines = off)
        pictures.gallery = listOf(Picture("image/png", PNG))
        rule.onNodeWithContentDescription("Gallery").performClick()
        rule.waitForIdle()
        send("Look at this")
        waiting(1, "Look at this").assertIsDisplayed()
        rule.onNodeWithTag("waiting-picture:1:0", useUnmergedTree = true).assertIsDisplayed()

        pictures.gallery = listOf(Picture("image/png", ByteArray(2_000_000)))
        rule.onNodeWithContentDescription("Gallery").performClick()
        rule.waitForIdle()
        send("And this")
        assertEquals(1, phone.state.value.messages.size)
        rule.assertToast("server is offline since 22:14", Palette.Light, failed = true)
        assertEquals("And this", typed())
        rule.onNodeWithTag("attachments").assertIsDisplayed()
    }

    @Test
    fun a_message_its_machine_does_not_take_for_now_says_why_and_is_taken_back() {
        val phone = start("a1", machines = off)
        send("/review")
        turn(phone, on)
        val held = phone.state.value.messages.map { it.copy(why = "server: app has 8 agents already") }
        phone.state.value = phone.state.value.copy(messages = held)
        rule.waitForIdle()
        waiting(1, "Queued · server: app has 8 agents already").assertIsDisplayed()
        rule.onNodeWithTag("waiting-edit:1").assertIsDisplayed()
        rule.onNodeWithTag("waiting-cancel:1").performClick()
        rule.waitForIdle()
        assertEquals(listOf(1L), phone.takenBack)
    }

    @Test
    fun a_message_that_may_have_been_read_is_not_said_unsent() {
        val phone = start("a1", machines = off)
        phone.state.value = phone.state.value.copy(
            asides = listOf(DocumentAside(1, "Fix the login", "This session is no longer there. It may have been read all the same.", "Ship it.", message = true, unsure = true)),
        )
        rule.waitForIdle()
        rule.onNodeWithText("Your message may have been read").assertIsDisplayed()
        rule.onNodeWithText("Your message was not sent").assertDoesNotExist()
    }

    @Test
    fun a_page_opened_while_its_machine_is_off_is_written_in() {
        val phone = start("a1", machines = off, page = page().copy(mode = ""))
        rule.onNodeWithTag("mode").assertDoesNotExist()
        rule.onNodeWithTag("page-off").assertTextEquals("server is offline since 22:14: its messages are read once it is back.")
        send("Ship it.")
        waiting(1, "Ship it.").assertIsDisplayed()

        phone.pages["a1"] = page(*said)
        turn(phone, on)
        rule.onNodeWithTag("page-off").assertDoesNotExist()
        rule.onNodeWithText("On it.").assertIsDisplayed()
    }

    @Test
    fun a_message_that_waited_for_a_bot_reads_as_sent_until_its_conversation_shows_it() {
        val phone = start("b1", machines = off)
        send("Ship it.")
        waiting(1, "Queued · server is offline since 22:14").assertIsDisplayed()
        rule.onNodeWithTag("sending:0").assertDoesNotExist()

        turn(phone, on)
        phone.state.value = phone.state.value.copy(messages = emptyList())
        rule.waitForIdle()
        rule.onNode(hasText("Ship it.") and hasAnyAncestor(hasTestTag("sending:0"))).assertIsDisplayed()
        phone.state.value = phone.state.value.copy(conversation = page(*said, Entry(3, "user", "Ship it."), agent = "b1"))
        rule.waitForIdle()
        rule.onNodeWithTag("sending:0").assertDoesNotExist()
    }

    @Test
    fun a_message_shown_before_it_is_said_taken_does_not_stay_as_being_sent() {
        val phone = start("b1", machines = off)
        send("Ship it.")
        turn(phone, on)
        phone.state.value = phone.state.value.copy(conversation = page(*said, Entry(3, "user", "Ship it."), agent = "b1"))
        rule.waitForIdle()
        phone.state.value = phone.state.value.copy(messages = emptyList())
        rule.waitForIdle()
        rule.onNodeWithTag("waiting:1").assertDoesNotExist()
        rule.onNodeWithTag("sending:0").assertDoesNotExist()
    }

    @Test
    fun a_message_no_machine_took_is_said_with_its_words() {
        val phone = start("b1", machines = off)
        send("Ship it.")
        phone.state.value = phone.state.value.copy(
            messages = emptyList(),
            asides = listOf(DocumentAside(1, "Ada", "This bot was removed.", "Ship it.", message = true)),
        )
        rule.waitForIdle()

        rule.onNodeWithText("Your message was not sent").assertIsDisplayed()
        rule.onNodeWithTag("aside-why").assertTextEquals("What you wrote to “Ada”. This bot was removed.")
        rule.onNodeWithTag("aside-words").assertTextEquals("Ship it.")
        rule.onNodeWithTag("sending:0").assertDoesNotExist()
    }
}
