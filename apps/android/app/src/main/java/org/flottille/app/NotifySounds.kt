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
 * [raw] is its file; [group] the one the sounds are listed in.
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

        /** Every sound, as the computer lists them (`notification_settings.rs`), by what it suits best. */
        val singles = SOUNDS.map { (id, label, group) -> NotifySound(id, label, id.replace('-', '_'), group) }

        val entries = listOf(Phone) + singles + None

        /** The sound [id]; null for one this version does not know. */
        fun of(id: String?) = entries.firstOrNull { it.id == id }
    }
}

private val SOUNDS = listOf(
    Triple("message", "Message", "For a message"),
    Triple("soft", "Soft", "For a message"),
    Triple("toast", "Toast", "For a message"),
    Triple("ping", "Ping", "For a message"),
    Triple("instant", "Instant", "For a message"),
    Triple("letter", "Letter", "For a message"),
    Triple("question", "Question", "For a question"),
    Triple("double-tap", "Double tap", "For a question"),
    Triple("dutdut", "Dutdut", "For a question"),
    Triple("bell", "Bell", "For a question"),
    Triple("marimba", "Marimba", "For good news"),
    Triple("pop", "Pop", "For good news"),
    Triple("vibraphone", "Vibraphone", "For good news"),
    Triple("triad", "Triad", "For good news"),
    Triple("complete", "Complete", "For good news"),
    Triple("plugged-in", "Plugged in", "For good news"),
    Triple("going-up", "Going up", "For good news"),
    Triple("bright", "Bright", "For good news"),
    Triple("chime", "Chime", "For good news"),
    Triple("error", "Error", "For trouble"),
    Triple("warning", "Warning", "For trouble"),
    Triple("battery-low", "Battery low", "For trouble"),
    Triple("going-down", "Going down", "For trouble"),
    Triple("celesta", "Celesta", "For trouble"),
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
