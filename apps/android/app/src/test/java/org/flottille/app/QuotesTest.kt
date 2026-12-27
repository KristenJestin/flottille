package org.flottille.app

import android.os.Build
import android.view.View
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasAnyDescendant
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isSelected
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.pressKey
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.app.ui.Palette
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Part
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.Quote
import org.flottille.core.SessionRow
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.util.ReflectionHelpers

/** The selection menus the page shows, recorded in place of the system's floating toolbar. */
class RecordedMenus : MenuPresenter {
    var shown: List<MenuEntry>? = null

    override fun show(view: View, rect: Rect, entries: List<MenuEntry>, onHidden: () -> Unit): () -> Unit {
        shown = entries
        return {
            if (shown === entries) shown = null
            onHidden()
        }
    }

    val titles: List<String> get() = shown?.map { it.title }.orEmpty()

    fun choose(title: String) = (shown ?: error("no menu is shown")).single { it.title == title }.action()
}

/**
 * Quoting a passage of a message on the phone and answering it in the composer (#1988), as the
 * window does (#1933, #2122): a message is a real selection whose menu offers Copy, Quote and Select
 * all, a Quote is a chip `Quote 1` in the composer's field with the keyboard open right after it,
 * what is typed there is its answer, and the core is asked to send each quote with its answer and
 * where it was written. One test for each scenario of the issues, named after it.
 */
// The legacy graphics, as the session page's tests: native ones break the platform's magnifier the
// selection shows. Each glyph is one pixel wide there, so a long press at x = 1 is on the first word.
@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-night-xhdpi", application = android.app.Application::class)
class QuotesTest {
    @get:Rule
    val rule = createComposeRule()

    private val menus = RecordedMenus()
    private lateinit var context: android.content.Context

