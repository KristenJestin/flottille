package org.flottille.app

import android.content.Intent
import android.webkit.CookieManager
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasAnyDescendant
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.text.TextLayoutResult
import java.time.Instant
import java.time.ZoneOffset
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.FileLink
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.OpenedTunnel
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.Run
import org.flottille.core.SessionRow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** What the system is asked for a run's page, kept. */
class FakeTunnelHost : TunnelHost {
    val kept = mutableListOf<OpenedTunnel>()
    val browsed = mutableListOf<String>()

    override fun keepForBrowser(opened: OpenedTunnel) {
        kept += opened
    }

    override fun browse(url: String) {
        browsed += url
    }
}

/**
 * A run's page and the links an agent shows (#831, `docs/remote.md`, "Tunnels", "On the phone"),
 * against a fake core: Open reads the address through a tunnel in the app, Open in browser hands it
 * to the user's browser and keeps the tunnel (the system's side is the instrumentation tests'),
 * a page of the web opens as it is, a viewer has no tunnel to open.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-night-xhdpi", application = android.app.Application::class)
class TunnelPageTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val since = Instant.parse("2026-11-21T22:14:00Z").toEpochMilli()
    private val host = FakeTunnelHost()
    private val dev = Run("r1", "pnpm dev", "http://localhost:5173/app")

    private fun phone(
        runs: List<Run> = listOf(dev),
        entries: List<Entry> = listOf(Entry(1, "user", "Start the app")),
        role: String = "controller",
    ): FakePhone {
        val phone = FakePhone(
            PhoneView(
                role = role,
                name = "pixel",
                machines = listOf(Machine("server", MachineState.Online, since)),
                projects = listOf(Project("app", listOf(SessionRow("server", "a1", "Fix the login", "idle", 5)))),
            ),
        )
        phone.pages["a1"] = Conversation("server", "a1", "Fix the login", "auto", false, false, false, false, entries, emptyList(), runs)
        return phone
    }

    private fun start(phone: FakePhone, tunnels: TunnelHost = host) {
        rule.setContent {
            FlottilleApp(phone = phone, deviceName = "pixel", zone = ZoneOffset.UTC, tunnels = tunnels)
        }
        rule.onNodeWithTag("tab:sessions").performClick()
        rule.onNodeWithTag("session:server:a1").performClick()
        rule.waitForIdle()
    }

    /** What the node tagged [tag] says, in a text of its own. */
    private fun says(tag: String, text: String) {
        rule.onNode(hasTestTag(tag) and hasAnyDescendant(hasText(text, substring = true))).assertExists()
    }

    @Test
    fun a_run_s_page_opens_in_the_app_through_a_tunnel() {
        val phone = phone()
        start(phone)
        rule.onNodeWithTag("run:r1").assertIsDisplayed()
        rule.onNodeWithTag("run-open:r1").performClick()
        rule.waitForIdle()
        // The core was asked for the run's own address, then the web view reads the address through the tunnel.
        assertEquals(listOf(Triple("server", "r1", "http://localhost:5173/app")), phone.opened)
        // For the app's own web view: its tunnel has no idle end, its panel closes it.
        assertEquals(listOf(false), phone.openedForBrowser)
        rule.onNodeWithTag("browser").assertIsDisplayed()
        rule.onNodeWithTag("browser-page").assertIsDisplayed()
        says("tunnel:r1", "localhost:41001 to server")
        rule.onNodeWithTag("browser-close").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("browser-page").assertDoesNotExist()
        assertTrue(host.kept.isEmpty() && host.browsed.isEmpty())
    }

    @Test
    fun closing_the_in_app_browser_closes_its_tunnel() {
        val phone = phone()
        start(phone)
        rule.onNodeWithTag("run-open:r1").performClick()
        rule.waitForIdle()
        // Open: its row says the tunnel, and none is closed while the page is up.
        says("tunnel:r1", "localhost:41001 to server")
        assertEquals(emptyList<String>(), phone.closedTunnels)
        rule.onNodeWithTag("browser-close").performClick()
        rule.waitForIdle()
        // The listener of a tunnel is reachable by any app of the phone: it does not outlive its page.
        assertEquals(listOf("t1"), phone.closedTunnels)
        rule.onNodeWithTag("tunnel:r1").assertDoesNotExist()
    }

    @Test
    fun pressing_back_in_the_in_app_browser_closes_its_tunnel() {
        val phone = phone()
        start(phone)
        rule.onNodeWithTag("run-open:r1").performClick()
        rule.waitForIdle()
        assertEquals(emptyList<String>(), phone.closedTunnels)
        // Back with no page to go back to leaves the panel, as Close does.
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
        assertEquals(listOf("t1"), phone.closedTunnels)
        rule.onNodeWithTag("browser-page").assertDoesNotExist()
        rule.onNodeWithTag("tunnel:r1").assertDoesNotExist()
    }

    @Test
    fun a_tunnel_does_not_outlive_the_page_it_was_opened_from() {
        val phone = phone()
        start(phone)
        rule.onNodeWithTag("run-open:r1").performClick()
        rule.waitForIdle()
        // The session page itself goes (the screen under the browser's panel): the tunnel goes with it.
        rule.onNodeWithTag("page-back").performSemanticsAction(SemanticsActions.OnClick)
        rule.waitForIdle()
        rule.onNodeWithTag("page").assertDoesNotExist()
        assertEquals(listOf("t1"), phone.closedTunnels)
    }

    @Test
    fun the_cookies_of_a_page_go_when_its_panel_closes() {
        val phone = phone()
        start(phone)
        rule.onNodeWithTag("run-open:r1").performClick()
        rule.waitForIdle()
        CookieManager.getInstance().setCookie("http://localhost:41001/", "session=abc")
        assertEquals("session=abc", CookieManager.getInstance().getCookie("http://localhost:41001/"))
        rule.onNodeWithTag("browser-close").performClick()
        rule.waitForIdle()
        assertNull(CookieManager.getInstance().getCookie("http://localhost:41001/"))
    }

    @Test
    fun the_cookies_of_a_page_go_when_its_tunnel_ends() {
        val phone = phone()
        start(phone)
        rule.onNodeWithTag("run-open:r1").performClick()
        rule.waitForIdle()
        CookieManager.getInstance().setCookie("http://localhost:41001/", "session=abc")
        phone.tunnelEnds("t1", "run r1 ended")
        rule.waitForIdle()
        assertNull(CookieManager.getInstance().getCookie("http://localhost:41001/"))
    }

    @Test
    fun open_in_browser_hands_the_local_address_to_the_system_and_keeps_the_tunnel() {
        val phone = phone()
        start(phone)
        rule.onNodeWithTag("run-browser:r1").performClick()
        rule.waitForIdle()
        assertEquals(1, host.kept.size)
        // The user's browser reaches this tunnel for as long as it likes: it has an idle end.
        assertEquals(listOf(true), phone.openedForBrowser)
        assertEquals("http://localhost:41001/app", host.kept.single().url)
        assertEquals("t1", host.kept.single().tunnel.tunnel)
        // The in-app browser stays closed: the page is the user's browser's.
        rule.onNodeWithTag("browser-page").assertDoesNotExist()
    }

    @Test
    fun a_link_an_agent_shows_opens_like_a_run_s_address() {
        val shown = Entry(2, "link", "The app", emptyList(), "http://localhost:5173/")
        val phone = phone(runs = emptyList(), entries = listOf(Entry(1, "user", "Start the app"), shown))
        start(phone)
        rule.onNodeWithTag("link:2").assertIsDisplayed()
        rule.onNodeWithTag("link-open:2").performClick()
        rule.waitForIdle()
        // A link names no run: the core takes the one that serves its port.
        assertEquals(listOf(Triple("server", null, "http://localhost:5173/")), phone.opened)
        rule.onNodeWithTag("browser-page").assertIsDisplayed()
    }

    @Test
    fun a_page_of_the_web_opens_as_it_is() {
        val shown = Entry(2, "link", "The docs", emptyList(), "https://example.org/docs")
        start(phone(runs = emptyList(), entries = listOf(shown)))
        rule.onNodeWithTag("link-browser:2").assertDoesNotExist()
        rule.onNodeWithTag("link-open:2").performClick()
        rule.waitForIdle()
        assertEquals(listOf("https://example.org/docs"), host.browsed)
        rule.onNodeWithTag("browser-page").assertDoesNotExist()
    }

    @Test
    fun a_viewer_s_page_draws_no_tunnel() {
        val shown = Entry(2, "link", "The app", emptyList(), "http://localhost:5173/")
        start(phone(role = "viewer", entries = listOf(shown)))
        rule.onNodeWithTag("run:r1").assertDoesNotExist()
        rule.onNodeWithTag("link-open:2").assertDoesNotExist()
        rule.onNodeWithTag("link-browser:2").assertDoesNotExist()
    }

    @Test
    fun a_tunnel_the_machine_refuses_is_said_and_opens_nothing() {
        val phone = phone()
        phone.refusals["openAddress"] = "refused: port 5173 is none of run r1's"
        start(phone)
        rule.onNodeWithTag("run-open:r1").performClick()
        rule.waitForIdle()
        says("toast", "Not opened: refused: port 5173 is none of run r1's")
        rule.onNodeWithTag("browser-page").assertDoesNotExist()
        // The button is there to be tried again.
        rule.onNodeWithTag("run-open:r1").assertIsDisplayed()
    }

    @Test
    fun the_browser_says_when_its_tunnel_ends() {
        val phone = phone()
        start(phone)
        rule.onNodeWithTag("run-open:r1").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("browser-ended").assertDoesNotExist()
        phone.tunnelEnds("t1", "run r1 ended")
        rule.waitForIdle()
        says("browser-ended", "The tunnel ended: run r1 ended")
    }

    @Test
    fun a_tunnel_held_to_a_run_is_closed_from_its_row() {
        val phone = phone()
        start(phone)
        rule.onNodeWithTag("run-browser:r1").performClick()
        rule.waitForIdle()
        rule.onNodeWithTag("tunnel-close:r1").performClick()
        rule.waitForIdle()
        assertEquals(listOf("t1"), phone.closedTunnels)
        rule.onNodeWithTag("tunnel:r1").assertDoesNotExist()
    }

    /** Taps the link that reads [word] in the message text that reads [text]. */
    private fun tapLink(text: String, word: String) {
        val node = rule.onNodeWithText(text)
        val out = mutableListOf<TextLayoutResult>()
        node.fetchSemanticsNode().config[SemanticsActions.GetTextLayoutResult].action!!.invoke(out)
        val box = out.first().getBoundingBox(text.indexOf(word))
        node.performTouchInput { click(box.center) }
        rule.waitForIdle()
    }

    /** The page with the system's own host: what it hands the user's browser is a started activity. */
    private fun startWithTheSystem(vararg messages: String): FakePhone {
        val phone = phone(runs = emptyList(), entries = messages.mapIndexed { i, text -> Entry(i + 1L, "agent", text) })
        start(phone, SystemTunnelHost(rule.activity))
        return phone
    }

    @Test
    fun a_markdown_link_of_another_scheme_starts_no_activity() {
        val phone = startWithTheSystem(
            "Read [the notes](file:///sdcard/notes.txt) here.",
            "Scan <intent://scan/#Intent;scheme=zxing;end> there.",
            "Or [call](tel:1) them.",
        )
        tapLink("Read the notes here.", "notes")
        tapLink("Scan intent://scan/#Intent;scheme=zxing;end there.", "intent")
        tapLink("Or call them.", "call")
        assertNull(shadowOf(rule.activity).nextStartedActivity)
        assertTrue(phone.opened.isEmpty())
    }

    @Test
    fun a_markdown_link_to_the_machine_opens_through_its_tunnel() {
        val phone = phone(runs = emptyList(), entries = listOf(Entry(1, "agent", "It runs on [the app](http://localhost:5173/login).")))
        start(phone)
        tapLink("It runs on the app.", "app")
        // As a link card's Open: the core opens the address through a tunnel, read in the app.
        assertEquals(listOf(Triple("server", null, "http://localhost:5173/login")), phone.opened)
        rule.onNodeWithTag("browser-page").assertIsDisplayed()
        assertTrue(host.browsed.isEmpty())
    }

    @Test
    fun a_markdown_link_of_the_web_opens_in_the_browser() {
        val phone = startWithTheSystem("Read [the guide](https://example.org/guide) first.")
        tapLink("Read the guide first.", "guide")
        val started = shadowOf(rule.activity).nextStartedActivity
        assertEquals(Intent.ACTION_VIEW, started?.action)
        assertEquals("https://example.org/guide", started?.dataString)
        assertTrue(phone.opened.isEmpty())
    }

    @Test
    fun a_path_of_a_message_opens_the_copy_its_machine_sends() {
        val text = "The report: /w/out/report.html now."
        val linked = "Or see [the report](/w/out/report.html) again."
        val link = FileLink("/w/out/report.html", 7, "report.html", false)
        // The same file shown with `show_link`: its card's Open goes where the path goes.
        val card = Entry(3, "link", "Report", emptyList(), "/w/out/report.html", files = listOf(FileLink("/w/out/report.html", 3, "report.html", false)))
        val phone = phone(
            runs = emptyList(),
            entries = listOf(Entry(1, "agent", text, files = listOf(link)), Entry(2, "agent", linked, files = listOf(link)), card),
        )
        phone.fileBytes[7] = "<h1>report</h1>".toByteArray()
        phone.fileBytes[3] = "<h1>report</h1>".toByteArray()
        start(phone, SystemTunnelHost(rule.activity))
        tapLink(text, "report.html")
        rule.waitForIdle()
        // The machine sent a copy into the app's cache, and the phone's handler is given it, read only.
        assertEquals(1, phone.copied.size)
        assertEquals("<h1>report</h1>", java.io.File(phone.copied[0]).readText())
        assertTrue(phone.copied[0].endsWith("/files/7-report.html"))
        val started = shadowOf(rule.activity).nextStartedActivity
        assertEquals(Intent.ACTION_VIEW, started?.action)
        assertTrue(started!!.dataString!!.startsWith("content://"))
        assertTrue(started.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
        assertTrue(phone.opened.isEmpty())

        // A Markdown link to the same file opens the same copy.
        tapLink("Or see the report again.", "report")
        rule.waitForIdle()
        assertEquals(Intent.ACTION_VIEW, shadowOf(rule.activity).nextStartedActivity?.action)

        // The card of the file shown: its own copy, opened the same way.
        rule.onNodeWithTag("link-open:3").performClick()
        rule.waitForIdle()
        assertTrue("${phone.copied}", phone.copied.last().endsWith("/files/3-report.html"))
        assertEquals(Intent.ACTION_VIEW, shadowOf(rule.activity).nextStartedActivity?.action)
        assertTrue(phone.opened.isEmpty())
    }

    @Test
    fun a_path_its_machine_did_not_say_stays_text() {
        val phone = startWithTheSystem("See /w/missing.md here.")
        tapLink("See /w/missing.md here.", "missing")
        assertNull(shadowOf(rule.activity).nextStartedActivity)
        assertTrue(phone.copied.isEmpty())
    }

    @Test
    fun a_markdown_link_its_machine_refused_says_why_on_a_tap() {
        val text = "See [the brief](/w/brief.md) first."
        val link = FileLink("/w/brief.md", 9, "", false, refused = "/w/brief.md is outside what this agent may show")
        val phone = phone(runs = emptyList(), entries = listOf(Entry(1, "agent", text, files = listOf(link))))
        start(phone, SystemTunnelHost(rule.activity))
        tapLink("See the brief first.", "brief")
        says("toast", "Not opened: /w/brief.md is outside what this agent may show")
        assertNull(shadowOf(rule.activity).nextStartedActivity)
        assertTrue(phone.copied.isEmpty())
    }

    @Test
    fun a_markdown_link_to_a_path_its_machine_did_not_say_says_why() {
        val phone = startWithTheSystem("See [the notes](/w/notes.md) here.")
        tapLink("See the notes here.", "notes")
        says("toast", "Not opened: /w/notes.md is no file this agent showed")
        assertNull(shadowOf(rule.activity).nextStartedActivity)
        assertTrue(phone.copied.isEmpty())
    }
}
