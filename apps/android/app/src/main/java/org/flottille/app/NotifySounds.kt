package org.flottille.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.media.AudioAttributes
import android.media.Ringtone
import android.media.RingtoneManager
import android.net.Uri
import android.provider.Settings

/**
 * A sound a notification of the phone can have: the phone's own, one the window lists too, or none.
 * [raw] is its file; [group] the one the sounds alone are listed in.
 */
class NotifySound private constructor(val id: String, val label: String, private val raw: String? = null, val group: String? = null) {
    /** By the resource's name, never its number: Android keeps it, and an update changes the numbers. */
    fun uri(context: Context): Uri? = when (this) {
        Phone -> Settings.System.DEFAULT_NOTIFICATION_URI
        None -> null
        else -> Uri.parse("android.resource://${context.packageName}/raw/$raw")
    }

    override fun toString() = id

    companion object {
        val Phone = NotifySound("phone", "The phone's own")
        val None = NotifySound("none", "None")

        /** The families: the phone's channel has one sound, so each is its notification here. */
        val families = listOf("zen" to "Zen", "minimal" to "Minimal", "cinematic" to "Cinematic")
            .map { (id, label) -> NotifySound(id, label, "${id}_notification") }

        /** Every sound alone, as the computer lists them (`notification_settings.rs`). */
        val singles = SOUNDS.map { (id, label) ->
            val group = families.firstOrNull { id.startsWith("${it.id}-") }?.label ?: "Kenney"
            NotifySound(id, label, id.replace('-', '_'), group)
        }

        val entries = listOf(Phone) + families + singles + None

        /** The sound [id]; null for one this version does not know. */
        fun of(id: String?) = entries.firstOrNull { it.id == id }
    }
}

private val SOUNDS = listOf(
    "zen-notification" to "Zen notification",
    "zen-mention" to "Zen mention",
    "zen-receive" to "Zen receive",
    "zen-info" to "Zen info",
    "zen-success" to "Zen success",
    "zen-complete" to "Zen complete",
    "zen-reaction" to "Zen reaction",
    "zen-warning" to "Zen warning",
    "zen-error" to "Zen error",
    "minimal-notification" to "Minimal notification",
    "minimal-mention" to "Minimal mention",
    "minimal-receive" to "Minimal receive",
    "minimal-info" to "Minimal info",
    "minimal-success" to "Minimal success",
    "minimal-complete" to "Minimal complete",
    "minimal-reaction" to "Minimal reaction",
    "minimal-warning" to "Minimal warning",
    "minimal-error" to "Minimal error",
    "cinematic-notification" to "Cinematic notification",
    "cinematic-mention" to "Cinematic mention",
    "cinematic-info" to "Cinematic info",
    "cinematic-success" to "Cinematic success",
    "cinematic-complete" to "Cinematic complete",
    "cinematic-reaction" to "Cinematic reaction",
    "cinematic-warning" to "Cinematic warning",
    "cinematic-error" to "Cinematic error",
    "kenney-notification-pop" to "Notification pop",
    "kenney-success-chime" to "Success chime",
    "kenney-confirmation-001" to "Confirmation 1",
    "kenney-confirmation-002" to "Confirmation 2",
    "kenney-drop-002" to "Drop 2",
    "kenney-pep-sound-1" to "Pep 1",
    "kenney-pep-sound-2" to "Pep 2",
    "kenney-pep-sound-3" to "Pep 3",
    "kenney-pep-sound-4" to "Pep 4",
    "kenney-pep-sound-5" to "Pep 5",
    "kenney-question-001" to "Question 1",
    "kenney-question-002" to "Question 2",
    "kenney-question-003" to "Question 3",
    "kenney-question-004" to "Question 4",
    "kenney-select-003" to "Select 3",
    "kenney-select-004" to "Select 4",
    "kenney-select-005" to "Select 5",
)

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
 * sound when the channel is made, and gives a channel made again under an old name the settings it
 * had when it was deleted: each change of sound makes a channel of a new name, and only the last is
 * kept. It takes the importance the user gave the one before; one that still shows a notification
 * stays until it shows none, as Android removes a channel's notifications with it.
 */
class ChannelSounds(private val context: Context, private val play: (Uri) -> Unit = player(context)) : NotifySounds {
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val prefs by lazy { context.getSharedPreferences(PREFS, Context.MODE_PRIVATE) }

    override val chosen: NotifySound
        get() = NotifySound.of(prefs.getString(KEY, null)) ?: NotifySound.Phone

    /** The channel of the chosen sound: until one is chosen, the one the app always had. */
    val channel: String
        get() = prefs.getInt(CHANGES, 0).let { changes ->
            if (changes == 0) HubService.CHANNEL_NEEDS_YOU else "${HubService.CHANNEL_NEEDS_YOU}-${chosen.id}-$changes"
        }

    override fun choose(sound: NotifySound) {
        if (sound != chosen) {
            val importance = manager.getNotificationChannel(channel)?.importance
            prefs.edit().putString(KEY, sound.id).putInt(CHANGES, prefs.getInt(CHANGES, 0) + 1).apply()
            ready(importance)
        }
        sound.uri(context)?.let(play)
    }

    /**
     * Makes the chosen channel when it is not there, and forgets the others. With no [importance]
     * it takes the last one's: a sound this version no longer has changes the channel too.
     */
    fun ready(importance: Int? = null) {
        val (sound, now) = chosen to channel
        val before = manager.notificationChannels.filter { it.id != now && it.id.startsWith(HubService.CHANNEL_NEEDS_YOU) }
        val kept = importance ?: before.lastOrNull()?.importance ?: NotificationManager.IMPORTANCE_HIGH
        manager.createNotificationChannel(
            NotificationChannel(now, "What your agents tell you", kept).apply {
                if (sound != NotifySound.Phone) setSound(sound.uri(context), ATTRIBUTES)
            },
        )
        val others = before.map { it.id }
        if (others.isEmpty()) return
        val showing = manager.activeNotifications.map { it.notification.channelId }.toSet()
        others.filter { it !in showing }.forEach(manager::deleteNotificationChannel)
    }

    companion object {
        const val PREFS = "notifications"
        private const val KEY = "sound"
        private const val CHANGES = "changes"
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
