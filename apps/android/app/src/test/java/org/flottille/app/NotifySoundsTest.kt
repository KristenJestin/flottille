package org.flottille.app

import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.net.Uri
import android.provider.Settings
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.core.app.ApplicationProvider
import java.io.File
import org.flottille.core.PhoneView
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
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
        sounds.choose(NotifySound.Bell)
        assertEquals(raw("bell"), manager.getNotificationChannel(sounds.channel).sound)
        assertNull("one channel only", manager.getNotificationChannel(HubService.CHANNEL_NEEDS_YOU))
        assertEquals(listOf("needs-you-bell-1"), channels())
        assertEquals(listOf(raw("bell")), played)
        // Kept across a start of the app, which plays nothing.
        assertEquals(NotifySound.Bell, ChannelSounds(context) { played += it }.apply { ready() }.chosen)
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
        sounds.choose(NotifySound.Glass)
        assertEquals(NotificationManager.IMPORTANCE_LOW, manager.getNotificationChannel(sounds.channel).importance)
    }

    @Test
    fun a_return_to_an_earlier_sound_is_a_new_channel_with_the_importance_of_the_last() {
        sounds.ready(NotificationManager.IMPORTANCE_LOW)
        sounds.choose(NotifySound.Bell)
        val first = sounds.channel
        sounds.choose(NotifySound.Glass)
        sounds.choose(NotifySound.Bell)
        assertNotEquals("Android would give the old channel its old settings", first, sounds.channel)
        val bell = manager.getNotificationChannel(sounds.channel)
        assertEquals(raw("bell"), bell.sound)
        assertEquals(NotificationManager.IMPORTANCE_LOW, bell.importance)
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
        sounds.choose(NotifySound.Pop)
        assertNotNull(manager.getNotificationChannel(HubService.CHANNEL_NEEDS_YOU))
        manager.cancel(1)
        sounds.ready()
        assertNull(manager.getNotificationChannel(HubService.CHANNEL_NEEDS_YOU))
    }

    @Test
    fun settings_lists_the_sounds_and_the_one_tapped_is_chosen() {
        rule.setContent { SettingsScreen(view = PhoneView(name = "pixel"), onBack = {}, onRemove = {}, sounds = sounds) }
        NotifySound.entries.forEach { rule.onNodeWithTag("sound:${it.id}").assertExists() }
        rule.onNodeWithTag("sound:phone").assertIsSelected()
        rule.onNodeWithTag("sound:tick").performScrollTo().performClick()
        rule.onNodeWithTag("sound:tick").assertIsSelected()
        assertEquals(NotifySound.Tick, sounds.chosen)
        assertEquals(listOf(raw("tick")), played)
    }

    @Test
    fun each_sound_is_the_file_the_computer_plays() {
        File("../../../assets/sounds").listFiles { file -> file.extension == "wav" }!!.also { assertEquals(5, it.size) }.forEach { file ->
            val id = context.resources.getIdentifier(file.nameWithoutExtension.replace('-', '_'), "raw", context.packageName)
            assertArrayEquals(file.name, file.readBytes(), context.resources.openRawResource(id).readBytes())
        }
    }
}
