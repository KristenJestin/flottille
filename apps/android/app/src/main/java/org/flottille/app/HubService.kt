package org.flottille.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Build
import android.os.IBinder
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.core.app.NotificationCompat
import androidx.core.app.RemoteInput
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import org.flottille.app.face.facePicture
import org.flottille.core.Bot
import org.flottille.core.FaceLife
import org.flottille.core.Notice
import org.flottille.core.Phone
import org.flottille.core.PhoneException
import org.flottille.core.PhoneView

/**
 * Keeps the phone's connection to its hub while it is paired (`docs/remote.md`, "Notifications"):
 * no push service, the hub tells the phone over that connection when an agent needs the user. A
 * foreground service, whose permanent notification Android requires: silent, which the user may
 * hide, saying "Flottille is connected"; while the core dials the hub again (its session ended, or
 * it cannot be reached: after a wait that grows while it fails, at once when the network changed),
 * "Reconnecting to your hub…" with the last reason; once the hub refused the phone, "Not connected
 * to your hub" with the refusal, which is not dialled again. What the runners tell is drawn by
 * [Notices].
 */
class HubService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var hold: AutoCloseable? = null
    private var watching: Job? = null
    private var said: Pair<String, Boolean>? = null

    private val app get() = application as FlottilleApplication
    private val phone: Phone get() = app.phone

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        channels(this)
        ServiceCompat.startForeground(
            this,
            CONNECTED_ID,
            connected(phone.view.hub, phone.view.reconnecting),
            if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0,
        )
        if (hold == null) hold = phone.keepConnected()
        if (watching == null) watching = scope.launch { watch() }
        // Killed by the system, it is started again: the phone stays reachable.
        return START_STICKY
    }

    private suspend fun watch() {
        phone.views().collect { view ->
            // Removed from the user's list: nothing to keep connected to.
            if (!view.joined) {
                stop()
                return@collect
            }
            app.notices.show(view) { notice, bot -> scope.launch { picture(notice, bot) } }
            if (view.hub to view.reconnecting != said) {
                getSystemService(NotificationManager::class.java).notify(CONNECTED_ID, connected(view.hub, view.reconnecting))
            }
        }
    }

    /** The picture of a bot whose look is one, read from its machine, on its notification once it is in. */
    private suspend fun picture(notice: Notice, bot: Bot) {
        val bytes = try {
            phone.botPicture(bot.machine, bot.bot)
        } catch (refused: PhoneException) {
            return
        }
        val picture = BitmapFactory.decodeByteArray(bytes, 0, bytes.size) ?: return
        app.notices.pictured(notice, picture, phone.view)
    }

    private fun connected(hub: String, reconnecting: Boolean): Notification {
        said = hub to reconnecting
        val open = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return noticeBuilder(this, CHANNEL_CONNECTED)
            .setContentTitle(
                when {
                    hub.isEmpty() -> "Flottille is connected"
                    reconnecting -> "Reconnecting to your hub…"
                    else -> "Not connected to your hub"
                },
            )
            .apply { if (hub.isNotEmpty()) setContentText(hub) }
            .setContentIntent(open)
            .setOngoing(true)
            .setSilent(true)
            .setOnlyAlertOnce(true)
            .build()
    }

    private fun stop() {
        watching?.cancel()
        watching = null
        hold?.close()
        hold = null
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        hold?.close()
        hold = null
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        const val CHANNEL_CONNECTED = "hub-connected"
        const val CHANNEL_NEEDS_YOU = "needs-you"
        const val CONNECTED_ID = 8280

        /** Starts the service, or tells the one that runs: once the phone joined, at boot, at an answer. */
        fun start(context: Context) {
            ContextCompat.startForegroundService(context, Intent(context, HubService::class.java))
        }

        fun channels(context: Context) {
            val manager = context.getSystemService(NotificationManager::class.java)
            manager.createNotificationChannel(
                NotificationChannel(CHANNEL_CONNECTED, "Connection to your hub", NotificationManager.IMPORTANCE_MIN).apply {
                    setShowBadge(false)
                },
            )
            ChannelSounds(context).ready()
        }
    }
}

/**
 * Every notification of the app starts here: its mark, on its own dark (the launcher icon's ground),
 * never an icon of Android's nor the system's colour. A bot's face is its large picture.
 */
fun noticeBuilder(context: Context, channel: String): NotificationCompat.Builder =
    NotificationCompat.Builder(context, channel)
        .setSmallIcon(R.drawable.ic_notification)
        .setColor(context.getColor(R.color.ic_launcher_background))