    private fun phone(role: String = "controller", entries: List<Entry> = messages()): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = role,
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, Instant.parse("2026-11-21T22:14:00Z").toEpochMilli())),
                projects = listOf(Project("app", listOf(SessionRow("server", "a1", "Fix the login", "idle", 5)))),
            ),
        )
        phone.pages["a1"] = Conversation("server", "a1", "Fix the login", "auto", false, false, false, false, entries, emptyList())
        return phone
    }

    private fun messages() = listOf(
        Entry(1, "user", "Fix the login"),
        Entry(2, "agent", "Migrations"),
        Entry(3, "agent", "Tests"),
    )

    private fun start(phone: FakePhone) {
        rule.setContent {
            context = androidx.compose.ui.platform.LocalContext.current
            CompositionLocalProvider(LocalMenuPresenter provides menus) {
                FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, pictures = FakePictures(), shared = emptyList())
            }
        }
        rule.onNodeWithTag("tab:sessions").performClick()
        rule.onNodeWithTag("session:server:a1").performClick()
        rule.waitForIdle()
    }

    /** The words [text] of the message [seq]. */
    private fun words(seq: Long, text: String): SemanticsNodeInteraction =
        rule.onNode(hasText(text) and hasAnyAncestor(hasTestTag("entry:$seq")))

    /**
     * A long press on the first word of [text], in the message [seq]: it selects that word. Compose
     * shows the platform's magnifier during it from Android 9 on, which Robolectric cannot draw: the
     * press is played as on Android 8.1, where the selection is the same without a magnifier.
     */
    private fun select(seq: Long, text: String) {
        val sdk = Build.VERSION.SDK_INT
        ReflectionHelpers.setStaticField(Build.VERSION::class.java, "SDK_INT", Build.VERSION_CODES.O_MR1)
        try {
            words(seq, text).performTouchInput { longClick(Offset(1f, centerY)) }
            rule.waitForIdle()
        } finally {
            ReflectionHelpers.setStaticField(Build.VERSION::class.java, "SDK_INT", sdk)
        }
    }

    /** Selects the first word of [text] in the message [seq], and quotes it. */
    private fun quote(seq: Long, text: String) {
        select(seq, text)
        menus.choose(QUOTE)
        rule.waitForIdle()
    }

    /** Types [words] right after the chip [id], where its answer goes. */
    private fun answer(id: Int, words: String) {
        rule.onNodeWithTag("quote:$id:answer").performTextInput(words)
        rule.waitForIdle()
    }

    private fun send() {
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
    }

    @Test
    fun a_passage_selected_in_an_agent_message_is_quoted_from_the_selection_menu() {
        val phone = phone(entries = listOf(Entry(1, "user", "Fix the login"), Entry(2, "agent", "Migrations first, then the tests.")))
        start(phone)

        select(2, "Migrations first, then the tests.")
        assertEquals(listOf(COPY, QUOTE, SELECT_ALL), menus.titles)
        menus.choose(QUOTE)
        rule.waitForIdle()

        // A chip in the composer's field, with the passage's first words: the word the long
        // press selected.
        rule.onNode(hasTestTag("quote:0") and hasAnyAncestor(hasTestTag("composer-field"))).assertExists()
        rule.onNode(hasText("Quote 1") and hasAnyAncestor(hasTestTag("quote:0"))).assertExists()
        rule.onNode(hasText("«Migrations»") and hasAnyAncestor(hasTestTag("quote:0"))).assertExists()
        // Nothing is sent before Send.
        assertEquals(0, phone.sent.size)
    }

    @Test
    fun quote_puts_the_keyboard_right_after_its_chip_and_what_is_typed_is_its_answer() {
        val phone = phone()
        start(phone)

        quote(2, "Migrations")
        rule.onNodeWithTag("quote:0:answer").assertIsFocused()
        rule.onNodeWithTag("quote:0:answer").performTextInput("done")
        rule.waitForIdle()
        send()
        val sent = phone.sent.single()
        assertEquals("[Quote 1] done", sent.text)
        assertEquals(listOf(Quote("Migrations", "", "a1", 2)), sent.quotes)
    }

    @Test
    fun two_quotes_are_numbered_in_the_field() {
        start(phone())

        quote(2, "Migrations")
        quote(3, "Tests")
        rule.onNode(hasText("Quote 1") and hasAnyAncestor(hasTestTag("quote:0"))).assertExists()
        rule.onNode(hasText("Quote 2") and hasAnyAncestor(hasTestTag("quote:1"))).assertExists()
        rule.onNodeWithTag("quote:1:answer").assertIsFocused()
    }

    @Test
    fun two_quotes_with_answers_and_a_text_are_sent_in_order_with_the_text() {
        val phone = phone()
        start(phone)

        quote(2, "Migrations")
        // The user's own message is quoted as the agent's is.
        quote(1, "Fix the login")
        answer(0, "done")
        answer(1, "still broken")
        rule.onNodeWithTag("composer").performTextInput("and ship it")
        send()

        assertEquals(1, phone.sent.size)
        // What was written, in its order: the words, then each chip's marker with what follows it.
        assertEquals("and ship it\n[Quote 1] done\n[Quote 2] still broken", phone.sent[0].text)
        assertEquals(
            listOf(Quote("Migrations", "", "a1", 2), Quote("Fix", "", "a1", 1)),
            phone.sent[0].quotes,
        )
        // The composer is empty again: the chips folded away.
        rule.onNodeWithTag("quote:0").assertDoesNotExist()
        rule.onNodeWithTag("quote:1").assertDoesNotExist()
    }

    @Test
    fun a_passage_a_bot_told_is_quoted_and_sent_to_the_bot() {
        // A bot's page, open at start as the default one: what it told is its message (#2108).
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, Instant.parse("2026-12-21T09:00:00Z").toEpochMilli())),
                bots = listOf(Bot("server", "b1", "Ada", colour = "#4f8cf7", default = true)),
            ),
        )
        phone.pages["b1"] = Conversation(
            "server", "b1", "Ada", "ask", false, child = false, ended = false, more = false,
            entries = listOf(Entry(1, "user", "Where is the export"), Entry(2, "agent", "Merged this morning.")),
            children = emptyList(), bot = true,
        )
        rule.setContent {
            context = androidx.compose.ui.platform.LocalContext.current
            CompositionLocalProvider(LocalMenuPresenter provides menus) {
                FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, pictures = FakePictures(), shared = emptyList())
            }
        }
        rule.waitForIdle()

        select(2, "Merged this morning.")
        assertEquals(listOf(COPY, QUOTE, SELECT_ALL), menus.titles)
        menus.choose(QUOTE)
        rule.waitForIdle()
        rule.onNode(hasText("«Merged»") and hasAnyAncestor(hasTestTag("quote:0"))).assertExists()
        send()

        assertEquals(listOf(Quote("Merged", "", "b1", 2)), phone.sentToBots.single().quotes)
        assertEquals("[Quote 1]", phone.sentToBots.single().text)
        // While it is sent, it shows its chip already, as the message will.
        chip(1, "sending:0").assertContentDescriptionEquals("Quote 1: Merged")
        assertEquals(0, phone.sent.size)
    }

    @Test
    fun an_answer_stands_right_after_its_chip_while_it_is_sent() {
        // A bot's page: what is being sent is drawn as its conversation will show it.
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, Instant.parse("2026-12-21T09:00:00Z").toEpochMilli())),
                bots = listOf(Bot("server", "b1", "Ada", colour = "#4f8cf7", default = true)),
            ),
        )
        phone.pages["b1"] = Conversation(
            "server", "b1", "Ada", "ask", false, child = false, ended = false, more = false,
            entries = listOf(Entry(1, "user", "Where is the export"), Entry(2, "agent", "Merged this morning.")),
            children = emptyList(), bot = true,
        )
        rule.setContent {
            context = androidx.compose.ui.platform.LocalContext.current
            CompositionLocalProvider(LocalMenuPresenter provides menus) {
                FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, pictures = FakePictures(), shared = emptyList())
            }
        }
        rule.waitForIdle()
        select(2, "Merged this morning.")
        menus.choose(QUOTE)
        rule.waitForIdle()
        answer(0, "thanks")
        send()

        assertEquals("[Quote 1] thanks", phone.sentToBots.single().text)
        chip(1, "sending:0").assertExists()
        rule.onNode(hasText("Quote 1 thanks") and hasAnyAncestor(hasTestTag("sending:0"))).assertExists()
    }

    /** The chip of the quote [number] in what is tagged [within]. */
    private fun chip(number: Int, within: String): SemanticsNodeInteraction =
        rule.onNode(hasTestTag("sent-quote:$number") and hasAnyAncestor(hasTestTag(within)))

    /** Ada's page, open at start as the default bot's, with [entries]. */
    private fun ada(entries: List<Entry>, more: Boolean = false): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, Instant.parse("2026-12-21T09:00:00Z").toEpochMilli())),
                bots = listOf(Bot("server", "b1", "Ada", colour = "#4f8cf7", default = true)),
            ),
        )
        phone.pages["b1"] = Conversation(
            "server", "b1", "Ada", "ask", false, child = false, ended = false, more = more,
            entries = entries, children = emptyList(), bot = true,
        )
        return phone
    }

    private fun open(phone: FakePhone) {
        rule.setContent {
            CompositionLocalProvider(LocalMenuPresenter provides menus) {
                FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, pictures = FakePictures(), shared = emptyList())
            }
        }
        rule.waitForIdle()
    }

    /** The user's message [seq] that quotes the message [of] of [agent], as the core gives it. */
    private fun quoting(seq: Long, agent: String, of: Long, passage: String) = Entry(
        seq, "user", "I agree with\n> $passage\n\nbut not yet",
        parts = listOf(Part("I agree with "), Part("", 1, passage, agent, of), Part(" but not yet")),
    )

    @Test
    fun a_quote_sent_to_a_bot_shows_its_chip_in_the_message() {
        open(ada(listOf(Entry(1, "user", "Where is the export"), Entry(2, "agent", "Merged this morning."), quoting(3, "b1", 2, "Merged this morning."))))

        // Its passage whole for a screen reader, its first words on it.
        chip(1, "entry:3").assertIsDisplayed().assertContentDescriptionEquals("Quote 1: Merged this morning.")
        words(3, "I agree with Quote 1 but not yet").assertIsDisplayed()
        rule.onNode(hasText("> Merged", substring = true)).assertDoesNotExist()
    }

    @Test
    fun two_quoted_messages_in_flight_are_told_apart() {
        val before = listOf(Entry(1, "agent", "Merged this morning."), Entry(2, "agent", "Tests"))
        val phone = ada(before)
        open(phone)
        // The same words after another passage: their quotes alone tell them apart.
        quote(1, "Merged this morning.")
        answer(0, "thanks")
        send()
        quote(2, "Tests")
        answer(1, "thanks")
        send()
        chip(1, "sending:0").assertContentDescriptionEquals("Quote 1: Merged")
        chip(1, "sending:1").assertContentDescriptionEquals("Quote 1: Tests")

        // The conversation shows the second one first: the first is being sent still.
        fun shows(entries: List<Entry>) {
            val page = phone.pages.getValue("b1").copy(entries = before + entries)
            phone.state.value = phone.state.value.copy(conversation = page)
            rule.waitForIdle()
        }
        fun thanks(seq: Long, passage: String, of: Long) = Entry(
            seq, "user", "> $passage\n\nthanks", parts = listOf(Part("", 1, passage, "b1", of), Part(" thanks")),
        )
        shows(listOf(thanks(3, "Tests", 2)))
        rule.onNodeWithTag("sending:1").assertDoesNotExist()
        chip(1, "sending:0").assertContentDescriptionEquals("Quote 1: Merged")

        shows(listOf(thanks(3, "Tests", 2), thanks(4, "Merged", 1)))
        rule.onNodeWithTag("sending:0").assertDoesNotExist()
    }

    @Test
    fun a_quote_sent_to_a_session_shows_its_chip_in_the_message() {
        start(phone(entries = messages() + quoting(4, "a1", 2, "Migrations")))
        chip(1, "entry:4").assertIsDisplayed()
        words(4, "I agree with Quote 1 but not yet").assertIsDisplayed()
    }

    @Test
    fun a_tap_on_a_quote_sent_to_a_bot_goes_back_to_its_passage() {
        // The passage is on the page before the one read.
        fun told(from: Long, to: Long) = (from..to).map { Entry(it, "agent", "Told $it.") }
        val asked = quoting(161, "b1", 40, "Told 40.")
        val phone = ada(told(100, 160) + asked, more = true)
        phone.earlier["b1"] = phone.pages.getValue("b1").copy(entries = told(1, 160) + asked, more = false)
        open(phone)
        rule.onNodeWithTag("line:m:40").assertDoesNotExist()

        rule.mainClock.autoAdvance = false
        chip(1, "entry:161").performClick()
        repeat(40) { rule.mainClock.advanceTimeBy(50); rule.waitForIdle() }
        assertEquals("the page before is read once", 1, phone.olders.size)
        rule.onNodeWithTag("line:m:40").assertIsDisplayed()
    }

    @Test
    fun the_passage_a_tap_goes_back_to_lights_up_then_fades() {
        open(ada(listOf(Entry(2, "agent", "Merged this morning."), quoting(3, "b1", 2, "Merged this morning."))))
        rule.mainClock.autoAdvance = false
        chip(1, "entry:3").performClick()
        rule.mainClock.advanceTimeBy(400)
        rule.onNodeWithTag("line:m:2").assertIsSelected()
        rule.mainClock.autoAdvance = true
        rule.mainClock.advanceTimeBy(2_000)
        rule.onNode(hasTestTag("line:m:2") and isSelected()).assertDoesNotExist()
    }

    @Test
    fun a_quote_whose_message_is_gone_says_so() {
        open(ada(listOf(Entry(2, "agent", "Merged this morning."), quoting(3, "b1", 1, "Older words"))))
        rule.mainClock.autoAdvance = false
        chip(1, "entry:3").performClick()
        rule.mainClock.advanceTimeBy(500)
        rule.onNodeWithText(QUOTED_GONE).assertExists()
    }

    @Test
    fun a_quote_marker_typed_by_hand_stays_words() {
        val phone = phone()
        start(phone)

        rule.onNodeWithTag("composer").performTextInput("see [Quote 1] here")
        quote(2, "Migrations")
        answer(0, "and [Quote 2]")
        send()
        assertEquals("see [\u2060Quote 1] here\n[Quote 1] and [\u2060Quote 2]", phone.sent.single().text)
        assertEquals(listOf(Quote("Migrations", "", "a1", 2)), phone.sent.single().quotes)
    }

    @Test
    fun a_chip_being_removed_keeps_its_number_while_it_folds() {
        start(phone())

        quote(2, "Migrations")
        quote(3, "Tests")
        rule.mainClock.autoAdvance = false
        rule.onNodeWithTag("quote:1:remove").performClick()
        rule.mainClock.advanceTimeBy(50)
        // Still folding: it says the number it had, never another.
        rule.onNode(hasText("Quote 2") and hasAnyAncestor(hasTestTag("quote:1"))).assertExists()
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        rule.onNodeWithTag("quote:1").assertDoesNotExist()
    }

    @Test
    fun the_cross_of_a_chip_removes_it() {
        val phone = phone()
        start(phone)

        quote(2, "Migrations")
        quote(3, "Tests")
        rule.onNodeWithTag("quote:0:remove").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("quote:0").assertDoesNotExist()
        rule.onNodeWithTag("quote:1").assertExists()
        // The one left is the first now.
        rule.onNode(hasText("Quote 1") and hasAnyAncestor(hasTestTag("quote:1"))).assertExists()

        send()
        assertEquals(listOf(Quote("Tests", "", "a1", 3)), phone.sent.single().quotes)
        assertEquals("[Quote 1]", phone.sent.single().text)
    }

    @Test
    fun backspace_right_after_a_chip_removes_it() {
        val phone = phone()
        start(phone)

        quote(2, "Migrations")
        quote(3, "Tests")
        rule.onNodeWithTag("quote:1:answer").performKeyInput { pressKey(Key.Backspace) }
        rule.waitForIdle()
        rule.onNodeWithTag("quote:1").assertDoesNotExist()

        send()
        assertEquals(listOf(Quote("Migrations", "", "a1", 2)), phone.sent.single().quotes)
    }

    @Test
    fun backspace_on_a_chip_moves_the_typing_to_what_is_before_it() {
        val phone = phone()
        start(phone)

        quote(2, "Migrations")
        quote(3, "Tests")
        rule.onNodeWithTag("quote:1:answer").performKeyInput { pressKey(Key.Backspace) }
        // At once, before the chip has folded away: the keyboard is on what is written before it.
        rule.onNodeWithTag("quote:0:answer").assertIsFocused()
        rule.onNodeWithTag("quote:0:answer").performTextInput("first")
        rule.waitForIdle()
        send()
        assertEquals("[Quote 1] first", phone.sent.single().text)
        assertEquals(listOf(Quote("Migrations", "", "a1", 2)), phone.sent.single().quotes)
    }

    @Test
    fun backspace_on_the_first_chip_moves_the_typing_to_the_words() {
        val phone = phone()
        start(phone)

        quote(2, "Migrations")
        rule.onNodeWithTag("quote:0:answer").performKeyInput { pressKey(Key.Backspace) }
        rule.onNodeWithTag("composer").assertIsFocused()
        rule.onNodeWithTag("composer").performTextInput("no quote after all")
        rule.waitForIdle()
        send()
        assertEquals("no quote after all", phone.sent.single().text)
        assertEquals(emptyList<Quote>(), phone.sent.single().quotes)
    }

    @Test
    fun a_quote_with_an_empty_answer_is_sent_alone() {
        val phone = phone()
        start(phone)

        quote(2, "Migrations")
        // Its answer left blank: the quote goes alone, and is a message by itself.
        answer(0, "   ")
        send()

        val sent = phone.sent.single()
        assertEquals("[Quote 1]", sent.text)
        assertEquals(listOf(Quote("Migrations", "", "a1", 2)), sent.quotes)
    }

    @Test
    fun a_page_without_a_composer_offers_no_quote() {
        start(phone(role = "viewer", entries = listOf(Entry(1, "user", "Fix the login"), Entry(2, "agent", "Migrations first, then the tests."))))

        select(2, "Migrations first, then the tests.")
        assertEquals(listOf(COPY, SELECT_ALL), menus.titles)
    }

    @Test
    fun the_whole_message_is_copied_by_select_all_then_copy() {
        val phone = phone(entries = listOf(Entry(1, "user", "Fix the login"), Entry(2, "agent", "**Done.** See `main.rs` and the notes.")))
        start(phone)

        select(2, "Done. See main.rs and the notes.")
        menus.choose(SELECT_ALL)
        rule.waitForIdle()
        menus.choose(COPY)
        rule.waitForIdle()

        assertEquals("Done. See main.rs and the notes.", clipboard())
        rule.onNode(hasTestTag("toast") and (hasText(COPIED, substring = true) or hasAnyDescendant(hasText(COPIED, substring = true)))).assertExists()
        rule.assertToast(COPIED, Palette.Dark, failed = false)
    }

    private fun clipboard(): String? =
        context.getSystemService(android.content.ClipboardManager::class.java).primaryClip?.getItemAt(0)?.text?.toString()
}
