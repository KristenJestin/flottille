package org.flottille.app

// Throwaway (#2101), never committed: the Bots section and a bot's page on the phone, as PNGs.
import android.graphics.Bitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import java.io.File
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.core.Bot
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Member
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.SessionRow
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@GraphicsMode(GraphicsMode.Mode.NATIVE)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h740dp-night-xhdpi", application = android.app.Application::class)
class PhoneCapture2101 {
    @get:Rule
    val rule = createComposeRule()

    private val now = Instant.parse("2026-12-17T10:00:00Z").toEpochMilli()

    private fun save(name: String) {
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(2000)
        val out = File(System.getenv("PHONE_OUT") ?: "/tmp/phone-2101").apply { mkdirs() }
        val bitmap = rule.onRoot().captureToImage().asAndroidBitmap()
        File(out, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    @Test
    fun capture() {
        val phone = FakePhone(
            PhoneView(
                role = "controller",
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, now), Machine("laptop", MachineState.Offline, now)),
                members = listOf(
                    Member("server", "runner", "server", "teal", you = false, addedBy = "the hub"),
                    Member("laptop", "runner", "laptop", "blue", you = false, addedBy = "the hub"),
                ),
                bots = listOf(
                    Bot("server", "b1", "Ada", colour = "", faceHead = "egg", faceColour = "teal", state = "at_rest"),
                    Bot("server", "b3", "Scout", colour = "#e85d9c", state = "working"),
                    Bot("laptop", "b2", "Pip", colour = "", faceHead = "dome", faceColour = "blue", state = "offline"),
                ),
                projects = listOf(Project("atlas", listOf(SessionRow("server", "s1", "Ship the export", "working", now, created = now)))),
            ),
        )
        phone.pages["b1"] = Conversation(
            "server", "b1", "Ada", "ask", false, child = false, ended = false, more = false,
            entries = listOf(Entry(1, "user", "Watch the nightly build"), Entry(2, "agent", "I will watch it.")),
            children = emptyList(), bot = true, tasks = emptyList(), tasksRead = true,
        )
        rule.setContent { FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, now = { now }) }
        rule.waitForIdle()
        rule.onNodeWithTag("tab:sessions").performClick()
        save("phone-1-bots")
        rule.onNodeWithTag("bot:server:b1").performClick()
        save("phone-2-page")
    }
}
