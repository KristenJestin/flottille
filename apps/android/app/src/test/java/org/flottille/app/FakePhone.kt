package org.flottille.app

import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import org.flottille.core.BotChanges
import org.flottille.core.BotSettings
import org.flottille.core.Conversation
import org.flottille.core.DocumentAgainst
import org.flottille.core.DocumentCompared
import org.flottille.core.DocumentText
import org.flottille.core.FlottilleCore
import org.flottille.core.HubCard
import org.flottille.core.Listen
import org.flottille.core.ListenSaid
import org.flottille.core.MemoryEntry
import org.flottille.core.NewSession
import org.flottille.core.OpenedTunnel
import org.flottille.core.Tunnel
import org.flottille.core.TunnelEnd
import org.flottille.core.Phone
import org.flottille.core.PhoneException
import org.flottille.core.Picture
import org.flottille.core.Quote
import org.flottille.core.PhoneView
import org.flottille.core.Project
import org.flottille.core.Reply
import org.flottille.core.SessionRow
import org.flottille.core.StartAgent
import org.flottille.core.StartChoices

/**
 * The core the screens see, played: what the tests give it is what the screens draw, and what the
 * screens ask of it is kept. The real core stands behind the same interface in the app.
 */
class FakePhone(initial: PhoneView = PhoneView()) : Phone {
    val state = MutableStateFlow(initial)

    /** The card a code gives; a code that is not here is refused as the core refuses it. */
    val cards = mutableMapOf("CODE-1" to HubCard("https://hub.example.net", "SHA256:q1w2e3r4"))

    /** What the view is once the phone joined. */
    var afterJoin = PhoneView(role = "controller", name = "pixel")

    /** What the view is once the phone left. */
    var afterLeave = PhoneView(said = listOf("this phone was removed from the user's hub: pair it again"))

    data class Joined(val code: String, val name: String, val role: String)

    val joins = mutableListOf<Joined>()
    var leaves = 0

    /** What the session page asked of the core, in order. */
    data class Sent(val machine: String, val agent: String, val text: String, val pictures: List<Picture>, val quotes: List<Quote> = emptyList(), val seen: List<Long> = emptyList())

    data class AskAnswered(val machine: String, val agent: String, val asked: Long, val replies: List<Reply>)

    val sent = mutableListOf<Sent>()
    val askAnswers = mutableListOf<AskAnswered>()
    val allowed = mutableListOf<Triple<String, Long, Boolean>>()
    val modes = mutableListOf<Triple<String, String, String>>()
    val stops = mutableListOf<Pair<String, String>>()
    val follows = mutableListOf<Pair<String, String>>()
    val olders = mutableListOf<Pair<String, String>>()
    var unfollows = 0

    /** The conversation a session gives once it is followed. */
    val pages = mutableMapOf<String, Conversation>()

    /** What older messages `older` brings: it replaces the page. */
    val earlier = mutableMapOf<String, Conversation>()

    /** The sentence the core refuses a method with (`send`, `answer`, `answerAsk`, `setMode`, `pin`, `stop`). */
    val refusals = mutableMapOf<String, String>()

    /** The bytes of the pictures of a conversation, by name. */
    val pictureBytes = mutableMapOf<String, ByteArray>()

    /** The methods whose refusal says the request or the question is decided or gone. */
    val gone = mutableSetOf<String>()

    /** What the page asked to open, in order: machine, run (none for a link) and address. */
    val opened = mutableListOf<Triple<String, String?, String>>()
    /** For each of [opened]: whether it was for the user's browser. */
    val openedForBrowser = mutableListOf<Boolean>()
    val closedTunnels = mutableListOf<String>()

    /** What a new session in a project offers, by `machine:project`; [startChoicesDefault] otherwise. */
    val choices = mutableMapOf<String, StartChoices>()
    var startChoicesDefault = StartChoices(listOf(StartAgent("claude", "Claude")), agent = "claude", mode = "auto")

    /** The projects whose choices were asked, as `machine:project`. */
    val choicesAsked = mutableListOf<String>()

    /** A workspace asked for: where, its name, its branch and its bases. */
    data class Made(val machine: String, val project: String, val name: String, val branch: String?, val bases: Map<String, String>)

    val made = mutableListOf<Made>()

    /** The answers for [startChoices] that wait until [answerChoices] lets them go, by `machine:project`. */
    val held = mutableMapOf<String, kotlinx.coroutines.CompletableDeferred<Unit>>()

