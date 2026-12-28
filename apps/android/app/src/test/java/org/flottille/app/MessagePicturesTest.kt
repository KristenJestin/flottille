package org.flottille.app

import android.graphics.Bitmap
import androidx.activity.ComponentActivity
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.doubleClick
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasStateDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipe
import java.io.ByteArrayOutputStream
import java.time.Instant
import java.time.ZoneOffset
import java.util.concurrent.atomic.AtomicInteger
import kotlin.coroutines.CoroutineContext
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Runnable
import kotlinx.coroutines.runBlocking
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Part
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.SessionRow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * The pictures of a message on the phone (#2462): its marker is a chip in the line where the user put
 * it, in a session's conversation as in a bot's, and a tap on it or on its thumbnail opens the picture
 * over the whole screen, from its place and back to it.
 */
// The native graphics: a picture is really decoded.
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w360dp-h720dp-night-xhdpi", application = android.app.Application::class)
class MessagePicturesTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val since = Instant.parse("2026-12-27T09:00:00Z").toEpochMilli()

    private fun picture(): ByteArray = ByteArrayOutputStream().also {
        Bitmap.createBitmap(640, 400, Bitmap.Config.ARGB_8888).apply { eraseColor(0xFF1D2430.toInt()) }.compress(Bitmap.CompressFormat.PNG, 100, it)
    }.toByteArray()

    /** The user's message, as the core cuts it. */
    private fun message(after: String = " stays red") = Entry(
        1, "user", "The third row of [Image 1: login-page.png]$after", listOf("a-0.png"),
        parts = listOf(Part("The third row of "), Part("", 1, picture = "a-0.png", name = "login-page.png"), Part(after)),
    )

    private fun phone(entry: Entry, agent: String = "a1"): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, since)),
                projects = listOf(Project("app", listOf(SessionRow("server", "a1", "Fix the login", "idle", 5)))),
                bots = listOf(Bot("server", "b1", "Ada", colour = "#4f8cf7")),
            ),
        )
        phone.pages[agent] = Conversation(
            "server", agent, "Fix the login", "ask", false, child = false, ended = false, more = false,
            entries = listOf(entry), children = emptyList(), bot = agent == "b1",
        )
        phone.pictureBytes["a-0.png"] = picture()
        phone.pictureBytes["a-1.png"] = picture()
        return phone
    }

    private fun start(phone: FakePhone, agent: String = "a1") {
        rule.setContent { FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, open = SessionKey("server", agent)) }
        rule.waitForIdle()
    }

    private fun chip(number: Int = 1): SemanticsNodeInteraction =
        rule.onNode(hasTestTag("sent-picture:$number") and hasAnyAncestor(hasTestTag("entry:1")))

    private fun thumbnail() = rule.onNodeWithTag("picture:a-0.png")

    private fun SemanticsNodeInteraction.bounds(): Rect = fetchSemanticsNode().boundsInRoot

    private fun opened() = rule.onAllNodesWithTag("picture-open").fetchSemanticsNodes().isNotEmpty()

    /** Waits for the picture to be read, on another thread, and open whole. */
    private fun whole() {
        rule.waitUntil(5_000) { opened() }
        rule.waitForIdle()
    }

    /** Where the picture is as it starts to grow. */
    private fun grownFrom(tapped: SemanticsNodeInteraction): Rect {
        rule.mainClock.autoAdvance = false
        tapped.performClick()
        repeat(500) {
            if (opened()) return rule.onNodeWithTag("picture-open").bounds()
            Thread.sleep(10)
            rule.mainClock.advanceTimeByFrame()
        }
        error("the picture did not open")
    }

    private fun near(expected: Rect, seen: Rect) {
        val far = listOf(expected.left - seen.left, expected.top - seen.top, expected.right - seen.right, expected.bottom - seen.bottom)
        assertTrue("$seen, not $expected", far.all { kotlin.math.abs(it) <= 2f })
    }

    @Test
    fun a_picture_s_marker_is_a_chip_on_the_phone() {
        start(phone(message()))
        chip().assertIsDisplayed().assertContentDescriptionEquals("Image 1: login-page.png")
        rule.onNode(hasText("The third row of Image 1 stays red") and hasAnyAncestor(hasTestTag("entry:1"))).assertIsDisplayed()
        rule.onNode(hasText("[Image", substring = true)).assertDoesNotExist()
        thumbnail().assertIsDisplayed().assertContentDescriptionEquals("Image 1: login-page.png")
    }

    @Test
    fun a_picture_s_marker_is_a_chip_in_a_bot_s_conversation() {
        start(phone(message(), "b1"), "b1")
        chip().assertIsDisplayed()
        chip().performClick()
        whole()
        rule.onNodeWithTag("picture-viewer").assertIsDisplayed()
    }

    @Test
    fun a_marker_typed_by_hand_stays_text_on_the_phone() {
        start(phone(message(" and [Image 1: login-page.png] or [Image 4: x.png]")))
        rule.onNode(hasText("The third row of Image 1 and [Image 1: login-page.png] or [Image 4: x.png]")).assertIsDisplayed()
        chip(4).assertDoesNotExist()
    }

    @Test
    fun the_picture_grows_from_its_thumbnail_and_goes_back_there() {
        start(phone(message()))
        val place = thumbnail().bounds()
        near(place, grownFrom(chip()))
        rule.mainClock.advanceTimeBy(100)
        val growing = rule.onNodeWithTag("picture-open").bounds()
        rule.mainClock.advanceTimeBy(500)
        val screen = rule.onNodeWithTag("picture-viewer").bounds()
        val open = rule.onNodeWithTag("picture-open").bounds()
        assertEquals(screen.width, open.width, 1f)
        assertTrue(growing.width > place.width && growing.width < open.width)

        rule.onNodeWithTag("picture-close").performClick()
        rule.mainClock.advanceTimeBy(100)
        assertTrue(rule.onNodeWithTag("picture-open").bounds().width < open.width)
        rule.mainClock.advanceTimeBy(500)
        rule.onNodeWithTag("picture-viewer").assertDoesNotExist()
        thumbnail().assertIsDisplayed()
    }

    @Test
    fun the_picture_grows_from_its_chip_when_its_thumbnail_is_out_of_sight() {
        // The page opens on its end: the thumbnail is above it, the chip in sight.
        val long = (1..60).joinToString("") { "Line $it.\n" }
        val entry = Entry(
            1, "user", "$long[Image 1: login-page.png]", listOf("a-0.png"),
            parts = listOf(Part(long), Part("", 1, picture = "a-0.png", name = "login-page.png")),
        )
        start(phone(entry))
        val place = chip().bounds()
        near(place, grownFrom(chip()))
    }

    @Test
    fun a_double_tap_zooms_and_one_tap_hides_the_bar() {
        start(phone(message()))
        thumbnail().performClick()
        whole()
        val surface = rule.onNodeWithTag("picture-surface")
        rule.onNodeWithTag("picture-bar").assertIsDisplayed()

        surface.performTouchInput { click() }
        rule.mainClock.advanceTimeBy(1_000)
        rule.onNodeWithTag("picture-bar").assertDoesNotExist()
        surface.performTouchInput { click() }
        rule.mainClock.advanceTimeBy(1_000)
        rule.onNodeWithTag("picture-bar").assertIsDisplayed()

        surface.performTouchInput { doubleClick() }
        rule.mainClock.advanceTimeBy(1_000)
        rule.onNode(hasTestTag("picture-surface") and hasStateDescription("Zoomed in")).assertExists()
        // Zoomed, a drag moves it: it does not close.
        surface.performTouchInput { swipe(center, center + Offset(0f, 400f)) }
        rule.mainClock.advanceTimeBy(1_000)
        surface.performTouchInput { doubleClick() }
        rule.mainClock.advanceTimeBy(1_000)
        rule.onNode(hasTestTag("picture-surface") and hasStateDescription("Whole")).assertExists()
    }

    @Test
    fun a_drag_down_or_back_sends_the_picture_back() {
        start(phone(message()))
        thumbnail().performClick()
        whole()
        // A short drag is let go: it comes back to the middle.
        val middle = rule.onNodeWithTag("picture-open").bounds()
        rule.onNodeWithTag("picture-surface").performTouchInput { swipe(center, center + Offset(0f, 60.dpx())) }
        rule.waitForIdle()
        near(middle, rule.onNodeWithTag("picture-open").bounds())
        rule.onNodeWithTag("picture-surface").performTouchInput { swipe(center, center + Offset(0f, 200.dpx())) }
        rule.waitForIdle()
        rule.onNodeWithTag("picture-viewer").assertDoesNotExist()

        thumbnail().performClick()
        whole()
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
        rule.onNodeWithTag("picture-viewer").assertDoesNotExist()
        // The page itself stays.
        chip().assertIsDisplayed()
    }

    private fun Int.dpx(): Float = this * rule.density.density

    @Test
    fun the_bar_says_which_of_its_message_s_pictures_it_is() {
        val two = message().copy(images = listOf("a-0.png", "a-1.png"))
        start(phone(two))
        chip().performClick()
        whole()
        rule.onNodeWithText("Image 1 of 2").assertIsDisplayed()
        rule.onNodeWithText("login-page.png").assertIsDisplayed()
        rule.onNodeWithTag("picture-close").performClick()
        rule.waitForIdle()
        // One no marker names has its number alone.
        rule.onNodeWithTag("picture:a-1.png").performClick()
        whole()
        rule.onNodeWithText("Image 2 of 2").assertIsDisplayed()
    }

    @Test
    fun a_picture_read_already_opens_while_its_machine_is_off() {
        val phone = phone(message())
        start(phone)
        phone.pictureBytes.clear()
        phone.state.value = phone.state.value.copy(machines = listOf(Machine("server", MachineState.Offline, since)))
        rule.waitForIdle()
        chip().performClick()
        whole()
        rule.onNodeWithTag("picture-viewer").assertIsDisplayed()
    }

    @Test
    fun a_thumbnail_is_decoded_once_and_off_the_thread_that_draws() = runBlocking {
        val decodes = AtomicInteger()
        val aside = object : CoroutineDispatcher() {
            override fun dispatch(context: CoroutineContext, block: Runnable) {
                decodes.incrementAndGet()
                Dispatchers.Default.dispatch(context, block)
            }
        }
        val pictures = MessagePictures(
            phone(message()), SessionKey("server", "a1"), mutableStateOf(true), PictureViewer(), this, 720, mutableStateOf({ _: String -> }), aside,
        )
        val first = pictures.thumbnail("a-0.png")
        assertNotNull(first)
        // It comes back into sight: the same one, at once.
        assertSame(first, pictures.thumbnail("a-0.png"))
        assertSame(first, pictures.look("a-0.png"))
        assertEquals(1, decodes.get())
    }

    @Test
    fun a_picture_that_was_never_read_says_why() {
        val phone = phone(message())
        phone.pictureBytes.clear()
        start(phone)
        rule.mainClock.autoAdvance = false
        chip().performClick()
        rule.mainClock.advanceTimeBy(500)
        rule.onNodeWithText("no picture named a-0.png").assertExists()
        rule.onNodeWithTag("picture-viewer").assertDoesNotExist()
    }
}
