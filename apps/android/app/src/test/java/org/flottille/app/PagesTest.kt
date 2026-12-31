package org.flottille.app

import android.content.Context
import android.view.View
import androidx.activity.BackEventCompat
import androidx.activity.OnBackPressedDispatcher
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.test.core.app.ApplicationProvider
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.ObjectInputStream
import java.io.ObjectOutputStream
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.core.Ask
import org.flottille.core.AskOption
import org.flottille.core.AskQuestion
import org.flottille.core.Bot
import org.flottille.core.BotSettings
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.FaceLook
import org.flottille.core.ListedProject
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.flottille.core.Picture
import org.flottille.core.Project
import org.flottille.core.SessionRow
import org.flottille.core.Task
import org.flottille.core.TaskSession
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * How one moves in the app (#2713): pages from the right, which follow the finger, forms and sheets from
 * the bottom, a sheet over a sheet, and the way back. The gesture is Android's own, played on the
 * dispatcher it is told to.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w390dp-h844dp-xhdpi", application = android.app.Application::class)
class PagesTest {
    /** The system's scale of the animations: 0, "Remove animations" is on. */
    private val motion = object : MotionDurationScale {
        override var scaleFactor by mutableStateOf(1f)
    }

    @get:Rule
    val rule = createComposeRule(effectContext = motion)

    private val now = Instant.parse("2026-12-27T10:00:00Z").toEpochMilli()
    private val restoration = StateRestorationTester(rule)
    private lateinit var back: OnBackPressedDispatcher
    private lateinit var view: View
    private var open by mutableStateOf<SessionKey?>(null)

    private val ask = Ask(
        "server", "a1", 7, "Which one first?",
        listOf(AskQuestion("Which one first?", listOf(AskOption("The form", ""), AskOption("The API", "")), multiple = false)),
    )

    private fun phone(asks: List<Ask> = emptyList()): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now)),
                bots = listOf(Bot("server", "b1", "Ada", face = FaceLook("dome", "teal"), state = "at_rest")),
                projects = listOf(Project("recipes", listOf(SessionRow("server", "a1", "Fix the login", "idle", now)))),
                listed = listOf(ListedProject("server", "recipes", now), ListedProject("server", "shop")),
                asks = asks,
            ),
        )
        val said = listOf(Entry(1, "user", "Fix the login"), Entry(2, "agent", "They pass."))
        phone.pages["a1"] = Conversation("server", "a1", "Fix the login", "auto", working = false, child = false, ended = false, more = false, entries = said, children = emptyList())
        phone.pages["b1"] = Conversation(
            "server", "b1", "Ada", "ask", working = false, child = false, ended = false, more = false, entries = said, children = emptyList(), bot = true, tasksRead = true,
            tasks = listOf(Task(3, "Add the export", "in_progress", "In progress", open = true, sessions = listOf(TaskSession("server", "a1", "Fix the login", "idle", "idle")))),
        )
        phone.botSettings["b1"] = BotSettings(
            name = "Ada", role = "Review what I name.", mode = "ask", allProjects = true, scope = emptyList(), staleDays = 3,
            ceiling = 120_000, machine = "server", face = FaceLook("dome", "teal"),
        )
        phone.notebooks["b1"] = "The release waits."
        return phone
    }

    private fun start(phone: FakePhone = phone(), at: String? = null, shared: List<Picture> = emptyList(), updates: UpdateModel? = null): FakePhone {
        open = at?.let { SessionKey("server", it) }
        restoration.setContent {
            back = LocalOnBackPressedDispatcherOwner.current!!.onBackPressedDispatcher
            view = LocalView.current
            FlottilleApp(phone, "pixel", ZoneOffset.UTC, { now }, scanner = {}, shared = shared, open = open, onOpened = { open = null }, updates = updates)
        }
        rule.waitForIdle()
        return phone
    }

    private fun tap(tag: String) {
        rule.onNodeWithTag(tag).performClick()
        rule.waitForIdle()
    }

    /** Read by a screen reader: what is hidden is in the unmerged tree alone. */
    private fun there(tag: String) = rule.onAllNodes(hasTestTag(tag)).fetchSemanticsNodes().isNotEmpty()

    private fun at(tag: String): Offset = rule.onNodeWithTag(tag, useUnmergedTree = true).fetchSemanticsNode().positionInRoot

    /** Back, by its button or by a gesture that Android gives no progress of. */
    private fun pressBack() {
        rule.runOnUiThread { back.onBackPressed() }
        rule.waitForIdle()
    }

    /** The finger comes from the left edge, as far as [progress]. */
    private fun finger(progress: Float) {
        fun event(to: Float) = BackEventCompat(to * 700f, 400f, to, BackEventCompat.EDGE_LEFT)
        rule.runOnUiThread { back.dispatchOnBackStarted(event(0f)) }
        rule.waitForIdle()
        rule.runOnUiThread { back.dispatchOnBackProgressed(event(progress)) }
        rule.waitForIdle()
    }

    private fun giveUp() {
        rule.runOnUiThread { back.dispatchOnBackCancelled() }
        rule.waitForIdle()
    }

    private fun keyboard(height: Int) {
        val shown = WindowInsetsCompat.Builder()
            .setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, height))
            .setVisible(WindowInsetsCompat.Type.ime(), height > 0)
            .build()
        rule.runOnUiThread { ViewCompat.dispatchApplyWindowInsets(view, shown) }
        rule.waitForIdle()
    }

    /** What can be opened: the way there, what it is known by, and what it came over. */
    private class Way(val name: String, val shown: String, val under: String, val rises: Boolean = false, val go: PagesTest.() -> Unit)

    private fun toBot() {
        tap("tab:sessions")
        tap("bot:server:b1")
    }

    private val pages = listOf(
        Way("a session", "page", "tab:sessions") {
            tap("tab:sessions")
            tap("session:server:a1")
        },
        Way("a bot", "page", "tab:sessions") { toBot() },
        Way("Settings", "settings", "tab:sessions") { tap("open-settings") },
        Way("the sounds", "sounds-back", "settings") {
            tap("open-settings")
            tap("sound-row")
        },
        Way("the update", "update-page", "settings") {
            tap("open-settings")
            tap("update-row")
        },
        Way("a new session", "new-session-sheet", "tab:sessions", rises = true) {
            tap("tab:sessions")
            tap("new-session")
        },
    )
    private val sheets = listOf(
        Way("a session's agents", "tree", "page", rises = true) {
            pages[0].go(this)
            tap("open-tree")
        },
        Way("its mode", "modes", "page", rises = true) {
            pages[0].go(this)
            tap("mode")
        },
        Way("a bot's tasks", "bot-rail-sheet", "page", rises = true) {
            toBot()
            tap("open-rail")
        },
        Way("a bot's notebook", "bot-notebook", "page", rises = true) {
            toBot()
            tap("open-bot-menu")
            tap("bot-menu:notebook")
        },
        Way("the channel", "update-channels", "settings", rises = true) {
            tap("open-settings")
            tap("update-channel")
        },
    )

    private fun home() {
        val over = listOf("page", "settings", "new-session-sheet")
        repeat(4) { if (over.any(::there)) pressBack() }
        assertTrue("home", over.none(::there) && there("tab:sessions"))
    }

    private fun updates() = FakeUpdate(ApplicationProvider.getApplicationContext<Context>()).model()

    @Test
    fun back_by_the_finger_follows_it_from_each_page_and_each_sheet() {
        start(updates = updates())
        for (way in pages + sheets) {
            way.go(this)
            val rest = at(way.shown)
            finger(0.5f)
            val held = at(way.shown)
            if (way.rises) assertTrue("${way.name} goes down with the finger: $rest, $held", held.y > rest.y + 50 && held.x == rest.x)
            else assertTrue("${way.name} goes to the right with the finger: $rest, $held", held.x > rest.x + 50 && held.y == rest.y)
            assertTrue("what is under ${way.name} is in sight", there(way.under))
            finger(0.8f)
            assertTrue("${way.name} goes further", at(way.shown).let { it.x + it.y } > held.x + held.y)
            giveUp()
            assertEquals("${way.name} comes back when the finger gives up", rest, at(way.shown))
            finger(0.4f)
            pressBack()
            assertTrue("${way.name} is left", !there(way.shown))
            rule.onNodeWithTag(way.under).assertIsDisplayed()
            home()
        }
    }

    @Test
    fun back_by_the_button_leads_from_each_page_and_each_sheet_to_what_it_came_from() {
        start(updates = updates())
        for (way in pages + sheets) {
            way.go(this)
            rule.onNodeWithTag(way.shown).assertIsDisplayed()
            pressBack()
            assertTrue("${way.name} is left", !there(way.shown))
            rule.onNodeWithTag(way.under).assertIsDisplayed()
            home()
        }
    }

    @Test
    fun a_page_comes_from_the_right_and_the_one_under_it_steps_aside() {
        start()
        tap("tab:sessions")
        val rest = at("tab:sessions")
        rule.mainClock.autoAdvance = false
        rule.onNodeWithTag("open-settings").performClick()
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeBy(48)
        val coming = at("settings")
        assertTrue("from the right: $coming", coming.x > 20f && coming.y == 0f)
        assertTrue("the one under it goes to the left", at("tab:sessions").x < rest.x)
        rule.mainClock.advanceTimeBy(1_000)
        assertEquals(0f, at("settings").x)
        assertTrue("hidden, it is read no more", !there("tab:sessions"))
    }

    @Test
    fun a_session_opened_from_a_bot_leads_back_to_the_bot() {
        start()
        toBot()
        tap("open-rail")
        tap("task:3")
        tap("task-session:3:a1")
        rule.onNodeWithTag("page-title").assertTextContains("Fix the login")
        pressBack()
        rule.onNodeWithTag("page-title").assertTextContains("Ada")
        pressBack()
        rule.onNodeWithTag("tab:sessions").assertIsDisplayed()
    }

    @Test
    fun a_second_tap_on_back_is_not_the_next_page_s() {
        start(updates = updates())
        tap("open-settings")
        tap("sound-row")
        val button = at("sounds-back") + Offset(40f, 40f)
        rule.mainClock.autoAdvance = false
        rule.onNodeWithTag("sounds-back").performClick()
        rule.mainClock.advanceTimeBy(64)
        rule.onNodeWithTag("sounds-back").performTouchInput { click(button - at("sounds-back")) }
        rule.mainClock.autoAdvance = true
        rule.waitForIdle()
        rule.onNodeWithTag("settings").assertIsDisplayed()
    }

    @Test
    fun a_second_sheet_takes_the_place_of_the_first_and_gives_it_back() {
        start(at = "b1")
        tap("open-bot-menu")
        tap("bot-menu:settings")
        rule.onNodeWithTag("bot-settings-name").performTextInput("New ")
        rule.onNodeWithTag("face-row:top").performScrollTo()
        val row = at("face-row:top")
        tap("face-row:top")
        rule.onNodeWithTag("face-page:top").assertIsDisplayed()
        assertTrue("one sheet at a time", !there("bot-settings"))
        finger(0.5f)
        giveUp()
        rule.onNodeWithTag("face-page:top").assertIsDisplayed()
        pressBack()
        assertTrue(!there("face-page:top"))
        rule.onNodeWithTag("bot-settings").assertIsDisplayed()
        assertEquals("where it was", row, at("face-row:top"))
        rule.onNodeWithTag("bot-settings-name").performScrollTo().assertTextContains("New Ada")
        pressBack()
        assertTrue(!there("bot-settings"))
        rule.onNodeWithTag("page").assertIsDisplayed()
    }

    @Test
    fun a_sheet_is_dragged_down_by_its_head_and_a_short_drag_gives_it_back() {
        start(at = "a1")
        tap("open-tree")
        val rest = at("tree")
        fun drag(by: Float) {
            rule.onNodeWithTag("tree").performTouchInput {
                down(Offset(centerX, 20.dp.toPx()))
                repeat(8) { moveBy(Offset(0f, by / 8)) }
                up()
            }
            rule.waitForIdle()
        }
        val px = rule.density.density
        drag(40 * px)
        assertEquals(rest, at("tree"))
        drag(160 * px)
        assertTrue(!there("tree"))
        rule.onNodeWithTag("page").assertIsDisplayed()
    }

    @Test
    fun what_was_typed_is_kept_over_a_way_back() {
        start(shared = listOf(Picture("image/png", ByteArray(8), "plan.png")))
        toBot()
        rule.onNodeWithTag("composer").performTextInput("Look at the plan")
        tap("open-rail")
        tap("task:3")
        tap("task-session:3:a1")
        pressBack()
        rule.onNodeWithTag("composer").assertTextContains("Look at the plan")
        rule.onNodeWithTag("attached:0").assertIsDisplayed()
    }

    @Test
    fun a_page_gone_back_to_keeps_its_conversation_until_it_is_read_again() {
        val phone = start(at = "b1")
        tap("open-rail")
        tap("task:3")
        tap("task-session:3:a1")
        val said = phone.pages.remove("b1")!!
        pressBack()
        assertEquals("server" to "b1", phone.follows.last())
        rule.onNodeWithText("They pass.").assertIsDisplayed()
        rule.runOnIdle { phone.state.value = phone.state.value.copy(conversation = said.copy(entries = said.entries + Entry(3, "agent", "Pushed."))) }
        rule.waitForIdle()
        rule.onNodeWithText("Pushed.").assertIsDisplayed()
    }

    private fun kept(again: () -> Unit) {
        start(phone(asks = listOf(ask)))
        tap("tab:sessions")
        tap("new-session")
        tap("listed:server:shop")
        rule.onNodeWithTag("place:new").performScrollTo()
        tap("place:new")
        rule.onNodeWithTag("new-workspace-name").performScrollTo().performTextInput("login-fix")
        rule.onNodeWithTag("start-mode:ask").performScrollTo()
        tap("start-mode:ask")
        rule.onNodeWithTag("new-session-message").performScrollTo().performTextInput("Fix the login")
        again()
        rule.onNodeWithTag("new-session-message").performScrollTo().assertTextContains("Fix the login")
        rule.onNodeWithTag("new-workspace-name").performScrollTo().assertTextContains("login-fix")
        rule.onNodeWithTag("start-mode:ask").performScrollTo().assertIsSelected()
        home()

        tap("session:server:a1")
        tap("option:0:The API")
        tap("ask-note-add")
        rule.onNodeWithTag("ask-note").performTextInput("It is quicker")
        rule.onNodeWithTag("composer").performTextInput("Then the rest")
        tap("open-tree")
        again()
        rule.onNodeWithTag("tree").assertIsDisplayed()
        pressBack()
        rule.onNodeWithTag("ask-note").assertTextContains("It is quicker")
        rule.onNodeWithTag("composer").assertTextContains("Then the rest")
        // The way back is the same as before.
        pressBack()
        rule.onNodeWithTag("tab:sessions").assertIsDisplayed()
    }

    @Test
    fun what_was_typed_and_what_is_open_are_kept_over_a_rotation() = kept {
        restoration.emulateSavedInstanceStateRestore()
        rule.waitForIdle()
    }

    @Test
    fun the_process_killed_every_page_is_found_again() {
        for (page in listOf(SessionKey("server", "a1"), SettingsPage, SoundsPage, UpdatesPage, NewSessionPage)) {
            val kept = ByteArrayOutputStream().also { ObjectOutputStream(it).writeObject(page) }.toByteArray()
            assertEquals(page, ObjectInputStream(kept.inputStream()).readObject())
        }
    }

    @Test
    fun a_page_under_another_is_kept_over_a_rotation() {
        start(updates = updates())
        tap("open-settings")
        tap("sound-row")
        restoration.emulateSavedInstanceStateRestore()
        rule.waitForIdle()
        rule.onNodeWithTag("sounds-back").assertIsDisplayed()
        pressBack()
        rule.onNodeWithTag("settings").assertIsDisplayed()
        pressBack()
        assertTrue(!there("settings"))
    }

    @Test
    fun the_keyboard_covers_neither_what_is_written_nor_the_way_out() {
        start()
        tap("tab:sessions")
        tap("new-session")
        tap("listed:server:shop")
        val high = rule.onNodeWithTag("new-session-sheet").fetchSemanticsNode().boundsInRoot.bottom
        keyboard(700)
        rule.onNodeWithTag("new-session-message").performScrollTo().performTextInput("Fix the login")
        val message = rule.onNodeWithTag("new-session-message").fetchSemanticsNode().boundsInRoot
        assertTrue("over the keyboard: $message", message.bottom <= view.height - 700)
        rule.onNodeWithTag("new-session-start").performScrollTo().assertIsEnabled()
        rule.onNode(hasContentDescription("Close") and hasAnyAncestor(hasTestTag("new-session-sheet"))).assertIsDisplayed()
        keyboard(0)
        assertEquals(high, rule.onNodeWithTag("new-session-sheet").fetchSemanticsNode().boundsInRoot.bottom)
    }

    @Test
    @Config(qualifiers = "w320dp-h480dp-xhdpi")
    fun a_small_screen_holds_each_page_and_each_sheet_with_its_way_out() {
        start(updates = updates())
        for (way in pages + sheets) {
            way.go(this)
            val shown = rule.onNodeWithTag(way.shown).fetchSemanticsNode().boundsInRoot
            assertTrue("${way.name} is in the screen: $shown", shown.top >= 0f && shown.left >= 0f && shown.right <= view.width && shown.bottom <= view.height)
            if (way.rises) rule.onNode(hasContentDescription("Close") and hasAnyAncestor(hasTestTag(way.shown))).assertIsDisplayed().performClick() else pressBack()
            rule.waitForIdle()
            assertTrue("${way.name} is left", !there(way.shown))
            home()
        }
    }

    @Test
    fun a_notification_opens_its_page_straight_and_its_way_back_leads_home() {
        start(updates = updates())
        tap("tab:sessions")
        tap("open-settings")
        tap("sound-row")
        rule.runOnIdle { open = SessionKey("server", "a1") }
        rule.waitForIdle()
        rule.onNodeWithTag("page-title").assertTextContains("Fix the login")
        pressBack()
        rule.onNodeWithTag("tab:sessions").assertIsDisplayed()
        assertTrue(!there("settings") && !there("sounds-back"))
    }

    @Test
    fun a_toast_stands_over_a_page_and_over_a_sheet() {
        val phone = start()
        fun says(words: String) {
            rule.runOnIdle { phone.state.value = phone.state.value.let { it.copy(said = it.said + words) } }
            rule.waitForIdle()
        }
        tap("tab:sessions")
        tap("session:server:a1")
        says("Not read whole")
        rule.onNodeWithTag("toast").assertIsDisplayed()
        tap("open-tree")
        rule.onNodeWithTag("toast").assertIsDisplayed()
        // Its cross takes the tap, over the sheet and its scrim.
        tap("toast-close")
        assertTrue(!there("toast"))
        rule.onNodeWithTag("tree").assertIsDisplayed()
        // It stands still while the page goes under it.
        pressBack()
        says("Not read whole either")
        val rest = at("toast")
        finger(0.5f)
        assertEquals(rest, at("toast"))
        giveUp()
    }

    @Test
    fun with_the_animations_removed_nothing_moves() {
        motion.scaleFactor = 0f
        start(updates = updates())
        for (way in pages + sheets) {
            way.go(this)
            val rest = at(way.shown)
            finger(0.5f)
            assertEquals("${way.name} stays under the finger", rest, at(way.shown))
            giveUp()
            finger(0.5f)
            pressBack()
            assertTrue("${way.name} is left all the same", !there(way.shown))
            home()
        }
        // A page is there on the next frame, in its place.
        rule.mainClock.autoAdvance = false
        rule.onNodeWithTag("open-settings").performClick()
        repeat(4) { rule.mainClock.advanceTimeByFrame() }
        assertEquals(0f, at("settings").x)
    }

    @Test
    fun the_way_back_is_android_s_own() {
        val manifest = File("src/main/AndroidManifest.xml").readText()
        assertTrue("Android tells the app the gesture as it goes", "android:enableOnBackInvokedCallback=\"true\"" in manifest)
    }
}