    /** Lets the held answer of `machine:project` go. */
    fun answerChoices(key: String) {
        held.getValue(key).complete(Unit)
    }

    /** The sessions started, in order; each is `new<n>`, under its project at once, as the core puts it. */
    val started = mutableListOf<NewSession>()

    /** How many holds of the connection are on (`keepConnected`). */
    var holds = 0

    /** How many times Android said the network changed. */
    var networkChanges = 0

    /** The methods no answer came of. */
    val unanswered = mutableSetOf<String>()

    private fun refuse(method: String) {
        refusals[method]?.let { throw PhoneException(it, gone = method in gone, unanswered = method in unanswered) }
    }

    override val view: PhoneView get() = state.value

    override fun views(): Flow<PhoneView> = state

    override fun card(code: String): HubCard =
        cards[code.trim()] ?: throw PhoneException("this is not a Flottille pair code")

    override suspend fun join(code: String, name: String, role: String) {
        joins += Joined(code, name, role)
        state.value = afterJoin.copy(role = role.ifEmpty { afterJoin.role })
    }

    override suspend fun leave() {
        leaves += 1
        state.value = afterLeave
    }

    override suspend fun follow(machine: String, agent: String) {
        follows += machine to agent
        state.value = state.value.copy(conversation = pages[agent])
    }

    /** Holds each read of older messages until it is completed. */
    var holding: kotlinx.coroutines.CompletableDeferred<Unit>? = null

    override suspend fun older(machine: String, agent: String) {
        olders += machine to agent
        holding?.await()
        refuse("older")
        earlier[agent]?.let { state.value = state.value.copy(conversation = it) }
    }

    override fun unfollow() {
        unfollows += 1
        state.value = state.value.copy(conversation = null)
    }

    /** Holds each message and each answer to a question on its way until it is completed. */
    var sending: kotlinx.coroutines.CompletableDeferred<Unit>? = null

    override suspend fun send(
        machine: String,
        agent: String,
        text: String,
        pictures: List<Picture>,
        quotes: List<Quote>,
        seen: List<Long>,
    ): Boolean {
        sending?.await()
        refuse("send")
        sent += Sent(machine, agent, text, pictures, quotes, seen)
        return went(machine, agent, text, quotes, pictures)
    }

    /** As the core: a message for a machine that is not linked waits, but one past a frame of the link. */
    private fun went(machine: String, agent: String, text: String, quotes: List<Quote>, pictures: List<Picture>): Boolean {
        if (state.value.machines.none { it.name == machine && it.state != org.flottille.core.MachineState.Online }) return true
        if (pictures.sumOf { it.bytes.size } > 700_000) throw PhoneException("$machine is not linked: its link ended")
        waited += org.flottille.core.MessageTakenBack(text, quotes, "$text (whole)", pictures)
        val chip = Regex("""\[Quote (\d+)]""")
        val parts = text.split(Regex("""(?=\[Quote \d+])|(?<=\d])""")).filter { it.isNotEmpty() }.map { piece ->
            val number = chip.matchEntire(piece)?.groupValues?.get(1)?.toInt()
            if (number == null) org.flottille.core.Part(piece) else org.flottille.core.Part("", number, quotes[number - 1].text)
        }
        val waiting = org.flottille.core.MessageWaiting(waited.size.toLong(), machine, agent, text, if (quotes.isEmpty()) emptyList() else parts, null, pictures.count { !it.file }, pictures.filter { it.file }.map { it.name })
        state.value = state.value.copy(messages = state.value.messages + waiting)
        return false
    }

    /** The messages that waited, by their number less one, and those taken back. */
    private val waited = mutableListOf<org.flottille.core.MessageTakenBack>()
    val takenBack = mutableListOf<Long>()

    /** Holds the taking back of a message until it is completed. */
    var takingBack: kotlinx.coroutines.CompletableDeferred<Unit>? = null

    override suspend fun takeMessageBack(message: Long): org.flottille.core.MessageTakenBack {
        takingBack?.await()
        refuse("takeMessageBack")
        takenBack += message
        state.value = state.value.copy(messages = state.value.messages.filter { it.id != message })
        return waited[message.toInt() - 1]
    }

    override suspend fun waitingPicture(message: Long, at: Int): ByteArray = waited[message.toInt() - 1].pictures.filter { !it.file }[at].bytes

    /** The core's own words. */
    override fun waitsSaid(why: String): String = FlottilleCore.waitsSaid(why)

