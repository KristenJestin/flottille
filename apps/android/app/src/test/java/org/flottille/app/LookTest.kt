package org.flottille.app

import android.content.Context
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import androidx.activity.BackEventCompat
import androidx.activity.OnBackPressedDispatcher
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import java.io.File
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.core.Ask
import org.flottille.core.AskOption
import org.flottille.core.AskQuestion
import org.flottille.core.Blocked
import org.flottille.core.Bot
import org.flottille.core.BotSettings
import org.flottille.core.Child
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.FaceLook
import org.flottille.core.ListedProject
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Member
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.Request
import org.flottille.core.Room
import org.flottille.core.SessionRow
import org.flottille.core.Subject
import org.flottille.core.Task
import org.flottille.core.TaskSession
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * Every screen of the app at 390 dp, light and dark (#2677): what is tapped is 44 dp at least, and the
 * screen is drawn to `build/captures`, to be looked at beside the drawing.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w390dp-h844dp-xhdpi", application = android.app.Application::class)
class LookTest {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-27T10:00:00Z").toEpochMilli()
    private var dark by mutableStateOf(false)
    private var open by mutableStateOf<SessionKey?>(null)
    private lateinit var view: View
    private lateinit var back: OnBackPressedDispatcher

    private val request = Request(
        "server", 4, "a1", "run", "call", "git push origin login-fix", false, "It leaves this machine.", "", "",
        "asked by the conversation · #4", listOf("It wants to push a branch."),
    )
    private val ask = Ask(
        "server", "a1", 7, "Which one first?",
        listOf(AskQuestion("Which one first?", listOf(AskOption("The form", "It is what people see."), AskOption("The API", "")), multiple = false)),
    )
    private val said = listOf(
        Entry(1, "user", "Fix the login"),
        Entry(2, "thought", "The form sends no token."),
        Entry(3, "tool", "read src/login.ts"),
        Entry(4, "agent", "## Found it\nThe form sends **no token**. The fix is in `login.ts`:\n\n```ts\nsend({ token })\n```\n\n- the form\n- its test"),
        Entry(5, "user", "And the tests?"),
        Entry(6, "agent", "They pass."),
    )

    private fun phone(joined: Boolean = true, asks: Boolean = false): FakePhone {
        if (!joined) return FakePhone()
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(
                    Machine("server", MachineState.Online, now),
                    Machine("laptop", MachineState.Offline, now),
                    Machine("tower", MachineState.NeedsUpdate, now, "It runs an older Flottille.", version = "0.6.2", toUpdate = true),
                ),
                members = listOf(
                    Member("server", "runner", "server", "teal", you = false, addedBy = "the hub"),
                    Member("laptop", "runner", "laptop", "blue", you = false, addedBy = "the hub"),
                    Member("tower", "runner", "desktop", "orange", you = false, addedBy = "server"),
                    Member("pixel", "controller", "phone", "purple", you = true, addedBy = "the hub"),
                ),
                bots = listOf(
                    Bot("server", "b1", "Ada", face = FaceLook("dome", "teal", mouth = true), state = "at_rest", scope = listOf("recipes", "shop"), lastSaid = "The export is ready to try.", lastAt = now - 3_600_000, unreadSince = now),
                    Bot("server", "b2", "Bo", colour = "#4f8cf7", state = "working", waiting = 1, lastSaid = "One thing is yours to decide.", lastAt = now - 90_000_000),
                    Bot("laptop", "b3", "Cleo", face = FaceLook("cloud", "purple", mouth = true), state = "offline", lastSaid = "Portions scale by weight too.", lastAt = now - 900_000_000),
                ),
                projects = listOf(
                    Project(
                        "recipes",
                        listOf(
                            SessionRow("server", "a1", "Fix the login", "working", now, waiting = asks, subject = Subject("SHOP-60", "Fix the login")),
                            SessionRow("server", "a2", "Its tests", "idle", now - 60_000, pilot = "a1", pilotMachine = "server"),
                            SessionRow("server", "a3", "Read the review", "idle", now - 3_600_000, blocked = Blocked(listOf("Maya"), "review of #12", now), pinned = true),
                        ),
                    ),
                ),
                listed = listOf(ListedProject("server", "recipes", now)),
                requests = if (asks) listOf(request) else emptyList(),
                asks = if (asks) listOf(ask) else emptyList(),
            ),
        )
        phone.pages["a1"] = Conversation(
            "server", "a1", "Fix the login", "auto", working = false, child = false, ended = false, more = false, entries = said,
            children = listOf(Child("c1", "Look for the cause", "reads", "helper", 1), Child("c2", "The tests", "ended", "helper", 1)),
            rooms = listOf(Room("claude", "home", "Claude · home", "38%", 38, "Continue on Claude · home", "38% used")), runsOn = "Claude",
        )
        phone.pages["b1"] = Conversation(
            "server", "b1", "Ada", "ask", working = false, child = false, ended = false, more = false, entries = said, children = emptyList(), bot = true, tasksRead = true,
            tasks = listOf(
                Task(
                    1, "Release the shop", "waiting_for_you", "Waiting for you", open = true, tickets = listOf("SHOP-12"),
                    sessions = listOf(TaskSession("server", "a1", "Fix the login", "working", "working · server")),
                ),
                Task(2, "Tidy the tests", "in_progress", "In progress", open = true),
            ),
        )
        phone.botSettings["b1"] = BotSettings(
            name = "Ada", role = "Review what I name.", mode = "ask", allProjects = false, scope = listOf("recipes"), staleDays = 3,
            ceiling = 120_000, botModel = "opus", machine = "server", face = FaceLook("dome", "teal", mouth = true),
        )
        phone.notebooks["b1"] = "The release waits for the review of #12."
        return phone
    }

    private fun start(phone: FakePhone, at: String? = null, updates: UpdateModel? = null) {
        open = at?.let { SessionKey("server", it) }
        rule.setContent {
            view = LocalView.current
            back = LocalOnBackPressedDispatcherOwner.current!!.onBackPressedDispatcher
            val night = if (dark) Configuration.UI_MODE_NIGHT_YES else Configuration.UI_MODE_NIGHT_NO
            val themed = Configuration(LocalConfiguration.current).apply { uiMode = (uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or night }
            CompositionLocalProvider(LocalConfiguration provides themed) {
                FlottilleApp(phone, "pixel", ZoneOffset.UTC, { now }, scanner = {}, open = open, updates = updates)
            }
        }
        rule.waitForIdle()
    }

    private fun tap(tag: String) {
        rule.onNodeWithTag(tag).performClick()
        rule.waitForIdle()
    }

    /** The words of a text open what they name: a target within a line is as high as the line. */
    private val inLine = listOf("task-ref:", "dropped-ref:", "task-proof:", "task-card-end:", "sent-quote:", "sent-picture:")

    private fun looked(screen: String) {
        val least = with(rule.density) { 44.dp.roundToPx() }
        val tapped = SemanticsMatcher.keyIsDefined(SemanticsActions.OnClick) and SemanticsMatcher.keyNotDefined(SemanticsActions.SetText) and SemanticsMatcher.keyNotDefined(SemanticsProperties.EditableText)
        val small = rule.onAllNodes(tapped, useUnmergedTree = true).fetchSemanticsNodes().mapNotNull { node ->
            val tag = node.config.getOrNull(SemanticsProperties.TestTag).orEmpty()
            val name = tag.ifEmpty { "${node.config.getOrNull(SemanticsProperties.ContentDescription) ?: node.children.map { it.config.getOrNull(SemanticsProperties.Text) }}" }
            "$name: ${node.size}".takeIf { (node.size.width < least || node.size.height < least) && inLine.none(tag::startsWith) }
        }
        for (night in listOf(false, true)) {
            dark = night
            rule.waitForIdle()
            rule.mainClock.advanceTimeBy(500)
            val picture = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
            rule.runOnUiThread { view.draw(Canvas(picture)) }
            val file = File("build/captures/$screen-${if (night) "dark" else "light"}.png").apply { parentFile!!.mkdirs() }
            file.outputStream().use { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }
            assertTrue("$screen is drawn", (0 until picture.height step 8).map { picture.getPixel(picture.width / 2, it) }.distinct().size > 1)
        }
        dark = false
        rule.waitForIdle()
        assertEquals("$screen: what is tapped is 44 dp at least", emptyList<String>(), small)
    }

    @Test
    fun every_target_of_the_first_pages_is_44_dp() {
        start(phone(asks = true))
        looked("home")
        tap("open-machines")
        looked("machines")
        tap("pile:bots:server")
        looked("machines-pile")
        tap("machine-more:laptop")
        looked("machine-about")
        rule.runOnUiThread { back.onBackPressed() }
        rule.waitForIdle()
        rule.runOnUiThread { back.onBackPressed() }
        rule.waitForIdle()
        tap("open-settings")
        looked("this-phone")
        rule.runOnUiThread { back.onBackPressed() }
        rule.waitForIdle()
        tap("open-search")
        looked("search")
    }

    @Test
    fun every_target_of_joining_is_44_dp() {
        start(phone(joined = false))
        looked("join")
    }

    @Test
    fun every_target_of_a_new_session_is_44_dp() {
        start(phone())
        tap("new-session")
        looked("new-session")
        tap("listed:server:recipes")
        looked("new-session-form")
    }

    /** The finger half way, on Android's own back. */
    private fun half() {
        rule.runOnUiThread { back.dispatchOnBackStarted(BackEventCompat(0f, 800f, 0f, BackEventCompat.EDGE_LEFT)) }
        rule.waitForIdle()
        rule.runOnUiThread { back.dispatchOnBackProgressed(BackEventCompat(390f, 800f, 0.5f, BackEventCompat.EDGE_LEFT)) }
        rule.waitForIdle()
    }

    @Test
    fun every_target_is_44_dp_with_the_finger_half_way_back() {
        start(phone())
        tap("session:server:a1")
        half()
        looked("back-from-a-page")
        rule.runOnUiThread { back.dispatchOnBackCancelled() }
        rule.waitForIdle()
        tap("open-tree")
        half()
        looked("back-from-a-sheet")
    }

    @Test
    @Config(qualifiers = "w320dp-h480dp-xhdpi")
    fun every_target_on_a_small_screen_is_44_dp() {
        start(phone())
        looked("small-home")
        tap("new-session")
        tap("listed:server:recipes")
        looked("small-new-session")
        rule.runOnUiThread { back.onBackPressed() }
        rule.waitForIdle()
        rule.runOnUiThread { back.onBackPressed() }
        rule.waitForIdle()
        tap("bot:server:b1")
        looked("small-bot")
        tap("open-bot-menu")
        tap("bot-menu:settings")
        looked("small-bot-settings")
    }

    @Test
    fun every_target_of_a_session_is_44_dp() {
        val phone = phone(asks = true)
        start(phone, at = "a1")
        looked("session")
        tap("open-tree")
        looked("session-tree")
        rule.runOnIdle { phone.state.value = phone.state.value.let { it.copy(said = it.said + "The sessions of laptop could not be read whole") } }
        rule.waitForIdle()
        looked("toast")
    }

    @Test
    fun every_target_of_a_session_s_menus_is_44_dp() {
        start(phone(), at = "a1")
        tap("mode")
        looked("session-mode")
        tap("mode:ask")
        tap("open-session-menu")
        looked("session-menu")
    }

    @Test
    fun every_target_of_a_bot_is_44_dp() {
        val phone = phone()
        phone.state.value = phone.state.value.copy(
            requests = listOf(
                request.copy(
                    agent = "a9", title = "Put this work online?", does = "It goes on the forge, where the others can see it.", undone = "Can be undone",
                    button = "Put it online", saysWho = "The session “Remove the export” says", said = "The export is ready.", why = "", says = emptyList(), page = "b1", session = "a9",
                ),
            ),
        )
        start(phone, at = "b1")
        looked("bot")
        rule.runOnIdle { phone.state.value = phone.state.value.copy(machines = phone.state.value.machines.map { it.copy(state = MachineState.Offline) }) }
        rule.waitForIdle()
        looked("bot-off")
        rule.runOnIdle { phone.state.value = phone(asks = false).view.copy(conversation = phone.state.value.conversation) }
        rule.waitForIdle()
        tap("page-title")
        looked("bot-places")
        rule.runOnUiThread { back.onBackPressed() }
        rule.waitForIdle()
        tap("open-rail")
        looked("bot-rail")
    }

    @Test
    fun every_target_of_a_bot_s_menu_and_its_settings_is_44_dp() {
        start(phone(), at = "b1")
        tap("open-bot-menu")
        looked("bot-menu")
        tap("bot-menu:settings")
        looked("bot-settings")
        rule.onNodeWithTag("face-row:top").performScrollTo()
        tap("face-row:top")
        looked("bot-face")
    }

    @Test
    fun every_target_of_an_update_is_44_dp() {
        val context: Context = ApplicationProvider.getApplicationContext()
        val updates = FakeUpdate(context).model()
        start(phone(), updates = updates)
        rule.runOnIdle { updates.inFront() }
        rule.waitForIdle()
        looked("home-update")
        tap("update-line")
        looked("update")
    }
}
