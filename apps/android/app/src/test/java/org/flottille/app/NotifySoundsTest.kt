package org.flottille.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.net.Uri
import android.provider.Settings
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.core.app.ApplicationProvider
import java.io.File
import org.flottille.core.PhoneView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The phone's own choice of its notifications' sound (#2139): its channel's, heard once when chosen. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h900dp-xhdpi", application = android.app.Application::class)
class NotifySoundsTest {
    @get:Rule
    val rule = createComposeRule()

    private val context: Context = ApplicationProvider.getApplicationContext()
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val played = mutableListOf<Uri>()
    private val sounds = ChannelSounds(context) { played += it }

    private val mention = NotifySound.of("double-tap")!!
    private val select = NotifySound.of("celesta")!!

    private fun raw(name: String) = Uri.parse("android.resource://${context.packageName}/raw/$name")

    private fun channels() = manager.notificationChannels.map { it.id }.filter { it.startsWith("needs-you") }

    @Test
    fun until_one_is_chosen_the_phone_s_own_rings_on_the_channel_it_always_had() {
        sounds.ready()
        assertEquals(NotifySound.Phone, sounds.chosen)
        val channel = manager.getNotificationChannel(HubService.CHANNEL_NEEDS_YOU)
        assertEquals(Settings.System.DEFAULT_NOTIFICATION_URI, channel.sound)
        assertEquals(NotificationManager.IMPORTANCE_HIGH, channel.importance)
    }

    @Test
    fun a_chosen_sound_is_the_channel_s_and_is_heard_once() {
        sounds.ready()
        sounds.choose(mention)
        assertEquals(raw("double_tap"), manager.getNotificationChannel(sounds.channel).sound)
        assertNull("one channel only", manager.getNotificationChannel(HubService.CHANNEL_NEEDS_YOU))
        assertEquals(listOf("needs-you-double-tap-1"), channels())
        assertEquals(listOf(raw("double_tap")), played)
        // Kept across a start of the app, which plays nothing.
        assertEquals(mention, ChannelSounds(context) { played += it }.apply { ready() }.chosen)
        assertEquals(1, played.size)
    }

    @Test
    fun none_is_a_silent_channel_and_plays_nothing() {
        sounds.choose(NotifySound.None)
        assertNull(manager.getNotificationChannel(sounds.channel).sound)
        assertEquals(emptyList<Uri>(), played)
    }

    @Test
    fun the_importance_the_user_gave_the_channel_is_kept() {
        sounds.ready(NotificationManager.IMPORTANCE_LOW)
        sounds.choose(select)
        assertEquals(NotificationManager.IMPORTANCE_LOW, manager.getNotificationChannel(sounds.channel).importance)
    }

    @Test
    fun a_return_to_an_earlier_sound_is_a_new_channel_with_the_importance_of_the_last() {
        sounds.ready(NotificationManager.IMPORTANCE_LOW)
        sounds.choose(mention)
        val first = sounds.channel
        sounds.choose(select)
        sounds.choose(mention)
        assertNotEquals("Android would give the old channel its old settings", first, sounds.channel)
        val back = manager.getNotificationChannel(sounds.channel)
        assertEquals(raw("double_tap"), back.sound)
        assertEquals(NotificationManager.IMPORTANCE_LOW, back.importance)
        assertEquals(listOf(sounds.channel), channels())
        // The phone's own again too, and the one chosen already changes nothing.
        sounds.choose(NotifySound.Phone)
        assertNotEquals(HubService.CHANNEL_NEEDS_YOU, sounds.channel)
        assertEquals(Settings.System.DEFAULT_NOTIFICATION_URI, manager.getNotificationChannel(sounds.channel).sound)
        val phone = sounds.channel
        sounds.choose(NotifySound.Phone)
        assertEquals(phone, sounds.channel)
    }

    @Test
    fun a_channel_that_still_shows_a_notification_stays_until_it_shows_none() {
        sounds.ready()
        manager.notify(1, Notification.Builder(context, HubService.CHANNEL_NEEDS_YOU).setSmallIcon(android.R.drawable.stat_notify_sync).build())
        sounds.choose(select)
        assertNotNull(manager.getNotificationChannel(HubService.CHANNEL_NEEDS_YOU))
        manager.cancel(1)
        sounds.ready()
        assertNull(manager.getNotificationChannel(HubService.CHANNEL_NEEDS_YOU))
    }

    @Test
    fun the_sounds_have_their_own_page() {
        rule.setContent { SettingsScreen(view = PhoneView(name = "pixel"), onBack = {}, onRemove = {}, sounds = sounds) }
        rule.onNodeWithTag("sound:phone").assertDoesNotExist()
        rule.onNodeWithTag("sound-row").assertTextContains("The phone's own").performClick()
        rule.onNodeWithTag("sound:none").performClick()
        rule.onNodeWithTag("sounds-back").performClick()
        rule.onNodeWithTag("sound:none").assertDoesNotExist()
        rule.onNodeWithTag("sound-row").assertTextContains("None")
    }

    @Test
    fun its_page_lists_the_sounds_by_group_and_the_one_tapped_is_chosen() {
        rule.setContent { SettingsScreen(view = PhoneView(name = "pixel"), onBack = {}, onRemove = {}, sounds = sounds) }
        rule.onNodeWithTag("sound-row").performClick()
        listOf(NotifySound.Phone, NotifySound.None).forEach { rule.onNodeWithTag("sound:${it.id}").assertExists() }
        rule.onNodeWithTag("sound:phone").assertIsSelected()
        // A group's sounds unfold with a tap on its name.
        rule.onNodeWithTag("sound:celesta").assertDoesNotExist()
        val groups = listOf("For a message", "For a question", "For good news", "For trouble")
        assertEquals(groups, NotifySound.singles.map { it.group }.distinct())
        groups.forEach { rule.onNodeWithTag("sounds:$it").performScrollTo().performClick() }
        NotifySound.entries.forEach { rule.onNodeWithTag("sound:${it.id}").assertExists() }
        rule.onNodeWithTag("sound:celesta").performScrollTo().performClick()
        rule.onNodeWithTag("sound:celesta").assertIsSelected()
        assertEquals("celesta", sounds.chosen.id)
        assertEquals(listOf(raw("celesta")), played)
        rule.onNodeWithTag("sounds:For trouble").performScrollTo().performClick()
        rule.onNodeWithTag("sound:error").assertDoesNotExist()
    }

    @Test
    fun the_group_of_the_chosen_sound_is_unfolded_as_its_page_opens() {
        sounds.choose(mention)
        rule.setContent { SettingsScreen(view = PhoneView(name = "pixel"), onBack = {}, onRemove = {}, sounds = sounds) }
        rule.onNodeWithTag("sound-row").assertTextContains("Double tap").performClick()
        rule.onNodeWithTag("sounds:For a question").assertTextContains("Double tap")
        rule.onNodeWithTag("sound:${mention.id}").assertIsSelected()
        rule.onNodeWithTag("sound:celesta").assertDoesNotExist()
    }

    @Test
    fun its_page_says_whose_sounds_they_are_and_under_which_licence() {
        rule.setContent { SettingsScreen(view = PhoneView(name = "pixel"), onBack = {}, onRemove = {}, sounds = sounds) }
        rule.onNodeWithTag("sound-row").performClick()
        listOf("WoodenBeaver", "Mads Rosendahl", "CC BY-SA 3.0", "CC0").forEach {
            rule.onNodeWithTag("sounds-credits").performScrollTo().assertTextContains(it, substring = true)
        }
    }

    @Test
    fun a_family_of_before_is_no_sound_of_the_phone() {
        listOf("zen", "minimal", "cinematic", "zen-mention", "kenney-drop-002").forEach { assertNull(it, NotifySound.of(it)) }
    }

    @Test
    fun a_sound_of_before_is_the_phone_s_own_with_the_importance_its_channel_had() {
        context.getSharedPreferences(ChannelSounds.PREFS, Context.MODE_PRIVATE).edit().putString("sound", "zen-mention").putInt("changes", 1).commit()
        manager.createNotificationChannel(NotificationChannel("needs-you-zen-mention-1", "Before", NotificationManager.IMPORTANCE_LOW))
        sounds.ready()
        assertEquals(NotifySound.Phone, sounds.chosen)
        val channel = manager.getNotificationChannel(sounds.channel)
        assertEquals(Settings.System.DEFAULT_NOTIFICATION_URI, channel.sound)
        assertEquals(NotificationManager.IMPORTANCE_LOW, channel.importance)
        assertEquals(listOf(sounds.channel), channels())
        // Its name is kept for the version that knows it.
        assertEquals("zen-mention", context.getSharedPreferences(ChannelSounds.PREFS, Context.MODE_PRIVATE).getString("sound", null))
    }

    @Test
    fun every_sound_listed_has_its_resource_and_the_channel_takes_it() {
        val computer = File("../../../assets/sounds").listFiles { file -> file.extension == "wav" }!!.map { it.nameWithoutExtension }
        assertEquals("the computer's list", computer.sorted(), NotifySound.singles.map { it.id }.sorted())
        NotifySound.singles.forEach { sound ->
            sounds.choose(sound)
            val uri = manager.getNotificationChannel(sounds.channel).sound
            assertEquals(sound.uri(context), uri)
            val id = context.resources.getIdentifier(uri.lastPathSegment, "raw", context.packageName)
            assertTrue(sound.id, context.resources.openRawResource(id).readBytes().isNotEmpty())
        }
    }
}