    /** What the bot's page sent its bot (`bot.send`), in order. */
    val sentToBots = mutableListOf<Sent>()

    /** The bytes of each bot's picture, by its id. */
    val botPictures = mutableMapOf<String, ByteArray>()

    override suspend fun sendBot(machine: String, bot: String, text: String, pictures: List<Picture>, quotes: List<Quote>): Boolean {
        refuse("sendBot")
        sentToBots += Sent(machine, bot, text, pictures, quotes)
        return went(machine, bot, text, quotes, pictures)
    }

    override suspend fun botPicture(machine: String, bot: String): ByteArray =
        botPictures[bot] ?: throw PhoneException("$bot has no picture")

    /** Each bot's settings as its machine gives them, by its id; the reads asked, as `machine:bot`. */
    val botSettings = mutableMapOf<String, BotSettings>()
    val botSettingsAsked = mutableListOf<String>()

    /** The machines of before what a face wears: they keep its head, its colour and its mouth. */
    val before = mutableSetOf<String>()

    /** A change of a bot asked (`bot.set`). */
    data class BotSet(val machine: String, val bot: String, val changes: BotChanges)

    val botSets = mutableListOf<BotSet>()

    /** Each bot's notebook, by its id; the reads asked, as `machine:bot`. */
    val notebooks = mutableMapOf<String, String>()
    val notebooksAsked = mutableListOf<String>()

    /** The entries of each bot's own memory, by its id; the reads asked, and the entries removed, as `machine:id`. */
    val memories = mutableMapOf<String, List<MemoryEntry>>()
    val memoriesAsked = mutableListOf<String>()
    val memoryRemoved = mutableListOf<String>()

    /** The bots removed, as `machine:bot`. */
    val botsRemoved = mutableListOf<String>()

    override suspend fun botSettings(machine: String, bot: String): BotSettings {
        botSettingsAsked += "$machine:$bot"
        refuse("botSettings")
        return botSettings[bot] ?: throw PhoneException("there is no bot $bot")
    }

    /** As its machine: the change is done, and its event changes the bot in the list. */
    /** Holds the answers of [setBot] while it is not null. */
    var setting: kotlinx.coroutines.CompletableDeferred<Unit>? = null

    override suspend fun setBot(machine: String, bot: String, changes: BotChanges): Boolean {
        setting?.await()
        refuse("setBot")
        botSets += BotSet(machine, bot, changes)
        state.value = state.value.copy(
            bots = state.value.bots.map {
                when {
                    it.machine == machine && it.bot == bot -> it.copy(
                        name = changes.name ?: it.name,
                        showWork = changes.showWork ?: it.showWork,
                        default = changes.default ?: it.default,
                        face = changes.face?.look?.let { face -> if (machine in before) face.copy(eyes = "", top = "", mark = "", temper = "") else face } ?: it.face,
                    )
                    // One default at most on a machine.
                    changes.default == true && it.machine == machine -> it.copy(default = false)
                    else -> it
                }
            },
        )
        return changes.face == null || machine !in before
    }

    override suspend fun botNotebook(machine: String, bot: String): String {
        notebooksAsked += "$machine:$bot"
        refuse("botNotebook")
        return notebooks[bot].orEmpty()
    }

    override suspend fun botMemory(machine: String, bot: String): List<MemoryEntry> {
        memoriesAsked += "$machine:$bot"
        refuse("botMemory")
        return memories[bot].orEmpty()
    }

    override suspend fun removeMemory(machine: String, id: String) {
        refuse("removeMemory")
        memoryRemoved += "$machine:$id"
    }

    override suspend fun removeBot(machine: String, bot: String) {
        refuse("removeBot")
        botsRemoved += "$machine:$bot"
        state.value = state.value.copy(bots = state.value.bots.filterNot { it.machine == machine && it.bot == bot })
    }

    /** Each pause (true) and resume (false) of a subscription asked, and each removal, as `machine:listen`. */
    val listenPauses = mutableListOf<Pair<String, Boolean>>()
    val listensRemoved = mutableListOf<String>()

    /** As its machine: the change is done, and what the bot listens to is read again. */
    private fun relisten(change: (List<Listen>) -> List<Listen>) {
        state.value = state.value.copy(conversation = state.value.conversation?.let { it.copy(listens = change(it.listens)) })
    }

