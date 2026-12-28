package org.flottille.app

import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertTextContains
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
import androidx.compose.ui.test.performTouchInput
import java.time.Instant
import java.time.ZoneOffset
import kotlinx.coroutines.CompletableDeferred
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.Document
import org.flottille.core.DocumentAgainst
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
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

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
            DocumentPassage("title", 1, markdown = "# The week"),
            DocumentPassage("text", markdown = "Eleven **merged**."),
            DocumentPassage("table", markdown = "| Project | Merged |\n|---|---|\n| app | 8 |"),
            DocumentPassage("text", markdown = "We keep it.", mine = true, choices = listOf(choice)),
        ),
        versions = listOf(DocumentVersion(1, false, "First version", now - 900_000), DocumentVersion(2, false, "Numbers added", now - 300_000)),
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

    private fun start(phone: FakePhone): FakePhone {
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = SessionKey("laptop", "b1"))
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
        // It is not corrected here yet, and says so.
        passage("Eleven merged.").performClick()
        toasted(CORRECTED_IN_WINDOW)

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
        toasted("Version 1 is back, as version 3")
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
        toasted("Ada's is in; yours is kept in version 2")
        rule.onNodeWithTag("choice:4").assertDoesNotExist()
        passage("I suggest dropping it.").assertIsDisplayed()
    }

    @Test
    fun a_passage_kept_stays_and_the_other_words_fold_away() {
        val phone = start(phone())
        tap("document-open:d1")
        tap("choice-keep:4")
        assertEquals(listOf(4L to false), phone.chosen)
        toasted("Yours stays; Ada's is kept in version 2")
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
        says("document-copy", "laptop is offline since 14:15: this is its last copy, from 14:10.")
        passage("Eleven merged.").assertIsDisplayed()
        // What both wrote is there to read, and chosen once that machine is back.
        rule.onNodeWithTag("choice:4").assertIsDisplayed()
        rule.onNodeWithTag("choice-keep:4").assertDoesNotExist()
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
        says("document-copy", "laptop is not reachable: this is its last copy, from 14:10.")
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
        toasted("Yours stays; Ada's is kept in version 2")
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
        hold("Eleven merged.")
        tap("passage-quote")
        rule.onNodeWithTag("document-page").assertDoesNotExist()
        rule.onNodeWithText("Quote 1").assertExists()
        tap("send")
        assertEquals(listOf(Quote("Eleven merged.", "", "", 0)), phone.sentToBots.single().quotes)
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