/** At boot, and once the app was updated: a paired phone keeps its connection to the hub again; an update says it is in place. */
class StartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as FlottilleApplication
        if (app.phone.view.joined) HubService.start(context)
        if (intent.action == Intent.ACTION_MY_PACKAGE_REPLACED) {
            UpToDateNotice.replaced(context, context.packageManager.getPackageInfo(context.packageName, 0).versionName)
        }
    }
}

/**
 * What the runners told, drawn once each, for the life of the process (`docs/remote.md`,
 * "Notifications"): each with what its runner says it offers (Allow and Deny, a question's choices,
 * the user's own words), none on a `viewer`, and opening its session; a bot's has its face, or its
 * picture. A dismissed one is removed; one answered from its notification, swiped away or tapped is
 * not drawn again. An answer needs the phone unlocked, and the lock screen shows no excerpt.
 */
class Notices(private val context: Context) {
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val drawn = mutableMapOf<String, Notice>()
    private val done = mutableSetOf<String>()
    private val failures = mutableSetOf<String>()
    private val pictures = mutableMapOf<String, Bitmap>()

    /** Draws what is new in [view]; [picture] is asked for that of a bot whose look is one. */
    @Synchronized
    fun show(view: PhoneView, picture: (Notice, Bot) -> Unit = { _, _ -> }) {
        HubService.channels(context)
        view.dismissed.forEach { handled(it.machine, it.notification) }
        view.notices.forEach { notice ->
            val key = key(notice.machine, notice.notification)
            // Once: drawn again, one the user swiped away or tapped would ring a second time.
            if (key in done || key in drawn) return@forEach
            drawn[key] = notice
            manager.notify(notice.machine, notice.notification.toInt(), build(notice, view, said = null))
            botOf(notice, view)?.takeIf { it.picture && it.face == null }?.let { picture(notice, it) }
        }
    }

    /** The picture of a bot is in: on its notification, silently, unless it left the screen. */
    @Synchronized
    fun pictured(notice: Notice, picture: Bitmap, view: PhoneView) {
        val key = key(notice.machine, notice.notification)
        val shown = manager.activeNotifications.any { it.tag == notice.machine && it.id == notice.notification.toInt() }
        if (key in done || key in failures || !shown) return
        pictures[key] = picture
        manager.notify(notice.machine, notice.notification.toInt(), build(notice, view, said = null))
    }

    private fun botOf(notice: Notice, view: PhoneView): Bot? =
        view.bots.firstOrNull { it.machine == notice.machine && it.bot == notice.session }

    /** Answered, opened or dismissed: removed, and not drawn again. */
    @Synchronized
    fun handled(machine: String, notification: Long) {
        pictures.remove(key(machine, notification))
        if (done.add(key(machine, notification))) manager.cancel(machine, notification.toInt())
    }

    /**
     * What the user wrote is sent. Android keeps on the screen a notification written in until it is
     * drawn again: it is, then removed.
     */
    @Synchronized
    fun written(notice: Notice, view: PhoneView) {
        manager.notify(notice.machine, notice.notification.toInt(), build(notice, view, said = "Sent"))
        handled(notice.machine, notice.notification)
        // Dismissed before this drew it again: it was handled then, and is removed now.
        manager.cancel(notice.machine, notice.notification.toInt())
    }

    /**
     * An answer did not reach the machine, or was refused, or may have been taken when [unsure]: the
     * notification says why, with what the user had [written], and opens the session. It is not
     * drawn over, and one with their words stays until they are done with it.
     */
    @Synchronized
    fun failed(notice: Notice, why: String, view: PhoneView, unsure: Boolean, written: String) {
        val key = key(notice.machine, notice.notification)
        drawn[key] = notice
        failures += key
        if (written.isNotEmpty()) done += key
        val what = if (notice.request == 0L && notice.question == 0L) "sent" else "answered"
        val said = (if (unsure) "It may not have been $what: " else "Not $what: ") + why
        manager.notify(notice.machine, notice.notification.toInt(), build(notice, view, said, written))
    }

