package org.flottille.app

import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import kotlin.concurrent.thread
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import org.flottille.core.BotChanges
import org.flottille.core.BotSettings
import org.flottille.core.HubCard
import org.flottille.core.MemoryEntry
import org.flottille.core.NewSession
import org.flottille.core.OpenedTunnel
import org.flottille.core.Phone
import org.flottille.core.PhoneException
import org.flottille.core.PhoneView
import org.flottille.core.Picture
import org.flottille.core.Quote
import org.flottille.core.Reply
import org.flottille.core.StartChoices
import org.flottille.core.Tunnel
import org.flottille.core.TunnelEnd

/** An answer the played core took, and how many held its connection when it took it. */
data class Answered(val machine: String, val number: Long, val allow: Boolean, val holds: Int, val words: String? = null)

/** What the real core listens on: `127.0.0.1`, never another address. */
val IPV4_LOOPBACK: InetAddress = InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1))

/**
 * A fake server standing for a run's port on a machine: it answers each request with a page and
 * keeps what it was asked, and by whom (the web view's `User-Agent` says it was the app's).
 */
class FakeRunServer : AutoCloseable {
    private val socket = ServerSocket(0, 50, IPV4_LOOPBACK)
    val port: Int get() = socket.localPort
    val requests: MutableList<String> = java.util.Collections.synchronizedList(mutableListOf())

    init {
        thread(isDaemon = true) {
            while (!socket.isClosed) {
                val client = try {
                    socket.accept()
                } catch (closed: java.io.IOException) {
                    return@thread
                }
                thread(isDaemon = true) {
                    client.use {
                        val head = it.getInputStream().bufferedReader().let { reader ->
                            generateSequence { reader.readLine() }.takeWhile { line -> line.isNotEmpty() }.toList()
                        }
                        requests += head.joinToString("\n")
                        val body = "<html><head><title>hello from the run</title></head><body>hello from the run</body></html>"
                        it.getOutputStream().write(
                            "HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: ${body.length}\r\n\r\n$body".toByteArray(),
                        )
                    }
                }
            }
        }
    }

    override fun close() = socket.close()
}

/**
 * The core, played for the emulator (the issue's "fake core and fake server"): a real listener on
 * the phone's loopback whose connections go to [server], as a tunnel's do, and the view the screens
 * draw. The machine's side (the run ends, the link drops) is [endTunnel].
 */
class PlayedPhone(private val server: FakeRunServer, initial: PhoneView) : Phone {
    val state = MutableStateFlow(initial)
    val opened = java.util.Collections.synchronizedList(mutableListOf<Triple<String, String?, String>>())
    val closed = java.util.Collections.synchronizedList(mutableListOf<String>())

    /** Each Allow or Deny: the machine, the request, the answer, and the connection's holds then. */
    val answers = java.util.Collections.synchronizedList(mutableListOf<Answered>())

    @Volatile
    var holds = 0
    private val listeners = mutableMapOf<String, ServerSocket>()
    private var count = 0

    override val view: PhoneView get() = state.value

    override fun views(): Flow<PhoneView> = state

    override fun card(code: String): HubCard = throw PhoneException("not played")

    override suspend fun join(code: String, name: String, role: String) = throw PhoneException("not played")

    override suspend fun leave() = throw PhoneException("not played")

    override suspend fun follow(machine: String, agent: String) = Unit

    override suspend fun older(machine: String, agent: String) = Unit

    override fun unfollow() = Unit

    override suspend fun send(
        machine: String,
        agent: String,
        text: String,
        pictures: List<Picture>,
        quotes: List<Quote>,
        seen: List<Long>,
    ) = Unit

    /** What the user wrote to a bot, the question's answers and the notifications read, in order. */
    val said = java.util.Collections.synchronizedList(mutableListOf<String>())

    /** Why the core refuses the next answers and messages. */
    @Volatile
    var refusal: String? = null

    /** Whether it answers nothing instead of refusing. */
    @Volatile
    var unanswered = false

    private fun say(what: String) {
        refusal?.let { throw PhoneException(it, unanswered = unanswered) }
        said += what
    }

    override suspend fun sendBot(machine: String, bot: String, text: String, pictures: List<Picture>, quotes: List<Quote>) = Unit

    override suspend fun reply(machine: String, bot: String, text: String, delivery: String) {
        check(Regex("user-[0-9a-f]{32}").matches(delivery)) { delivery }
        say("$machine:$bot: $text")
    }