    override suspend fun pauseListen(machine: String, listen: Long, paused: Boolean) {
        refuse("pauseListen")
        listenPauses += "$machine:$listen" to paused
        relisten { all ->
            all.map { if (it.id == listen) it.copy(paused = paused, kept = org.json.JSONObject(it.kept).put("paused", paused).toString()) else it }
        }
    }

    override suspend fun removeListen(machine: String, listen: Long) {
        refuse("removeListen")
        listensRemoved += "$machine:$listen"
        relisten { all -> all.filterNot { it.id == listen } }
    }

    /** The core's own words. */
    override fun listenSaid(listen: Listen, bot: String, now: Long, zone: java.time.ZoneId, twelve: Boolean): ListenSaid =
        FlottilleCore.listenSaid(listen, bot, now, zone, twelve)

    /** What each document says, by its id, and its versions against others; what was asked of them, in order. */
    val documents = mutableMapOf<String, DocumentText>()
    val versions = mutableMapOf<Pair<Long, DocumentAgainst>, DocumentCompared>()
    val chosen = mutableListOf<Pair<Long, Boolean>>()
    val restored = mutableListOf<Long>()
    val versionsAsked = mutableListOf<Long>()

    /** Holds each read of a document until it is completed. */
    var documentHeld: kotlinx.coroutines.CompletableDeferred<Unit>? = null

    /** As the core: its last copy, without its versions, while its machine is not linked. */
    override suspend fun document(machine: String, document: String): DocumentText {
        documentHeld?.await()
        refuse("document")
        val read = documents[document] ?: throw PhoneException("there is no document $document", gone = true)
        val linked = state.value.hub.isEmpty() && state.value.machines.any { it.name == machine && it.state == org.flottille.core.MachineState.Online }
        return if (linked) read else read.copy(lastCopy = true, versions = emptyList())
    }

    override suspend fun documentVersion(machine: String, document: String, number: Long, against: DocumentAgainst): DocumentCompared {
        versionsAsked += number
        refuse("documentVersion")
        return versions[number to against] ?: throw PhoneException("the document has no version $number")
    }

    /** As its machine: nothing of that passage is left to choose. */
    override suspend fun choosePassage(machine: String, document: String, choice: Long, take: Boolean): Boolean {
        refuse("choosePassage")
        chosen += choice to take
        val read = documents.getValue(document)
        val passages = read.passages.map { passage ->
            val chosen = passage.choices.firstOrNull { it.id == choice } ?: return@map passage
            passage.copy(markdown = if (take) chosen.other.joinToString("\n\n") { it.markdown } else passage.markdown, choices = passage.choices - chosen)
        }
        documents[document] = read.copy(passages = passages)
        return !waits
    }

    override suspend fun restoreDocument(machine: String, document: String, number: Long): Long? {
        refuse("restoreDocument")
        restored += number
        return if (waits) null else documents.getValue(document).version + 1
    }

    /** A passage corrected as the core was given it: from which text, at which place, and what was typed. */
    data class Corrected(val document: String, val title: String, val from: String, val place: Int, val words: String)

    val corrections = mutableListOf<Corrected>()

    /** The machine of the documents does not answer: what is written there waits. */
    var waits = false

    /** What a correction becomes; held until it is completed. */
    var settles: org.flottille.core.DocumentSettled = org.flottille.core.DocumentSettled.Saved()
    var settling: kotlinx.coroutines.CompletableDeferred<Unit>? = null

    /** As the core: the document is as it says now, with the passage as it was typed. */
    override suspend fun correctDocument(machine: String, document: String, title: String, from: String, place: Int, words: String): org.flottille.core.DocumentCorrection {
        refuse("correctDocument")
        corrections += Corrected(document, title, from, place, words)
        val read = documents[document] ?: return org.flottille.core.DocumentCorrection(corrections.size.toLong(), null)
        val made = read.copy(
            text = "$from\n$words",
            passages = read.passages.map { if (it.corrected && it.place == place) it.copy(markdown = words, written = words, mine = true) else it },
        )
        documents[document] = made
        return org.flottille.core.DocumentCorrection(corrections.size.toLong(), made)
    }

    /** Holds the reading of a text typed in until it is completed; how many times it was asked. */
    var typedInHeld: kotlinx.coroutines.CompletableDeferred<Unit>? = null
    var typedInAsked = 0

    /** What a document said, by its text. */
    val former = mutableMapOf<String, DocumentText>()

    override suspend fun documentTypedIn(machine: String, document: String, from: String): DocumentText {
        typedInAsked += 1
        typedInHeld?.await()
        return former.getValue(from)
    }

