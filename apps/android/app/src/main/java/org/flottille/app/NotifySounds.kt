package org.flottille.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.media.AudioAttributes
import android.media.Ringtone
import android.media.RingtoneManager
import android.net.Uri
import android.provider.Settings

/** The sounds a notification of the phone can have: the phone's own, those the window lists too, or none. */
enum class NotifySound(val id: String, val label: String, private val raw: String? = null) {
    Phone("phone", "The phone's own"),
    SoftChime("soft-chime", "Soft chime", "soft_chime"),
    Glass("glass", "Glass", "glass"),
    Pop("pop", "Pop", "pop"),
    Bell("bell", "Bell", "bell"),
    Tick("tick", "Tick", "tick"),
    None("none", "None"),
    ;

    /** The phone's own keeps the channel's first name, and with it what the user set of it in Android. */
    val channel: String get() = if (this == Phone) HubService.CHANNEL_NEEDS_YOU else "${HubService.CHANNEL_NEEDS_YOU}-$id"

    /** By the resource's name, never its number: Android keeps it, and an update changes the numbers. */
    fun uri(context: Context): Uri? = when (this) {
        Phone -> Settings.System.DEFAULT_NOTIFICATION_URI
        None -> null
        else -> Uri.parse("android.resource://${context.packageName}/raw/$raw")
    }
}

/** What Settings asks of the notifications' sound. The screens hold this, so that their tests play it. */
interface NotifySounds {
    val chosen: NotifySound

    /** Keeps [sound] for this phone, and plays it once. */
    fun choose(sound: NotifySound)

    object Silent : NotifySounds {
        override val chosen = NotifySound.Phone

        override fun choose(sound: NotifySound) = Unit
    }
}

/**
 * The sound of what the agents tell (`docs/remote.md`, "Notifications"). Android fixes a channel's
 * sound when the channel is made, so each sound is a channel of its own, and only the chosen one is
 * kept. The new one takes the importance the user gave the last; one that still shows a
 * notification stays until it shows none, as Android removes a channel's notifications with it.
 */
class ChannelSounds(private val context: Context, private val play: (Uri) -> Unit = player(context)) : NotifySounds {
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val prefs by lazy { context.getSharedPreferences("notifications", Context.MODE_PRIVATE) }

    override val chosen: NotifySound
        get() = prefs.getString(KEY, null).let { id -> NotifySound.entries.firstOrNull { it.id == id } } ?: NotifySound.Phone

    override fun choose(sound: NotifySound) {
        val importance = manager.getNotificationChannel(chosen.channel)?.importance
        prefs.edit().putString(KEY, sound.id).apply()
        ready(importance ?: NotificationManager.IMPORTANCE_HIGH)
        sound.uri(context)?.let(play)
    }

    /** Makes the chosen channel when it is not there, and forgets the others. */
    fun ready(importance: Int = NotificationManager.IMPORTANCE_HIGH) {
        val sound = chosen
        manager.createNotificationChannel(
            NotificationChannel(sound.channel, "What your agents tell you", importance).apply {
                if (sound != NotifySound.Phone) setSound(sound.uri(context), ATTRIBUTES)
            },
        )
        val others = NotifySound.entries.map { it.channel }.filter { it != sound.channel && manager.getNotificationChannel(it) != null }
        if (others.isEmpty()) return
        val showing = manager.activeNotifications.map { it.notification.channelId }.toSet()
        others.filter { it !in showing }.forEach(manager::deleteNotificationChannel)
    }

    companion object {
        private const val KEY = "sound"
        private val ATTRIBUTES: AudioAttributes = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_NOTIFICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()

        /** Plays one sound at a time, at the volume of the phone's notifications. */
        private fun player(context: Context): (Uri) -> Unit {
            var last: Ringtone? = null
            return { uri ->
                last?.stop()
                last = RingtoneManager.getRingtone(context, uri)?.apply {
                    audioAttributes = ATTRIBUTES
                    play()
                }
            }
        }
    }
}