    override suspend fun readNotice(machine: String, notification: Long) = say("read $machine:$notification")

    override suspend fun botPicture(machine: String, bot: String): ByteArray = throw PhoneException("no picture on the played phone")

    override suspend fun botSettings(machine: String, bot: String): BotSettings = throw PhoneException("no bot on the played phone")

    override suspend fun setBot(machine: String, bot: String, changes: BotChanges): Boolean = true

    override suspend fun botNotebook(machine: String, bot: String): String = ""

    override suspend fun botMemory(machine: String, bot: String): List<MemoryEntry> = emptyList()

    override suspend fun removeMemory(machine: String, id: String) = Unit

    override suspend fun removeBot(machine: String, bot: String) = Unit

    override suspend fun answerAsk(machine: String, agent: String, asked: Long, replies: List<Reply>) =
        say("$machine:$agent:$asked: ${replies.single().choices} ${replies.single().text}")

    override suspend fun answer(machine: String, number: Long, allow: Boolean, words: String?) {
        answers += Answered(machine, number, allow, holds, words)
    }

    override suspend fun allowDiscarding(machine: String, number: Long, words: String) = Unit

    override suspend fun wholeRequest(machine: String, number: Long, words: String): String = ""

    override suspend fun setMode(machine: String, agent: String, mode: String) = Unit

    override suspend fun pin(machine: String, agent: String, pinned: Boolean) = Unit

    override suspend fun startChoices(machine: String, project: String): StartChoices =
        throw PhoneException("no session starts on the played phone")

    override suspend fun start(session: NewSession): String = throw PhoneException("no session starts on the played phone")

    override suspend fun createWorkspace(machine: String, project: String, name: String, branch: String?, bases: Map<String, String>): String =
        throw PhoneException("no workspace is made on the played phone")

    override suspend fun stop(machine: String, agent: String) = Unit

    override suspend fun picture(machine: String, agent: String, name: String): ByteArray = ByteArray(0)

    override suspend fun file(machine: String, agent: String, shown: Long, to: String) = Unit

    override suspend fun openAddress(machine: String, run: String?, url: String, browser: Boolean): OpenedTunnel {
        opened += Triple(machine, run, url)
        val listener = ServerSocket(0, 50, IPV4_LOOPBACK)
        val tunnel = Tunnel("t${++count}", machine, run ?: "r1", server.port, listener.localPort)
        listeners[tunnel.tunnel] = listener
        thread(isDaemon = true) {
            while (!listener.isClosed) {
                val local = try {
                    listener.accept()
                } catch (closed: java.io.IOException) {
                    return@thread
                }
                pipe(local)
            }
        }
        state.value = state.value.copy(tunnels = state.value.tunnels + tunnel)
        val local = url.replace(Regex("^(\\w+://)[^/?#]+"), "$1localhost:${tunnel.localPort}")
        return OpenedTunnel(tunnel, local)
    }

    /** What a tunnel does with a connection: the bytes go to the run's port, and come back. */
    private fun pipe(local: Socket) {
        // A probe of the listener, or a test that ended with the server: the connection just ends.
        val remote = try {
            Socket(IPV4_LOOPBACK, server.port)
        } catch (refused: java.io.IOException) {
            local.close()
            return
        }
        fun copy(from: Socket, to: Socket) = thread(isDaemon = true) {
            try {
                from.getInputStream().copyTo(to.getOutputStream())
                to.shutdownOutput()
            } catch (ended: java.io.IOException) {
                // The other side ended: so does this one.
            }
        }
        copy(local, remote)
        copy(remote, local)
    }

    override fun closeTunnel(tunnel: String) {
        closed += tunnel
        end(tunnel, "closed by the user")
    }

    /** The machine ends the tunnel: its run ended, or the link dropped. */
    fun endTunnel(tunnel: String, reason: String) = end(tunnel, reason)

    @Synchronized
    private fun end(tunnel: String, reason: String) {
        listeners.remove(tunnel)?.close()
        val held = state.value.tunnels.firstOrNull { it.tunnel == tunnel } ?: throw PhoneException("no tunnel $tunnel is held by this phone")
        state.value = state.value.copy(
            tunnels = state.value.tunnels - held,
            tunnelsEnded = state.value.tunnelsEnded + TunnelEnd(held.tunnel, held.machine, held.run, reason),
        )
    }

