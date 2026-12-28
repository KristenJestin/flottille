package org.flottille.core

import android.content.Context
import java.io.File
import java.time.Instant
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.callbackFlow
import org.flottille.core.ffi.AttachedFile
import org.flottille.core.ffi.Batch
import org.flottille.core.ffi.Core
import org.flottille.core.ffi.Listener
import org.flottille.core.ffi.LimitAct as LimitActIn
import org.flottille.core.ffi.Moment
import org.flottille.core.ffi.Offsets
import org.flottille.core.ffi.Picture
import org.flottille.core.ffi.Quote
import org.flottille.core.ffi.Reply
import org.flottille.core.ffi.Sealer
import org.flottille.core.ffi.ViewState
import org.flottille.core.ffi.addressIsLocal as addressIsLocalIn
import org.flottille.core.ffi.hubCard as hubCardOf
import org.flottille.core.ffi.keepPanics as keepPanicsIn
import org.flottille.core.ffi.lastPanic as lastPanicIn
import org.flottille.core.ffi.limitBarSaid as limitBarSaidIn
import org.flottille.core.ffi.limitSaid as limitSaidIn
import org.flottille.core.ffi.limitsSaid as limitsSaidIn
import org.flottille.core.ffi.listenSaid as listenSaidIn
import org.flottille.core.ffi.quotedAt as quotedAtIn
import org.flottille.core.ffi.timeBetween as timeBetweenIn
import org.flottille.core.ffi.timeSaid as timeSaidIn

/**
 * The mobile core, as the screens use it (`docs/remote.md`, "The Android app"): `connect` is
 * collecting [batches], then [request], [answer], [stop]. Everything that talks to a machine is in
 * the Rust core; this class only carries it.
 */
class FlottilleCore(folder: File, sealer: Sealer = KeystoreSealer()) : AutoCloseable {
    private val core = Core(folder.path, sealer)

    /** The core in the app's own [folder], which no backup copies. */
    constructor(context: Context, sealer: Sealer = KeystoreSealer()) : this(folder(context), sealer)

    /** The device key's fingerprint, once this phone joined its hub. */
    val fingerprint: String? get() = core.fingerprint()

    val joined: Boolean get() = core.joined()

    /** The view state as it is now; each batch carries it too. */
    val view: ViewState get() = core.view()

    /**
     * Pairs with the hub whose pair code the QR holds (`flottille-hub pair`), as `name` with `role`
     * (`controller` or `viewer`), which the app proposes and the user confirms.
     */
    suspend fun join(code: String, name: String, role: String = "controller") = core.join(code, name, role)

    /**
     * Connected while collected: the control session to the hub, a link to each runner, and their
     * events in batches, each with the view state. Collecting ends with the app in the background.
     */
    fun batches(): Flow<Batch> = callbackFlow {
        try {
            core.connect(
                object : Listener {
                    override fun batch(batch: Batch) {
                        trySend(batch)
                    }
                },
            )
        } catch (cancelled: CancellationException) {
            // Collecting ended while the hub was dialled: the core's own work goes on unless told.
            core.disconnect()
            throw cancelled
        }
        awaitClose { core.disconnect() }
    }.buffer(Channel.UNLIMITED)

    /** Android says the network changed: a hub the core dials again is dialled at once. */
    fun networkChanged() = core.networkChanged()

    /** Removes this device from the user's list: the hub sends the list back without it. */
    suspend fun leave() = core.leave()

    /** Whether the user is using the app, for the hub (the runners' notifications). */
    suspend fun presence(active: Boolean) = core.presence(active)

    /** `method` with `params` (JSON) on `machine`, signed with the device key: its result. */
    suspend fun request(machine: String, method: String, params: String = "{}"): String =
        core.request(machine, method, params)

    /** Allow or Deny for the request `number` of `machine`. */
    suspend fun answer(machine: String, number: Long, allow: Boolean, words: String? = null) =
        core.answer(machine, number.toULong(), allow, words)

    /** Allows a removal with what its card says would be lost. */
    suspend fun allowDiscarding(machine: String, number: Long, words: String) =
        core.allowDiscarding(machine, number.toULong(), words)

    /** A request whole, as text. */
    suspend fun wholeRequest(machine: String, number: Long, words: String): String =
        core.wholeRequest(machine, number.toULong(), words)

    /** What a new session in `project` of `machine` can start on, with the window's defaults. */
    suspend fun startChoices(machine: String, project: String) = core.startChoices(machine, project)

