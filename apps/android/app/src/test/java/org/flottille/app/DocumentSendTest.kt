package org.flottille.app

import android.content.Intent
import androidx.activity.OnBackPressedDispatcher
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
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
import org.flottille.core.DocumentSend
import org.flottille.core.DocumentText
import org.flottille.core.Entry
import org.flottille.core.FoundPiece
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Part
import org.flottille.core.PhoneView
import org.flottille.core.QuotedDocument
import org.flottille.core.SendAct
import org.flottille.core.SendFound
import org.flottille.core.SendRow
import org.flottille.core.SendSaid
import org.flottille.core.SendStep
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A document sent to a ticket or a pull request, and its passages found from their quotes (#2607): the sheet draws what the core holds. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class DocumentSendTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-28T14:15:00Z").toEpochMilli()
    private lateinit var back: OnBackPressedDispatcher
    private val browsed = mutableListOf<String>()

    private val origin = "From the document «The week», version 2."
    private val lines = (1..40).map { "Line $it of the week." }

    private fun phone(role: String = "controller", project: String = ""): FakePhone {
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
                Entry(1, "document", "The week", document = DocumentCard("d1", "The week", "Summary", 2, "Forty lines.", "First version")),
                Entry(2, "user", "Which?", parts = listOf(Part("", 1, "Line 30 of the week.\n\n$origin", ofDocument = true), Part(" Which?"))),
            ),
            children = emptyList(), bot = true, tasksRead = true, documentsRead = true,
            documents = listOf(Document("d1", "The week", "Summary", 2, byUser = false, at = now)),
        )
        phone.documents["d1"] = DocumentText(
            "The week", "Ada", 2, byUser = false, at = now, text = lines.joinToString("\n\n"),
            passages = lines.mapIndexed { at, line -> DocumentPassage("text", markdown = line, corrected = true, place = at, written = line) },
            project = project, origin = origin,
        )
        phone.quotedFrom["Line 30 of the week.\n\n$origin"] = QuotedDocument.There("d1", "Line 30 of the week.")
        phone.sendFinds = { typed ->
            when {
                phone.documentSending.step == SendStep.Project -> SendFound(listOf(SendRow("project-laptop-app", "Projects", "project", listOf(FoundPiece("app")), "on laptop")))
                typed == "nowhere" -> SendFound(nothing = "Nothing matches what is typed.")
                phone.documentSending.reading -> SendFound()
                else -> SendFound(
                    listOf(
                        SendRow("ticket-.-21", "Tickets", "ticket", listOf(FoundPiece("Keep the old "), FoundPiece("export", typed = true), FoundPiece("?")), "#21 · open"),
                        SendRow("pull-.-12", "Pull requests", "pull", listOf(FoundPiece("The export waits")), "#12 · open"),
                    ),
                )
            }
        }
        return phone
    }

    private val tunnels = object : TunnelHost {
        override fun keepForBrowser(opened: org.flottille.core.OpenedTunnel) = Unit

        override fun browse(url: String) {
            browsed += url
        }
    }

    private fun start(phone: FakePhone): FakePhone {
        rule.setContent {
            back = LocalOnBackPressedDispatcherOwner.current!!.onBackPressedDispatcher
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }, open = SessionKey("laptop", "b1"), tunnels = tunnels)
        }
        rule.waitForIdle()
        return phone
    }

    private fun tap(tag: String) {
        rule.onNodeWithTag(tag).performClick()
        rule.waitForIdle()
    }

    private fun FakePhone.now(change: (DocumentSend) -> DocumentSend) {
        rule.runOnIdle { sends(change) }
        rule.waitForIdle()
    }

    private fun shares() {
        tap("document-open:d1")
        tap("document-share")
    }

    /** The laptop goes off while its document is open. */
    private fun off(phone: FakePhone) {
        rule.runOnIdle { phone.state.value = phone.state.value.copy(machines = listOf(Machine("laptop", MachineState.Offline, now))) }
        rule.waitForIdle()
    }

    private val items = DocumentSend(opened = 1, step = SendStep.Item, place = "project-laptop-app", heading = "Send to a ticket or a pull request", cancel = "Cancel", title = "The week", document = "Its text")

    private fun exact(kind: String = "ticket", label: String = "#21") = items.copy(
        step = SendStep.Text, heading = "Comment on the $kind $label?", sentence = "The week, version 2. Everyone who reads $label will see it.",
        text = "The exact text.\n\nMasked: ••••", act = SendAct.Send, actSaid = "Send the comment", ready = true, url = "https://forge.test/21",
    )

    private fun bottom(tag: String) = rule.onNodeWithTag(tag).fetchSemanticsNode().run { positionInRoot.y + size.height }

    private fun top(tag: String) = rule.onNodeWithTag(tag).fetchSemanticsNode().positionInRoot.y

    @Test
    fun a_document_is_sent_to_a_ticket_once_its_exact_text_was_confirmed() {
        val phone = start(phone(project = "app"))
        shares()
        rule.onNodeWithTag("share-send").assertTextContains("Send to a ticket or a pull request…")
        tap("share-send")
        rule.onNodeWithTag("share-sheet").assertDoesNotExist()
        assertEquals(listOf("document laptop:app:The week:2"), phone.sendAsked)
        phone.now { items.copy(reading = true) }
        rule.onNodeWithTag("send-reading").assertIsDisplayed()
        phone.now { items }
        rule.onNodeWithTag("send-reading").assertDoesNotExist()
        rule.onNodeWithTag("send:ticket-.-21").assertTextContains("Keep the old export?").assertTextContains("#21 · open")
        rule.onNodeWithTag("send-field").performTextReplacement("nowhere")
        rule.waitForIdle()
        rule.onNodeWithTag("send-nothing").assertTextEquals("Nothing matches what is typed.")
        rule.onNodeWithTag("send:ticket-.-21").assertDoesNotExist()
        rule.onNodeWithTag("send-field").performTextReplacement("export")
        rule.waitForIdle()
        tap("send:ticket-.-21")
        assertEquals("choose ticket-.-21", phone.sendAsked.last())

        phone.now { exact() }
        rule.onNodeWithText("Comment on the ticket #21?").assertIsDisplayed()
        rule.onNodeWithText("The week, version 2. Everyone who reads #21 will see it.").assertIsDisplayed()
        // The text is in sight over the button, line by line.
        rule.onNodeWithText("The exact text.").assertIsDisplayed()
        rule.onNodeWithText("Masked: ••••").assertIsDisplayed()
        assertTrue(bottom("send-text") <= top("send-act"))
        assertTrue("post" !in phone.sendAsked)
        // Android's Back is the step before, where what was typed is there again.
        rule.runOnIdle { back.onBackPressed() }
        rule.waitForIdle()
        assertEquals("back", phone.sendAsked.last())
        phone.now { items }
        rule.onNodeWithTag("send-field").assertTextEquals("export")
        phone.now { exact() }
        rule.onNodeWithTag("send-act").assertTextEquals("Send the comment")
        tap("send-act")
        assertEquals("post", phone.sendAsked.last())
        phone.now { it.copy(actSaid = "Sending…", ready = false) }
        rule.onNodeWithTag("send-act").assertTextEquals("Sending…").assertIsNotEnabled()

        phone.now { DocumentSend(said = SendSaid("Sent to #21: The week, version 2", failed = false)) }
        rule.onNodeWithTag("send-sheet").assertDoesNotExist()
        rule.assertToast("Sent to #21: The week, version 2", Palette.Light, failed = false)
        assertEquals("it is said once", null, phone.documentSending.said)
        rule.onNodeWithTag("document-page").assertIsDisplayed()
    }

    @Test
    fun a_document_is_sent_to_a_pull_request_once_its_exact_text_was_confirmed() {
        val phone = start(phone(project = "app"))
        phone.now { items }
        tap("send:pull-.-12")
        assertEquals("choose pull-.-12", phone.sendAsked.last())
        phone.now { exact("pull request", "#12") }
        rule.onNodeWithText("Comment on the pull request #12?").assertIsDisplayed()
        // Refused, it says why and may be sent.
        phone.now { it.copy(problem = "Nothing was sent: the pull request is locked") }
        rule.onNodeWithTag("send-problem").assertTextEquals("Nothing was sent: the pull request is locked")
        rule.onNodeWithTag("send-act").assertIsEnabled()
        tap("send-cancel")
        assertEquals("close", phone.sendAsked.last())
        rule.onNodeWithTag("send-sheet").assertDoesNotExist()
    }

    @Test
    fun a_text_too_long_for_its_ticket_is_said_before_it_is_sent() {
        val phone = start(phone(project = "app"))
        val why = "The text is 68,943 characters long, and a comment on GitHub holds 65,536 at most. Share its Markdown to keep it as a file, or copy the part that matters."
        phone.now { exact().copy(problem = why, act = SendAct.Share, actSaid = "Share…") }
        rule.onNodeWithTag("send-problem").assertTextEquals(why)
        tap("send-act")
        val chooser = shadowOf(RuntimeEnvironment.getApplication()).nextStartedActivity
        @Suppress("DEPRECATION")
        val sent = chooser.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
        assertEquals("Its text", sent.getStringExtra(Intent.EXTRA_TEXT))
        assertEquals(listOf("close"), phone.sendAsked)
    }

    @Test
    fun a_bot_s_document_asks_for_its_project_first() {
        // Another machine may send it: that of the bot is off.
        val phone = start(phone())
        tap("document-open:d1")
        off(phone)
        tap("document-share")
        rule.onNodeWithTag("share-send").assertIsEnabled()
        tap("share-send")
        assertEquals(listOf("document laptop::The week:2"), phone.sendAsked)
        phone.now { items.copy(step = SendStep.Project, place = "", heading = "Send to a ticket or a pull request: which project?") }
        rule.onNodeWithText("Send to a ticket or a pull request: which project?").assertIsDisplayed()
        rule.onNodeWithTag("send:project-laptop-app").assertTextContains("on laptop")
        tap("send:project-laptop-app")
        assertEquals("choose project-laptop-app", phone.sendAsked.last())
        // What could not be read is asked again.
        phone.now { items.copy(problem = "laptop is not linked: its link ended") }
        rule.onNodeWithTag("send-refused").assertTextEquals("laptop is not linked: its link ended")
        tap("send-again")
        assertEquals("again", phone.sendAsked.last())
    }

    @Test
    fun a_comment_that_may_have_been_sent_is_not_sent_again() {
        val phone = start(phone(project = "app"))
        val lost = "It may have been sent: its answer was lost. Look at #21 before you send it again."
        phone.now { exact().copy(problem = lost, act = SendAct.Open, actSaid = "Open #21", cancel = "Close") }
        rule.onNodeWithTag("send-problem").assertTextEquals(lost)
        rule.onNodeWithTag("send-cancel").assertTextEquals("Close")
        rule.onNodeWithTag("send-act").assertTextEquals("Open #21")
        tap("send-act")
        assertEquals(listOf("https://forge.test/21"), browsed)
        assertTrue(phone.sendAsked.isEmpty())
        // Closed meanwhile, or the app put aside, it is said over the page.
        phone.now { DocumentSend(said = SendSaid(lost, failed = true)) }
        rule.assertToast(lost, Palette.Light, failed = true)
    }

    @Test
    fun a_document_whose_machine_is_off_is_not_sent_and_says_so() {
        val phone = start(phone(project = "app"))
        tap("document-open:d1")
        off(phone)
        tap("document-share")
        rule.onNodeWithTag("share-send").assertIsNotEnabled().assertTextContains("laptop is offline since 14:15: it is sent from there")
        assertTrue(phone.sendAsked.isEmpty())
    }

    @Test
    fun a_viewer_sends_no_document() {
        start(phone(role = "viewer"))
        shares()
        rule.onNodeWithTag("share-copy").assertIsDisplayed()
        rule.onNodeWithTag("share-send").assertDoesNotExist()
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Config(fontScale = 2f)
    fun the_buttons_stand_one_under_the_other_in_a_large_text_and_the_exact_text_stays_in_sight() {
        val phone = start(phone(project = "app"))
        phone.now { exact().copy(text = lines.joinToString("\n")) }
        assertTrue(top("send-act") >= bottom("send-cancel"))
        rule.onNodeWithText("Line 1 of the week.").assertIsDisplayed()
        rule.onNodeWithTag("send-act").assertIsDisplayed()
    }

    @Test
    fun a_passage_quoted_leads_back_to_its_document() {
        val phone = start(phone())
        val chip = { rule.onNodeWithTag("sent-quote:1", useUnmergedTree = true).assert(hasClickAction()).performClick() }
        // The light goes by itself: the clock is held to see it.
        rule.mainClock.autoAdvance = false
        chip()
        rule.mainClock.advanceTimeBy(1_200)
        rule.onNodeWithTag("document-page").assertIsDisplayed()
        rule.onNodeWithTag("passage-at:29", useUnmergedTree = true).assertIsDisplayed().assertIsSelected()
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        rule.onNodeWithTag("toast").assertDoesNotExist()
        tap("document-back")

        // Written otherwise since: it opens, and says so.
        phone.documents["d1"] = phone.documents.getValue("d1").copy(text = "Nothing of it.", passages = listOf(DocumentPassage("text", markdown = "Nothing of it.")))
        chip()
        rule.waitForIdle()
        rule.onNodeWithTag("document-page").assertIsDisplayed()
        rule.assertToast("That passage changed since. The document says something else there now.", Palette.Light, failed = false)
        tap("document-back")

        // Gone: nothing opens.
        phone.quotedFrom.replaceAll { _, _ -> QuotedDocument.Gone("That document is no longer here: The week") }
        chip()
        rule.waitForIdle()
        rule.onNodeWithTag("document-page").assertDoesNotExist()
        rule.assertToast("That document is no longer here: The week", Palette.Light, failed = true)
        rule.onNode(hasText("Which?", substring = true)).assertIsDisplayed()
    }
}
