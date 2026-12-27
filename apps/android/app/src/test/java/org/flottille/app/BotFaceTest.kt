package org.flottille.app

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.app.face.FaceExpressionKey
import org.flottille.app.face.FaceLookKey
import org.flottille.app.face.LocalFaceTicks
import org.flottille.core.Bot
import org.flottille.core.BotSettings
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.FaceDrawing
import org.flottille.core.FaceLife
import org.flottille.core.FaceLook
import org.flottille.core.FaceTick
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.flottille.core.Run
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * A bot's face on the phone (#2027, `docs/bots.md`, "Its face"): the window's face, in its list
 * row and on its page, its expression following its state.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class BotFaceTest {
    private val scale = object : MotionDurationScale {
        override var scaleFactor by mutableFloatStateOf(1f)
    }

    @get:Rule
    val rule = createComposeRule(effectContext = scale)

    private val now = Instant.parse("2026-12-18T10:00:00Z").toEpochMilli()

    private val ada = Bot("server", "b1", "Ada", state = "at_rest", face = FaceLook("dome", "teal"))
    private val bea = Bot("server", "b2", "Bea", colour = "#4f8cf7", state = "at_rest")

    /** Each tick a face asked for, with the face's id. */
    private val ticks = mutableListOf<Pair<String, FaceTick>>()

    private fun start(bots: List<Bot>): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now)),
                bots = bots,
            ),
        )
        for (bot in listOf("b1" to "Ada", "b2" to "Bea")) {
            phone.pages[bot.first] = Conversation(
                "server", bot.first, bot.second, "ask", false, child = false, ended = false, more = false,
                entries = listOf(Entry(1, "user", "Ship the export")), children = emptyList(), bot = true, tasksRead = true,
            )
        }
        rule.setContent {
            CompositionLocalProvider(LocalFaceTicks provides { id, tick -> ticks += id to tick }) {
                FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now })
            }
        }
        rule.waitForIdle()
        rule.onNodeWithTag("tab:sessions").performClick()
        rule.waitForIdle()
        return phone
    }

    /**
     * Ada's face in [where] (its row, or its page's top bar), on screen, saying [said]; never to a
     * screen reader, which hears the state in words beside it.
     */
    private fun face(said: String, where: String = "bot:server:b1") {
        val face = rule.onNode(hasTestTag("bot-face:b1") and hasAnyAncestor(hasTestTag(where)), useUnmergedTree = true)
        face.assertIsDisplayed()
        val config = face.fetchSemanticsNode().config
        assertEquals(said, config.getOrNull(FaceExpressionKey))
        assertEquals("said once, by the words beside it", null, config.getOrNull(SemanticsProperties.ContentDescription))
    }

    @Test
    fun a_bot_with_a_face_shows_it_in_its_row_and_on_its_page() {
        start(listOf(ada, bea))
        face("awake")
        // A bot of another look keeps its avatar.
        rule.onNodeWithTag("bot-face:b2", useUnmergedTree = true).assertDoesNotExist()
        rule.onNodeWithTag("bot-avatar:b2", useUnmergedTree = true).assertIsDisplayed()

        rule.onNodeWithTag("bot:server:b1").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("page-title").assertIsDisplayed()
        face("awake", where = "top-bar")
    }

    @Test
    fun its_face_is_the_expression_its_machine_says() {
        val phone = start(listOf(ada))
        face("awake")
        for ((bot, said) in listOf(
            ada.copy(state = "working", expression = "busy") to "busy",
            // A machine of before 0.7.4 says it of a turn that thinks.
            ada.copy(state = "working", expression = "thinking") to "busy",
            ada.copy(expression = "waiting") to "waiting",
            ada.copy(expression = "unread", unreadSince = 5) to "unread",
            ada.copy(expression = "asleep") to "asleep",
            ada.copy(expression = "error") to "error",
            ada.copy(expression = "blocked") to "blocked",
            ada.copy(expression = "loading") to "loading",
            ada.copy(state = "working", waiting = 1, expression = "asking") to "asking",
            ada.copy(state = "offline", expression = "offline") to "offline",
            ada.copy(expression = "unknown") to "loading",
            ada.copy(state = "at_rest", expression = "awake") to "awake",
        )) {
            phone.state.value = phone.state.value.copy(bots = listOf(bot))
            rule.waitForIdle()
            face(said)
        }

        // On its page too.
        rule.onNodeWithTag("bot:server:b1").performClick()
        rule.waitForIdle()
        face("awake", where = "top-bar")
        phone.state.value = phone.state.value.copy(bots = listOf(ada.copy(state = "working", expression = "busy")))
        rule.waitForIdle()
        face("busy", where = "top-bar")
        phone.state.value = phone.state.value.copy(bots = listOf(ada.copy(expression = "waiting")))
        rule.waitForIdle()
        face("waiting", where = "top-bar")
    }

    @Test
    fun a_face_with_a_mouth_shows_it_and_a_new_look_turns_it_off() {
        val phone = start(listOf(ada.copy(face = FaceLook("dome", "teal", mouth = true))))
        fun mouth() = rule.onNode(hasTestTag("bot-face:b1") and hasAnyAncestor(hasTestTag("bot:server:b1")), useUnmergedTree = true)
            .fetchSemanticsNode().config.getOrNull(FaceLookKey)?.mouth
        assertEquals(true, mouth())
        phone.state.value = phone.state.value.copy(bots = listOf(ada))
        rule.waitForIdle()
        assertEquals("a face has no mouth unless its look says so", false, mouth())
    }

    @Test
    fun a_new_look_draws_its_face_or_its_avatar_again() {
        val phone = start(listOf(bea))
        rule.onNodeWithTag("bot-face:b2", useUnmergedTree = true).assertDoesNotExist()
        phone.state.value = phone.state.value.copy(bots = listOf(bea.copy(colour = "", face = FaceLook("cloud", "purple"))))
        rule.waitForIdle()
        rule.onNodeWithTag("bot-face:b2", useUnmergedTree = true).assertIsDisplayed()
        phone.state.value = phone.state.value.copy(bots = listOf(bea))
        rule.waitForIdle()
        rule.onNodeWithTag("bot-face:b2", useUnmergedTree = true).assertDoesNotExist()
    }

    /** What a drawing fills, to compare two of them. */
    private fun filled(drawing: FaceDrawing) = drawing.fills.map { fill -> fill.colour to fill.outlines.map { it.toList() } }

    /**
     * What the phone draws for a bot, in each place it draws it, is what the crate gives for its look.
     * That the look is the one the daemon keeps is the core's test of the same name
     * (`crates/flottille-mobile/src/face.rs`).
     */
    @Test
    fun a_bot_wears_the_same_on_the_phone_and_in_the_window() {
        // Stills: what is drawn is the look and nothing of an act.
        scale.scaleFactor = 0f
        val cat = FaceLook("cloud", "purple", true, "lashes", "cat", "freckles", "shy")
        val cook = FaceLook("tv", "#12ab34", true, "sleepy", "cook", "moustache", "grumpy")
        val phone = start(listOf(ada.copy(face = cat), Bot("laptop", "b9", "Cleo", face = cook)))
        phone.botSettings["b1"] = BotSettings("Ada", "", "ask", allProjects = true, scope = emptyList(), staleDays = 3, ceiling = 120_000, face = cat)
        fun drawn(id: String, look: FaceLook, side: Float, where: String) {
            val asked = FaceLife("another", "awake", look).tick(side, 0.0, still = true, has = 0).drawing!!
            assertEquals(where, filled(asked), filled(ticks.last { (of, tick) -> of == id && tick.drawing != null }.second.drawing!!))
        }
        fun worn(bot: String, where: String) =
            rule.onNode(hasTestTag("bot-face:$bot") and hasAnyAncestor(hasTestTag(where)), useUnmergedTree = true)
                .assertIsDisplayed().fetchSemanticsNode().config.getOrNull(FaceLookKey)
        assertEquals(cat, worn("b1", "bot:server:b1"))
        drawn("bot-face-server-b1", cat, 22f, "its row")
        assertEquals(cook, worn("b9", "bot:laptop:b9"))
        drawn("bot-face-laptop-b9", cook, 22f, "the row of a bot of another machine")

        rule.onNodeWithTag("bot:server:b1").performClick()
        rule.waitForIdle()
        assertEquals(cat, worn("b1", "top-bar"))
        drawn("bot-face-server-b1", cat, 30f, "its page")

        rule.onNodeWithTag("open-bot-menu").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("bot-menu:settings").performClick()
        rule.waitForIdle()
        drawn("bot-face-draft-server-b1", cat, 128f, "its settings")
    }

    @Test
    fun the_header_s_face_asks_for_nothing_behind_a_full_page() {
        rule.mainClock.autoAdvance = false
        val phone = start(listOf(ada.copy(state = "working", expression = "busy", face = FaceLook("dome", "teal"))))
        phone.botSettings["b1"] = BotSettings("Ada", "", "ask", allProjects = true, scope = emptyList(), staleDays = 3, ceiling = 120_000, face = ada.face)
        phone.pages["b1"] = phone.pages.getValue("b1").copy(runs = listOf(Run("r1", "pnpm dev", "http://localhost:5173/app")))
        fun asks(): Int {
            rule.mainClock.advanceTimeBy(1_000)
            val before = ticks.size
            rule.mainClock.advanceTimeBy(5_000)
            return ticks.drop(before).count { it.first == "bot-face-server-b1" }
        }
        fun tap(tag: String) {
            rule.onNodeWithTag(tag).performClick()
            rule.mainClock.advanceTimeBy(1_000)
        }
        rule.mainClock.advanceTimeBy(1_000)
        tap("bot:server:b1")
        assertTrue("on its page", asks() > 60)
        tap("run-open:r1")
        rule.onNodeWithTag("browser").assertExists()
        assertEquals("behind the browser", 0, asks())
        tap("browser-close")
        assertTrue("and back", asks() > 30)

        tap("open-bot-menu")
        tap("bot-menu:settings")
        assertTrue("beside its settings", asks() > 60)
        rule.onNodeWithTag("face-row:top").performScrollTo()
        tap("face-row:top")
        rule.onNodeWithTag("face-page:top").assertExists()
        assertEquals("behind a family's page", 0, asks())
        tap("face-back")
        assertTrue("and back", asks() > 30)
    }

    @Test
    fun a_face_on_a_page_behind_another_asks_for_nothing() {
        // Ada talks to herself in the list; the page that opens over it is of a bot with no face.
        rule.mainClock.autoAdvance = false
        start(listOf(ada.copy(state = "working", expression = "busy"), bea))
        fun asks(): Int {
            rule.mainClock.advanceTimeBy(1_000)
            val before = ticks.size
            rule.mainClock.advanceTimeBy(5_000)
            return ticks.size - before
        }
        assertTrue("in sight: ${asks()}", asks() > 60)
        rule.onNodeWithTag("bot:server:b2").performClick()
        assertEquals("behind Bea's page", 0, asks())
    }
}