    private fun build(notice: Notice, view: PhoneView, said: String?, written: String = ""): Notification {
        val kind = when (notice.kind) {
            "request" -> "A request waits for you"
            "question" -> "Asks you a question"
            "report" -> "Reported"
            else -> "Failed"
        }
        val title = notice.title.ifEmpty { kind }
        val text = said ?: listOf(notice.machine, notice.excerpt).filter { it.isNotEmpty() }.joinToString(" · ")
        val channel = ChannelSounds(context).channel
        val builder = noticeBuilder(context, channel)
            .setContentTitle(title)
            .setContentText(text)
            // What is said whole is read whole, on as many lines as it takes.
            .setStyle(NotificationCompat.BigTextStyle().bigText(if (written.isEmpty()) text else "$text\nYou wrote: ${written.take(SAID_AGAIN)}"))
            .setContentIntent(opening(notice, view))
            .setAutoCancel(true)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(
                noticeBuilder(context, channel)
                    // What a request does names files and hosts: a locked screen does not say it.
                    .setContentTitle(if (notice.kind == "request") kind else title)
                    .setContentText(notice.machine)
                    .build(),
            )
            .setOnlyAlertOnce(true)
            .setCategory(if (notice.kind == "request" || notice.kind == "question") NotificationCompat.CATEGORY_REMINDER else NotificationCompat.CATEGORY_STATUS)
        faceOf(notice, view)?.let { builder.setLargeIcon(it) }
        if (said == null && view.role != "viewer") answers(notice, view).forEach { builder.addAction(it) }
        return builder.build()
    }

    /** The face of the bot it is of, as it is now, or its picture once it was read. */
    private fun faceOf(notice: Notice, view: PhoneView): Bitmap? {
        val bot = botOf(notice, view) ?: return null
        val look = bot.face ?: return pictures[key(notice.machine, notice.notification)]
        return facePicture(look, FaceLife.expression(bot.expression), FACE_SIDE).asAndroidBitmap()
    }

    /**
     * A button for each answer its runner offers. Android shows [SHOWN] at most: a question of more
     * choices is answered in its session, and a written answer goes after the choices when there is
     * room.
     */
    private fun answers(notice: Notice, view: PhoneView): List<NotificationCompat.Action> = buildList {
        // From a runner of before, which offers Allow on it too: a proposal to write a connection is
        // read on a computer before it is allowed, as in the window.
        val proposal = view.requests.any { it.machine == notice.machine && it.number == notice.request && it.proposesAConnection }
        if (notice.allows && !proposal) add(unlocked(notice.button.ifEmpty { "Allow" }, AnswerReceiver.pending(context, notice, "allow")).build())
        if (notice.denies) add(unlocked("No", AnswerReceiver.pending(context, notice, "deny")).build())
        if (notice.choices.size > SHOWN) return@buildList
        notice.choices.forEachIndexed { at, choice ->
            add(unlocked(choice, AnswerReceiver.pending(context, notice, "choice-$at", choice)).build())
        }
        if (notice.written.isNotEmpty() && size < SHOWN) {
            val field = RemoteInput.Builder(AnswerReceiver.WRITTEN).setLabel(notice.placeholder).build()
            val answer = AnswerReceiver.pending(context, notice, AnswerReceiver.WRITE)
            add(unlocked(notice.written, answer).addRemoteInput(field).setAllowGeneratedReplies(false).build())
        }
    }

    /** An answer that a phone left on a table does not give: Android asks for its unlock first. */
    private fun unlocked(title: String, answer: PendingIntent) =
        NotificationCompat.Action.Builder(0, title, answer).setAuthenticationRequired(true)

    /** The page that has what it says, through the app's own entry point; the app, for what is no session's. */
    private fun opening(notice: Notice, view: PhoneView): PendingIntent {
        val request = view.requests.firstOrNull { notice.request != 0L && it.machine == notice.machine && it.number == notice.request }
        val page = if (request != null) SessionKey(request.pageMachine, request.page) else view.pageOf(SessionKey(notice.machine, notice.session))
        val intent = if (page.agent.isEmpty()) {
            Intent(context, MainActivity::class.java)
        } else {
            Intent()
                .setComponent(ComponentName(context.packageName, OPEN_SESSION))
                .putExtra(MainActivity.EXTRA_MACHINE, page.machine)
                .putExtra(MainActivity.EXTRA_AGENT, page.agent)
        }
        return PendingIntent.getActivity(
            context,
            0,
            intent.setData(noticeUri(notice, "open")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }

    private fun key(machine: String, notification: Long) = "$machine:$notification"

    private companion object {
        /** The most buttons Android shows. */
        const val SHOWN = 3

        /** The side of a bot's face on its notification, in pixels: the desktop's. */
        const val FACE_SIDE = 96

        /** The most a refusal says again of what the user wrote, in characters: the desktop's. */
        const val SAID_AGAIN = 500
    }
}

/**
 * What tells one notice's intents apart (`what` is `open`, or its answer): Android keeps one
 * pending intent per intent and request code, and a code made from a hash could be another
 * notice's.
 */
fun noticeUri(notice: Notice, what: String): Uri = Uri.Builder()
    .scheme("flottille")
    .authority("notice")
    .appendPath(notice.machine)
    .appendPath(notice.notification.toString())
    .appendPath(what)
    .build()