    /** Whether something still listens on the tunnel's local port. */
    fun listening(tunnel: Tunnel): Boolean =
        try {
            Socket(IPV4_LOOPBACK, tunnel.localPort).use { true }
        } catch (refused: java.io.IOException) {
            false
        }

    override fun timeBetween(before: Long, at: Long, now: Long, zone: java.time.ZoneId, twelve: Boolean): String? = null

    override fun timeSaid(at: Long, now: Long, zone: java.time.ZoneId, twelve: Boolean): String = "16:12"

    override suspend fun quotaResume(machine: String, agent: String, resume: Boolean) = Unit

    override suspend fun quotaTry(machine: String, agent: String) = Unit

    override fun closeLimit() = Unit

    override fun limitBarSaid(bar: String, whom: String, now: Long, zone: java.time.ZoneId, twelve: Boolean) = null

    override fun limitsSaid(waiters: List<org.flottille.core.LimitWaiter>, now: Long, zone: java.time.ZoneId, twelve: Boolean) = org.flottille.core.LimitsSaid()

    override fun limitSaid(kept: org.flottille.core.LimitKept, now: Long, zone: java.time.ZoneId, twelve: Boolean): String = "Usage limit reached · 16:12"

    override suspend fun pauseListen(machine: String, listen: Long, paused: Boolean) = Unit

    override suspend fun removeListen(machine: String, listen: Long) = Unit

    override fun listenSaid(listen: org.flottille.core.Listen, bot: String, now: Long, zone: java.time.ZoneId, twelve: Boolean): org.flottille.core.ListenSaid =
        throw PhoneException("nothing is listened to on the played phone")

    override suspend fun document(machine: String, document: String): org.flottille.core.DocumentText =
        throw PhoneException("no document is handed on the played phone")

    override fun find(query: String): List<org.flottille.core.Found> = emptyList()

    override fun closedDocuments(project: String): List<org.flottille.core.KnownDocument> = emptyList()

    override fun knownDocument(machine: String, document: String): org.flottille.core.KnownDocument? = null

    override fun documentIsGone(machine: String, document: String) = false

    override fun quotedDocument(machine: String, agent: String, quote: String): org.flottille.core.QuotedDocument? = null

    override fun quotedAt(text: String, passage: String): IntRange? = null

    override val documentSending = org.flottille.core.DocumentSend()

    override fun documentSendings(): Flow<org.flottille.core.DocumentSend> = MutableStateFlow(documentSending)

    override fun sendDocument(machine: String, read: org.flottille.core.DocumentText) = Unit

    override fun sendFound(query: String) = org.flottille.core.SendFound()

    override fun sendChoose(key: String) = Unit

    override fun sendPost() = Unit

    override fun sendAgain() = Unit

    override fun sendBack() = Unit

    override fun sendClose() = Unit

    override fun sendHeard() = Unit

    override suspend fun removeDocument(machine: String, document: String) = throw PhoneException("no document is handed on the played phone")

    override suspend fun documentVersion(machine: String, document: String, number: Long, against: org.flottille.core.DocumentAgainst): org.flottille.core.DocumentCompared =
        throw PhoneException("no document is handed on the played phone")

    override suspend fun choosePassage(machine: String, document: String, choice: Long, take: Boolean) = true

    override suspend fun restoreDocument(machine: String, document: String, number: Long): Long =
        throw PhoneException("no document is handed on the played phone")

    override suspend fun correctDocument(machine: String, document: String, title: String, from: String, place: Int, words: String): org.flottille.core.DocumentCorrection =
        throw PhoneException("no document is handed on the played phone")

    override suspend fun documentTypedIn(machine: String, document: String, from: String): org.flottille.core.DocumentText =
        throw PhoneException("no document is handed on the played phone")

    override suspend fun correctionSettled(write: Long): org.flottille.core.DocumentSettled = org.flottille.core.DocumentSettled.Saved()

    override suspend fun setWordsAside(title: String, words: String, why: String) = Unit

    override suspend fun letAsideGo(aside: Long) = Unit

    override fun isLocal(url: String): Boolean =
        Regex("^\\w+://(localhost|127\\.0\\.0\\.1|\\[::1]|0\\.0\\.0\\.0)(:\\d+)?([/?#]|$)").containsMatchIn(url)

    override fun networkChanged() = Unit

    override fun keepConnected(): AutoCloseable {
        holds += 1
        return AutoCloseable { holds -= 1 }
    }
}