    override suspend fun correctionSettled(write: Long): org.flottille.core.DocumentSettled {
        settling?.await()
        return if (waits) org.flottille.core.DocumentSettled.Waits else settles
    }

    override suspend fun setWordsAside(title: String, words: String, why: String) {
        state.value = state.value.copy(asides = state.value.asides + org.flottille.core.DocumentAside(state.value.asides.size + 1L, title, why, words))
    }

    override suspend fun letAsideGo(aside: Long) {
        state.value = state.value.copy(asides = state.value.asides.filter { it.id != aside })
    }

    override suspend fun answerAsk(machine: String, agent: String, asked: Long, replies: List<Reply>) {
        sending?.await()
        refuse("answerAsk")
        askAnswers += AskAnswered(machine, agent, asked, replies)
    }

    /** The answers to a bot from its notification, in order. */
    val replied = mutableListOf<String>()

    override suspend fun reply(machine: String, bot: String, text: String, delivery: String) {
        refuse("reply")
        replied += text
    }

    override suspend fun readNotice(machine: String, notification: Long) = refuse("readNotice")

    override suspend fun answer(machine: String, number: Long, allow: Boolean, words: String?) {
        refuse("answer")
        allowed += Triple(machine, number, allow)
    }

    /** Each removal allowed with what it would lose, and the words its card said. */
    val discarded = mutableListOf<Triple<String, Long, String>>()

    override suspend fun allowDiscarding(machine: String, number: Long, words: String) {
        refuse("answer")
        discarded += Triple(machine, number, words)
    }

    /** What [wholeRequest] answers. */
    var whole = ""

    override suspend fun wholeRequest(machine: String, number: Long, words: String): String {
        refuse("wholeRequest")
        return whole
    }

    override suspend fun setMode(machine: String, agent: String, mode: String) {
        refuse("setMode")
        modes += Triple(machine, agent, mode)
    }

    /** Each pin asked: machine, session, pinned. The machine's event follows: the row says it. */
    val pins = mutableListOf<Triple<String, String, Boolean>>()

    override suspend fun pin(machine: String, agent: String, pinned: Boolean) {
        refuse("pin")
        pins += Triple(machine, agent, pinned)
        state.value = state.value.copy(
            projects = state.value.projects.map { project ->
                project.copy(sessions = project.sessions.map { if (it.machine == machine && it.agent == agent) it.copy(pinned = pinned) else it })
            },
        )
    }

    override suspend fun startChoices(machine: String, project: String): StartChoices {
        choicesAsked += "$machine:$project"
        held["$machine:$project"]?.await()
        refuse("startChoices")
        return choices["$machine:$project"] ?: startChoicesDefault
    }

    override suspend fun start(session: NewSession): String {
        refuse("start")
        started += session
        val agent = "new${started.size}"
        val row = SessionRow(
            session.machine, agent, session.message.lines().first(), "starting", 0,
            created = Long.MAX_VALUE - started.size,
        )
        val projects = state.value.projects
        state.value = state.value.copy(
            projects = if (projects.any { it.name == session.project }) {
                projects.map { if (it.name == session.project) it.copy(sessions = listOf(row) + it.sessions) else it }
            } else {
                (projects + Project(session.project, listOf(row))).sortedBy { it.name }
            },
        )
        return agent
    }

    override suspend fun createWorkspace(machine: String, project: String, name: String, branch: String?, bases: Map<String, String>): String {
        refuse("createWorkspace")
        made += Made(machine, project, name.trim(), branch, bases)
        state.value = state.value.copy(
            workspaces = state.value.workspaces + org.flottille.core.WorkspaceState(machine, project, name.trim(), "preparing"),
        )
        return name.trim()
    }

    /** The machine says the workspace is ready. */
    fun workspaceReady(machine: String, project: String, name: String) {
        state.value = state.value.copy(
            workspaces = state.value.workspaces.filterNot { it.machine == machine && it.project == project && it.name == name } +
                org.flottille.core.WorkspaceState(machine, project, name, "ready"),
        )
    }

    override suspend fun stop(machine: String, agent: String) {
        refuse("stop")
        stops += machine to agent
    }

    override suspend fun picture(machine: String, agent: String, name: String): ByteArray =
        pictureBytes[name] ?: throw PhoneException("no picture named $name")

    /** The files a message's path names, by the event that said it, and the copies written. */
    val fileBytes = mutableMapOf<Long, ByteArray>()
    val copied = mutableListOf<String>()

