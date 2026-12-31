package org.flottille.app

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.onAllNodesWithText
import java.time.ZoneOffset
import org.flottille.core.Argument
import org.flottille.core.Ask
import org.flottille.core.AskOption
import org.flottille.core.AskQuestion
import org.flottille.core.Child
import org.flottille.core.Conversation
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.Reply
import org.flottille.core.Request
import org.flottille.core.SessionRow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The cards of what waits for the user, on the page of who asks (`docs/remote.md`, "The Android app"):
 * what they say, and what answering them does.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class WaitingTest {
    @get:Rule
    val rule = createComposeRule()

    private val opened = mutableListOf<Pair<String, String>>()

    /** The app on the page of [open], of the server unless it says its machine. */
    private fun start(phone: FakePhone, open: SessionKey = SessionKey("server", "a1")) {
        for (agent in listOf("a1", "b1")) {
            phone.pages[agent] = Conversation(
                if (agent == "a1") "server" else "laptop", agent, "Fix the build", "ask", working = false, child = false, ended = false, more = false,
                entries = emptyList(), children = listOf(Child("c7", "Check the tests", "reads", "helper", 1)),
            )
        }
        rule.setContent {
            FlottilleApp(
                phone = phone,
                deviceName = "pixel",
                zone = ZoneOffset.UTC,
                onOpenSession = { machine, agent -> opened += machine to agent },
                open = open,
            )
        }
    }

    private fun request(machine: String, number: Long, agent: String, call: String, at: Long = 0, session: String = agent, child: String = "") =
        Request(
            machine = machine,
            number = number,
            agent = agent,
            tool = "run",
            kind = "call",
            call = call,
            arguments = listOf(Argument("command", call)),
            base = false,
            judgement = "",
            why = "run asks in Ask mode",
            always = "",
            source = "asked by the conversation · #$number",
            says = emptyList(),
            at = at,
            session = session,
            child = child,
        )

    private fun ask(machine: String, agent: String, asked: Long, question: String, at: Long = 0) =
        Ask(
            machine = machine,
            agent = agent,
            asked = asked,
            question = question,
            questions = listOf(AskQuestion(question, listOf(AskOption("Yes", ""), AskOption("No", "")), multiple = false)),
            at = at,
        )

    private fun joined(requests: List<Request> = emptyList(), asks: List<Ask> = emptyList()) = PhoneView(
        role = "controller",
        name = "pixel",
        machines = listOf(Machine("server", MachineState.Online, 0), Machine("laptop", MachineState.Online, 0)),
        projects = listOf(
            Project(
                "alpha",
                listOf(
                    SessionRow("server", "a1", "Fix the build", "working", 300, waiting = requests.isNotEmpty() || asks.isNotEmpty()),
                    SessionRow("laptop", "b1", "Write the notes", "idle", 200),
                ),
            ),
        ),
        requests = requests,
        asks = asks,
    )

    @Test
    fun a_request_is_answered_on_its_card() {
        val phone = FakePhone(joined(requests = listOf(request("server", 4, "a1", "cargo test -p flottille"))))
        start(phone)

        // The whole call in sight.
        assertTrue("cargo test -p flottille" in shown("request:4"))
        rule.onNodeWithTag("allow:4").performClick()
        rule.waitForIdle()
        assertEquals(listOf(Triple("server", 4L, true)), phone.allowed)
        // The machine decided it: the card leaves.
        phone.state.value = phone.state.value.copy(requests = emptyList())
        rule.waitForIdle()
        rule.onNodeWithTag("request:4").assertDoesNotExist()
    }

    @Test
    fun a_question_is_answered_on_its_card() {
        val phone = FakePhone(joined(asks = listOf(ask("laptop", "b1", 7, "Ship it tonight?"))))
        start(phone, SessionKey("laptop", "b1"))

        assertTrue("Ship it tonight?" in shown("ask:7"))
        rule.onNodeWithTag("option:0:Yes").performClick()
        rule.onNodeWithTag("ask-answer").performClick()
        rule.waitForIdle()
        assertEquals(listOf(FakePhone.AskAnswered("laptop", "b1", 7, listOf(Reply(listOf("Yes"), "")))), phone.askAnswers)
    }

    @Test
    fun a_request_says_what_it_does_and_its_button_the_action() {
        val stated = request("server", 4, "a1", "rm -r out").copy(
            title = "Delete 214 files?",
            does = "Everything in the folder “out” is deleted.",
            button = "Delete them",
            undone = "Can be undone",
            saysWho = "Otto says",
            said = "Nobody opens them.",
        )
        val phone = FakePhone(joined(requests = listOf(stated, request("server", 5, "a1", "git push"))))
        start(phone)

        val card = shown("request:4")
        for (said in listOf("Delete 214 files?", "Everything in the folder “out” is deleted.", "Can be undone", "Otto says", "Nobody opens them.", "rm -r out")) {
            assertTrue("$said in $card", said in card)
        }
        rule.onNodeWithTag("allow:4").assertTextContains("Delete them")
        // One of a machine of before says what it said.
        rule.onNodeWithTag("allow:5").assertTextContains("Allow")
    }

    @Test
    fun a_request_answered_elsewhere_while_tapping_says_so_and_folds() {
        val phone = FakePhone(joined(requests = listOf(request("server", 4, "a1", "cargo build"))))
        phone.refusals["answer"] = "request #4 is decided already"
        phone.gone += "answer"
        start(phone)
        rule.waitForIdle()
        rule.mainClock.autoAdvance = false

        rule.onNodeWithTag("allow:4").performClick()
        rule.mainClock.advanceTimeBy(300)
        assertTrue("request #4 is decided already" in shown("request:4"))
        rule.mainClock.advanceTimeBy(6_000)
        rule.onNodeWithTag("request:4").assertDoesNotExist()
    }

    @Test
    fun a_card_answered_elsewhere_leaves() {
        val phone = FakePhone(joined(requests = listOf(request("server", 4, "a1", "cargo build"), request("server", 5, "a1", "git push", at = 1))))
        start(phone)
        rule.waitForIdle()

        // Answered in the window: the machine says it is decided, and its card goes.
        phone.state.value = phone.state.value.copy(requests = listOf(request("server", 5, "a1", "git push", at = 1)))
        rule.waitForIdle()
        rule.onNodeWithTag("request:4").assertDoesNotExist()
        rule.onNodeWithTag("request:5").assertIsDisplayed()
        assertTrue(phone.allowed.isEmpty())
    }

    /** A call of `session_send` of a session of another machine, as its machine's daemon says it. */
    private fun standIn(
        number: Long,
        session: String,
        sessionMachine: String,
        arguments: List<Argument> = listOf(Argument("session", "9732b1fad5b0"), Argument("text", "Done.")),
        says: List<String> = listOf("Let the session \"Card label\" (agent 917395484c2d of laptop) write to the session \"Release\""),
    ) = Request(
        machine = "server",
        number = number,
        agent = "917395484c2d@d1caedbb9e00",
        tool = "session_send",
        kind = "call",
        call = "session_send {\"session\":\"9732b1fad5b0\",\"text\":\"Done.\"}",
        base = true,
        judgement = "",
        why = "session_send always asks",
        always = "",
        source = "asked by Card label · #$number",
        says = says,
        at = 5,
        session = session,
        sessionMachine = sessionMachine,
        arguments = arguments,
    )

    /** Every text a card shows, its tags and buttons too, from the unmerged tree. */
    private fun shown(tag: String): List<String> {
        fun walk(node: androidx.compose.ui.semantics.SemanticsNode): List<String> =
            (node.config.getOrNull(SemanticsProperties.Text)?.map { it.text } ?: emptyList()) + node.children.flatMap(::walk)
        return walk(rule.onNodeWithTag(tag, useUnmergedTree = true).fetchSemanticsNode())
    }

    @Test
    fun the_sentence_comes_first_then_the_call_laid_out_never_raw_json() {
        val text = "Done:\n\n- **F1** fixed\n- F2 \"quoted\""
        val request = standIn(4, "a1", "server", listOf(Argument("session", "9732b1fad5b0"), Argument("text", text)))
        start(FakePhone(joined(requests = listOf(request))))

        // The readable sentence is above the call, which says its tool and each argument by name.
        val sentence = rule.onNodeWithText("Let the session", substring = true, useUnmergedTree = true).fetchSemanticsNode().positionInRoot.y
        val tool = rule.onNodeWithTag("call-tool:4", useUnmergedTree = true).fetchSemanticsNode().positionInRoot.y
        assertTrue("$sentence < $tool", sentence < tool)
        rule.onNodeWithTag("call-tool:4", useUnmergedTree = true).assertTextContains("session_send")
        rule.onNodeWithTag("call-arg-name:4:text", useUnmergedTree = true).assertTextContains("text")
        // Text as text: its line breaks are line breaks, its Markdown and quotes as written.
        rule.onNodeWithTag("call-arg:4:text", useUnmergedTree = true).assertTextContains(text)
        val card = shown("request:4")
        assertTrue(card.toString(), card.none { it.contains("{") || it.contains("\\n") || it.contains("\\\"") })
    }

    @Test
    fun a_long_argument_is_folded_and_shown_whole_by_show_all() {
        val text = (1..40).joinToString("\n") { "line $it of the message" }
        val request = standIn(4, "a1", "server", listOf(Argument("text", text)))
        start(FakePhone(joined(requests = listOf(request))))

        rule.onNodeWithTag("call-arg:4:text", useUnmergedTree = true).assertTextContains("line 1 of the message", substring = true)
        rule.onAllNodesWithText("line 40 of the message", substring = true).assertCountEquals(0)
        // Whole, the card is taller than the screen: its button may be out of sight, not out of reach.
        rule.onNodeWithTag("call-fold:4:text", useUnmergedTree = true).performSemanticsAction(SemanticsActions.OnClick)
        rule.onNodeWithTag("call-arg:4:text", useUnmergedTree = true).assertTextContains("line 40 of the message", substring = true)
        rule.onNodeWithTag("call-fold:4:text", useUnmergedTree = true).performSemanticsAction(SemanticsActions.OnClick)
        rule.onAllNodesWithText("line 40 of the message", substring = true).assertCountEquals(0)
    }

    @Test
    fun a_short_argument_has_no_show_all() {
        start(FakePhone(joined(requests = listOf(standIn(4, "a1", "server")))))

        rule.onAllNodesWithText("Show all").assertCountEquals(0)
    }
}
