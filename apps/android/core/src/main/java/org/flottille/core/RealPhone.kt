package org.flottille.core

import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.shareIn
import kotlinx.coroutines.launch
import org.flottille.core.ffi.MobileException
import org.flottille.core.ffi.ViewState

/** The real core, as [Phone]: the bindings stay in this module. */
class RealPhone(
    private val core: FlottilleCore,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Default),
) : Phone {
    override val view: PhoneView get() = core.view.toPhoneView()

    /**
     * One connection for everyone who follows the view: the screens, while the app is on screen,
     * and the service that keeps a tunnel for the user's browser, once it is not. It lasts while
     * any of them collects, and a collector that comes later starts from the view as it is.
     */
    private val shared: Flow<PhoneView> =
        connected().shareIn(scope, SharingStarted.WhileSubscribed(replayExpirationMillis = 0), replay = 1)

    /**
     * Connected while collected. A hub that cannot be reached, or whose session ends, is said in
     * the view and dialled again by the core, after a wait that grows; one that refuses the phone is
     * said and not dialled again until the next collection. A phone that joined no hub has nothing
     * to connect to: its view, once.
     */
    override fun views(): Flow<PhoneView> = shared

    private fun connected(): Flow<PhoneView> = flow {
        emit(view)
        if (!view.joined) return@flow
        try {
            core.batches().collect { emit(it.view.toPhoneView()) }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (refused: MobileException) {
            emit(view.copy(hub = refused.sentence(), reconnecting = false))
        }
    }

    override fun card(code: String): HubCard =
        try {
            FlottilleCore.card(code).let { HubCard(it.url, it.fingerprint) }
        } catch (refused: MobileException) {
            throw PhoneException(refused.sentence())
        }

    override suspend fun join(code: String, name: String, role: String) =
        try {
            core.join(code, name, role)
        } catch (refused: MobileException) {
            throw PhoneException(refused.sentence())
        }

    override suspend fun leave() =
        try {
            core.leave()
        } catch (refused: MobileException) {
            throw PhoneException(refused.sentence())
        }

    override suspend fun follow(machine: String, agent: String) = guarded { core.follow(machine, agent) }

    override suspend fun older(machine: String, agent: String) = guarded { core.older(machine, agent) }

    override fun unfollow() = core.unfollow()

    override suspend fun send(
        machine: String,
        agent: String,
        text: String,
        pictures: List<Picture>,
        quotes: List<Quote>,
        seen: List<Long>,
    ) =
        guarded {
            core.send(
                machine,
                agent,
                text,
                pictures.filter { !it.file }.map { org.flottille.core.ffi.Picture(it.mime, it.bytes) },
                pictures.filter { it.file }.map { org.flottille.core.ffi.AttachedFile(it.name, it.bytes) },
                quotes.map { org.flottille.core.ffi.Quote(it.text, it.answer, it.agent, it.seq.toULong()) },
                seen,
            )
        }

    override suspend fun sendBot(machine: String, bot: String, text: String, pictures: List<Picture>, quotes: List<Quote>) =
        guarded {
            core.sendBot(
                machine,
                bot,
                text,
                pictures.filter { !it.file }.map { org.flottille.core.ffi.Picture(it.mime, it.bytes) },
                pictures.filter { it.file }.map { org.flottille.core.ffi.AttachedFile(it.name, it.bytes) },
                quotes.map { org.flottille.core.ffi.Quote(it.text, it.answer, it.agent, it.seq.toULong()) },
            )
        }

    override suspend fun botPicture(machine: String, bot: String): ByteArray = guarded { core.botPicture(machine, bot) }

    override suspend fun botSettings(machine: String, bot: String): BotSettings =
        guarded { core.botSettings(machine, bot) }.let {
            BotSettings(
                it.name, it.role, it.mode, it.allProjects, it.scope, it.staleDays.toInt(), it.ceiling.toLong(), it.apart,
                it.botModel, it.botEffort, it.sessionsModel, it.sessionsEffort, it.helpersModel, it.helpersEffort, it.machine,
                it.face?.let(FaceLife::look), it.takesParts,
            )
        }

    override suspend fun setBot(machine: String, bot: String, changes: BotChanges): Boolean =
        guarded {
            core.setBot(
                machine,
                bot,
                org.flottille.core.ffi.BotChanges(
                    name = changes.name,
                    role = changes.role,
                    mode = changes.mode,
                    allProjects = changes.allProjects,
                    scope = changes.scope,
                    staleDays = changes.staleDays?.toUInt(),
                    ceiling = changes.ceiling?.toULong(),
                    apart = changes.apart,
                    showWork = changes.showWork,
                    default = changes.default,
                    face = changes.face?.let { org.flottille.core.ffi.FaceChange(FaceLife.crossing(it.had), FaceLife.crossing(it.look), it.parts) },
                ),
            )
        }

    override suspend fun botNotebook(machine: String, bot: String): String = guarded { core.botNotebook(machine, bot) }

    override suspend fun botMemory(machine: String, bot: String): List<MemoryEntry> =
        guarded { core.botMemory(machine, bot) }.map { MemoryEntry(it.id, it.kind, it.title, it.body, it.at.toLong()) }

    override suspend fun removeMemory(machine: String, id: String) = guarded { core.removeMemory(machine, id) }

    override suspend fun removeBot(machine: String, bot: String) = guarded { core.removeBot(machine, bot) }

    override suspend fun pauseListen(machine: String, listen: Long, paused: Boolean) = guarded { core.pauseListen(machine, listen, paused) }

    override suspend fun removeListen(machine: String, listen: Long) = guarded { core.removeListen(machine, listen) }

    override suspend fun document(machine: String, document: String): DocumentText =
        guarded { core.document(machine, document) }.toText()

    override fun find(query: String): List<Found> =
        core.find(query).map { found ->
            Found(
                found.group, found.machine, found.agent, found.title.map { FoundPiece(it.words, it.typed) }, found.line,
                found.at.toLong(), found.document, found.page,
            )
        }

    override fun closedDocuments(project: String): List<KnownDocument> = core.closedDocuments(project).map { it.toKnown() }

    override fun knownDocument(machine: String, document: String): KnownDocument? = core.knownDocument(machine, document)?.toKnown()

    override fun documentIsGone(machine: String, document: String): Boolean = core.documentIsGone(machine, document)

    override fun quotedDocument(machine: String, agent: String, quote: String): QuotedDocument? =
        when (val found = core.quotedDocument(machine, agent, quote)) {
            is org.flottille.core.ffi.QuotedDocument.There -> QuotedDocument.There(found.document, found.passage)
            is org.flottille.core.ffi.QuotedDocument.Gone -> QuotedDocument.Gone(found.why)
            null -> null
        }

    override fun quotedAt(text: String, passage: String): IntRange? = FlottilleCore.quotedAt(text, passage)

    override val documentSending: DocumentSend get() = core.sending.toSending()

    override fun documentSendings(): Flow<DocumentSend> = flow {
        var now = core.sending
        while (true) {
            emit(now.toSending())
            now = core.sendingAfter(now.turn)
        }
    }

    override fun sendDocument(machine: String, read: DocumentText) = core.sendDocument(machine, read.project, read.title, read.version, read.text)

    override fun sendFound(query: String): SendFound = core.sendFound(query).let { found ->
        SendFound(
            found.rows.map { row -> SendRow(row.key, row.group, row.kind, row.title.map { FoundPiece(it.words, it.typed) }, row.line) },
            found.nothing,
        )
    }

    override fun sendChoose(key: String) = core.sendChoose(key)

    override fun sendPost() = core.sendPost()

    override fun sendAgain() = core.sendAgain()

    override fun sendBack() = core.sendBack()

    override fun sendClose() = core.sendClose()

    override fun sendHeard() = core.sendHeard()

    override suspend fun removeDocument(machine: String, document: String) = guarded { core.removeDocument(machine, document) }

    override suspend fun documentTypedIn(machine: String, document: String, from: String): DocumentText =
        guarded { core.documentTypedIn(machine, document, from) }.toText()

    override suspend fun correctDocument(machine: String, document: String, title: String, from: String, place: Int, words: String): DocumentCorrection =
        guarded { core.correctDocument(machine, document, title, from, place, words) }.let { DocumentCorrection(it.write.toLong(), it.text?.toText()) }

    override suspend fun correctionSettled(write: Long): DocumentSettled =
        when (val settled = guarded { core.correctionSettled(write) }) {
            is org.flottille.core.ffi.DocumentSettled.Saved -> DocumentSettled.Saved(settled.notices)
            is org.flottille.core.ffi.DocumentSettled.Waits -> DocumentSettled.Waits
            is org.flottille.core.ffi.DocumentSettled.Aside -> DocumentSettled.Aside
        }

    override suspend fun setWordsAside(title: String, words: String, why: String) = guarded { core.setWordsAside(title, words, why) }

    override suspend fun letAsideGo(aside: Long) = guarded { core.letAsideGo(aside) }

    override suspend fun documentVersion(machine: String, document: String, number: Long, against: DocumentAgainst): DocumentCompared {
        val other = when (against) {
            DocumentAgainst.Nothing -> org.flottille.core.ffi.DocumentAgainst.NOTHING
            DocumentAgainst.Before -> org.flottille.core.ffi.DocumentAgainst.BEFORE
            DocumentAgainst.Handed -> org.flottille.core.ffi.DocumentAgainst.HANDED
        }
        return guarded { core.documentVersion(machine, document, number, other) }.let { read ->
            DocumentCompared(read.from?.toLong(), read.to.toLong(), read.said, read.passages.map { it.toPassage() }, read.origin)
        }
    }

    override suspend fun choosePassage(machine: String, document: String, choice: Long, take: Boolean): Boolean =
        guarded { core.choosePassage(machine, document, choice, take) }

    override suspend fun restoreDocument(machine: String, document: String, number: Long): Long? =
        guarded { core.restoreDocument(machine, document, number) }

    override suspend fun reply(machine: String, bot: String, text: String, delivery: String) =
        guarded { core.reply(machine, bot, text, delivery) }

    override suspend fun readNotice(machine: String, notification: Long) = guarded { core.readNotice(machine, notification) }

    override suspend fun answerAsk(machine: String, agent: String, asked: Long, replies: List<Reply>) =
        guarded { core.answerAsk(machine, agent, asked, replies.map { org.flottille.core.ffi.Reply(it.choices, it.text) }) }

    override suspend fun answer(machine: String, number: Long, allow: Boolean, words: String?) =
        guarded { core.answer(machine, number, allow, words) }

    override suspend fun allowDiscarding(machine: String, number: Long, words: String) =
        guarded { core.allowDiscarding(machine, number, words) }

    override suspend fun wholeRequest(machine: String, number: Long, words: String): String =
        guarded { core.wholeRequest(machine, number, words) }

    override suspend fun setMode(machine: String, agent: String, mode: String) =
        guarded { core.setMode(machine, agent, mode) }

    override suspend fun pin(machine: String, agent: String, pinned: Boolean) =
        guarded { core.pin(machine, agent, pinned) }

    override suspend fun quotaResume(machine: String, agent: String, resume: Boolean) =
        guarded { core.quotaResume(machine, agent, resume) }

    override suspend fun quotaTry(machine: String, agent: String) = guarded { core.quotaTry(machine, agent) }

    override fun closeLimit() = core.closeLimit()

    override suspend fun startChoices(machine: String, project: String): StartChoices =
        guarded { core.startChoices(machine, project) }.let { choices ->
            StartChoices(
                agents = choices.agents.map { agent ->
                    StartAgent(
                        agent.name, agent.title, agent.model, agent.effort, agent.warnings,
                        agent.limits.map { StartLimit(it.said, it.resetsAt?.toLong()) },
                    )
                },
                agent = choices.agent,
                mode = choices.mode,
                places = choices.places.map { StartPlace(it.workspace, it.ready) },
                whyNone = choices.whyNone,
                repositories = choices.repositories.map { StartRepository(it.path, it.label, it.rule) },
            )
        }

    override suspend fun createWorkspace(machine: String, project: String, name: String, branch: String?, bases: Map<String, String>): String =
        guarded { core.createWorkspace(machine, project, name, branch, bases) }

    override suspend fun start(session: NewSession): String =
        guarded {
            with(session) { core.start(machine, project, workspace, agent, model, effort, mode, message) }
        }

    override suspend fun stop(machine: String, agent: String) = guarded { core.stop(machine, agent) }

    override suspend fun picture(machine: String, agent: String, name: String): ByteArray =
        guarded { core.image(machine, agent, name) }

    override suspend fun file(machine: String, agent: String, shown: Long, to: String) =
        guarded { core.file(machine, agent, shown.toULong(), to) }

    override suspend fun openAddress(machine: String, run: String?, url: String, browser: Boolean): OpenedTunnel =
        guarded { core.openAddress(machine, run, url, browser) }.let { OpenedTunnel(it.tunnel.toTunnel(), it.url) }

    override fun closeTunnel(tunnel: String) =
        try {
            core.closeTunnel(tunnel)
        } catch (refused: MobileException) {
            throw PhoneException(refused.sentence())
        }

    override fun timeBetween(before: Long, at: Long, now: Long, zone: ZoneId, twelve: Boolean): String? =
        FlottilleCore.timeBetween(before, at, now, zone, twelve)

    override fun timeSaid(at: Long, now: Long, zone: ZoneId, twelve: Boolean): String =
        FlottilleCore.timeSaid(at, now, zone, twelve)

    override fun limitSaid(kept: LimitKept, now: Long, zone: ZoneId, twelve: Boolean): String =
        FlottilleCore.limitSaid(kept, now, zone, twelve)

    override fun limitBarSaid(bar: String, whom: String, now: Long, zone: ZoneId, twelve: Boolean): LimitBarSaid? =
        FlottilleCore.limitBarSaid(bar, whom, now, zone, twelve)

    override fun limitsSaid(waiters: List<LimitWaiter>, now: Long, zone: ZoneId, twelve: Boolean): LimitsSaid =
        FlottilleCore.limitsSaid(waiters, now, zone, twelve)

    override fun listenSaid(listen: Listen, bot: String, now: Long, zone: ZoneId, twelve: Boolean): ListenSaid =
        FlottilleCore.listenSaid(listen, bot, now, zone, twelve)

    override fun isLocal(url: String): Boolean = FlottilleCore.isLocal(url)

    override fun keepConnected(): AutoCloseable {
        val job = scope.launch { shared.collect { } }
        return AutoCloseable { job.cancel() }
    }

    override fun networkChanged() = core.networkChanged()

    /** The core's refusal, as the sentence the screens say. */
    private suspend fun <T> guarded(work: suspend () -> T): T =
        try {
            work()
        } catch (refused: MobileException) {
            throw PhoneException(refused.sentence(), gone = refused is MobileException.Gone, unanswered = refused is MobileException.Unanswered)
        }
}

private fun MobileException.sentence(): String =
    (this as? MobileException.Refused)?.why ?: (this as? MobileException.Gone)?.why ?: (this as? MobileException.Unanswered)?.why ?: message.orEmpty()

/** What the core's view state says, in the module's own types. */
internal fun ViewState.toPhoneView(): PhoneView {
    val waiting = requests.map { it.machine to it.agent }.toSet() + asks.map { it.machine to it.agent }.toSet()
    return PhoneView(
        role = role,
        name = name,
        hub = hub,
        reconnecting = reconnecting,
        machines = machines.map {
            Machine(
                name = it.name,
                state = when (it.state) {
                    "online" -> MachineState.Online
                    "needs an update" -> MachineState.NeedsUpdate
                    else -> MachineState.Offline
                },
                since = it.since.toLong(),
                why = it.why,
            )
        },
        projects = projects.map { project ->
            Project(
                project.name,
                project.sessions.map {
                    SessionRow(
                        it.machine,
                        it.agent,
                        it.title,
                        it.state,
                        it.last.toLong(),
                        (it.machine to it.agent) in waiting,
                        created = it.created.toLong(),
                        pilot = it.pilot,
                        pilotMachine = it.pilotMachine,
                        subject = it.subject?.let { said -> Subject(said.key, said.line, free = said.kind == "free") },
                        renamed = it.renamed,
                        blocked = it.blocked?.let { wait -> Blocked(wait.by, wait.why, wait.since.toLong()) },
                        pinned = it.pinned,
                        limit = it.limit,
                    )
                },
                routines = project.routines,
                documents = project.documents.toInt(),
            )
        },
        bots = bots.map {
            Bot(it.machine, it.bot, it.name, it.colour, it.icon, it.picture, it.state, it.default, it.waiting.toInt(), it.face?.let(FaceLife::look), it.showWork, it.expression, it.unreadSince?.toLong(), it.reaction?.let { said -> BotReaction(said.error, said.nth.toLong()) }, it.limit)
        },
        listed = listed.map { ListedProject(it.machine, it.name, it.last.toLong()) },
        workspaces = workspaces.map { WorkspaceState(it.machine, it.project, it.name, it.state) },
        members = members.map { Member(it.name, it.role, it.icon, it.colour, it.you, it.addedBy) },
        said = said,
        asides = asides.map { DocumentAside(it.id.toLong(), it.title, it.why, it.words) },
        documentsChanged = documentsChanged.toLong(),
        conversation = conversation?.let { page ->
            Conversation(
                machine = page.machine,
                agent = page.agent,
                title = page.title,
                mode = page.mode,
                working = page.working,
                child = page.child,
                ended = page.ended,
                more = page.more,
                entries = page.entries.map { entry ->
                    Entry(
                        entry.seq.toLong(), entry.kind, entry.text, entry.images, entry.link, entry.delivery, entry.summary,
                        entry.files.map { FileLink(it.src, it.shown.toLong(), it.name, it.folder, it.program, it.refused, it.machine) },
                        entry.task.toLong(), entry.work, entry.ledTo.toLong(), entry.at.toLong(),
                        entry.given.map { GivenLine(it.kind, it.text, it.about) },
                        entry.parts.map { Part(it.words, it.number.toInt(), it.quote, it.agent, it.seq.toLong(), it.picture, it.name, it.ofDocument) },
                        entry.document?.let { DocumentCard(it.document, it.title, it.kind, it.version.toLong(), it.line, it.said, it.newer, it.corrected) },
                        entry.limit?.let { LimitKept(it.at.toLong(), it.ended?.toLong(), it.resumed, it.refused, it.sentence) },
                        entry.waits,
                    )
                },
                children = page.children.map { Child(it.agent, it.title, it.doing, it.role, it.depth.toInt(), it.led, it.parent) },
                runs = page.runs.map { Run(it.run, it.line, it.url) },
                bot = page.bot,
                tasks = page.tasks.map { task ->
                    Task(
                        task.id.toLong(), task.title, task.state, task.said, task.open,
                        task.sessions.map { TaskSession(it.machine, it.agent, it.title, it.state, it.facts) },
                        task.line, task.tickets, task.pulls, task.watches, task.proof, task.reason,
                        task.stuckDays?.toLong(),
                        task.proofFile?.let { FileLink(it.src, it.shown.toLong(), it.name, it.folder, it.program, it.refused, it.machine) },
                    )
                },
                tasksRead = page.tasksRead,
                tidying = page.tidying,
                waits = page.waits,
                listens = page.listens.map { Listen(it.id.toLong(), it.title, it.paused, it.kept) },
                deaf = page.deaf,
                documents = page.documents.map { it.toDocument() },
                documentsRead = page.documentsRead,
                limit = page.limit,
            )
        },
        requests = requests.map {
            Request(
                it.machine, it.number.toLong(), it.agent, it.tool, it.kind, it.call, it.base, it.judgement, it.why, it.always, it.source, it.says,
                at = it.at.toLong(), session = it.session, child = it.child,
                sessionMachine = it.sessionMachine, arguments = it.arguments.map { a -> Argument(a.name, a.value) },
                missing = it.missing, words = it.words, losses = it.losses.map { l -> Loss(l.heading, l.cause, l.lines) },
                allLosses = it.allLosses.map { l -> Loss(l.heading, l.cause, l.lines) }, cut = it.cut,
            )
        },
        tunnels = tunnels.map { it.toTunnel() },
        tunnelsEnded = tunnelsEnded.map { TunnelEnd(it.tunnel, it.machine, it.run, it.reason) },
        notices = notices.map {
            Notice(
                it.machine, it.notification.toLong(), it.kind, it.session, it.title, it.excerpt, it.request.toLong(), it.words,
                it.allows, it.denies, it.choices, it.written, it.placeholder, it.question.toLong(),
            )
        },
        dismissed = dismissed.map { Dismissed(it.machine, it.notification.toLong()) },
        asks = asks.map { ask ->
            Ask(
                ask.machine,
                ask.agent,
                ask.asked.toLong(),
                ask.question,
                ask.questions.map { q -> AskQuestion(q.question, q.options.map { AskOption(it.label, it.description) }, q.multiple) },
                at = ask.at.toLong(),
            )
        },
    )
}

private fun org.flottille.core.ffi.DocumentPassage.toPassage() = DocumentPassage(
    kind, level.toInt(), mark, markdown, words.map { it.toWords() },
    rows.map { row -> DocumentRow(row.cells.map { cell -> cell.map { it.toWords() } }, row.change) }, change, goesOn, more, widest, mine,
    choices.map { DocumentChoice(it.id.toLong(), it.said, it.other.map { piece -> DocumentPiece(piece.markdown, piece.level.toInt(), piece.mark) }, it.take, it.kept, it.taken) },
    corrected, place.toInt(), written,
)

private fun org.flottille.core.ffi.DocumentView.toDocument() = Document(id, title, kind, version.toLong(), byUser, at.toLong(), choices.toInt())

private fun org.flottille.core.ffi.KnownDocument.toKnown() = KnownDocument(machine, agent, said, document.toDocument())

private fun org.flottille.core.ffi.DocumentText.toText() = DocumentText(
    title, author, version.toLong(), byUser, at.toLong(), text, passages.map { it.toPassage() },
    versions.map { DocumentVersion(it.number.toLong(), it.byUser, it.said, it.at.toLong()) }, lastCopy, project, origin,
)

private fun org.flottille.core.ffi.SendView.toSending() = DocumentSend(
    turn.toLong(), opened.toLong(), place,
    when (step) {
        org.flottille.core.ffi.SendStep.CLOSED -> SendStep.Closed
        org.flottille.core.ffi.SendStep.PROJECT -> SendStep.Project
        org.flottille.core.ffi.SendStep.ITEM -> SendStep.Item
        org.flottille.core.ffi.SendStep.TEXT -> SendStep.Text
    },
    heading, reading, problem, sentence, text,
    when (act) {
        org.flottille.core.ffi.SendAct.SEND -> SendAct.Send
        org.flottille.core.ffi.SendAct.OPEN -> SendAct.Open
        org.flottille.core.ffi.SendAct.SHARE -> SendAct.Share
        org.flottille.core.ffi.SendAct.AGAIN -> SendAct.Again
        null -> null
    },
    actSaid, ready, cancel, url, title, document, said?.let { SendSaid(it.words, it.failed) },
)

private fun org.flottille.core.ffi.DocumentWords.toWords() = DocumentWords(words, change)

private fun org.flottille.core.ffi.TunnelView.toTunnel() = Tunnel(tunnel, machine, run, port.toInt(), localPort.toInt())