    override suspend fun file(machine: String, agent: String, shown: Long, to: String) {
        refuse("file")
        val bytes = fileBytes[shown] ?: throw PhoneException("no file shown as $shown")
        java.io.File(to).writeBytes(bytes)
        copied += to
    }

    override suspend fun openAddress(machine: String, run: String?, url: String, browser: Boolean): OpenedTunnel {
        refuse("openAddress")
        opened += Triple(machine, run, url)
        openedForBrowser += browser
        val n = state.value.tunnels.size + closedTunnels.size + 1
        val tunnel = Tunnel("t$n", machine, run ?: "r1", 5173, 41000 + n)
        state.value = state.value.copy(tunnels = state.value.tunnels + tunnel)
        return OpenedTunnel(tunnel, url.replace(Regex("^(\\w+://)[^/?#]+"), "$1localhost:${tunnel.localPort}"))
    }

    override fun closeTunnel(tunnel: String) {
        closedTunnels += tunnel
        val held = state.value.tunnels.firstOrNull { it.tunnel == tunnel } ?: throw PhoneException("no tunnel $tunnel is held by this phone")
        state.value = state.value.copy(
            tunnels = state.value.tunnels - held,
            tunnelsEnded = state.value.tunnelsEnded + TunnelEnd(held.tunnel, held.machine, held.run, "closed by the user"),
        )
    }

    /** The tunnel ends by itself: the run ended, the link dropped. */
    fun tunnelEnds(tunnel: String, reason: String) {
        val held = state.value.tunnels.first { it.tunnel == tunnel }
        state.value = state.value.copy(
            tunnels = state.value.tunnels - held,
            tunnelsEnded = state.value.tunnelsEnded + TunnelEnd(held.tunnel, held.machine, held.run, reason),
        )
    }

    /** What the core says stands over a message of the user's, by when the one before it and it were said. */
    val times = mutableMapOf<Pair<Long, Long>, String>()

    override fun timeBetween(before: Long, at: Long, now: Long, zone: java.time.ZoneId, twelve: Boolean): String? = times[before to at]

    /** What the core says over a message a bot told, by when it was said. */
    val said = mutableMapOf<Long, String>()

    override fun timeSaid(at: Long, now: Long, zone: java.time.ZoneId, twelve: Boolean): String = said[at] ?: "at $at"

    override fun limitSaid(kept: org.flottille.core.LimitKept, now: Long, zone: java.time.ZoneId, twelve: Boolean): String =
        "Usage limit reached · ${kept.at}" + (kept.ended?.let { " · resumed $it" } ?: "")

    /** The core's own words. */
    override fun limitBarSaid(bar: String, whom: String, now: Long, zone: java.time.ZoneId, twelve: Boolean) =
        FlottilleCore.limitBarSaid(bar, whom, now, zone, twelve)

    override fun limitsSaid(waiters: List<org.flottille.core.LimitWaiter>, now: Long, zone: java.time.ZoneId, twelve: Boolean) =
        FlottilleCore.limitsSaid(waiters, now, zone, twelve)

    /** Each choice for a reset asked, by session or bot, and those that tried at once. */
    val quotaChoices = mutableListOf<Pair<String, Boolean>>()
    val quotaTries = mutableListOf<String>()

    /** The page's bar once its choice, its try or its closing is taken: the next of them each time. */
    val nextLimits = ArrayDeque<String?>()

    private fun limitTaken() {
        if (nextLimits.isEmpty()) return
        val next = nextLimits.removeFirst()
        state.value = state.value.copy(conversation = state.value.conversation?.copy(limit = next))
    }

    override suspend fun quotaResume(machine: String, agent: String, resume: Boolean) {
        refuse("quotaResume")
        quotaChoices += "$machine:$agent" to resume
        limitTaken()
    }

    override suspend fun quotaTry(machine: String, agent: String) {
        refuse("quotaTry")
        quotaTries += "$machine:$agent"
        limitTaken()
    }

    override fun closeLimit() = limitTaken()

    override fun isLocal(url: String): Boolean = Regex("^\\w+://(localhost|127\\.0\\.0\\.1|\\[::1]|0\\.0\\.0\\.0)(:\\d+)?([/?#]|$)").containsMatchIn(url)

    override fun networkChanged() {
        networkChanges += 1
    }

    override fun keepConnected(): AutoCloseable {
        holds += 1
        return AutoCloseable { holds -= 1 }
    }
}