    /** Makes a workspace as the window's New workspace form does, on `machine`: its name. */
    suspend fun createWorkspace(machine: String, project: String, name: String, branch: String?, bases: Map<String, String>): String =
        core.createWorkspace(machine, project, name, branch, bases)

    /** Starts a session as the window's composer does, on `machine`: its id. */
    suspend fun start(
        machine: String,
        project: String,
        workspace: String?,
        agent: String?,
        model: String?,
        effort: String?,
        mode: String,
        message: String,
    ): String = core.start(machine, project, workspace, agent, model, effort, mode, message)

    /** Stops the turn of the session `agent` of `machine`. */
    suspend fun stop(machine: String, agent: String) = core.stop(machine, agent)

    /** The conversation of `agent` of `machine`, in the view state from now on. */
    suspend fun follow(machine: String, agent: String) = core.follow(machine, agent)

    /** The page leaves the screen: the conversation goes from the view state. */
    fun unfollow() = core.unfollow()

    /** The messages before the oldest held. */
    suspend fun older(machine: String, agent: String) = core.older(machine, agent)

    /** A message of the user with its pictures, which the core checks before it sends, and the passages it quotes. */
    suspend fun send(
        machine: String,
        agent: String,
        text: String,
        pictures: List<Picture>,
        files: List<AttachedFile>,
        quotes: List<Quote>,
        seen: List<Long>,
    ) = core.send(machine, agent, text, pictures, files, quotes, seen.map { it.toULong() })

    /** A message of the user to the bot `bot` (`bot.send`), checked as [send] checks one. */
    suspend fun sendBot(machine: String, bot: String, text: String, pictures: List<Picture>, files: List<AttachedFile>, quotes: List<Quote>) =
        core.sendBot(machine, bot, text, pictures, files, quotes)

    /** The picture of a bot whose look is one. */
    suspend fun botPicture(machine: String, bot: String): ByteArray = core.botPicture(machine, bot)

    /** The bot's settings (`bot.show`). */
    suspend fun botSettings(machine: String, bot: String) = core.botSettings(machine, bot)

    /** Changes what `changes` says of the bot (`bot.set`). */
    suspend fun setBot(machine: String, bot: String, changes: org.flottille.core.ffi.BotChanges) = core.setBot(machine, bot, changes)

    /** The bot's notebook (`bot.notebook`). */
    suspend fun botNotebook(machine: String, bot: String): String = core.botNotebook(machine, bot)

    /** The entries of the bot's own memory (`memory.list`). */
    suspend fun botMemory(machine: String, bot: String) = core.botMemory(machine, bot)

    /** Removes the memory entry `id` (`memory.remove`). */
    suspend fun removeMemory(machine: String, id: String) = core.removeMemory(machine, id)

    /** Removes the bot (`bot.remove`). */
    suspend fun removeBot(machine: String, bot: String) = core.removeBot(machine, bot)

    /** Pauses what a bot listens to, or resumes it. */
    suspend fun pauseListen(machine: String, listen: Long, paused: Boolean) = core.pauseListen(machine, listen.toULong(), paused)

    /** Removes what a bot listens to. */
    suspend fun removeListen(machine: String, listen: Long) = core.removeListen(machine, listen.toULong())

    /** A document as it says now (`document.show`), or its last copy. */
    suspend fun document(machine: String, document: String) = core.document(machine, document)

    /** What a search finds, in the window's order. */
    fun find(query: String) = core.find(query)

    /** The documents the closed sessions of `project` handed, on every machine. */
    fun closedDocuments(project: String) = core.closedDocuments(project)

    /** A document as the lists of the machines say it; none once it is removed. */
    fun knownDocument(machine: String, document: String) = core.knownDocument(machine, document)

    /** Whether `machine`, which answers, has no such document any more. */
    fun documentIsGone(machine: String, document: String): Boolean = core.documentIsGone(machine, document)

    /** The document a passage was quoted from, among those the page followed knows. */
    fun quotedDocument(machine: String, agent: String, quote: String) = core.quotedDocument(machine, agent, quote)

    /** A document on its way to a ticket or a pull request (`items.comment`), a step after the other. */
    val sending: org.flottille.core.ffi.SendView get() = core.sendView()

    suspend fun sendingAfter(turn: ULong) = core.sendChanged(turn)

