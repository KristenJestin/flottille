package org.flottille.app

import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import androidx.activity.OnBackPressedDispatcher
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.click
import androidx.compose.ui.test.filterToOne
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.dp
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.time.Instant
import java.time.ZoneOffset
import kotlinx.coroutines.CompletableDeferred
import org.flottille.app.ui.Palette
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.Document
import org.flottille.core.DocumentAgainst
import org.flottille.core.DocumentAside
import org.flottille.core.DocumentCard
import org.flottille.core.DocumentChoice
import org.flottille.core.DocumentCompared
import org.flottille.core.DocumentPassage
import org.flottille.core.DocumentPiece
import org.flottille.core.DocumentRow
import org.flottille.core.DocumentText
import org.flottille.core.DocumentVersion
import org.flottille.core.DocumentWords
import org.flottille.core.Entry
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.flottille.core.Quote
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The documents a bot hands, on the phone (#2555, `docs/documents.md`, "On the phone"). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class DocumentsTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-27T14:15:00Z").toEpochMilli()

    private val choice = DocumentChoice(4, "Ada wrote meanwhile", listOf(DocumentPiece("I suggest **dropping** it.")), "Take Ada's", "Yours stays; Ada's is kept in version 2", "Ada's is in; yours is kept in version 2")

    private val week = DocumentText(
        "The week", "Ada", 2, byUser = false, at = now - 300_000, text = "# The week\n\nEleven **merged**.\n",
        passages = listOf(
            DocumentPassage("title", 1, markdown = "# The week", corrected = true, written = "The week"),
            DocumentPassage("text", markdown = "Eleven **merged**.", corrected = true, place = 1, written = "Eleven **merged**."),
            DocumentPassage("table", markdown = "| Project | Merged |\n|---|---|\n| app | 8 |"),
            DocumentPassage("text", markdown = "We keep it.", mine = true, choices = listOf(choice), corrected = true, place = 4, written = "We keep it."),
        ),
        versions = listOf(DocumentVersion(1, false, "First version", now - 900_000), DocumentVersion(2, false, "Numbers added", now - 300_000)),
        origin = "From the document «The week», version 2.",
    )

    private val changed = DocumentCompared(
        1, 2, "Numbers added",
        listOf(
            DocumentPassage("title", 1, markdown = "# The week"),
            DocumentPassage("text", words = listOf(DocumentWords("Ten", "removed"), DocumentWords("Eleven", "added"), DocumentWords(" merged.")), change = "changed"),
        ),
    )

    private fun phone(role: String = "controller", document: DocumentText = week): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = role, name = "pixel",
                machines = listOf(Machine("laptop", MachineState.Online, now)),
                bots = listOf(Bot("laptop", "b1", "Ada", colour = "#4f8cf7", default = true)),
            ),
        )
        phone.pages["b1"] = Conversation(
            "laptop", "b1", "Ada", "ask", false, child = false, ended = false, more = false,
            entries = listOf(
                Entry(1, "user", "Write me the summary of the week."),
                Entry(2, "document", "The week", document = DocumentCard("d1", "The week", "Summary", 1, "Ten merged.", "First version", newer = true)),
                Entry(3, "document", "The week", document = DocumentCard("d1", "The week", "Summary", 2, "Eleven merged.", "Numbers added")),
            ),
            children = emptyList(), bot = true, tasksRead = true,
            documentsRead = true,
            documents = listOf(
                Document("d1", "The week", "Summary", 2, byUser = false, at = now - 300_000, choices = 1),
                Document("d2", "Plan of the export", "Plan", 1, byUser = false, at = now - 26 * 3_600_000),
            ),
        )
        phone.documents["d1"] = document
        phone.versions[2L to DocumentAgainst.Handed] = changed
        phone.versions[2L to DocumentAgainst.Before] = changed
        phone.versions[1L to DocumentAgainst.Nothing] = DocumentCompared(null, 1, "First version", listOf(DocumentPassage("text", markdown = "Ten merged.")))
        phone.said[now - 300_000] = "14:10"
        phone.said[now - 900_000] = "14:00"
        return phone
    }

    private lateinit var back: OnBackPressedDispatcher
    private var shows by mutableStateOf(true)

    private fun start(phone: FakePhone): FakePhone {
        rule.setContent {
            back = LocalOnBackPressedDispatcherOwner.current!!.onBackPressedDispatcher
            if (shows) FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = SessionKey("laptop", "b1"))
        }
        rule.waitForIdle()
        return phone
    }

    private fun tap(tag: String) {
        rule.onNodeWithTag(tag).performClick()
        rule.waitForIdle()
    }

    private fun says(tag: String, text: String) = rule.onNodeWithTag(tag, useUnmergedTree = true).assertTextContains(text)

    private fun toasted(text: String) = rule.onNodeWithTag("toast").assertExists().also { rule.onNodeWithText(text).assertExists() }

    /** What went well is said, and not in the red of a failure (#2570). */
    private fun done(words: String) = rule.assertToast(words, if (dark()) Palette.Dark else Palette.Light, failed = false)

    private fun dark() = RuntimeEnvironment.getApplication().resources.configuration.isNightModeActive

    private fun type(words: String) {
        rule.onNodeWithTag("passage-field").performTextReplacement(words)
        rule.waitForIdle()
    }

    /** Typed at an earlier run of the app. */
    private fun typed(typed: Typed) {
        drafts().open(typed)
        drafts().type(typed)
    }

    private fun changed(phone: FakePhone, version: Long) {
        rule.runOnIdle {
            phone.state.value = phone.state.value.let { view ->
                val page = view.conversation!!
                view.copy(conversation = page.copy(documents = page.documents.map { if (it.id == "d1") it.copy(version = version, at = now) else it }))
            }
        }
        rule.waitForIdle()
    }

    private fun drafts() = Drafts(RuntimeEnvironment.getApplication())

    private fun passage(text: String) = rule.onAllNodesWithTag("passage").filterToOne(hasText(text, substring = true))

    private fun hold(text: String) {
        passage(text).performTouchInput { longClick() }
        rule.waitForIdle()
    }

    private fun clipboard() =
        (RuntimeEnvironment.getApplication().getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).primaryClip!!.getItemAt(0).text.toString()

    @Test
    fun the_phone_reads_a_document_from_its_card_with_its_versions() {
        val phone = start(phone())
        // The version before is a line; the last one is whole.
        rule.onNodeWithTag("document-former:d1:1").assertIsDisplayed()
        rule.onNodeWithTag("document-former:d1:2").assertDoesNotExist()
        says("document-said:d1", "Summary · version 2")
        rule.onNodeWithText("Eleven merged.").assertExists()

        tap("document-open:d1")
        rule.onNodeWithTag("document-page").assertIsDisplayed()
        says("document-version", "Version 2")
        // No mark of its Markdown is left.
        passage("Eleven merged.").assertIsDisplayed()
        // A table is not corrected here, and says so.
        passage("Project").performClick()
        done(TABLE_IN_WINDOW)

        // Its versions: the last says what it changed, the first what it said.
        tap("document-versions")
        rule.onNodeWithText("Ada, 14:10 · Numbers added", useUnmergedTree = true).assertExists()
        rule.onNodeWithText("Ada, 14:00 · as it was handed", useUnmergedTree = true).assertExists()
        tap("version:2")
        says("document-version", "1 → 2")
        says("document-compared", "Version 1 → 2: Numbers added")
        passage("TenEleven merged.").assertIsDisplayed()
        tap("document-versions")
        tap("version:1")
        says("document-compared", "Version 1, read only")
        passage("Ten merged.").assertIsDisplayed()

        // That one put back is a new one.
        tap("document-restore")
        assertEquals(listOf(1L), phone.restored)
        done("Version 1 is back, as version 3")
        rule.onNodeWithTag("document-compared").assertDoesNotExist()
        tap("document-back")
        rule.onNodeWithTag("document-page").assertDoesNotExist()

        // From the card, what changed; from its folded line, what it said then.
        tap("document-changes:d1")
        says("document-version", "1 → 2")
        tap("document-compare-close")
        says("document-version", "Version 2")
        tap("document-back")
        tap("document-former:d1:1")
        says("document-version", "Version 1")
    }

    @Test
    fun the_phone_keeps_or_takes_a_passage_both_wrote() {
        val phone = start(phone())
        tap("document-open:d1")
        rule.onNodeWithText("Ada wrote meanwhile").assertIsDisplayed()
        rule.onNodeWithText("I suggest dropping it.").assertIsDisplayed()
        // Refused, it is still to choose.
        phone.refusals["choosePassage"] = "laptop is not linked"
        tap("choice-keep:4")
        toasted("Not chosen: laptop is not linked")
        rule.onNodeWithTag("choice:4").assertIsDisplayed()
        phone.refusals.clear()

        tap("choice-take:4")
        assertEquals(listOf(4L to true), phone.chosen)
        done("Ada's is in; yours is kept in version 2")
        rule.onNodeWithTag("choice:4").assertDoesNotExist()
        passage("I suggest dropping it.").assertIsDisplayed()
    }

    @Test
    fun a_passage_kept_stays_and_the_other_words_fold_away() {
        val phone = start(phone())
        tap("document-open:d1")
        tap("choice-keep:4")
        assertEquals(listOf(4L to false), phone.chosen)
        done("Yours stays; Ada's is kept in version 2")
        rule.onNodeWithTag("choice:4").assertDoesNotExist()
        passage("We keep it.").assertIsDisplayed()
    }

    @Test
    fun the_phone_lists_the_documents_of_a_bot() {
        val phone = start(phone())
        tap("open-rail")
        rule.onNodeWithText("DOCUMENTS", useUnmergedTree = true).assertIsDisplayed()
        says("rail-documents-count", "2")
        says("rail-document-line:d1", "Summary · version 2, 5 min ago")
        says("rail-document-line:d2", "Plan · version 1, 1 d ago")
        val tops = listOf("d1", "d2").map { rule.onNodeWithTag("rail-document:$it").getBoundsInRoot().top.value }
        assertTrue("$tops", tops[0] < tops[1])
        tap("rail-document:d1")
        rule.onNodeWithTag("bot-rail-sheet").assertDoesNotExist()
        rule.onNodeWithTag("document-page").assertIsDisplayed()

        // Removed while it is read: it closes, saying why.
        phone.documents.clear()
        rule.runOnIdle { phone.state.value = phone.state.value.let { it.copy(conversation = it.conversation!!.copy(documents = emptyList())) } }
        rule.waitForIdle()
        rule.onNodeWithTag("document-page").assertDoesNotExist()
        toasted("This document was removed")
        tap("open-rail")
        says("documents-none", "No document yet. Ask Ada for a summary, a plan or a note.")
    }

    @Test
    fun a_document_of_a_machine_that_is_off_reads_from_its_last_copy() {
        val phone = start(phone())
        tap("document-open:d1")
        rule.onNodeWithTag("document-copy").assertDoesNotExist()
        // Its machine goes while it is read.
        link(phone, MachineState.Offline)
        says("document-copy", "laptop is offline since 14:15: this is its last copy, from 14:10. What you correct goes there once it is back.")
        passage("Eleven merged.").assertIsDisplayed()
        // What both wrote is there to choose, for when that machine is back.
        phone.waits = true
        tap("choice-keep:4")
        assertEquals(listOf(4L to false), phone.chosen)
        rule.onNodeWithTag("choice:4").assertDoesNotExist()
        tap("document-versions")
        says("versions-away", "laptop is offline since 14:15, and the versions of this document are there alone.")
        // It is back: the document is its own again.
        link(phone, MachineState.Online)
        rule.onNodeWithTag("document-copy").assertDoesNotExist()
        rule.onNodeWithTag("version:2").assertExists()
    }

    private fun link(phone: FakePhone, state: MachineState, hub: String = "") {
        rule.runOnIdle { phone.state.value = phone.state.value.copy(machines = listOf(Machine("laptop", state, now)), hub = hub) }
        rule.waitForIdle()
    }

    /** The phone alone lost its hub: nothing is known of the machine. */
    @Test
    fun a_phone_cut_from_its_hub_says_no_machine_is_off() {
        val phone = start(phone())
        tap("document-open:d1")
        link(phone, MachineState.Offline, hub = "the hub does not answer")
        says("document-copy", "laptop is not reachable: this is its last copy, from 14:10. What you correct goes there once it is back.")
    }

    /** The empty part of the header, the words said while it loads: a tap there is no tap on what is under. */
    @Test
    fun a_tap_on_the_page_never_falls_to_the_conversation_under_it() {
        val phone = phone()
        val held = CompletableDeferred<Unit>()
        phone.documentHeld = held
        start(phone)
        val under = listOf("document-changes:d1", "document-former:d1:1").map { rule.onNodeWithTag(it).getBoundsInRoot() }
        tap("document-open:d1")
        rule.onNodeWithText("Loading the document…").assertIsDisplayed()
        for (bounds in under) {
            rule.onNodeWithTag("document-page").performTouchInput { click(Offset(bounds.left.toPx() + 20f, bounds.top.toPx() + 20f)) }
            rule.waitForIdle()
        }
        held.complete(Unit)
        rule.waitForIdle()
        says("document-version", "Version 2")
        rule.onNodeWithTag("document-compared").assertDoesNotExist()
        assertEquals(emptyList<Long>(), phone.versionsAsked)
    }

    /** A machine of before lists none, and one that has not answered neither: nothing is said to ask the bot for. */
    @Test
    fun a_rail_has_no_documents_until_they_are_listed() {
        val phone = phone()
        val listed = phone.pages.getValue("b1")
        phone.pages["b1"] = listed.copy(documents = emptyList(), documentsRead = false)
        start(phone)
        tap("open-rail")
        rule.onNodeWithTag("rail-agents").assertIsDisplayed()
        rule.onNodeWithTag("rail-documents").assertDoesNotExist()
        rule.onNodeWithTag("documents-none").assertDoesNotExist()
        rule.runOnIdle { phone.state.value = phone.state.value.copy(conversation = listed.copy(documents = emptyList())) }
        rule.waitForIdle()
        rule.onNodeWithTag("rail-documents").assertIsDisplayed()
        rule.onNodeWithTag("documents-none", useUnmergedTree = true).assertExists()
    }

    @Test
    fun a_document_that_changes_slides_to_the_top_of_the_rail() {
        val phone = start(phone())
        tap("open-rail")
        rule.mainClock.autoAdvance = false
        rule.runOnIdle {
            phone.state.value = phone.state.value.let { view ->
                val page = view.conversation!!
                view.copy(conversation = page.copy(documents = page.documents.asReversed().map { if (it.id == "d2") it.copy(at = now) else it }))
            }
        }
        val before = rule.onNodeWithTag("rail-document:d2").getBoundsInRoot().top.value
        val tops = (1..30).map {
            rule.mainClock.advanceTimeByFrame()
            rule.onNodeWithTag("rail-document:d2").getBoundsInRoot().top.value
        }
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        val first = rule.onNodeWithTag("rail-document:d1").getBoundsInRoot().top.value
        assertTrue("$tops then d1 at $first", tops.last() < first && tops.last() < before)
        assertTrue("it goes there little by little: $before $tops", tops.distinct().size > 4)
    }

    @Test
    fun a_passage_is_corrected_in_place_and_marked_in_the_margin() {
        val phone = start(phone())
        tap("document-open:d1")
        val at = passage("Eleven merged.").getBoundsInRoot().top.value
        passage("Eleven merged.").performClick()
        rule.waitForIdle()
        // Where it stood, its Markdown typed, the caret at its end, the keyboard asked for.
        val field = rule.onNodeWithTag("passage-field").assertIsFocused().assertTextEquals("Eleven **merged**.")
        assertEquals(at, field.getBoundsInRoot().top.value, 12f)
        rule.onNodeWithText("Correcting this passage").assertIsDisplayed()

        // Cancelled, nothing of it stays.
        type("Nothing.")
        tap("correct-cancel")
        rule.onNodeWithTag("passage-field").assertDoesNotExist()
        rule.onNodeWithTag("correct-bar").assertDoesNotExist()
        passage("Eleven merged.").assertIsDisplayed()
        assertNull(drafts().typed("laptop", "d1"))

        val settling = CompletableDeferred<Unit>()
        phone.settling = settling
        passage("Eleven merged.").performClick()
        rule.waitForIdle()
        type("Twelve merged.")
        tap("correct-done")
        assertEquals(listOf(FakePhone.Corrected("d1", "The week", week.text, 1, "Twelve merged.")), phone.corrections)
        rule.onNodeWithTag("passage-field").assertDoesNotExist()
        passage("Twelve merged.").assertIsDisplayed().assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "You corrected this"))
        says("document-saved", "Saving…")
        rule.mainClock.autoAdvance = false
        rule.runOnUiThread { settling.complete(Unit) }
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(600)
        says("document-saved", "Saved")
        rule.mainClock.autoAdvance = true
        rule.waitUntil(5_000) { rule.onAllNodesWithTag("document-saved", useUnmergedTree = true).fetchSemanticsNodes().isEmpty() }
        assertNull(drafts().typed("laptop", "d1"))
    }

    /** Back closes the field, with what is typed in it, then the document; the arrow does both. */
    @Test
    fun back_closes_the_field_first_and_loses_nothing() {
        val phone = start(phone())
        tap("document-open:d1")
        passage("Eleven merged.").performClick()
        rule.waitForIdle()
        type("Twelve merged.")
        rule.runOnUiThread { back.onBackPressed() }
        rule.waitForIdle()
        rule.onNodeWithTag("document-page").assertIsDisplayed()
        assertEquals("Twelve merged.", phone.corrections.single().words)
        passage("Twelve merged.").performClick()
        rule.waitForIdle()
        type("Thirteen merged.")
        tap("document-back")
        rule.onNodeWithTag("document-page").assertDoesNotExist()
        assertEquals("Thirteen merged.", phone.corrections.last().words)
        // Typed as it was, it is no correction.
        tap("document-open:d1")
        passage("Thirteen merged.").performClick()
        rule.waitForIdle()
        tap("correct-done")
        assertEquals(2, phone.corrections.size)
    }

    @Test
    fun what_was_typed_is_there_after_the_app_was_killed_and_goes_once_linked() {
        // Typed in the text of before, which the bot changed since.
        val former = week.copy(text = "# The week\n\nTen merged.\n", passages = listOf(DocumentPassage("text", markdown = "Ten merged.", corrected = true, place = 1, written = "Ten merged.")))
        typed(Typed("laptop", "b1", "d1", "The week", former.text, 1, "Ten merged, and mine."))
        val phone = phone()
        phone.former[former.text] = former
        start(phone)
        tap("document-open:d1")
        rule.onNodeWithTag("passage-field").assertTextEquals("Ten merged, and mine.")
        // Not kept: it is in its field still, and says why.
        phone.refusals["correctDocument"] = "it cannot be kept on this phone: no space left"
        tap("correct-done")
        toasted("Not saved: it cannot be kept on this phone: no space left")
        rule.onNodeWithTag("passage-field").assertTextEquals("Ten merged, and mine.")
        assertEquals("Ten merged, and mine.", drafts().typed("laptop", "d1")?.words)
        phone.refusals.clear()
        tap("correct-done")
        assertEquals(FakePhone.Corrected("d1", "The week", former.text, 1, "Ten merged, and mine."), phone.corrections.single())
        assertNull(drafts().typed("laptop", "d1"))
        rule.onNodeWithTag("passage-field").assertDoesNotExist()
    }

    @Test
    fun a_version_that_comes_while_the_user_types_undoes_nothing() {
        val phone = start(phone())
        tap("document-open:d1")
        passage("Eleven merged.").performClick()
        rule.waitForIdle()
        type("Twelve")
        phone.documents["d1"] = week.copy(version = 3, text = "Other.", passages = listOf(DocumentPassage("text", markdown = "Other.", corrected = true, written = "Other.")))
        changed(phone, 3)
        rule.onNodeWithTag("passage-field").assertIsFocused().assertTextEquals("Twelve")
        passage("The week").assertIsDisplayed()
        // Cancelled, the page is the version that came.
        tap("correct-cancel")
        says("document-version", "Version 3")
        passage("Other.").assertIsDisplayed()
        rule.onNodeWithText("The week").assertDoesNotExist()
        assertEquals(emptyList<FakePhone.Corrected>(), phone.corrections)

        // Done, it is written from the text it was typed in, and the page goes on from the version that came.
        phone.documents["d1"] = week
        changed(phone, 4)
        passage("Eleven merged.").performClick()
        rule.waitForIdle()
        type("Twelve merged.")
        phone.documents["d1"] = week.copy(version = 3, text = "Other.", passages = listOf(DocumentPassage("text", markdown = "Other.", corrected = true, written = "Other.")))
        changed(phone, 5)
        tap("correct-done")
        assertEquals(week.text, phone.corrections.single().from)
        says("document-version", "Version 3")
    }

    @Test
    fun a_correction_for_a_machine_that_is_off_waits_and_is_said() {
        val phone = start(phone())
        tap("document-open:d1")
        link(phone, MachineState.Offline)
        phone.waits = true
        passage("Eleven merged.").performClick()
        rule.waitForIdle()
        type("Twelve merged.")
        tap("correct-done")
        says("document-copy", "laptop is offline since 14:15: this is its last copy, from 14:10. What you correct goes there once it is back.")
        passage("Twelve merged.").assertIsDisplayed()
        rule.onNodeWithTag("document-saved", useUnmergedTree = true).assertDoesNotExist()
        rule.onNodeWithTag("toast").assertDoesNotExist()
        // Said online, and silent all the same.
        link(phone, MachineState.Online)
        passage("Twelve merged.").performClick()
        rule.waitForIdle()
        type("Thirteen merged.")
        tap("correct-done")
        toasted("Not saved yet: it is kept on this phone, and sent again")
    }

    @Test
    fun words_no_machine_takes_are_said_until_the_user_lets_them_go() {
        val phone = start(phone())
        tap("document-open:d1")
        passage("Eleven merged.").performClick()
        rule.waitForIdle()
        type("Twelve merged.")
        // Removed on its machine while it is typed.
        phone.documents.clear()
        rule.runOnIdle { phone.state.value = phone.state.value.let { it.copy(conversation = it.conversation!!.copy(documents = emptyList())) } }
        rule.waitForIdle()
        rule.onNodeWithTag("document-page").assertDoesNotExist()
        says("aside-why", "What you wrote in “The week”. This document was removed.")
        says("aside-words", "Twelve merged.")
        assertEquals(1, phone.state.value.asides.size)
        assertNull(drafts().typed("laptop", "d1"))
        tap("aside-copy")
        assertEquals("Twelve merged.", clipboard())
        tap("aside-go")
        rule.onNodeWithTag("aside-sheet").assertDoesNotExist()
        assertEquals(emptyList<DocumentAside>(), phone.state.value.asides)
    }

    @Test
    fun words_typed_as_the_phone_leaves_its_hub_are_said() {
        typed(Typed("laptop", "b1", "d1", "The week", week.text, 1, "Twelve merged."))
        typed(Typed("server", "b2", "d3", "Notes", "One.\n", 0, "Two."))
        val phone = start(phone())
        // The server is none of the user's machines any more.
        says("aside-why", "What you wrote in “Notes”. server is no longer one of your machines.")
        tap("aside-go")
        rule.runOnIdle { phone.state.value = PhoneView(asides = phone.state.value.asides) }
        rule.waitForIdle()
        says("aside-words", "Twelve merged.")
        assertEquals(emptyList<Typed>(), drafts().typed())
    }

    /** The page reads again while the text a draft was typed in is: the draft is placed all the same, and is never erased. */
    @Test
    fun a_draft_is_placed_though_the_document_changes_as_it_is() {
        val former = week.copy(text = "Before.", passages = listOf(DocumentPassage("text", markdown = "Before.", corrected = true, written = "Before.")))
        typed(Typed("laptop", "b1", "d1", "The week", former.text, 0, "Before, mine."))
        val phone = phone()
        phone.former[former.text] = former
        val held = CompletableDeferred<Unit>()
        phone.typedInHeld = held
        start(phone)
        tap("document-open:d1")
        changed(phone, 3)
        assertEquals("the first was let go", 2, phone.typedInAsked)
        assertEquals("Before, mine.", drafts().typed("laptop", "d1")?.words)
        held.complete(Unit)
        rule.waitForIdle()
        rule.onNodeWithTag("passage-field").assertTextEquals("Before, mine.")
    }

    /** What is typed is a draft once the user pauses, and as the page goes; the text it is typed in, once, as the field opens. */
    @Test
    fun what_is_typed_is_a_draft_once_the_user_pauses_and_as_the_page_goes() {
        val phone = start(phone())
        tap("document-open:d1")
        passage("Eleven merged.").performClick()
        rule.waitForIdle()
        assertNull("nothing is typed yet", drafts().typed("laptop", "d1"))
        rule.mainClock.autoAdvance = false
        rule.onNodeWithTag("passage-field").performTextReplacement("Twelve")
        rule.mainClock.advanceTimeBy(100)
        assertNull(drafts().typed("laptop", "d1"))
        rule.mainClock.advanceTimeBy(400)
        assertEquals("Twelve" to week.text, drafts().typed("laptop", "d1")?.let { it.words to it.from })
        // Another page takes its place before the pause ends.
        rule.onNodeWithTag("passage-field").performTextReplacement("Twelve merged.")
        rule.runOnUiThread { shows = false }
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        assertEquals("Twelve merged.", drafts().typed("laptop", "d1")?.words)
        assertEquals(emptyList<FakePhone.Corrected>(), phone.corrections)
    }

    /** The line typed, Cancel and Done stay over the keyboard, with the largest text too. */
    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Config(fontScale = 2f)
    fun the_keyboard_hides_neither_the_line_typed_nor_the_buttons() {
        lateinit var view: android.view.View
        val long = (1..40).joinToString(" ") { "Sentence number $it of a long passage." }
        val passages = List(12) { DocumentPassage("text", markdown = "Passage $it.", corrected = true, place = it, written = "Passage $it.") } +
            DocumentPassage("text", markdown = long, corrected = true, place = 12, written = long)
        val phone = phone(document = week.copy(passages = passages))
        rule.setContent {
            view = androidx.compose.ui.platform.LocalView.current
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = SessionKey("laptop", "b1"))
        }
        rule.waitForIdle()
        tap("document-open:d1")
        rule.onNodeWithTag("document-text").performScrollToIndex(12)
        rule.waitForIdle()
        passage("Sentence number 1 of").performClick()
        rule.waitForIdle()
        val high = with(rule.density) { 320.dp.toPx() }.toInt()
        val insets = WindowInsetsCompat.Builder()
            .setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, high))
            .setVisible(WindowInsetsCompat.Type.ime(), true)
            .build()
        rule.runOnUiThread { ViewCompat.dispatchApplyWindowInsets(view, insets) }
        rule.waitForIdle()

        val field = rule.onNodeWithTag("passage-field").fetchSemanticsNode()
        val layouts = mutableListOf<TextLayoutResult>()
        field.config[SemanticsActions.GetTextLayoutResult].action?.invoke(layouts)
        val caret = layouts.single().getCursorRect(field.config[SemanticsProperties.TextSelectionRange].end)
        val list = rule.onNodeWithTag("document-text").fetchSemanticsNode().boundsInRoot
        val line = field.positionInRoot.y + caret.bottom
        assertTrue("the line at $line in $list", line <= list.bottom + 1f && line > list.top)
        val page = rule.onNodeWithTag("document-page").fetchSemanticsNode().boundsInRoot
        for (tag in listOf("correct-cancel", "correct-done")) {
            val bounds = rule.onNodeWithTag(tag).assertIsDisplayed().fetchSemanticsNode().boundsInRoot
            assertTrue("$tag $bounds in $page", bounds.right <= page.right && bounds.bottom <= page.bottom)
        }
    }

    /** The second tap waits for the document to be read again, which has nothing left to choose. */
    @Test
    fun keep_then_take_at_once_is_one_choice() {
        val phone = start(phone())
        tap("document-open:d1")
        val held = CompletableDeferred<Unit>()
        phone.documentHeld = held
        tap("choice-keep:4")
        tap("choice-take:4")
        assertEquals(listOf(4L to false), phone.chosen)
        done("Yours stays; Ada's is kept in version 2")
        held.complete(Unit)
        rule.waitForIdle()
        rule.onNodeWithTag("choice:4").assertDoesNotExist()
    }

    @Test
    fun a_table_taken_out_is_copied_with_its_words() {
        val phone = phone()
        fun row(vararg cells: String) = DocumentRow(cells.map { listOf(DocumentWords(it, "removed")) }, "removed")
        phone.versions[2L to DocumentAgainst.Handed] =
            changed.copy(passages = listOf(DocumentPassage("table", rows = listOf(row("Project", "Open"), row("app", "4")), change = "removed")))
        start(phone)
        tap("document-changes:d1")
        hold("Project")
        tap("passage-copy")
        assertEquals("Project | Open\napp | 4", clipboard())
    }

    @Test
    fun a_link_that_opens_nothing_says_why() {
        val links = listOf("[the plan](docs/plan.md)", "[below](#next)")
        start(phone(document = week.copy(passages = links.map { DocumentPassage("text", markdown = it) })))
        tap("document-open:d1")
        rule.onAllNodesWithTag("passage")[0].performTouchInput { click(Offset(60f, height / 2f)) }
        rule.waitForIdle()
        rule.onNodeWithText("Not opened: docs/plan.md is no file this agent showed").assertExists()
        rule.onAllNodesWithTag("passage")[1].performTouchInput { click(Offset(60f, height / 2f)) }
        rule.waitForIdle()
        rule.onNodeWithText("Not opened: #next is a place in this text, which has no link to it here").assertExists()
    }

    /** A table of hundreds of rows, in parts: those in sight alone composed, their columns one under the other. */
    @Test
    fun a_long_table_composes_what_is_in_sight_and_its_columns_stand_in_line() {
        fun rows(from: Int, to: Int) = (from..to).joinToString("\n") { "| ${if (it == 333) "the longest name of them all" else "row $it"} | $it |" }
        val head = "| Name | Number |\n|---|---|\n"
        val widest = head + rows(333, 333)
        val parts = (0 until 20).map { DocumentPassage("table", markdown = head + rows(it * 20 + 1, it * 20 + 20), goesOn = it > 0, more = it < 19, widest = widest) }
        start(phone(document = week.copy(passages = parts)))
        tap("document-open:d1")
        rule.onAllNodesWithText("Name", useUnmergedTree = true).assertCountEquals(1)
        val left = rule.onNodeWithText("Number", useUnmergedTree = true).getBoundsInRoot().left
        rule.onNodeWithTag("document-text").performScrollToIndex(16)
        rule.waitForIdle()
        rule.onNodeWithText("row 321", useUnmergedTree = true).assertIsDisplayed()
        // Its head is not said again.
        rule.onNodeWithText("Name", useUnmergedTree = true).assertDoesNotExist()
        assertEquals(left.value, rule.onNodeWithText("321", useUnmergedTree = true).getBoundsInRoot().left.value, 1f)
        assertTrue(rule.onAllNodesWithTag("passage").fetchSemanticsNodes().size < 8)
    }

    @Test
    fun a_passage_is_quoted_with_the_next_message_or_copied() {
        val phone = start(phone())
        tap("document-open:d1")
        hold("Eleven merged.")
        says("passage-words", "Eleven merged.")
        tap("passage-copy")
        assertEquals("Eleven merged.", clipboard())
        done(COPIED)
        hold("Eleven merged.")
        tap("passage-quote")
        rule.onNodeWithTag("document-page").assertDoesNotExist()
        rule.onNodeWithText("Quote 1").assertExists()
        tap("send")
        // Its last line leads back to it, on every client.
        assertEquals(listOf(Quote("Eleven merged.\n\nFrom the document «The week», version 2.", "", "", 0)), phone.sentToBots.single().quotes)
        assertEquals("[Quote 1]", phone.sentToBots.single().text)
    }

    @Test
    fun a_document_is_shared_by_the_phone_s_own_sheet() {
        start(phone())
        tap("document-open:d1")
        tap("document-share")
        tap("share-copy")
        assertEquals(week.text, clipboard())
        tap("document-share")
        tap("share-system")
        val chooser = shadowOf(RuntimeEnvironment.getApplication()).nextStartedActivity
        assertEquals(Intent.ACTION_CHOOSER, chooser.action)
        @Suppress("DEPRECATION")
        val sent = chooser.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
        assertEquals(week.text, sent.getStringExtra(Intent.EXTRA_TEXT))
        assertEquals("The week", sent.getStringExtra(Intent.EXTRA_SUBJECT))
    }

    @Test
    fun a_viewer_reads_a_document_and_changes_nothing_of_it() {
        start(phone(role = "viewer"))
        tap("document-changes:d1")
        rule.onNodeWithTag("document-restore").assertDoesNotExist()
        tap("document-compare-close")
        rule.onNodeWithTag("choice:4").assertIsDisplayed()
        rule.onNodeWithTag("choice-keep:4").assertDoesNotExist()
        passage("Eleven merged.").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("passage-field").assertDoesNotExist()
        hold("Eleven merged.")
        rule.onNodeWithTag("passage-quote").assertDoesNotExist()
        rule.onNodeWithTag("passage-copy").assertIsDisplayed()
    }

    @Test
    fun a_document_that_could_not_be_read_is_asked_again() {
        val phone = phone()
        phone.refusals["document"] = "the link to laptop ended before it answered"
        start(phone)
        tap("document-open:d1")
        rule.onNodeWithText("Not read: the link to laptop ended before it answered").assertIsDisplayed()
        phone.refusals.clear()
        tap("document-again")
        passage("Eleven merged.").assertIsDisplayed()
    }

    /** Two thousand passages, a long table among them: those in sight alone are composed, wherever it is scrolled. */
    @Test
    fun a_long_document_composes_what_is_in_sight() {
        val long = week.copy(passages = (1..2_000).map {
            if (it in 902..1_100) {
                DocumentPassage("table", markdown = "| A |\n|---|\n| Passage number $it. |", goesOn = it > 902, more = it < 1_100, widest = "| A |\n|---|\n| Passage number 1100. |")
            } else {
                DocumentPassage("text", markdown = "Passage number $it.")
            }
        })
        start(phone(document = long))
        tap("document-open:d1")
        for (at in listOf(0, 900, 1_000, 1_999)) {
            rule.onNodeWithTag("document-text").performScrollToIndex(at)
            rule.waitForIdle()
            passage("Passage number ${at + 1}.").assertIsDisplayed()
            val composed = rule.onAllNodesWithTag("passage").fetchSemanticsNodes().size
            assertTrue("$composed composed at $at", composed < 60)
        }
    }

    @Test
    fun a_screen_reader_hears_a_title_what_changed_and_how_to_quote() {
        start(phone())
        tap("document-changes:d1")
        val title = passage("The week").fetchSemanticsNode().config
        assertTrue(title.any { it.key.name == "Heading" })
        assertEquals("Quote or copy", title[SemanticsActions.OnLongClick].label)
        val spoken = SemanticsMatcher("says what was taken out") { node ->
            node.config.any { (key, value) -> key.name == "ContentDescription" && "$value".contains("taken out: Ten") }
        }
        rule.onNode(spoken).assertIsDisplayed()
    }

    @Test
    @Config(fontScale = 2f)
    fun the_buttons_of_a_document_stay_whole_with_the_largest_text() {
        start(phone())
        tap("document-changes:d1")
        val page = rule.onNodeWithTag("document-page").getBoundsInRoot()
        for (tag in listOf("document-restore", "document-compare-close", "document-versions", "document-share")) {
            val bounds = rule.onNodeWithTag(tag).assertIsDisplayed().getBoundsInRoot()
            assertTrue("$tag $bounds in $page", bounds.left >= page.left && bounds.right <= page.right)
        }
        tap("document-compare-close")
        rule.onNodeWithTag("document-text").performScrollToIndex(3)
        rule.waitForIdle()
        for (tag in listOf("choice-keep:4", "choice-take:4")) {
            val bounds = rule.onNodeWithTag(tag).getBoundsInRoot()
            assertTrue("$tag $bounds in $page", bounds.right <= page.right)
        }
    }
}
