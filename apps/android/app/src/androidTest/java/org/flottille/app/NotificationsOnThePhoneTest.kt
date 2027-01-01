package org.flottille.app

import android.Manifest
import android.app.ActivityManager
import android.app.Notification
import android.app.NotificationManager
import android.app.RemoteInput
import android.content.Context
import android.service.notification.StatusBarNotification
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import org.flottille.core.Ask
import org.flottille.core.AskQuestion
import org.flottille.core.Bot
import org.flottille.core.Dismissed
import org.flottille.core.FaceLook
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Notice
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.SessionRow
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test

/**
 * The notifications on the emulator (#828, `docs/remote.md`, "Notifications"): the service that keeps
 * the connection to the hub, its notifications, Allow and Deny and the activity they open are the
 * real ones; the core is played by [PlayedPhone], whose view says what the hub told.
 */
class NotificationsOnThePhoneTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context: Context = instrumentation.targetContext
    private val server = FakeRunServer()
    private val manager = context.getSystemService(NotificationManager::class.java)
    private lateinit var phone: PlayedPhone
    private val application get() = context.applicationContext as FlottilleApplication

    private val request = Notice("server", 12, "request", "a1", "Run a command Flottille does not know?", "make", 7, "w1", allows = true, denies = true, button = "Run it")
    private val question = Notice("server", 13, "question", "a1", "Asks you a question", "Which branch?", 0)

    @Before
    fun a_phone_joined_and_kept_connected() {
        instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.POST_NOTIFICATIONS)
        manager.cancelAll()
        phone = PlayedPhone(server, joined("controller"))
        application.phone = phone
        application.notices = Notices(context)
    }

    @After
    fun nothing_is_left_running() {
        context.stopService(android.content.Intent(context, HubService::class.java))
        instrumentation.runOnMainSync {
            listOf(Stage.RESUMED, Stage.STARTED, Stage.PAUSED, Stage.STOPPED, Stage.CREATED).forEach { stage ->
                ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(stage)
                    .filterIsInstance<MainActivity>()
                    .forEach { it.finish() }
            }
        }
        manager.cancelAll()
        server.close()
    }

    private fun joined(role: String) = PhoneView(
        role = role,
        name = "pixel",
        machines = listOf(Machine("server", MachineState.Online, 0)),
        projects = listOf(Project("app", listOf(SessionRow("server", "a1", "Fix the login", "idle", 5)))),
    )

    private fun until(what: String, seconds: Int = 20, holds: () -> Boolean) {
        val limit = System.currentTimeMillis() + seconds * 1_000L
        while (!holds()) {
            check(System.currentTimeMillis() < limit) { "$what within $seconds s" }
            Thread.sleep(100)
        }
    }

    private fun drawn(notice: Notice): StatusBarNotification? =
        manager.activeNotifications.firstOrNull { it.tag == notice.machine && it.id == notice.notification.toInt() }

    private fun serviceRuns(): Boolean =
        @Suppress("DEPRECATION")
        (context.getSystemService(ActivityManager::class.java).getRunningServices(100))
            .any { it.service.className == HubService::class.java.name }

    /** The service started, as the app starts it once the phone joined, and [notice] told by the hub. */
    private fun told(notice: Notice): Notification {
        HubService.start(context)
        until("the service's notification") { manager.activeNotifications.any { it.id == HubService.CONNECTED_ID } }
        phone.state.value = phone.state.value.copy(notices = phone.state.value.notices + notice)
        until("the notice drawn") { drawn(notice) != null }
        return drawn(notice)!!.notification
    }

    private fun Notification.titles(): List<String> = actions.orEmpty().map { it.title.toString() }

    @Test
    fun a_request_push_draws_a_notification_with_the_words_of_its_card() {
        val drawn = told(request)
        assertEquals(listOf("Run it", "No"), drawn.titles())
        assertEquals("Run a command Flottille does not know?", drawn.extras.getCharSequence(Notification.EXTRA_TITLE).toString())
        assertEquals("server · make", drawn.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertEquals(HubService.CHANNEL_NEEDS_YOU, drawn.channelId)
        // The connection is held for the service, which says so in its own notification.
        assertTrue(serviceRuns())
        assertEquals(1, phone.holds)
    }

    private val chime = NotifySound.of("chime")!!

    @Test
    fun a_notification_rings_on_the_channel_of_the_sound_chosen() {
        val sounds = ChannelSounds(context) {}
        try {
            sounds.choose(chime)
            assertEquals(sounds.channel, told(request).channelId)
            val sound = manager.getNotificationChannel(sounds.channel).sound
            assertEquals("android.resource://${context.packageName}/raw/chime", sound.toString())
            // Android finds a sound there.
            context.contentResolver.openAssetFileDescriptor(sound, "r")!!.use { assertTrue(it.length > 0) }
        } finally {
            forgetTheSound()
        }
    }

    /** The app as it was before a sound was chosen, for the other tests. */
    private fun forgetTheSound() {
        context.getSharedPreferences(ChannelSounds.PREFS, Context.MODE_PRIVATE).edit().clear().commit()
        manager.cancelAll()
    }

    @Test
    fun a_return_to_an_earlier_sound_does_not_bring_back_what_its_channel_was() {
        val sounds = ChannelSounds(context) {}
        try {
            // Its channel was made at the highest importance, then deleted.
            sounds.ready()
            sounds.choose(chime)
            assertEquals(NotificationManager.IMPORTANCE_HIGH, manager.getNotificationChannel(sounds.channel).importance)
            sounds.choose(NotifySound.singles.first())
            // Lowered since, as the user does in Android's settings (an app may lower its own).
            sounds.ready(NotificationManager.IMPORTANCE_LOW)
            assertEquals(NotificationManager.IMPORTANCE_LOW, manager.getNotificationChannel(sounds.channel).importance)
            sounds.choose(chime)
            val back = manager.getNotificationChannel(sounds.channel)
            assertEquals(NotificationManager.IMPORTANCE_LOW, back.importance)
            assertEquals("android.resource://${context.packageName}/raw/chime", back.sound.toString())
        } finally {
            forgetTheSound()
        }
    }

    @Test
    fun allow_from_the_notification_answers_the_request_with_the_app_killed() {
        val drawn = told(request)
        // Nothing of the app runs any more: no screen, no service, no connection held.
        context.stopService(android.content.Intent(context, HubService::class.java))
        until("the service to end") { !serviceRuns() && phone.holds == 0 }
        drawn.actions.single { it.title.toString() == "Run it" }.actionIntent.send()
        until("the request answered") { phone.answers.isNotEmpty() }
        val answered = phone.answers.single()
        assertEquals(Answered("server", 7, true, answered.holds, "w1"), answered)
        // The answer went over a connection the receiver held for it.
        assertTrue("held ${answered.holds}", answered.holds >= 1)
        until("the notification gone") { drawn(request) == null }
    }

    @Test
    fun a_dismissed_push_removes_the_notification() {
        told(request)
        phone.state.value = phone.state.value.copy(dismissed = listOf(Dismissed("server", 12)))
        until("the notification removed") { drawn(request) == null }
        // The service and its own notification stay.
        assertTrue(manager.activeNotifications.any { it.id == HubService.CONNECTED_ID })
    }

    @Test
    fun a_swiped_away_notification_never_comes_back() {
        told(request)
        // Swiped away, or tapped (it cancels itself): no longer on the screen.
        manager.cancel(request.machine, request.notification.toInt())
        until("the notification gone") { drawn(request) == null }
        // The same notice, said again with other words: it does not ring a second time.
        phone.state.value = phone.state.value.copy(notices = listOf(request.copy(excerpt = "make test")))
        Thread.sleep(2_000)
        assertEquals(null, drawn(request))
    }

    @Test
    fun allow_and_deny_need_the_phone_unlocked_and_the_lock_screen_hides_the_excerpt() {
        val drawn = told(request)
        assertEquals(listOf("Run it", "No"), drawn.titles())
        assertTrue(drawn.actions.all { it.isAuthenticationRequired })
        assertEquals(Notification.VISIBILITY_PRIVATE, drawn.visibility)
        val public = drawn.publicVersion
        assertNotNull(public)
        assertTrue(public.actions.isNullOrEmpty())
        val shown = listOfNotNull(
            public.extras.getCharSequence(Notification.EXTRA_TITLE),
            public.extras.getCharSequence(Notification.EXTRA_TEXT),
        ).joinToString(" ")
        assertTrue(shown, "make" !in shown && "command" !in shown)
    }

    private val choices = question.copy(choices = listOf("main", "dev"), written = "Answer", placeholder = "Your answer", question = 3)

    /** The user writes [text] in the field of the button [label], the phone unlocked. */
    private fun write(drawn: Notification, label: String, text: String) {
        val action = drawn.actions.single { it.title.toString() == label }
        assertTrue(action.isAuthenticationRequired)
        val field = action.remoteInputs.single()
        val written = android.content.Intent()
        RemoteInput.addResultsToIntent(action.remoteInputs, written, android.os.Bundle().apply { putCharSequence(field.resultKey, text) })
        action.actionIntent.send(context, 0, written)
    }

    @Test
    fun a_choice_from_the_notification_answers_the_question_once_unlocked() {
        val drawn = told(choices)
        assertEquals(listOf("main", "dev", "Answer"), drawn.titles())
        assertTrue(drawn.actions.all { it.isAuthenticationRequired })
        drawn.actions.single { it.title.toString() == "dev" }.actionIntent.send()
        until("the question answered") { phone.said.isNotEmpty() }
        assertEquals(listOf("server:a1:3: [dev] "), phone.said.toList())
        until("the notification gone") { drawn(choices) == null }
    }

    @Test
    fun a_written_answer_from_the_notification_answers_the_question() {
        val drawn = told(choices)
        assertEquals("Your answer", drawn.actions.last().remoteInputs.single().label.toString())
        write(drawn, "Answer", "Neither")
        until("the question answered") { phone.said.isNotEmpty() }
        assertEquals(listOf("server:a1:3: [] Neither"), phone.said.toList())
        until("the notification gone") { drawn(choices) == null }
    }

    @Test
    fun a_reply_from_the_notification_of_a_bot_is_sent_to_it_with_its_face_on_it() {
        phone.state.value = phone.state.value.copy(bots = listOf(Bot("server", "b1", "Ada", face = FaceLook("dome", "teal"))))
        val message = Notice("server", 14, "report", "b1", "Ada", "Merged.", written = "Reply", placeholder = "Message Ada")
        val drawn = told(message)
        assertNotNull(drawn.getLargeIcon())
        write(drawn, "Reply", "Now the export")
        until("the message read") { phone.said.size == 2 }
        assertEquals(listOf("server:b1: Now the export", "read server:14"), phone.said.toList())
        until("the notification gone") { drawn(message) == null }
    }

    @Test
    fun a_refused_answer_from_the_notification_is_told() {
        phone.refusal = "question 3 does not wait for an answer"
        write(told(choices), "Answer", "Neither")
        until("the refusal said") {
            drawn(choices)?.notification?.extras?.getCharSequence(Notification.EXTRA_TEXT).toString() ==
                "Not answered: question 3 does not wait for an answer"
        }
        val said = drawn(choices)!!.notification
        assertTrue(said.titles().isEmpty())
        // What was written is not lost, even once the question is dismissed, answered elsewhere.
        val whole = said.extras.getCharSequence(Notification.EXTRA_BIG_TEXT).toString()
        assertTrue(whole, whole.endsWith("\nYou wrote: Neither"))
        phone.state.value = phone.state.value.copy(dismissed = listOf(Dismissed("server", 13)))
        Thread.sleep(1_000)
        assertNotNull(drawn(choices))
    }

    @Test
    fun a_reply_no_answer_came_of_may_not_have_been_sent() {
        phone.refusal = "the link to server ended before it answered"
        phone.unanswered = true
        val message = Notice("server", 14, "report", "b1", "Ada", "Merged.", written = "Reply", placeholder = "Message Ada")
        write(told(message), "Reply", "Now the export")
        until("it is said") {
            drawn(message)?.notification?.extras?.getCharSequence(Notification.EXTRA_TEXT).toString() ==
                "It may not have been sent: the link to server ended before it answered"
        }
    }

    @Test
    fun a_written_answer_dismissed_first_leaves_nothing_on_the_screen() {
        told(choices)
        val notices = application.notices
        notices.handled("server", 13)
        notices.written(choices, phone.view)
        until("the notification gone") { drawn(choices) == null }
        Thread.sleep(1_000)
        assertEquals(null, drawn(choices))
    }

    @Test
    fun a_question_of_more_choices_than_android_shows_only_opens() {
        val drawn = told(choices.copy(choices = listOf("main", "dev", "next", "stable")))
        assertTrue(drawn.titles().isEmpty())
        assertNotNull(drawn.contentIntent)
    }

    @Test
    fun a_question_opens_its_ask_card() {
        phone.state.value = phone.state.value.copy(
            asks = listOf(Ask("server", "a1", 3, "Which branch?", listOf(AskQuestion("Which branch?", emptyList(), false)))),
        )
        val drawn = told(question)
        assertTrue(drawn.titles().isEmpty())
        assertNotNull(drawn.contentIntent)
        drawn.contentIntent.send()
        rule.waitUntil(20_000) { rule.onAllNodesWithTag("ask:3").fetchSemanticsNodes().isNotEmpty() }
        rule.onNodeWithTag("ask:3").assertIsDisplayed()
    }

    @Test
    fun a_viewer_s_request_notification_has_no_allow_or_deny() {
        phone.state.value = joined("viewer")
        val drawn = told(request)
        assertTrue(drawn.titles().isEmpty())
        // It opens the request, read only.
        assertNotNull(drawn.contentIntent)
    }

    @Test
    fun a_phone_that_may_sleep_says_it_in_settings() {
        // Android's own list of the apps exempted from battery optimisation, without this one.
        instrumentation.uiAutomation.executeShellCommand("dumpsys deviceidle whitelist -${context.packageName}").close()
        rule.setContent {
            SettingsScreen(view = joined("controller"), onBack = {}, onRemove = {}, background = SystemBackground(rule.activity))
        }
        rule.waitUntil(5_000) { rule.onAllNodesWithTag("background-sleep").fetchSemanticsNodes().isNotEmpty() }
        rule.onNodeWithTag("background-sleep").assertIsDisplayed()
        rule.onNodeWithTag("background-exempt").assertIsDisplayed()
    }
}