    fun sendDocument(machine: String, project: String, title: String, version: Long, text: String) =
        core.sendDocument(machine, project, title, version.toULong(), text)

    fun sendFound(query: String) = core.sendFound(query)

    fun sendChoose(key: String) = core.sendChoose(key)

    fun sendPost() = core.sendPost()

    fun sendAgain() = core.sendAgain()

    fun sendBack() = core.sendBack()

    fun sendClose() = core.sendClose()

    fun sendHeard() = core.sendHeard()

    /** Removes a document and its versions (`document.remove`). */
    suspend fun removeDocument(machine: String, document: String) = core.removeDocument(machine, document)

    /** A version of a document against another (`document.compare`). */
    suspend fun documentVersion(machine: String, document: String, number: Long, against: org.flottille.core.ffi.DocumentAgainst) =
        core.documentVersion(machine, document, number.toULong(), against)

    /** Takes the other words of a passage both wrote, or keeps the user's (`document.choose`). */
    suspend fun choosePassage(machine: String, document: String, choice: Long, take: Boolean) =
        core.choosePassage(machine, document, choice.toULong(), take)

    /** Puts a version of a document back (`document.restore`): none while it waits for its machine, 0 when that machine does not say its number. */
    suspend fun restoreDocument(machine: String, document: String, number: Long): Long? =
        core.restoreDocument(machine, document, number.toULong())?.toLong()

    /** The user made `words` of the passage `place` of `from`: kept on the phone, then sent (`document.edit`). */
    suspend fun correctDocument(machine: String, document: String, title: String, from: String, place: Int, words: String) =
        core.correctDocument(machine, document, title, from, place.toUInt(), words)

    /** The document as it said `from`, which a passage typed here is written in. */
    suspend fun documentTypedIn(machine: String, document: String, from: String) = core.documentTypedIn(machine, document, from)

    /** What became of a correction. */
    suspend fun correctionSettled(write: Long) = core.correctionSettled(write.toULong())

    /** Words typed in a document that nothing takes any more: shown until the user lets them go. */
    suspend fun setWordsAside(title: String, words: String, why: String) = core.setWordsAside(title, words, why)

    suspend fun letAsideGo(aside: Long) = core.letAsideGo(aside.toULong())

    /** The answers to the ask `asked`, one [Reply] per question. */
    suspend fun answerAsk(machine: String, agent: String, asked: Long, replies: List<Reply>) =
        core.answerAsk(machine, agent, asked.toULong(), replies)

    /** A message to a bot written in a notification, taken once under its `delivery`. */
    suspend fun reply(machine: String, bot: String, text: String, delivery: String) = core.reply(machine, bot, text, delivery)

    /** The notification is read (`notifications.read`). */
    suspend fun readNotice(machine: String, notification: Long) = core.readNotice(machine, notification.toULong())

    /** The session's mode: `ask`, `auto` or `full`. */
    suspend fun setMode(machine: String, agent: String, mode: String) = core.setMode(machine, agent, mode)

    /** Pins the root session, never closed for inactivity, or unpins it. */
    suspend fun pin(machine: String, agent: String, pinned: Boolean) = core.pin(machine, agent, pinned)

    /** Whether a session or a bot at its usage limit goes on by itself at the reset. */
    suspend fun quotaResume(machine: String, agent: String, resume: Boolean) = core.quotaResume(machine, agent, resume)

    /** It tries at once. */
    suspend fun quotaTry(machine: String, agent: String) = core.quotaTry(machine, agent)

    /** The line of a limit near is closed, on the page followed. */
    fun closeLimit() = core.closeLimit()

    /** The bytes of a picture of the conversation. */
    suspend fun image(machine: String, agent: String, name: String): ByteArray = core.image(machine, agent, name)

    /** The file a message's path names, said by the event `shown`, copied whole to `to`. */
    suspend fun file(machine: String, agent: String, shown: ULong, to: String) = core.file(machine, agent, shown, to)

    /** The tunnel to the run of `machine` that `url` names, and the address read through it. */
    suspend fun openAddress(machine: String, run: String?, url: String, browser: Boolean) =
        core.openAddress(machine, run, url, browser)

    /** Closes a tunnel the phone holds. */
    fun closeTunnel(tunnel: String) = core.closeTunnel(tunnel)

    override fun close() = core.close()

