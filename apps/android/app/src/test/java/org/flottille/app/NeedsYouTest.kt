package org.flottille.app

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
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
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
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

/**
 * Needs you (`docs/remote.md`, "The Android app"), the destination the app opens on: what waits for
 * the user on every machine, answered on its card. One test for each scenario of #1443, named after it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class NeedsYouTest {
    @get:Rule
    val rule = createComposeRule()

    private val opened = mutableListOf<Pair<String, String>>()

    private fun start(phone: FakePhone) {
        rule.setContent {
            FlottilleApp(
                phone = phone,
                deviceName = "pixel",
                zone = ZoneOffset.UTC,
                onOpenSession = { machine, agent -> opened += machine to agent },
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

    private fun tagged(prefix: String) =
        SemanticsMatcher("its tag starts with $prefix") {
            it.config.getOrNull(SemanticsProperties.TestTag)?.startsWith(prefix) == true
        }

    /** The tags of the cards of Needs you, from the top down. */
    private fun cards(): List<String> =
        rule.onAllNodes(tagged("needs:"))
            .fetchSemanticsNodes()
            .sortedBy { it.positionInRoot.y }
            .map { it.config[SemanticsProperties.TestTag] }

    @Test
    fun the_app_opens_on_needs_you() {
        start(FakePhone(joined()))

        // Three destinations in the bottom bar, each with its icon and its label; Needs you is on.
        rule.onNodeWithTag("tab:needs-you").assertTextContains("Needs you")
        rule.onNodeWithTag("tab:sessions").assertTextContains("Sessions")
        rule.onNodeWithTag("tab:machines").assertTextContains("Machines")
        listOf("needs-you", "sessions", "machines").forEach {
            rule.onNodeWithTag("tab-icon:$it", useUnmergedTree = true).assertIsDisplayed()
        }
        rule.onNodeWithTag("tab:needs-you").assert(SemanticsMatcher.expectValue(SemanticsProperties.Selected, true))
        rule.onNodeWithTag("tab:sessions").assert(SemanticsMatcher.expectValue(SemanticsProperties.Selected, false))
        rule.onNodeWithTag("needs-you").assertIsDisplayed()

        // The tab change is animated: the page that leaves fades out while the other fades in.
        rule.mainClock.autoAdvance = false
        rule.onNodeWithTag("tab:sessions").performClick()
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(60)
        rule.onNodeWithTag("needs-you").assertExists()
        rule.mainClock.advanceTimeBy(1000)
        rule.onNodeWithTag("needs-you").assertDoesNotExist()
        rule.onNodeWithTag("session:server:a1").assertIsDisplayed()
    }

    @Test
    fun a_request_is_answered_on_its_card() {
        val phone = FakePhone(joined(requests = listOf(request("server", 4, "a1", "cargo test -p flottille"))))
        start(phone)

        // The whole call in sight, with the session and the machine it waits on.
        val card = rule.onNodeWithTag("needs:request:server:4")
        card.assertTextContains("cargo test -p flottille", substring = true)
        card.assertTextContains("Fix the build", substring = true)
        card.assertTextContains("server", substring = true)
        rule.onNodeWithTag("allow:4").performClick()
        rule.waitForIdle()
        assertEquals(listOf(Triple("server", 4L, true)), phone.allowed)
        // The machine decided it: the card leaves.
        phone.state.value = phone.state.value.copy(requests = emptyList())
        rule.waitForIdle()
        rule.onNodeWithTag("needs:request:server:4").assertDoesNotExist()
    }

    @Test
    fun a_question_is_answered_on_its_card() {
        val phone = FakePhone(joined(asks = listOf(ask("laptop", "b1", 7, "Ship it tonight?"))))
        start(phone)

        rule.onNodeWithTag("needs:ask:laptop:7").assertTextContains("Ship it tonight?", substring = true)
        rule.onNodeWithTag("needs:ask:laptop:7").assertTextContains("Write the notes", substring = true)
        rule.onNodeWithTag("option:0:Yes").performClick()
        rule.onNodeWithTag("ask-answer").performClick()
        rule.waitForIdle()
        assertEquals(listOf(FakePhone.AskAnswered("laptop", "b1", 7, listOf(Reply(listOf("Yes"), "")))), phone.askAnswers)
    }

    @Test
    fun what_waits_on_every_machine_is_shown_newest_first() {
        val phone = FakePhone(
            joined(
                requests = listOf(request("server", 4, "a1", "cargo build", at = 100), request("server", 5, "a1", "git push", at = 300)),
                asks = listOf(ask("laptop", "b1", 7, "Ship it tonight?", at = 200)),
            ),
        )
        start(phone)

        assertEquals(listOf("needs:request:server:5", "needs:ask:laptop:7", "needs:request:server:4"), cards())
    }

    /** A button of the card [card], whose own tag ([tag]) another machine's card may have too. */
    private fun inCard(card: String, tag: String) = rule.onNode(hasTestTag(tag) and hasAnyAncestor(hasTestTag(card)))

    @Test
    fun what_waits_on_two_machines_is_ordered_by_when_it_came() {
        // Neither the machine's name nor the numbers (a request's and an ask's are two counters)
        // say which came first: the time each came does.
        val phone = FakePhone(
            joined(
                requests = listOf(request("server", 9, "a1", "cargo build", at = 100), request("laptop", 2, "b1", "git push", at = 300)),
                asks = listOf(ask("laptop", "b1", 50, "Ship it tonight?", at = 200), ask("server", "a1", 1, "Squash first?", at = 400)),
            ),
        )
        start(phone)

        assertEquals(
            listOf("needs:ask:server:1", "needs:request:laptop:2", "needs:ask:laptop:50", "needs:request:server:9"),
            cards(),
        )
    }

    @Test
    fun a_child_s_request_is_under_its_session() {
        val phone = FakePhone(
            joined(requests = listOf(request("server", 4, "c7", "cargo test", session = "a1", child = "Check the tests"))),
        )
        start(phone)

        // Headed by its session, as on the session page, and the child that asked said.
        val card = rule.onNodeWithTag("needs:request:server:4")
        card.assertTextContains("Fix the build", substring = true)
        card.assertTextContains("Check the tests", substring = true)
        rule.onNodeWithText("cargo test", useUnmergedTree = true).performClick()
        rule.waitForIdle()
        assertEquals(listOf("server" to "a1"), opened)
    }

    @Test
    fun the_same_number_on_two_machines_is_two_cards() {
        val phone = FakePhone(
            joined(requests = listOf(request("server", 4, "a1", "cargo build", at = 100), request("laptop", 4, "b1", "git push", at = 200))),
        )
        start(phone)

        assertEquals(listOf("needs:request:laptop:4", "needs:request:server:4"), cards())
        // Allow on the laptop's reaches the laptop alone.
        inCard("needs:request:laptop:4", "allow:4").performClick()
        rule.waitForIdle()
        assertEquals(listOf(Triple("laptop", 4L, true)), phone.allowed)
        inCard("needs:request:server:4", "deny:4").performClick()
        rule.waitForIdle()
        assertEquals(listOf(Triple("laptop", 4L, true), Triple("server", 4L, false)), phone.allowed)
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
        val phone = FakePhone(joined(requests = listOf(stated, request("laptop", 5, "b1", "git push"))))
        start(phone)

        val card = rule.onNodeWithTag("needs:request:server:4")
        for (said in listOf("Delete 214 files?", "Everything in the folder “out” is deleted.", "Can be undone", "Otto says", "Nobody opens them.", "rm -r out")) {
            card.assertTextContains(said, substring = true)
        }
        inCard("needs:request:server:4", "allow:4").assertTextContains("Delete them")
        // One of a machine of before says what it said.
        inCard("needs:request:laptop:5", "allow:5").assertTextContains("Allow")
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
        rule.onNodeWithTag("needs:request:server:4").assertTextContains("request #4 is decided already", substring = true)
        rule.mainClock.advanceTimeBy(6_000)
        rule.onNodeWithTag("needs:request:server:4").assertDoesNotExist()
    }

    @Test
    fun a_card_that_folds_answers_nothing() {
        val phone = FakePhone(joined(requests = listOf(request("server", 4, "a1", "cargo build"), request("server", 5, "a1", "git push", at = 1))))
        start(phone)
        rule.waitForIdle()
        rule.mainClock.autoAdvance = false

        // Answered in the window: while its card folds, its buttons are off.
        phone.state.value = phone.state.value.copy(requests = listOf(request("server", 5, "a1", "git push", at = 1)))
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(40)
        inCard("needs:request:server:4", "allow:4").assertIsNotEnabled()
        inCard("needs:request:server:4", "deny:4").assertIsNotEnabled()
    }

    @Test
    fun the_line_of_nothing_waits_fades_in_and_out() {
        val phone = FakePhone(joined())
        start(phone)
        rule.waitForIdle()
        rule.mainClock.autoAdvance = false

        // Something comes: the line fades out while the card comes, not at once.
        phone.state.value = phone.state.value.copy(requests = listOf(request("server", 4, "a1", "cargo build")))
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(40)
        rule.onNodeWithTag("needs-you-empty").assertExists()
        rule.mainClock.advanceTimeBy(1_000)
        rule.onNodeWithTag("needs-you-empty").assertDoesNotExist()

        // It is answered: the card folds away, then the line fades in.
        phone.state.value = phone.state.value.copy(requests = emptyList())
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(40)
        rule.onNodeWithTag("needs:request:server:4").assertExists()
        rule.mainClock.advanceTimeBy(2_000)
        rule.onNodeWithTag("needs-you-empty").assertIsDisplayed()
    }

    @Test
    fun a_card_answered_elsewhere_leaves() {
        val phone = FakePhone(joined(requests = listOf(request("server", 4, "a1", "cargo build"), request("server", 5, "a1", "git push", at = 1))))
        start(phone)
        rule.waitForIdle()
        rule.mainClock.autoAdvance = false

        // Answered in the window: the machine says it is decided, and its card folds away, not at once.
        phone.state.value = phone.state.value.copy(requests = listOf(request("server", 5, "a1", "git push", at = 1)))
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(40)
        rule.onNodeWithTag("needs:request:server:4").assertExists()
        rule.mainClock.advanceTimeBy(1000)
        rule.onNodeWithTag("needs:request:server:4").assertDoesNotExist()
        rule.onNodeWithTag("needs:request:server:5").assertIsDisplayed()
        assertTrue(phone.allowed.isEmpty())
    }

    @Test
    fun needs_you_says_when_nothing_waits() {
        val phone = FakePhone(joined())
        start(phone)

        rule.onNodeWithTag("needs-you-empty").assertTextContains("Nothing waits for you.")
        assertTrue(cards().isEmpty())

        // Something comes to wait: the line goes, its card comes.
        phone.state.value = phone.state.value.copy(requests = listOf(request("server", 4, "a1", "cargo build")))
        rule.waitForIdle()
        rule.onNodeWithTag("needs-you-empty").assertDoesNotExist()
        rule.onNodeWithTag("needs:request:server:4").assertIsDisplayed()
    }

    @Test
    fun a_card_opens_its_session_on_a_tap_outside_its_buttons() {
        val phone = FakePhone(joined(requests = listOf(request("server", 4, "a1", "cargo build"))))
        start(phone)

        // A tap on a button answers and opens nothing.
        rule.onNodeWithTag("deny:4").performClick()
        rule.waitForIdle()
        assertEquals(listOf(Triple("server", 4L, false)), phone.allowed)
        assertTrue(opened.isEmpty())

        // A tap on the rest of the card opens its session.
        rule.onNodeWithText("cargo build", useUnmergedTree = true).performClick()
        rule.waitForIdle()
        assertEquals(listOf("server" to "a1"), opened)
        assertEquals(listOf("server" to "a1"), phone.follows)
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
    fun a_card_of_a_session_of_another_machine_is_headed_by_its_title_and_machine_never_an_id() {
        val phone = FakePhone(joined(requests = listOf(standIn(4, session = "b1", sessionMachine = "laptop"))))
        start(phone)

        // The session's title and the machine it lives on, from the data the app holds.
        assertEquals(listOf("Write the notes"), shown("needs-title:request:server:4"))
        assertEquals(listOf("laptop"), shown("needs-machine:request:server:4"))
        // No id is read on the card, nor a brace of a call's JSON.
        val card = shown("needs:request:server:4")
        assertTrue(card.toString(), card.none { it.contains("@") || it.contains("{") })

        rule.onNodeWithTag("needs:request:server:4").performClick()
        assertEquals(listOf("laptop" to "b1"), opened)
    }

    @Test
    fun a_card_names_its_session_as_the_window_does_never_by_its_key() {
        val view = joined(requests = listOf(request("server", 4, "a1", "cargo test")))
        val about = view.projects.single().sessions.map {
            if (it.agent == "a1") it.copy(subject = Subject("SHOP-60", "Refunds in the export")) else it
        }
        start(FakePhone(view.copy(projects = listOf(Project("alpha", about)))))

        // What the session is about, as its row and its page say it, and no key (#1661, #1513).
        assertEquals(listOf("Refunds in the export"), shown("needs-title:request:server:4"))
    }

    @Test
    fun a_card_of_a_caller_the_phone_cannot_resolve_says_its_machine_and_a_session() {
        val unresolved = standIn(4, session = "", sessionMachine = "server")
        start(FakePhone(joined(requests = listOf(unresolved))))

        assertEquals(listOf("a session"), shown("needs-title:request:server:4"))
        assertEquals(listOf("server"), shown("needs-machine:request:server:4"))
    }

    @Test
    fun an_unresolved_card_opens_nothing_on_tap() {
        // The core leaves the session empty when no machine of the phone lists the caller.
        val unresolved = standIn(4, session = "", sessionMachine = "server")
        val phone = FakePhone(joined(requests = listOf(unresolved)))
        start(phone)

        rule.onNodeWithTag("needs:request:server:4").performClick()
        rule.waitForIdle()
        assertTrue(opened.isEmpty())
        assertTrue(phone.follows.isEmpty())
        // Its answers are on the card, and still answer.
        rule.onNodeWithTag("deny:4").performClick()
        rule.waitForIdle()
        assertEquals(listOf(Triple("server", 4L, false)), phone.allowed)
    }

    @Test
    fun the_sentence_comes_first_then_the_call_laid_out_never_raw_json() {
        val text = "Done:\n\n- **F1** fixed\n- F2 \"quoted\""
        val request = standIn(4, "b1", "laptop", listOf(Argument("session", "9732b1fad5b0"), Argument("text", text)))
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
        val request = standIn(4, "b1", "laptop", listOf(Argument("text", text)))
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
        start(FakePhone(joined(requests = listOf(standIn(4, "b1", "laptop")))))

        rule.onAllNodesWithText("Show all").assertCountEquals(0)
    }

    private companion object {
        const val TALL = "w360dp-h2400dp-xhdpi"
    }

    /** The cards of three requests and a question, each held at its own time. */
    private val four = joined(
        requests = listOf(
            request("server", 4, "a1", "cargo build", at = 100),
            request("server", 5, "a1", "git push", at = 300),
            request("laptop", 2, "b1", "pnpm test", at = 300),
        ),
        asks = listOf(ask("laptop", "b1", 7, "Ship it tonight?", at = 200)),
    )

    private val fourInOrder = listOf("needs:request:laptop:2", "needs:request:server:5", "needs:ask:laptop:7", "needs:request:server:4")

    // Tall enough for every card at once: the list composes only what is on screen.
    @Config(qualifiers = TALL)
    @Test
    fun the_needs_you_cards_keep_their_order_across_refreshes_with_nothing_new() {
        val phone = FakePhone(four)
        start(phone)
        rule.waitForIdle()
        assertEquals(fourInOrder, cards())

        // The view comes again, each second, as the machines report: the lists in another order,
        // a request and the question read again with a later time. No card moves.
        repeat(3) { refresh ->
            phone.state.value = four.copy(
                requests = four.requests.reversed().map { it.copy(at = it.at + 1_000L * (refresh + 1)) },
                asks = four.asks.map { it.copy(at = it.at + 2_000L * (refresh + 1)) },
                machines = four.machines.map { it.copy(since = refresh + 1L) },
            )
            rule.waitForIdle()
            assertEquals(fourInOrder, cards())
        }
    }

    // Tall enough for every card at once: the list composes only what is on screen.
    @Config(qualifiers = TALL)
    @Test
    fun a_new_request_comes_in_at_its_place_the_others_do_not_move() {
        val phone = FakePhone(four)
        start(phone)
        rule.waitForIdle()

        // Held after every other: it comes first, the others keep their order below it.
        phone.state.value = four.copy(requests = four.requests + request("server", 6, "a1", "cargo fmt", at = 500))
        rule.waitForIdle()
        assertEquals(listOf("needs:request:server:6") + fourInOrder, cards())

        // Held between two: it comes between them.
        phone.state.value = phone.state.value.copy(requests = phone.state.value.requests + request("laptop", 3, "b1", "pnpm lint", at = 250))
        rule.waitForIdle()
        assertEquals(
            listOf("needs:request:server:6", "needs:request:laptop:2", "needs:request:server:5", "needs:request:laptop:3", "needs:ask:laptop:7", "needs:request:server:4"),
            cards(),
        )
    }

    // Tall enough for every card at once: the list composes only what is on screen.
    @Config(qualifiers = TALL)
    @Test
    fun a_refresh_with_nothing_new_rebuilds_no_card() {
        val phone = FakePhone(four)
        start(phone)
        rule.waitForIdle()
        fun nodes() = rule.onAllNodes(tagged("needs:")).fetchSemanticsNodes().associate { it.config[SemanticsProperties.TestTag] to (it.id to it.positionInRoot) }
        val before = nodes()

        // The view is read again, equal in what it says of the cards: on each frame after it, every
        // card is the same node at the same place, none unfolds or slides again.
        rule.mainClock.autoAdvance = false
        phone.state.value = four.copy(
            requests = four.requests.reversed(),
            machines = four.machines.map { it.copy(since = 9) },
        )
        repeat(10) {
            rule.mainClock.advanceTimeByFrame()
            assertEquals(before, nodes())
        }
    }

    @Test
    fun needs_you_lists_its_cards_from_the_top() {
        val long = (1..40).joinToString("\n") { "line $it of the message" }
        start(FakePhone(joined(requests = listOf(standIn(4, "b1", "laptop", listOf(Argument("text", long)))))))

        // The only card sits at the top of the screen, whole above the bottom bar.
        val screen = rule.onNodeWithTag("needs-you").fetchSemanticsNode()
        val card = rule.onNodeWithTag("needs:request:server:4").fetchSemanticsNode()
        val gap = card.positionInRoot.y - screen.positionInRoot.y
        assertTrue("the card starts $gap px under the top of its screen", gap < 32 * 3)
        assertTrue(
            "the card ends at ${card.boundsInRoot.bottom}, past its screen's ${screen.boundsInRoot.bottom}",
            card.boundsInRoot.bottom <= screen.boundsInRoot.bottom,
        )
    }
}
