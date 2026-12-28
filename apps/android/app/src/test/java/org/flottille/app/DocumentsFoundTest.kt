package org.flottille.app

import androidx.activity.OnBackPressedDispatcher
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.filterToOne
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasStateDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.app.ui.Palette
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.Document
import org.flottille.core.DocumentCard
import org.flottille.core.DocumentPassage
import org.flottille.core.DocumentText
import org.flottille.core.Entry
import org.flottille.core.Found
import org.flottille.core.FoundPiece
import org.flottille.core.KnownDocument
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.SessionRow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The documents out of their conversation, on the phone (#2589): found, listed in their project, removed. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class DocumentsFoundTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-28T14:15:00Z").toEpochMilli()
    private lateinit var back: OnBackPressedDispatcher

    private fun text(title: String, version: Long = 2) = DocumentText(
        title, "The agent", version, byUser = false, at = now - 300_000, text = "What the export needs.\n",
        passages = listOf(DocumentPassage("text", markdown = "What the export needs.", corrected = true, written = "What the export needs.")),
    )

    private fun known(id: String, title: String, machine: String, ago: Long) =
        KnownDocument(machine, "gone", "Plan · Fix the login", Document(id, title, "Plan", 2, byUser = false, at = now - ago))

    private fun found(document: String, title: String, machine: String, agent: String, page: Boolean) = Found(
        "Documents", machine, agent, listOf(FoundPiece(title.substringBefore("export")), FoundPiece("export", typed = true)),
        "Plan · Fix the login · on $machine", now - 300_000, document, page,
    )

    /** The bot Ada and a session of `app` on the server; two documents of closed sessions, one on the laptop. */
    private fun phone(role: String = "controller", laptop: MachineState = MachineState.Online): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = role, name = "pixel",
                machines = listOf(Machine("laptop", laptop, now), Machine("server", MachineState.Online, now)),
                bots = listOf(Bot("server", "b1", "Ada", colour = "#4f8cf7")),
                projects = listOf(Project("app", listOf(SessionRow("server", "a1", "Fix the login", "idle", now)), documents = 2)),
            ),
        )
        phone.closed["app"] = listOf(known("d1", "Plan of the export", "laptop", 300_000), known("d2", "The week", "server", 7_200_000))
        phone.pages["a1"] = Conversation(
            "server", "a1", "Fix the login", "ask", false, child = false, ended = false, more = false,
            entries = listOf(Entry(1, "document", "Notes", document = DocumentCard("d3", "Notes", "Plan", 1, "Three notes.", "First version"))),
            children = emptyList(), documentsRead = true,
            documents = listOf(Document("d3", "Notes for the export", "Plan", 1, byUser = false, at = now - 300_000)),
        )
        phone.documents["d1"] = text("Plan of the export")
        phone.documents["d2"] = text("The week", version = 1)
        phone.documents["d3"] = text("Notes for the export")
        phone.found = { typed ->
            if (!typed.contains("export")) {
                emptyList()
            } else {
                listOf(
                    found("d3", "Notes for the export", "server", "a1", page = true),
                    found("d1", "Plan of the export", "laptop", "gone", page = false),
                    Found("Sessions", "server", "a1", listOf(FoundPiece("Fix the login")), "app · on server", now),
                    Found("Bots", "server", "b1", listOf(FoundPiece("Ada")), "bot on server"),
                )
            }
        }
        return phone
    }

    private fun start(phone: FakePhone): FakePhone {
        rule.setContent {
            back = LocalOnBackPressedDispatcherOwner.current!!.onBackPressedDispatcher
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now })
        }
        rule.waitForIdle()
        tap("tab:sessions")
        return phone
    }

    private fun tap(tag: String) {
        rule.onNodeWithTag(tag).performClick()
        rule.waitForIdle()
    }

    private fun goBack() {
        rule.runOnIdle { back.onBackPressed() }
        rule.waitForIdle()
    }

    private fun type(words: String) {
        rule.onNodeWithTag("search").performTextReplacement(words)
        rule.waitForIdle()
    }

    private fun link(phone: FakePhone, laptop: MachineState) {
        rule.runOnIdle {
            phone.state.value = phone.state.value.let { it.copy(machines = it.machines.map { one -> if (one.name == "laptop") one.copy(state = laptop) else one }) }
        }
        rule.waitForIdle()
    }

    private fun bounds(tag: String): Rect = rule.onNodeWithTag(tag, useUnmergedTree = true).fetchSemanticsNode().run {
        Rect(positionInRoot.x, positionInRoot.y, positionInRoot.x + size.width, positionInRoot.y + size.height)
    }

    private fun toasted(words: String, failed: Boolean) = rule.assertToast(words, Palette.Light, failed)

    /** Opens the removal of the document on screen. */
    private fun askRemoval() {
        tap("document-more")
        tap("document-remove")
    }

    @Test
    fun the_search_finds_a_document() {
        start(phone())
        rule.onNodeWithTag("project:app").assertIsDisplayed()
        type("export")
        // In the window's order, each under its heading, in place of the list.
        rule.onNodeWithTag("project:app").assertDoesNotExist()
        val tags = listOf("found-group:Documents", "found:Documents:server:d3", "found:Documents:laptop:d1", "found-group:Sessions", "found:Sessions:server:a1", "found-group:Bots", "found:Bots:server:b1")
        val tops = tags.map { bounds(it).top }
        assertEquals("$tops", tops.sorted(), tops)
        rule.onNodeWithTag("found:Documents:laptop:d1")
            .assertTextContains("Plan of the export")
            .assertTextContains("Plan · Fix the login · on laptop · 5 min ago")

        // Of a session that is open, over its page.
        tap("found:Documents:server:d3")
        rule.onNodeWithTag("document-page").assertIsDisplayed()
        tap("document-back")
        rule.onNodeWithTag("page").assertIsDisplayed()
        goBack()

        // The search is as it was left; of one that is closed, over it.
        tap("found:Documents:laptop:d1")
        rule.onNodeWithTag("document-page").assertIsDisplayed()
        rule.onNodeWithTag("page").assertDoesNotExist()
        rule.onNodeWithTag("document-back").assert(hasContentDescription("Back to Sessions"))
        goBack()
        rule.onNodeWithTag("document-page").assertDoesNotExist()

        type("nowhere")
        rule.onNodeWithTag("search-nothing").assertTextEquals("Nothing matches what is typed.")
        // Back empties it, and the list is there again.
        goBack()
        rule.onNodeWithTag("project:app").assertIsDisplayed()
        rule.onNodeWithTag("search-clear").assertDoesNotExist()
        type("export")
        tap("search-clear")
        rule.onNodeWithTag("project:app").assertIsDisplayed()
    }

    @Test
    fun the_search_finds_a_document_of_a_machine_that_is_off() {
        start(phone(laptop = MachineState.Offline))
        type("export")
        tap("found:Documents:laptop:d1")
        rule.onNodeWithTag("document-copy").assertTextContains("laptop is offline since 14:15: this is its last copy", substring = true)
        rule.onAllNodesWithTag("passage").filterToOne(hasText("What the export needs.")).assertIsDisplayed()
    }

    @Test
    fun the_documents_of_a_closed_session_are_in_its_project() {
        val phone = start(phone())
        rule.onNodeWithTag("documents:app").assertTextContains("Documents of closed sessions").assertTextContains("2").assert(hasStateDescription("Folded"))
        assertTrue(bounds("documents:app").top > bounds("session:server:a1").top)
        rule.onNodeWithTag("closed-document:laptop:d1").assertDoesNotExist()

        tap("documents:app")
        rule.onNodeWithTag("documents:app").assert(hasStateDescription("Unfolded"))
        rule.onNodeWithTag("closed-document:laptop:d1")
            .assertTextContains("Plan of the export")
            .assertTextContains("Plan · Fix the login · 5 min ago")
            .assert(hasContentDescription("laptop, online", substring = true))
        assertTrue(bounds("closed-document:laptop:d1").top < bounds("closed-document:server:d2").top)

        // Its session is known no more: it opens over the list, with nobody to quote it to.
        tap("closed-document:laptop:d1")
        rule.onNodeWithTag("document-page").assertIsDisplayed()
        rule.onNodeWithTag("page").assertDoesNotExist()
        goBack()
        rule.onNodeWithTag("closed-document:laptop:d1").assertIsDisplayed()

        // A project whose sessions are all closed is there for its documents.
        rule.runOnIdle { phone.state.value = phone.state.value.let { it.copy(projects = it.projects.map { one -> one.copy(sessions = emptyList()) }) } }
        rule.waitForIdle()
        rule.onNodeWithTag("closed-document:server:d2").assertIsDisplayed()
        // With none, the line goes.
        rule.runOnIdle { phone.state.value = phone.state.value.let { it.copy(documentsChanged = 9, projects = it.projects.map { one -> one.copy(documents = 0) }) } }
        rule.waitForIdle()
        rule.onNodeWithTag("documents:app").assertDoesNotExist()
    }

    @Test
    fun the_user_removes_a_document_once_confirmed() {
        val phone = start(phone())
        tap("documents:app")
        tap("closed-document:laptop:d1")
        askRemoval()
        rule.onNodeWithText("Remove Plan of the export?").assertIsDisplayed()
        rule.onNodeWithText("Its text and all its versions go, for good. Its card in the conversation stays, and no longer opens.").assertIsDisplayed()
        rule.onNodeWithTag("confirm").assertTextEquals("Remove document")
        // Not yet.
        rule.onNodeWithText("Cancel").performClick()
        rule.waitForIdle()
        assertTrue(phone.documentsRemoved.isEmpty())
        rule.onNodeWithTag("document-page").assertIsDisplayed()

        phone.refusals["removeDocument"] = "the store is full"
        askRemoval()
        tap("confirm")
        toasted("Not removed: the store is full", failed = true)
        rule.onNodeWithTag("document-page").assertIsDisplayed()
        phone.refusals.clear()

        askRemoval()
        tap("confirm")
        assertEquals(listOf("laptop:d1"), phone.documentsRemoved)
        rule.onNodeWithTag("document-page").assertDoesNotExist()
        toasted("Removed Plan of the export", failed = false)
        rule.onNodeWithTag("closed-document:laptop:d1").assertDoesNotExist()
        rule.onNodeWithTag("closed-document:server:d2").assertIsDisplayed()

        // One of a single version has no others to lose.
        tap("closed-document:server:d2")
        askRemoval()
        rule.onNodeWithText("Its text goes, for good. Its card in the conversation stays, and no longer opens.").assertIsDisplayed()
    }

    @Test
    fun the_user_removes_a_document_of_an_open_session_from_its_page() {
        val phone = start(phone())
        type("export")
        tap("found:Documents:server:d3")
        askRemoval()
        tap("confirm")
        assertEquals(listOf("server:d3"), phone.documentsRemoved)
        rule.onNodeWithTag("document-page").assertDoesNotExist()
        toasted("Removed Notes for the export", failed = false)
        rule.onNodeWithTag("page").assertIsDisplayed()
    }

    @Test
    fun a_document_of_a_machine_that_is_off_is_not_removed_and_says_so() {
        val phone = start(phone(laptop = MachineState.Offline))
        tap("documents:app")
        tap("closed-document:laptop:d1")
        askRemoval()
        rule.onNodeWithTag("document-remove-off", useUnmergedTree = true).assertTextEquals("laptop is offline since 14:15: it is removed there.")
        rule.onNodeWithTag("confirm").assertIsNotEnabled().performClick()
        rule.waitForIdle()
        assertTrue(phone.documentsRemoved.isEmpty())
        // It is back while it is asked.
        link(phone, MachineState.Online)
        rule.onNodeWithTag("document-remove-off", useUnmergedTree = true).assertDoesNotExist()
        rule.onNodeWithTag("confirm").assertIsEnabled()
        tap("confirm")
        assertEquals(listOf("laptop:d1"), phone.documentsRemoved)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Config(fontScale = 2f)
    fun the_buttons_of_the_confirmation_stand_one_under_the_other_in_a_large_text() {
        start(phone())
        tap("documents:app")
        tap("closed-document:laptop:d1")
        askRemoval()
        val cancel = rule.onNodeWithText("Cancel").fetchSemanticsNode().run { positionInRoot.y + size.height }
        assertTrue("$cancel, ${bounds("confirm")}", bounds("confirm").top >= cancel)
    }

    @Test
    fun a_viewer_removes_no_document() {
        start(phone(role = "viewer"))
        tap("documents:app")
        tap("closed-document:laptop:d1")
        rule.onNodeWithTag("document-page").assertIsDisplayed()
        rule.onNodeWithTag("document-more").assertDoesNotExist()
    }

    @Test
    fun words_typed_in_a_document_removed_elsewhere_are_said_with_no_page_open() {
        val drafts = Drafts(RuntimeEnvironment.getApplication())
        val typed = Typed("laptop", "gone", "d1", "Plan of the export", "What the export needs.\n", 0, "What it lacks.")
        drafts.open(typed)
        drafts.type(typed)
        val phone = start(phone())
        assertTrue("it is there still", phone.state.value.asides.isEmpty())
        rule.runOnIdle {
            phone.goneDocuments += "d1"
            phone.state.value = phone.state.value.copy(documentsChanged = 1)
        }
        rule.waitForIdle()
        rule.onNodeWithTag("aside-words").assertTextEquals("What it lacks.")
        assertNull(drafts.typed("laptop", "d1"))
    }

    @Test
    fun a_toast_stands_over_cancel_and_done() {
        val phone = start(phone())
        tap("documents:app")
        tap("closed-document:laptop:d1")
        rule.onAllNodesWithTag("passage").filterToOne(hasText("What the export needs.")).performClick()
        rule.waitForIdle()
        rule.runOnIdle { phone.state.value = phone.state.value.copy(said = listOf("The sessions of laptop could not be read whole")) }
        rule.waitForIdle()
        val (toast, bar) = bounds("toast") to bounds("correct-bar")
        assertTrue("$toast, $bar", toast.bottom <= bar.top)
        assertTrue("it is in sight", toast.top > bounds("document-versions").bottom)
        rule.onNodeWithTag("correct-done").assertIsEnabled()
        // Over a page's document the composer under it has no say: at the bottom once the field is closed.
        tap("correct-cancel")
        val floor = rule.onNodeWithTag("document-page").fetchSemanticsNode().size.height
        assertTrue("${bounds("toast")}, $floor", bounds("toast").bottom > floor - 100)
    }
}