    companion object {
        /**
         * The core's folder: in `noBackupFilesDir`, never in a backup. The endpoint's key is there
         * in clear (the app's private storage), and a device key copied to another phone would be
         * one its Keystore cannot open.
         */
        fun folder(context: Context): File = File(context.noBackupFilesDir, "flottille-core")

        /** The hub a pair code names, read with no network: its address and its key's fingerprint. */
        fun card(code: String): org.flottille.core.ffi.HubCard = hubCardOf(code)

        /** Whether an address names the machine it is read on (so that it opens through a tunnel). */
        fun isLocal(url: String): Boolean = addressIsLocalIn(url)

        /** Which passages drawn of a document that says `text` hold a passage quoted from it. */
        fun quotedAt(text: String, passage: String): IntRange? =
            quotedAtIn(text, passage)?.let { it.first.toInt() until (it.first + it.count).toInt() }

        private fun moment(ms: Long, zone: ZoneId) = Moment(ms.toULong(), zone.rules.getOffset(Instant.ofEpochMilli(ms)).totalSeconds)

        /** The time over a message of the user's on a bot's page, the one before it said at [before]; null when they are close. */
        fun timeBetween(before: Long, at: Long, now: Long, zone: ZoneId, twelve: Boolean): String? =
            timeBetweenIn(moment(before, zone), moment(at, zone), moment(now, zone), twelve)

        /** The time over a message a bot told. */
        fun timeSaid(at: Long, now: Long, zone: ZoneId, twelve: Boolean): String =
            timeSaidIn(moment(at, zone), moment(now, zone), twelve)

        /** The line of a wait at a usage limit. */
        fun limitSaid(kept: LimitKept, now: Long, zone: ZoneId, twelve: Boolean): String =
            limitSaidIn(
                org.flottille.core.ffi.LimitKept(kept.refused, kept.at.toULong(), kept.ended?.toULong(), kept.resumed, kept.sentence),
                moment(kept.at, zone), kept.ended?.let { moment(it, zone) }, moment(now, zone), twelve,
            )

        private fun offsets(zone: ZoneId) = object : Offsets {
            override fun at(ms: ULong): Int = zone.rules.getOffset(Instant.ofEpochMilli(ms.toLong())).totalSeconds
        }

        /** What the bar of a usage limit says at [now]. */
        fun limitBarSaid(bar: String, whom: String, now: Long, zone: ZoneId, twelve: Boolean): LimitBarSaid? =
            limitBarSaidIn(bar, whom, now.toULong(), twelve, offsets(zone))?.let { said ->
                LimitBarSaid(
                    said.title, said.detail,
                    when (said.act) {
                        LimitActIn.RESUME -> LimitAct.Resume
                        LimitActIn.DONT_RESUME -> LimitAct.DontResume
                        LimitActIn.TRY -> LimitAct.Try
                        LimitActIn.CLOSE -> LimitAct.Close
                        null -> null
                    },
                    said.button, said.enabled, said.quiet, said.over, said.trying, said.waiting,
                )
            }

        /** What the list says at [now] of the usage limits [waiters] wait on. */
        fun limitsSaid(waiters: List<LimitWaiter>, now: Long, zone: ZoneId, twelve: Boolean): LimitsSaid =
            limitsSaidIn(
                waiters.map { org.flottille.core.ffi.LimitWaiter(it.id, it.wait, it.bot) }, now.toULong(), twelve, offsets(zone),
            ).let { said ->
                LimitsSaid(
                    said.lines.map { LimitLine(it.key, it.title, it.who, it.`when`) },
                    said.rows.map { LimitRow(it.id, it.said, it.whole) },
                )
            }

        /** What the row of a subscription says at [now]. */
        fun listenSaid(listen: Listen, bot: String, now: Long, zone: ZoneId, twelve: Boolean): ListenSaid =
            listenSaidIn(listen.kept, bot, moment(now, zone), twelve).let { said ->
                ListenSaid(
                    said.tag, said.sign, said.what, said.onlyWhen,
                    said.note.map { NoteWords(it.words, it.code) },
                    said.heard.map { ListenHeard(it.key, it.said, it.`when`, it.held) },
                    said.newest.toLong(), said.flood, said.lost,
                )
            }

        /** At the app's start: a panic of the core is kept in `folder`. */
        fun keepPanics(folder: File) = keepPanicsIn(folder.path)

        /** The panic kept at the last run, once; to show at this start. */
        fun lastPanic(folder: File): String? = lastPanicIn(folder.path)
    }
}
