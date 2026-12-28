package org.flottille.app

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasAnyDescendant
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.test.swipeRight
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.app.ui.FillColour
import org.flottille.app.ui.Palette
import org.flottille.core.Argument
import org.flottille.core.Ask
import org.flottille.core.AskOption
import org.flottille.core.AskQuestion
import org.flottille.core.Child
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.LimitKept
import org.flottille.core.Loss
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.flottille.core.Picture
import org.flottille.core.Project
import org.flottille.core.Reply
import org.flottille.core.Request
import org.flottille.core.SessionRow
import org.flottille.core.Subject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The pictures a fake phone's gallery and camera give, its files, and what the app is asked for. */
class FakePictures(
    var gallery: List<Picture> = emptyList(),
    var camera: Picture? = null,
    var refused: String? = null,
    var files: List<Picture> = emptyList(),
) : PictureSource {
    override fun files(done: (Pictured) -> Unit) = done(Pictured(files, refused))

    override fun gallery(done: (Pictured) -> Unit) = done(Pictured(gallery, refused))

    override fun camera(done: (Picture?) -> Unit) = done(camera)
}

/**
 * The session page (#826, `docs/design.md` §10, `docs/remote.md`, "The Android app") against a
 * fake core: what the core says is what is drawn, what the user does reaches the core as the page
 * asks it. One test for each scenario of the issue, named after it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-night-xhdpi", application = android.app.Application::class)
class SessionPageTest {
    @get:Rule
    val rule = createComposeRule()

    private val since = Instant.parse("2026-11-21T22:14:00Z").toEpochMilli()
    private val pictures = FakePictures()

    private fun phone(
        conversation: Conversation = page(),
        role: String = "controller",
        machine: Machine = Machine("server", MachineState.Online, since),
        requests: List<Request> = emptyList(),
        asks: List<Ask> = emptyList(),
        agent: String = "a1",
    ): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = role,
                name = "pixel",
                machines = listOf(machine),
                projects = listOf(
                    Project("app", listOf(SessionRow("server", "a1", "Fix the login", "idle", 5), SessionRow("server", "c1", "Check", "working", 4))),
                ),
                requests = requests,
                asks = asks,
            ),
        )
        phone.pages[agent] = conversation
        phone.pages["a1"] = conversation
        return phone
    }

    private lateinit var context: android.content.Context
    private lateinit var view: android.view.View

    private fun start(phone: FakePhone, shared: List<Picture> = emptyList()) {
        rule.setContent {
            context = androidx.compose.ui.platform.LocalContext.current
            view = androidx.compose.ui.platform.LocalView.current
            FlottilleApp(
                phone = phone,
                deviceName = "pixel",
                zone = ZoneOffset.UTC,
                pictures = pictures,
                shared = shared,
            )
        }
        // The app opens on Needs you; the sessions are a tab away.
        rule.onNodeWithTag("tab:sessions").performClick()
    }

    private fun open(agent: String = "a1") {
        rule.onNodeWithTag("session:server:$agent").performClick()
        rule.waitForIdle()
    }

    private fun page(
        entries: List<Entry> = listOf(
            Entry(1, "user", "Fix the login"),
            Entry(2, "agent", "On it."),
        ),
        mode: String = "auto",
        working: Boolean = false,
        child: Boolean = false,
        more: Boolean = false,
        children: List<Child> = emptyList(),
    ) = Conversation("server", "a1", "Fix the login", mode, working, child, false, more, entries, children)

    private fun request(
        number: Long = 4,
        call: String = "rm -rf build",
        base: Boolean = false,
        tool: String = "run",
        kind: String = "call",
        why: String = "It deletes files.",
        always: String = if (base) "Flottille always asks you for this, in Ask and in Auto: it may lose work." else "",
        source: String = "asked by the conversation · #$number",
        judgement: String = "",
        arguments: List<Argument> = listOf(Argument("command", call)),
    ) = Request("server", number, "a1", tool, kind, call, base, judgement, why, always, source, emptyList(), arguments = arguments)

    private fun ask(asked: Long = 12) = Ask(
        "server",
        "a1",
        asked,
        "1. Push?\n2. Title?",
        listOf(
            AskQuestion("Push the branch?", listOf(AskOption("Yes", "Squash first"), AskOption("No", "")), multiple = false),
            AskQuestion("Title of the pull request?", emptyList(), multiple = false),
        ),
    )

    private fun update(phone: FakePhone, change: (Conversation) -> Conversation) {
        phone.state.value = phone.state.value.copy(conversation = change(phone.state.value.conversation!!))
    }

    @Test
    fun a_usage_limit_is_one_line_of_the_conversation_with_its_end() {
        val reached = Entry(3, "limit", "", limit = LimitKept(at = 42))
        val phone = phone(page(entries = listOf(Entry(1, "user", "Fix the login"), Entry(2, "agent", "On it."), reached)))
        start(phone)
        open()
        rule.onNodeWithTag("limit:3", useUnmergedTree = true).assertTextContains("Usage limit reached · 42")

        // Over, the same line says how.
        update(phone) { it.copy(entries = it.entries.dropLast(1) + reached.copy(limit = LimitKept(at = 42, ended = 99, resumed = true))) }
        rule.waitForIdle()
        rule.onNodeWithTag("limit:3", useUnmergedTree = true).assertTextContains("Usage limit reached · 42 · resumed 99")
    }

    @Test
    fun the_conversation_follows_live() {
        val phone = phone(
            page(
                entries = listOf(
                    Entry(1, "user", "Fix the login"),
                    Entry(2, "thought", "Looking at the form"),
                    Entry(3, "tool", "Read login.rs"),
                    Entry(4, "agent", "On it."),
                ),
                more = true,
            ),
        )
        start(phone)
        open()

        assertEquals(listOf("server" to "a1"), phone.follows)
        assertHas("entry:1", "Fix the login")
        assertHas("entry:4", "On it.")
        // Its steps are folded as in the window: one line until a click unfolds it.
        rule.onNodeWithText("2 steps").assertIsDisplayed()
        rule.onNodeWithText("Read login.rs").assertDoesNotExist()
        rule.onNodeWithText("2 steps").performClick()
        rule.onNodeWithText("Read login.rs").assertIsDisplayed()

        // Live: the agent's next words come in.
        update(phone) { it.copy(entries = it.entries + Entry(5, "agent", "Done."), working = true) }
        assertHas("entry:5", "Done.")

        // What it shows does not fill the page: it asked for the earlier ones by itself, once.
        assertEquals(listOf("server" to "a1"), phone.olders)

        // A long conversation pages in: the earlier ones are asked for, never loaded whole.
        phone.earlier["a1"] = phone.state.value.conversation!!.copy(
            entries = listOf(Entry(0, "user", "Earlier")) + phone.state.value.conversation!!.entries,
            more = false,
        )
        rule.onNodeWithText("Earlier messages").performClick()
        rule.waitForIdle()
        assertEquals(List(2) { "server" to "a1" }, phone.olders)
        rule.onNodeWithTag("entry:0").assertIsDisplayed()
        rule.onNodeWithText("Earlier messages").assertDoesNotExist()

        // Leaving the page ends the follow: it is live only while it is on screen.
        rule.onNodeWithContentDescription("Back").performClick()
        rule.waitForIdle()
        assertEquals(1, phone.unfollows)
    }

    @Test
    fun a_new_message_unfolds_and_fades_in() {
        val phone = phone()
        start(phone)
        open()
        rule.mainClock.autoAdvance = false
        update(phone) { it.copy(entries = it.entries + Entry(3, "agent", "A new message that is rather long, so that it wraps on a narrow phone")) }
        rule.mainClock.advanceTimeBy(60)
        val during = rule.onNodeWithTag("line:m:3").fetchSemanticsNode().size.height
        rule.mainClock.advanceTimeBy(1000)
        val after = rule.onNodeWithTag("line:m:3").fetchSemanticsNode().size.height
        assertTrue("it unfolds: $during, then $after", during < after)
    }

    @Test
    fun a_message_with_a_picture_is_sent() {
        val phone = phone()
        pictures.gallery = listOf(Picture("image/png", byteArrayOf(1, 2, 3), "shot.png"))
        start(phone)
        open()

        // Nothing is sent while there is nothing to send.
        rule.onNodeWithTag("send").assertIsNotEnabled()
        rule.onNodeWithContentDescription("Gallery").performClick()
        rule.onNodeWithTag("attached:0").assertIsDisplayed()
        rule.onNodeWithTag("composer").performTextInput("look at this")
        rule.onNodeWithTag("send").assertIsEnabled()
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()

        assertEquals(1, phone.sent.size)
        assertEquals("look at this", phone.sent[0].text)
        assertEquals("shot.png", phone.sent[0].pictures.single().name)
        assertEquals(listOf<Byte>(1, 2, 3), phone.sent[0].pictures.single().bytes.toList())
        // The composer is empty again.
        rule.onNodeWithTag("attached:0").assertDoesNotExist()

        // The camera adds a picture the same way.
        pictures.camera = Picture("image/jpeg", byteArrayOf(9), "photo.jpg")
        rule.onNodeWithContentDescription("Camera").performClick()
        rule.onNodeWithTag("attached:0").assertIsDisplayed()
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
        assertEquals("photo.jpg", phone.sent[1].pictures.single().name)
    }

    /** The keyboard opens, [height] high: the system tells the app through its insets. */
    private fun keyboard(height: Dp) {
        val insets = WindowInsetsCompat.Builder()
            .setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, px(height).toInt()))
            .setVisible(WindowInsetsCompat.Type.ime(), true)
            .build()
        rule.runOnUiThread { ViewCompat.dispatchApplyWindowInsets(view, insets) }
        rule.waitForIdle()
    }

    private fun px(size: Dp): Float = with(Density(context)) { size.toPx() }

    private fun shots(count: Int) = List(count) { Picture("image/png", byteArrayOf(it.toByte()), "shot-$it.png") }

    private fun bounds(tag: String) = rule.onNodeWithTag(tag).fetchSemanticsNode().boundsInRoot

    /** The heights of the field and of Send, by tag. */
    private fun composerHeights() = listOf("composer", "send").associateWith { rule.onNodeWithTag(it).fetchSemanticsNode().size.height }

    /** The field and Send are as high as [before] and above a keyboard [height] high, on the test's 900 dp screen. */
    private fun assertComposerAbove(height: Dp, before: Map<String, Int>) {
        val page = bounds("page")
        assertEquals("the keyboard takes its place", px(900.dp - height), page.bottom, 1f)
        for ((tag, high) in before) {
            rule.onNodeWithTag(tag).assertIsDisplayed()
            val node = rule.onNodeWithTag(tag).fetchSemanticsNode()
            // What is drawn of it is all of it: a node pushed off the screen is cut.
            assertEquals("$tag is whole", node.size.height.toFloat(), node.boundsInRoot.height, 1f)
            assertEquals("$tag keeps its height", high, node.size.height)
            assertTrue("$tag is above the keyboard", node.boundsInRoot.bottom <= page.bottom)
        }
    }

    @Test
    fun twelve_attachments_keep_the_field_and_send_visible_with_the_keyboard_open() {
        pictures.gallery = shots(12)
        start(phone())
        open()
        val before = composerHeights()
        keyboard(320.dp)
        rule.onNodeWithContentDescription("Gallery").performClick()
        rule.waitForIdle()

        assertComposerAbove(320.dp, before)
        // One row, whatever their number.
        assertTrue("one row high", bounds("attachments").height <= px(110.dp))
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
        assertEquals(0, rule.onAllNodesWithTag("attachments").fetchSemanticsNodes().size)
    }

    @Test
    fun the_attachments_give_way_to_the_field_on_a_short_screen() {
        pictures.gallery = shots(12)
        start(phone())
        open()
        // As a phone held sideways: what is left cannot hold the header, the strip and the field.
        val before = composerHeights()
        keyboard(750.dp)
        rule.onNodeWithContentDescription("Gallery").performClick()
        rule.waitForIdle()
        assertComposerAbove(750.dp, before)
    }

    @Test
    fun the_strip_of_attachments_scrolls_sideways() {
        pictures.gallery = shots(12)
        val phone = phone()
        start(phone)
        open()
        rule.onNodeWithContentDescription("Gallery").performClick()
        rule.waitForIdle()

        // What was just attached is in sight, the first ones are scrolled away.
        rule.onNodeWithTag("attached:11").assertIsDisplayed()
        rule.onNodeWithText("shot-11.png").assertIsDisplayed()
        rule.onNodeWithTag("attached:0").assertDoesNotExist()
        repeat(6) { rule.onNodeWithTag("attachments").performTouchInput { swipeRight() } }
        rule.waitForIdle()
        rule.onNodeWithTag("attached:0").assertIsDisplayed()
        rule.onNodeWithTag("attached:11").assertDoesNotExist()

        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
        assertEquals(List(12) { "shot-$it.png" }, phone.sent.single().pictures.map { it.name })
    }

    @Test
    fun removing_an_attachment_slides_the_others() {
        pictures.gallery = shots(3)
        val phone = phone()
        start(phone)
        open()
        rule.onNodeWithContentDescription("Gallery").performClick()
        rule.waitForIdle()
        val first = bounds("attached:0").left
        val second = bounds("attached:1").left

        rule.mainClock.autoAdvance = false
        rule.onNodeWithTag("remove:0").performClick()
        rule.mainClock.advanceTimeBy(100)
        val during = rule.onNodeWithText("shot-1.png").fetchSemanticsNode().boundsInRoot.left
        assertTrue("it slides: from $second to $first, at $during", during > first && during < second)
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        assertEquals(first, bounds("attached:0").left, 1f)

        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
        assertEquals(listOf("shot-1.png", "shot-2.png"), phone.sent.single().pictures.map { it.name })
    }

    @Test
    fun a_picture_attached_while_a_message_goes_is_kept_for_the_next_one() {
        val phone = phone()
        val held = kotlinx.coroutines.CompletableDeferred<Unit>()
        phone.sending = held
        pictures.gallery = listOf(Picture("image/png", byteArrayOf(1), "first.png"))
        start(phone)
        open()
        rule.onNodeWithContentDescription("Gallery").performClick()
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
        assertTrue("it is on its way", phone.sent.isEmpty())

        pictures.gallery = listOf(Picture("image/png", byteArrayOf(2), "second.png"))
        rule.onNodeWithContentDescription("Gallery").performClick()
        held.complete(Unit)
        rule.waitForIdle()
        assertEquals(listOf("first.png"), phone.sent.single().pictures.map { it.name })
        rule.onNodeWithText("second.png").assertIsDisplayed()
        rule.onNodeWithText("first.png").assertDoesNotExist()

        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
        assertEquals(listOf("second.png"), phone.sent[1].pictures.map { it.name })
    }

    @Test
    fun a_very_tall_picture_is_reduced_by_its_height_too() {
        assertEquals("a photo, by its width", 8, reduction(4000, 3000, 256))
        assertEquals("a screen, by its width", 4, reduction(1080, 2400, 256))
        // A page's whole screenshot: 1080 by 24000 kept 25 MB for a thumbnail.
        assertEquals("by its height", 32, reduction(1080, 24000, 256))
        assertEquals("a small one as it is", 1, reduction(100, 100, 256))
    }

    @Test
    fun a_file_of_any_kind_is_attached_and_sent_with_its_name() {
        val phone = phone()
        pictures.files = listOf(Picture("application/pdf", byteArrayOf(4, 5), "terms.pdf", file = true))
        start(phone)
        open()

        rule.onNodeWithContentDescription("Attach files").performClick()
        rule.onNodeWithTag("attached:0").assertIsDisplayed()
        // A tile of the strip that says its type, its name and its size.
        rule.onNodeWithText("PDF").assertIsDisplayed()
        rule.onNodeWithText("terms.pdf").assertIsDisplayed()
        rule.onNodeWithText("2 B").assertIsDisplayed()
        // A file alone is a message.
        rule.onNodeWithTag("send").assertIsEnabled()
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()

        val sent = phone.sent.single().pictures.single()
        assertTrue("sent as a file, not as a picture", sent.file)
        assertEquals("terms.pdf", sent.name)
        assertEquals(listOf<Byte>(4, 5), sent.bytes.toList())
        rule.onNodeWithTag("attached:0").assertDoesNotExist()
    }

    @Test
    fun a_file_over_the_window_s_cap_is_refused_in_the_composer() {
        val phone = phone()
        pictures.files = listOf(Picture("", ByteArray(FileLimits.BYTES + 1), "big.log", file = true))
        start(phone)
        open()
        rule.onNodeWithContentDescription("Attach files").performClick()
        rule.onNodeWithTag("toast").assertIsDisplayed()
        rule.onNodeWithText("big.log is over 20 MiB").assertIsDisplayed()
        rule.onNodeWithTag("attached:0").assertDoesNotExist()
    }

    @Test
    fun a_picture_over_the_window_s_limits_is_refused_in_the_composer() {
        val phone = phone()
        pictures.gallery = listOf(
            Picture("image/png", ByteArray(5 * 1024 * 1024 + 1), "huge.png"),
            Picture("image/bmp", byteArrayOf(1), "old.bmp"),
        )
        start(phone)
        open()
        rule.onNodeWithContentDescription("Gallery").performClick()
        // Said as a toast, and nothing joined the composer.
        rule.onNodeWithTag("toast").assertIsDisplayed()
        rule.onNodeWithTag("attached:0").assertDoesNotExist()
    }

    @Test
    fun a_picture_shared_to_the_app_waits_in_the_composer_and_is_never_sent_unasked() {
        val phone = phone()
        start(phone, shared = listOf(Picture("image/png", byteArrayOf(5), "shared.png")))
        // The user says where it goes: a session of the list.
        rule.onNodeWithText("Pick a session for the picture").assertIsDisplayed()
        open()
        rule.onNodeWithTag("attached:0").assertIsDisplayed()
        assertTrue(phone.sent.isEmpty())
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
        assertEquals("shared.png", phone.sent.single().pictures.single().name)
    }

    @Test
    fun an_ask_is_answered_from_its_card() {
        val phone = phone(asks = listOf(ask()))
        start(phone)
        open()

        // One question at a time, and one Answer for the card.
        rule.onNodeWithTag("ask:12").assertIsDisplayed()
        rule.onNodeWithText("Push the branch?").assertIsDisplayed()
        rule.onNodeWithText("Title of the pull request?").assertDoesNotExist()
        rule.onNodeWithText("1 of 2").assertIsDisplayed()
        rule.onNodeWithTag("ask-answer").assertIsNotEnabled()
        rule.onNodeWithText("Squash first").assertIsDisplayed()
        // Picking an option of a single-choice question moves to the next one.
        rule.onNodeWithTag("option:0:Yes").performClick()
        rule.waitForIdle()
        rule.onNodeWithText("2 of 2").assertIsDisplayed()
        rule.onNodeWithTag("ask-answer").assertIsNotEnabled()
        // A question with no options is answered in words.
        rule.onNodeWithTag("ask-words").performTextInput("Export orders as CSV")
        rule.onNodeWithTag("ask-answer").assertIsEnabled()
        rule.onNodeWithTag("ask-answer").performClick()
        rule.waitForIdle()

        assertEquals(
            listOf(
                FakePhone.AskAnswered(
                    "server",
                    "a1",
                    12,
                    listOf(Reply(listOf("Yes"), ""), Reply(emptyList(), "Export orders as CSV")),
                ),
            ),
            phone.askAnswers,
        )
    }

    @Test
    fun a_message_says_the_ask_in_sight() {
        val phone = phone(asks = listOf(ask()))
        start(phone)
        open()
        rule.onNodeWithTag("composer").performTextInput("Yes, squashed")
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
        assertEquals(listOf(12L), phone.sent.single().seen)
    }

    @Test
    fun an_ask_the_machine_no_longer_waits_for_says_so_and_folds() {
        val phone = phone(asks = listOf(ask()))
        phone.refusals["answerAsk"] = "that question does not wait for an answer"
        phone.gone += "answerAsk"
        start(phone)
        open()
        rule.onNodeWithTag("option:0:No").performClick()
        rule.onNodeWithTag("ask-words").performTextInput("x")
        rule.mainClock.autoAdvance = false
        rule.onNodeWithTag("ask-answer").performClick()
        rule.mainClock.advanceTimeBy(300)
        rule.onNodeWithText("that question does not wait for an answer").assertIsDisplayed()
        rule.mainClock.advanceTimeBy(6_000)
        rule.onNodeWithTag("ask:12").assertDoesNotExist()
    }

    @Test
    fun a_request_is_allowed_or_denied() {
        val phone = phone(requests = listOf(request(4, "rm -rf build", base = true), request(5, "fs_read .env", tool = "fs_read", arguments = listOf(Argument("path", ".env")))))
        start(phone)
        open()

        // The call as the daemon gave it, never re-summarised, and the strong warning of a base one.
        assertHas("request:4", "rm -rf build")
        assertHas("request:4", "Always asks")
        assertHas("request:5", "fs_read")
        assertHas("request:5", ".env")
        rule.onAllNodesWithText("Always asks", substring = true).assertCountEquals(1)
    }

    @Test
    fun a_request_that_is_cut_says_so_and_show_all_gives_it_whole() {
        val phone = phone(requests = listOf(request(4).copy(missing = "Show 14,185 more")))
        phone.whole = "Remove the workspace login\nthe last line"
        start(phone)
        open()
        assertHas("request:4", "Show 14,185 more")

        rule.onNodeWithTag("request-all:4").performClick()
        rule.waitForIdle()

        assertHas("request:4", "the last line")
        rule.onNodeWithTag("request-all:4").assertDoesNotExist()
    }

    @Test
    fun a_removal_that_would_lose_something_is_confirmed_on_the_words_shown() {
        val card = request(4, tool = "workspace", kind = "action").copy(
            says = listOf("Remove the workspace login", "Teardown step, checked: “Drop”: run `drop`"),
            losses = listOf(Loss("Lost for good", "Not committed", listOf("folder-1/ · 2 files"))),
            allLosses = listOf(
                Loss("Lost for good", "Not committed", (1..10).map { "folder-$it/ · 2 files" }),
                Loss("Kept on this machine", "", listOf("api · 1 commit on its branch login")),
            ),
            missing = "Show 10 more",
            words = "0ld0",
        )
        val phone = phone(requests = listOf(card))
        start(phone)
        open()
        assertHas("request:4", "Lost for good")
        rule.onNodeWithTag("allow:4").assertDoesNotExist()

        rule.onNodeWithTag("remove:4").performClick()
        rule.waitForIdle()
        rule.onNodeWithText("Remove the workspace login?").assertIsDisplayed()
        assertHas("request:4", "“Drop”")
        assertInDialog("removal-says", "“Drop”")
        assertInDialog("removal-losses", "folder-10/")
        assertInDialog("removal-losses", "Kept on this machine")

        // Reworded while it is open: it answers nothing until the new words are shown.
        phone.state.value = phone.state.value.copy(requests = listOf(card.copy(allLosses = listOf(Loss("Lost for good", "Not committed", listOf("late.txt"))), words = "4e44")))
        rule.waitForIdle()
        rule.onNodeWithTag("confirm").assertIsNotEnabled()
        assertEquals(emptyList<Triple<String, Long, String>>(), phone.discarded)
        rule.onNodeWithTag("removal-again").performClick()
        rule.waitForIdle()
        assertInDialog("removal-losses", "late.txt")
        rule.onNodeWithTag("confirm").performClick()
        rule.waitForIdle()

        assertEquals(listOf(Triple("server", 4L, "4e44")), phone.discarded)
        assertEquals(emptyList<Triple<String, Long, Boolean>>(), phone.allowed)
    }

    @Test
    fun a_request_is_allowed_and_another_denied() {
        val phone = phone(requests = listOf(request(4), request(5)))
        start(phone)
        open()
        rule.onNodeWithTag("allow:4").performClick()
        rule.onNodeWithTag("deny:5").performClick()
        rule.waitForIdle()
        assertEquals(listOf(Triple("server", 4L, true), Triple("server", 5L, false)), phone.allowed)

        // The core drops what was answered; the card folds away.
        phone.state.value = phone.state.value.copy(requests = emptyList())
        rule.mainClock.advanceTimeBy(1_000)
        rule.onNodeWithTag("request:4").assertDoesNotExist()
    }

    @Test
    fun a_request_already_answered_says_so_and_folds() {
        val phone = phone(requests = listOf(request(4)))
        phone.refusals["answer"] = "request #4 is decided already"
        phone.gone += "answer"
        start(phone)
        open()
        rule.mainClock.autoAdvance = false
        rule.onNodeWithTag("allow:4").performClick()
        rule.mainClock.advanceTimeBy(300)
        assertHas("request:4", "request #4 is decided already")
        rule.mainClock.advanceTimeBy(6_000)
        rule.onNodeWithTag("request:4").assertDoesNotExist()
    }

    @Test
    fun a_connection_proposal_cannot_be_allowed_from_the_card() {
        val phone = phone(requests = listOf(request(9, "connections save docs", tool = "connections", kind = "action")))
        start(phone)
        open()
        // As in the window: what it would write is read on a computer, never allowed from here.
        rule.onNodeWithTag("allow:9").assertDoesNotExist()
        rule.onNodeWithTag("deny:9").assertIsDisplayed()
        assertHas("request:9", "Open it on a computer")
        rule.onNodeWithTag("deny:9").performClick()
        rule.waitForIdle()
        assertEquals(listOf(Triple("server", 9L, false)), phone.allowed)
    }

    @Test
    fun a_call_still_has_its_allow_and_a_connection_call_is_not_a_proposal() {
        val phone = phone(requests = listOf(request(4, tool = "connections", kind = "call")))
        start(phone)
        open()
        rule.onNodeWithTag("allow:4").assertIsDisplayed()
    }

    @Test
    fun a_request_card_shows_what_the_window_shows() {
        val phone = phone(
            requests = listOf(
                request(
                    4,
                    base = true,
                    why = "It deletes files. Outside the project. Check the tests forwards it: it needs the build gone.",
                    always = "Flottille always asks you this, in every mode: allowing it lets this session write to that one.",
                    source = "asked by Check the tests · forwarded by agent a2 · #4",
                    judgement = "The judge (claude haiku) asks you: it deletes files",
                ),
            ),
        )
        start(phone)
        open()
        // Every reason and who forwarded it, who asked, the judge, and the core's own warning.
        assertHas("request:4", "Outside the project.")
        assertHas("request:4", "Check the tests forwards it: it needs the build gone.")
        assertHas("request:4", "asked by Check the tests · forwarded by agent a2 · #4")
        assertHas("request:4", "The judge (claude haiku) asks you: it deletes files")
        assertHas("request:4", "allowing it lets this session write to that one")
        // The app writes no warning of its own: it contradicted the daemon's wording.
        rule.onAllNodesWithText("It comes back every time, in every mode", substring = true).assertCountEquals(0)
    }

    @Test
    fun full_is_asked_to_be_confirmed_on_the_phone() {
        val phone = phone(page(mode = "auto"))
        start(phone)
        open()
        chooseMode("full")
        // The one confirmation dialog, and nothing sent while it is open.
        rule.onNodeWithText("Switch to Full mode?").assertIsDisplayed()
        assertTrue(phone.modes.isEmpty())
        rule.onNodeWithText("Cancel").performClick()
        rule.waitForIdle()
        rule.onNodeWithText("Switch to Full mode?").assertDoesNotExist()
        assertTrue(phone.modes.isEmpty())
        // Confirmed, it is sent.
        chooseMode("full")
        rule.onNodeWithText("Switch to Full").performClick()
        rule.waitForIdle()
        assertEquals(listOf(Triple("server", "a1", "full")), phone.modes)
        // Ask and Auto need no confirmation.
        chooseMode("ask")
        assertEquals(Triple("server", "a1", "ask"), phone.modes.last())
    }

    @Test
    fun a_refusal_that_is_not_the_end_of_the_request_keeps_its_card() {
        val phone = phone(requests = listOf(request(4)))
        phone.refusals["answer"] = "the link to server ended before it answered"
        start(phone)
        open()
        rule.mainClock.autoAdvance = false
        rule.onNodeWithTag("allow:4").performClick()
        rule.mainClock.advanceTimeBy(6_000)
        // The card stays, with its buttons, and the reason is said as a toast; the user can retry.
        rule.onNodeWithTag("request:4").assertExists()
        rule.onNodeWithTag("allow:4").assertIsEnabled()
        phone.refusals.remove("answer")
        rule.onNodeWithTag("allow:4").performClick()
        rule.mainClock.advanceTimeBy(300)
        assertEquals(listOf(Triple("server", 4L, true)), phone.allowed)
    }

    @Test
    fun a_picture_the_read_refused_is_said() {
        val phone = phone()
        pictures.refused = "huge.png is over 5 MiB"
        start(phone)
        open()
        rule.onNodeWithContentDescription("Gallery").performClick()
        rule.onNodeWithText("huge.png is over 5 MiB").assertIsDisplayed()
    }

    /** Opens the one mode control and chooses [mode] in its sheet. */
    private fun chooseMode(mode: String) {
        rule.onNodeWithTag("mode").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("mode:$mode").performClick()
        rule.waitForIdle()
    }

    /** Whether the node tagged [tag] is on screen: a line scrolled away is not, or no longer composed. */
    private fun shown(tag: String): Boolean =
        try {
            rule.onNodeWithTag(tag).assertIsDisplayed()
            true
        } catch (gone: AssertionError) {
            false
        }

    private fun long(): Conversation = page(entries = (1L..40L).map { Entry(it, if (it % 2 == 1L) "user" else "agent", "Message number $it of a long conversation") })

    @Test
    fun the_conversation_follows_its_last_message() {
        val phone = phone(long())
        start(phone)
        open()
        // It opens on its end...
        assertTrue("the last message is in sight", shown("entry:40"))
        assertTrue(!shown("entry:1"))
        // ...and follows each one that arrives.
        update(phone) { it.copy(entries = it.entries + Entry(41, "agent", "A new message")) }
        rule.waitForIdle()
        assertTrue("the new message is in sight", shown("entry:41"))
        update(phone) { it.copy(entries = it.entries + Entry(42, "agent", "And another")) }
        rule.waitForIdle()
        assertTrue(shown("entry:42"))
        rule.onNodeWithTag("new-messages").assertDoesNotExist()
    }

    @Test
    fun a_message_sent_from_a_page_scrolled_up_brings_its_end_in_sight() {
        val phone = phone(long())
        start(phone)
        open()
        repeat(3) { rule.onNodeWithTag("conversation").performTouchInput { swipeDown() } }
        rule.waitForIdle()
        assertTrue("scrolled up", !shown("entry:40"))

        rule.onNodeWithTag("composer").performTextInput("And the tests")
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()
        assertTrue("its end is in sight", shown("entry:40"))

        // The message, then its answer, are followed.
        update(phone) { it.copy(entries = it.entries + Entry(41, "user", "And the tests")) }
        rule.waitForIdle()
        assertTrue(shown("entry:41"))
        update(phone) { it.copy(entries = it.entries + Entry(42, "agent", "They pass")) }
        rule.waitForIdle()
        assertTrue(shown("entry:42"))
    }

    @Test
    fun a_conversation_scrolled_up_is_not_moved() {
        val phone = phone(long())
        start(phone)
        open()
        repeat(3) { rule.onNodeWithTag("conversation").performTouchInput { swipeDown() } }
        rule.waitForIdle()
        assertTrue("scrolled up", !shown("entry:40"))

        // What arrives does not move the page: an affordance says it and brings the user down.
        update(phone) { it.copy(entries = it.entries + Entry(41, "agent", "A new message")) }
        rule.waitForIdle()
        assertTrue(!shown("entry:41"))
        assertTrue(!shown("entry:40"))
        rule.onNodeWithTag("new-messages").assertIsDisplayed()
        rule.onNodeWithTag("new-messages").performClick()
        rule.waitForIdle()
        assertTrue(shown("entry:41"))
        rule.onNodeWithTag("new-messages").assertDoesNotExist()
    }

    @Test
    fun a_subscription_s_news_is_a_folded_block_not_a_message() {
        val news = "News of the pull request #12 of app:\nThe checks ended: 3 passed, 1 failed.\nSubscribe again to hear of the next run."
        val phone = phone(
            page(
                entries = listOf(
                    Entry(1, "user", "Fix the login"),
                    Entry(2, "agent", "On it."),
                    Entry(3, "delivery", news, delivery = "woken by", summary = "checks of #12 ended, 1 failed"),
                ),
            ),
        )
        start(phone)
        open()
        // One line saying what it is, never the user's bubble, never the raw text.
        assertHas("delivery:3", "woken by")
        assertHas("delivery:3", "checks of #12 ended, 1 failed")
        rule.onNodeWithTag("entry:3").assertDoesNotExist()
        rule.onNodeWithText("Subscribe again", substring = true).assertDoesNotExist()
        // A tap unfolds what the forge said, another folds it away.
        rule.onNodeWithTag("delivery:3").performClick()
        rule.waitForIdle()
        rule.onNodeWithText("Subscribe again", substring = true).assertIsDisplayed()
        rule.onNodeWithTag("delivery:3").performClick()
        rule.waitForIdle()
        rule.onNodeWithText("Subscribe again", substring = true).assertDoesNotExist()
    }

    @Test
    fun the_tree_opens_in_a_panel() {
        val phone = phone(
            page(
                children = listOf(
                    Child("c1", "Check the tests", "running cargo test", "worker", 1),
                    Child("c2", "Read the docs", "ended: it reported", "worker", 2),
                ),
            ),
        )
        start(phone)
        open()
        // Not under the conversation: the page is the conversation's.
        rule.onNodeWithTag("child:c1").assertDoesNotExist()
        rule.onNodeWithTag("tree").assertDoesNotExist()
        // From the top bar, a panel with the tree, read only.
        rule.onNodeWithContentDescription("Agents").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("tree").assertIsDisplayed()
        // The pilot first, then its children; the ended ones folded until asked for.
        assertHas("tree-pilot", "Fix the login")
        assertHas("child:c1", "running cargo test")
        rule.onNodeWithTag("child:c2").assertDoesNotExist()
        assertHas("tree-ended", "Ended")
        rule.onNodeWithTag("tree-ended").performClick()
        rule.waitForIdle()
        assertHas("child:c2", "ended: it reported")
        rule.onNodeWithContentDescription("Close").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("tree").assertDoesNotExist()
    }

    @Test
    fun the_mode_is_one_control() {
        val phone = phone(page(mode = "auto"))
        start(phone)
        open()
        // One control says the mode; its three choices are not on the page.
        assertHas("mode", "Auto")
        for (mode in listOf("ask", "auto", "full")) rule.onNodeWithTag("mode:$mode").assertDoesNotExist()
        // A tap opens them, the chosen one marked; a choice changes it and closes them.
        rule.onNodeWithTag("mode").performClick()
        rule.waitForIdle()
        for (mode in listOf("ask", "auto", "full")) rule.onNodeWithTag("mode:$mode").assertIsDisplayed()
        rule.onNodeWithTag("mode:ask").performClick()
        rule.waitForIdle()
        assertEquals(listOf(Triple("server", "a1", "ask")), phone.modes)
        rule.onNodeWithTag("mode:ask").assertDoesNotExist()
    }

    @Test
    fun the_switch_pins_and_unpins_a_root_session_through_agent_pin() {
        val phone = phone(page())
        start(phone)
        open()
        // The session's menu, from the top bar: its switch, off.
        rule.onNodeWithTag("session-menu").assertDoesNotExist()
        rule.onNodeWithContentDescription("Session actions").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("session-menu").assertIsDisplayed()
        rule.onNodeWithTag("pin").assertTextContains("Stays open: never closed for inactivity").assertIsOff()
        // On: pinned on its machine, said in a toast; the switch follows the machine.
        rule.onNodeWithTag("pin").performClick()
        rule.waitForIdle()
        assertEquals(listOf(Triple("server", "a1", true)), phone.pins)
        rule.onNodeWithTag("pin").assertIsOn()
        assertHas("toast", "Stays open: never closed for inactivity")
        // Off again: unpinned.
        rule.onNodeWithTag("pin").performClick()
        rule.waitForIdle()
        assertEquals(Triple("server", "a1", false), phone.pins.last())
        rule.onNodeWithTag("pin").assertIsOff()
        assertHas("toast", "May close for inactivity again")
        // A refusal is said, and the switch stays where the machine has it.
        phone.refusals["pin"] = "the link to server ended"
        rule.onNodeWithTag("pin").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("pin").assertIsOff()
        assertHas("toast", "the link to server ended")
    }

    @Test
    fun a_child_session_offers_no_switch() {
        val phone = phone(page(child = true))
        start(phone)
        open()
        rule.onNodeWithTag("page").assertIsDisplayed()
        rule.onNodeWithContentDescription("Session actions").assertDoesNotExist()
        rule.onNodeWithTag("pin").assertDoesNotExist()
    }

    @Test
    fun a_viewer_offers_no_switch() {
        val phone = phone(page(), role = "viewer")
        start(phone)
        open()
        rule.onNodeWithTag("page").assertIsDisplayed()
        rule.onNodeWithContentDescription("Session actions").assertDoesNotExist()
    }

    @Test
    fun the_composer_s_buttons_are_icons_with_labels() {
        val phone = phone(page(working = true))
        start(phone)
        open()
        // Icons, no words drawn; each says what it does to a screen reader.
        for (label in listOf("Back", "Gallery", "Camera", "Stop")) {
            rule.onNode(hasContentDescription(label) and hasClickAction()).assertIsDisplayed()
            rule.onNodeWithText(label).assertDoesNotExist()
        }
        rule.onNodeWithTag("composer").performTextInput("and the tests")
        rule.waitForIdle()
        rule.onNode(hasContentDescription("Send") and hasClickAction()).assertIsDisplayed()
        rule.onNodeWithText("Send").assertDoesNotExist()
    }

    @Test
    fun an_answered_request_folds_into_a_one_line_record() {
        val phone = phone(requests = listOf(request(4, "git push --force-with-lease origin login"), request(5, "rm -rf build")))
        start(phone)
        open()
        // Inline in the conversation, where it was asked, with Allow and Deny.
        rule.onNode(hasTestTag("request:4") and hasAnyAncestor(hasTestTag("conversation"))).assertExists()
        rule.onNodeWithTag("allow:4").performClick()
        rule.onNodeWithTag("deny:5").performClick()
        rule.waitForIdle()
        phone.state.value = phone.state.value.copy(requests = emptyList())
        rule.mainClock.advanceTimeBy(1_000)
        // Answered, it is one line saying what was asked and what the user said.
        rule.onNodeWithTag("request:4").assertDoesNotExist()
        assertHas("request-record:4", "git push --force-with-lease origin login")
        assertHas("request-record:4", "Allowed")
        assertHas("request-record:5", "Denied")
    }

    @Test
    fun the_mode_chip_is_in_the_top_bar() {
        val phone = phone(page(mode = "full"))
        start(phone)
        open()
        rule.onNode(hasTestTag("mode") and hasAnyAncestor(hasTestTag("top-bar"))).assertExists()
        rule.onNode(hasTestTag("mode") and hasAnyAncestor(hasTestTag("composer-bar"))).assertDoesNotExist()
        assertHas("mode", "Full")
    }

    /** The words of the page's header, over the machine and the project. */
    private fun header(): String =
        rule.onNodeWithTag("page-title", useUnmergedTree = true).fetchSemanticsNode()
            .config[SemanticsProperties.Text].joinToString("") { it.text }

    @Test
    fun the_page_header_says_the_session_s_line_as_the_window_s() {
        fun with(vararg sessions: SessionRow) = phone().also {
            it.state.value = it.state.value.copy(projects = listOf(Project("app", sessions.toList())))
        }
        // About a ticket: the row's first line, never its key (#1661, #1513).
        start(with(SessionRow("server", "a1", "Fix the login", "idle", 5, subject = Subject("SHOP-60", "Refunds in the export"))))
        open()
        assertEquals("Refunds in the export", header())
    }

    @Test
    fun a_pilot_that_leads_a_session_of_another_machine_with_its_agent_s_id_keeps_its_own_title() {
        val phone = phone().also {
            it.state.value = it.state.value.copy(
                projects = listOf(
                    Project(
                        "app",
                        listOf(
                            SessionRow("server", "a1", "Fix the login", "idle", 5, subject = Subject("SHOP-60", "Refunds in the export")),
                            // Another machine's session that happens to have the pilot's id.
                            SessionRow("laptop", "a1", "Check the login", "working", 4, pilot = "a1", pilotMachine = "server"),
                        ),
                    ),
                ),
            )
        }
        start(phone)
        open()
        // It leads: its header says its own title, as the window's (#1661).
        assertEquals("Fix the login", header())
    }

    @Test
    fun the_page_header_of_a_session_that_holds_nothing_says_its_own_title() {
        val phone = phone().also {
            it.state.value = it.state.value.copy(
                projects = listOf(Project("app", listOf(SessionRow("server", "a1", "Fix the login", "idle", 5, subject = Subject("", "Free · nothing in hand", free = true))))),
            )
        }
        start(phone)
        open()
        // The row's faint placeholder is not a page's name: the session's own title is.
        assertEquals("Fix the login", header())
    }

    /** The node tagged [tag] holds [text], itself or somewhere inside it: a card is a few texts, a control merges its own. */
    private fun assertHas(tag: String, text: String) {
        rule.onNode(hasTestTag(tag) and (hasText(text, substring = true) or hasAnyDescendant(hasText(text, substring = true)))).assertExists()
    }

    /** [assertHas] in an open confirmation, whose panel takes the taps and so merges what it holds. */
    private fun assertInDialog(tag: String, text: String) {
        rule.onNode(hasTestTag(tag) and (hasText(text, substring = true) or hasAnyDescendant(hasText(text, substring = true))), useUnmergedTree = true)
            .assertExists()
    }

    private fun fill(tag: String) = rule.onNodeWithTag(tag).fetchSemanticsNode().config.getOrNull(FillColour)

    @Test
    fun full_is_drawn_in_the_alarm_colour() {
        val phone = phone(page(mode = "auto"))
        start(phone)
        open()

        // The one control says the mode; once in Full, its fill moves to the alarm colour.
        assertTrue(fill("mode") != Palette.Dark.failBg)
        chooseMode("full")
        rule.onNodeWithText("Switch to Full").performClick()
        rule.waitForIdle()
        assertEquals(listOf(Triple("server", "a1", "full")), phone.modes)
        update(phone) { it.copy(mode = "full") }
        rule.mainClock.advanceTimeBy(1_000)
        assertEquals(Palette.Dark.failBg, fill("mode"))
        assertHas("mode", "Full")

        update(phone) { it.copy(mode = "ask") }
        rule.mainClock.advanceTimeBy(1_000)
        assertTrue(fill("mode") != Palette.Dark.failBg)
        assertHas("mode", "Ask")
    }

    @Test
    fun stop_interrupts_the_turn() {
        val phone = phone(page(working = true))
        start(phone)
        open()
        rule.onNodeWithTag("stop").assertIsDisplayed()
        rule.onNodeWithTag("stop").performClick()
        rule.waitForIdle()
        assertEquals(listOf("server" to "a1"), phone.stops)

        // No turn runs: nothing to stop.
        update(phone) { it.copy(working = false) }
        rule.mainClock.advanceTimeBy(1_000)
        rule.onNodeWithTag("stop").assertDoesNotExist()
    }

    @Test
    fun a_child_s_page_has_no_composer() {
        val child = Conversation(
            "server", "c1", "Check the tests", "ask", true, true, false, false,
            listOf(Entry(1, "agent", "Running the tests")),
            listOf(Child("c1", "Check the tests", "running cargo test", "worker", 1)),
        )
        val phone = phone(child, agent = "c1")
        start(phone)
        open("c1")
        rule.onNodeWithTag("entry:1").assertIsDisplayed()
        // Read only: its conversation and the tree, no composer, no mode, no Stop.
        rule.onNodeWithTag("composer").assertDoesNotExist()
        rule.onNodeWithTag("send").assertDoesNotExist()
        rule.onNodeWithTag("stop").assertDoesNotExist()
        rule.onNodeWithTag("mode").assertDoesNotExist()
        rule.onNodeWithContentDescription("Agents").performClick()
        rule.waitForIdle()
        assertHas("child:c1", "running cargo test")
    }

    @Test
    fun a_message_to_an_offline_machine_is_refused() {
        val phone = phone(machine = Machine("server", MachineState.Offline, since, "server is offline"))
        // Opened while the machine was on, then it went off.
        start(phone)
        phone.state.value = phone.state.value.copy(machines = listOf(Machine("server", MachineState.Online, since)))
        open()
        rule.onNodeWithTag("composer").performTextInput("are you there?")
        phone.state.value = phone.state.value.copy(machines = listOf(Machine("server", MachineState.Offline, since, "server is offline")))
        rule.waitForIdle()
        rule.onNodeWithTag("send").performClick()
        rule.waitForIdle()

        // Refused, saying since when, and kept in the composer: nothing is queued for later.
        assertTrue(phone.sent.isEmpty())
        rule.onNodeWithText("server is offline since 22:14").assertIsDisplayed()
        rule.onNodeWithTag("composer").assertTextContains("are you there?", substring = true)
    }

    @Test
    fun a_viewer_s_page_reads_only() {
        val phone = phone(
            page(mode = "auto", working = true),
            role = "viewer",
            requests = listOf(request()),
            asks = listOf(ask()),
        )
        start(phone)
        open()
        // It reads: the conversation, the question and the request are there...
        rule.onNodeWithTag("entry:2").assertIsDisplayed()
        assertHas("request:4", "rm -rf build")
        rule.onNodeWithTag("ask:12").assertIsDisplayed()
        // ...and nothing writes: no composer, no answer, no mode, no Stop.
        for (tag in listOf("composer", "send", "stop", "allow:4", "deny:4", "ask-answer", "mode:full", "mode:ask", "option:0:Yes")) {
            rule.onNodeWithTag(tag).assertDoesNotExist()
        }
        rule.onNodeWithContentDescription("Gallery").assertDoesNotExist()
        rule.onNodeWithContentDescription("Camera").assertDoesNotExist()
        rule.onNodeWithTag("mode").assertDoesNotExist()
        rule.onNodeWithText("View only").assertIsDisplayed()
    }

    @Test
    fun one_entry_point_opens_a_session_by_machine_and_agent() {
        val phone = phone()
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, pictures = pictures, open = SessionKey("server", "a1"))
        }
        rule.waitForIdle()
        rule.onNodeWithTag("entry:2").assertIsDisplayed()
        assertEquals(listOf("server" to "a1"), phone.follows)
    }

    @Test
    fun bold_italic_lists_and_headings_are_rendered_no_asterisk_or_hash_shown() {
        val message = """
            **What works:**

            - **The build:** it passes
            - *Lint* is ~~red~~ clean
              1. a nested step

            ## Next steps

            Nothing else.
        """.trimIndent()
        val phone = phone(page(entries = listOf(Entry(1, "user", "How is it **going**?"), Entry(2, "agent", message))))
        start(phone)
        open()

        val inMessages = hasAnyAncestor(hasTestTag("entry:1") or hasTestTag("entry:2"))
        rule.onAllNodes(hasText("What works", substring = true) and inMessages).assertCountEquals(1)
        rule.onAllNodes(hasText("*", substring = true) and inMessages).assertCountEquals(0)
        rule.onAllNodes(hasText("#", substring = true) and inMessages).assertCountEquals(0)
        rule.onAllNodes(hasText("~~", substring = true) and inMessages).assertCountEquals(0)
        assertTrue("bold", spans("What works:").any { it.item.fontWeight == FontWeight.Bold })
        assertTrue("bold in a list", spans("The build: it passes").any { it.item.fontWeight == FontWeight.Bold })
        assertTrue("italic", spans("Lint is red clean").any { it.item.fontStyle == FontStyle.Italic })
        assertTrue("struck", spans("Lint is red clean").any { it.item.textDecoration == TextDecoration.LineThrough })
        // The user's own message is Markdown too.
        assertTrue("the user's bold", spans("How is it going?").any { it.item.fontWeight == FontWeight.Bold })
        // The lists have their marks, the nested one inside its item.
        rule.onAllNodes(hasText("•") and hasAnyAncestor(hasTestTag("entry:2"))).assertCountEquals(2)
        rule.onAllNodes(hasText("1.") and hasAnyAncestor(hasTestTag("entry:2"))).assertCountEquals(1)
        // The heading is larger than the text.
        assertTrue("the heading is larger", fontSize("Next steps") > fontSize("Nothing else."))
    }

    /** The size of the type the text that reads [text] is laid out in, in sp. */
    private fun fontSize(text: String): Float {
        val out = mutableListOf<androidx.compose.ui.text.TextLayoutResult>()
        rule.onNodeWithText(text).fetchSemanticsNode().config[androidx.compose.ui.semantics.SemanticsActions.GetTextLayoutResult].action!!.invoke(out)
        return out.first().layoutInput.style.fontSize.value
    }

    /** The styles of the text that reads [text]. */
    private fun spans(text: String) =
        rule.onNodeWithText(text).fetchSemanticsNode().config[SemanticsProperties.Text].flatMap { it.spanStyles }
}
