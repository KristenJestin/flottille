package org.flottille.app

import android.content.Context
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.draw.scale
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.ZoneId
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.Entrance
import org.flottille.app.ui.FButton
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.KnownDocument
import org.flottille.core.LimitRow
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Member
import org.flottille.core.PhoneView
import org.flottille.core.SessionRow

/** A session's mark: the state is the row's mark, so a row never moves when it changes. */
private enum class Mark(val said: String) { Needs("Needs you"), Running("Running"), Limited("Waits for its usage limit"), Blocked("Blocked"), Rest("Idle"), Ended("Ended") }


private fun SessionRow.mark(): Mark =
    when {
        ended() -> Mark.Ended
        waiting -> Mark.Needs
        state == "working" || state == "starting" -> Mark.Running
        limit != null -> Mark.Limited
        blocked != null -> Mark.Blocked
        else -> Mark.Rest
    }

/** The most urgent of [marks]: what a folded pilot or project shows for the rows it hides. */
private fun strongest(marks: List<Mark>): Mark = marks.minByOrNull { it.ordinal } ?: Mark.Rest

/** What the list is made of, in the order it is drawn. */
private sealed interface Line {
    val key: String

    data class ProjectHeader(val project: String, val count: Int, val open: Boolean, val hidden: Mark) : Line {
        override val key get() = "project:$project"
    }

    /**
     * A project's Routines group, at the bottom of its sessions while its routines run or have a
     * result not opened (#1893): what they hold, as the window's sidebar says it.
     */
    data class Routines(val project: String, val said: String) : Line {
        override val key get() = "routines:$project"
    }

    /** The documents its closed sessions handed, folded under what they are and how many. */
    data class Documents(val project: String, val count: Int, val open: Boolean) : Line {
        override val key get() = "documents:$project"
    }

    /** One of them. */
    data class ClosedDocument(val known: KnownDocument) : Line {
        override val key get() = "document:${known.machine}:${known.document.id}"
    }

    /** A project's name over its ended sessions, in the folded "Ended" group. */
    data class EndedProject(val project: String) : Line {
        override val key get() = "ended-project:$project"
    }

    /**
     * A session's row, its machine a mark on it; [leads] the sessions an agent of this one launched,
     * [led] whether it sits under its launcher.
     */
    data class Session(
        val session: SessionRow,
        val offline: Boolean,
        val known: Machine?,
        val member: Member?,
        val leads: List<SessionRow> = emptyList(),
        val open: Boolean = false,
        val led: Boolean = false,
        val lastLed: Boolean = false,
    ) : Line {
        override val key get() = "session:${session.machine}:${session.agent}"
    }

    /** What "Ended" says once of a machine whose ended sessions it cannot list. */
    data class Unlisted(val machine: String, val member: Member?, val said: String) : Line {
        override val key get() = "unlisted:$machine"
    }
}

/**
 * What the tab has folded, kept on the phone as the window keeps its sidebar's: each project, each
 * launcher, its documents, the "Ended" group. A node that was never folded or unfolded keeps its default: a project
 * open, a launcher, the documents and "Ended" folded. The sections of the bots' rails are kept so under a [name] of
 * their own (`Bots.kt`).
 */
internal class Folds(context: Context, name: String = "sessions-folds") {
    private val prefs = context.getSharedPreferences(name, Context.MODE_PRIVATE)
    private val open = mutableStateMapOf<String, Boolean>().apply {
        prefs.all.forEach { (key, value) -> if (value is Boolean) put(key, value) }
    }

    fun isOpen(key: String, default: Boolean): Boolean = open[key] ?: default

    fun toggle(key: String, default: Boolean) {
        val now = !isOpen(key, default)
        open[key] = now
        prefs.edit().putBoolean(key, now).apply()
    }

    fun forget(gone: (String) -> Boolean) {
        val keys = open.keys.filter(gone)
        prefs.edit().apply { keys.forEach { remove(it) } }.apply()
        keys.forEach { open.remove(it) }
    }

    companion object {
        fun project(project: String) = "project:$project"

        fun documents(project: String) = "documents:$project"

        fun lead(session: SessionRow) = "lead:${session.machine}:${session.agent}"

        const val ENDED = "ended"

        const val BOTS = "bots"
    }
}

/** The tree of the live sessions, and the rows of "Ended" with what it says of the machines it cannot list. */
private class Tree(val lines: List<Line>, val ended: List<Line>, val endedCount: Int) {
    /** Nothing is there to list, nor to find. */
    fun isEmpty(view: PhoneView) = lines.isEmpty() && endedCount == 0 && view.bots.isEmpty()
}

/** The sessions' rows by project, each carrying its machine's mark. */
private class Places(view: PhoneView) {
    val machines = view.machines.associateBy { it.name }
    val members = view.members.associateBy { it.name }

    fun row(session: SessionRow, leads: List<SessionRow> = emptyList(), open: Boolean = false, led: Boolean = false, lastLed: Boolean = false) =
        Line.Session(
            session,
            offline = machines[session.machine]?.state != MachineState.Online,
            known = machines[session.machine],
            member = members[session.machine],
            leads = leads,
            open = open,
            led = led,
            lastLed = lastLed,
        )
}

/**
 * Who launched whom, across every project and both groups: the core gives a session a pilot only
 * when its launcher is a row the phone lists (the window's `Snapshot::launched`, #1522, "Machines
 * are one"), so a session with a pilot is never a row of its own. It sits under the row at the top
 * of its chain, wherever that row is: another project, or the other group.
 */
private class Launches(sessions: List<SessionRow>) {
    private fun id(session: SessionRow) = session.machine to session.agent
    private val byId = sessions.associateBy(::id)
    private fun launcher(session: SessionRow): SessionRow? =
        byId[session.pilotMachine to session.pilot]?.takeIf { session.pilot.isNotEmpty() && id(it) != id(session) }

    // The launcher at the top of its chain; a chain that loops ends at the row it started from.
    private fun top(session: SessionRow): SessionRow {
        val seen = mutableSetOf(id(session))
        var at = session
        while (true) {
            val next = launcher(at) ?: return at
            if (!seen.add(id(next))) return session
            at = next
        }
    }

    private val tops = sessions.associateWith(::top)

    /** Whether [session] stands alone in the list: the user's own, or handed to them. */
    fun isRow(session: SessionRow) = tops.getValue(session) == session

    /** What [root] launched, at any depth, newest first, in any project and either group. */
    fun leads(root: SessionRow) = tops.filter { (session, top) -> session != root && top == root }.keys.sortedWith(newest { it.created })
}

/**
 * One group's rows (live, or ended), in order: each with what its row launched under it, folded by
 * default; the list holds the user's own sessions and the ones handed to them, as the window's
 * sidebar does.
 */
private fun lay(roots: List<SessionRow>, launches: Launches, places: Places, folds: Folds): List<Line.Session> {
    val out = mutableListOf<Line.Session>()
    for (root in roots) {
        val leads = launches.leads(root)
        val open = leads.isNotEmpty() && folds.isOpen(Folds.lead(root), default = false)
        out += places.row(root, leads, open)
        if (open) leads.forEachIndexed { i, led -> out += places.row(led, led = true, lastLed = i == leads.lastIndex) }
    }
    return out
}

/** Newest first by [time]; a tie by the machine and the id, which never change: what lists them never moves them. */
private fun newest(time: (SessionRow) -> Long) =
    compareByDescending(time).thenBy<SessionRow> { it.machine }.thenBy { it.agent }

private fun tree(view: PhoneView, folds: Folds, zone: ZoneId, documents: (project: String) -> List<KnownDocument>): Tree {
    val places = Places(view)
    val launches = Launches(view.projects.flatMap { it.sessions })
    val out = mutableListOf<Line>()
    val endedLines = mutableListOf<Line>()
    var endedCount = 0
    for (project in view.projects.sortedBy { it.name }) {
        // Newest first, as the window's sidebar: what a session reports never moves its row, a
        // wait on someone else included (#1694).
        val live = project.sessions.filter { !it.ended() && launches.isRow(it) }.sortedWith(newest { it.created })
        val ended = project.sessions.filter { it.ended() && launches.isRow(it) }.sortedWith(newest { it.last })
        if (live.isNotEmpty() || project.routines.isNotEmpty() || project.documents > 0) {
            val open = folds.isOpen(Folds.project(project.name), default = true)
            out += Line.ProjectHeader(project.name, live.size, open, strongest((live + live.flatMap(launches::leads)).map { it.mark() }))
            if (open) out += lay(live, launches, places, folds)
            if (open && project.routines.isNotEmpty()) out += Line.Routines(project.name, project.routines)
            if (open && project.documents > 0) {
                val shown = folds.isOpen(Folds.documents(project.name), default = false)
                out += Line.Documents(project.name, project.documents, shown)
                if (shown) out += documents(project.name).map { Line.ClosedDocument(it) }
            }
        }
        if (ended.isNotEmpty()) {
            endedLines += Line.EndedProject(project.name)
            endedLines += lay(ended, launches, places, folds)
            endedCount += ended.size
        }
    }
    // A machine that is not online cannot list its ended sessions: said once.
    endedLines += view.machines.filter { it.state != MachineState.Online }.map {
        val why = if (it.state == MachineState.Offline) "is ${stateLine(it, zone).lowercase()}" else "needs an update"
        Line.Unlisted(it.name, places.members[it.name], "${it.name} $why: its ended sessions are not listed")
    }
    return Tree(out, endedLines, endedCount)
}

/**
 * The Sessions tab (`docs/remote.md`, "The Android app"; #1441, #1522): the window's sidebar.
 * Sessions by project, folded or not, in compact rows newest first, each with its machine as a
 * mark (#1249), never as a group. A session an agent launched is under its launcher, on any
 * machine, folded by default (`leads 3 · 1 waiting`); the state is the row's mark, so a row never
 * moves when its session reports. The ended sessions leave their places for one folded group
 * pinned at the bottom, by project. A session of a machine that is offline is greyed and is not
 * opened. Under a project's sessions, the documents of its closed ones, folded; over the list, the
 * search, whose results take its place while something is typed (`docs/documents.md`, "On the phone").
 */
@Composable
fun SessionsScreen(
    view: PhoneView,
    zone: ZoneId,
    now: () -> Long,
    onOpen: (machine: String, agent: String) -> Unit,
    /** New session; none for a `viewer`, which starts nothing (#1768). */
    onNew: (() -> Unit)? = null,
    /** What reads a bot's picture; none draws its colour. */
    phone: org.flottille.core.Phone? = null,
    /** Opens a document: over the [page] of who handed it, else over this list. */
    onDocument: (machine: String, agent: String, document: String, page: Boolean) -> Unit = { _, _, _, _ -> },
) {
    val context = LocalContext.current
    val folds = remember(context) { Folds(context) }
    val documents = remember(phone, view.documentsChanged) { mutableMapOf<String, List<KnownDocument>>() }
    val tree = tree(view, folds, zone) { project -> documents.getOrPut(project) { phone?.closedDocuments(project).orEmpty() } }
    var query by rememberSaveable { mutableStateOf("") }
    val at = rememberNow(now, zone)
    Column(Modifier.fillMaxSize()) {
        if (onNew != null) {
            Entrance(0) {
                FButton(
                    "New session",
                    onNew,
                    kind = ButtonKind.Primary,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = Space.Lg, vertical = Space.Sm).testTag("new-session"),
                )
            }
        }
        val searched = query.isNotBlank()
        if (phone != null && (query.isNotEmpty() || !tree.isEmpty(view))) Entrance(1) { SearchField(query) { query = it } }
        // What the results leaving were of.
        var last by remember { mutableStateOf(query) }
        if (searched) last = query
        Crossfade(searched, Modifier.weight(1f), Motion.spec(Motion.PANEL), "sessions or search") { results ->
            if (results && phone != null) {
                SearchResults(phone, view, last, now) {
                    if (it.document.isEmpty()) onOpen(it.machine, it.agent) else onDocument(it.machine, it.agent, it.document, it.page)
                }
            } else {
                SessionList(view, zone, at, now, tree, folds, onOpen, onDocument, Modifier, phone)
            }
        }
    }
}

@Composable
private fun SessionList(
    view: PhoneView,
    zone: ZoneId,
    at: Long,
    now: () -> Long,
    tree: Tree,
    folds: Folds,
    onOpen: (String, String) -> Unit,
    onDocument: (String, String, String, Boolean) -> Unit,
    modifier: Modifier,
    phone: org.flottille.core.Phone?,
) {
    val palette = LocalPalette.current
    val botsOpen = folds.isOpen(Folds.BOTS, default = true)
    val limits = rememberLimits(phone, view, at, zone)
    val limited = limits.rows.associateBy { it.id }
    Entrance(2, modifier.fillMaxSize()) {
        if (tree.isEmpty(view)) {
            Column(Modifier.fillMaxSize().padding(Space.Xl), verticalArrangement = Arrangement.spacedBy(Space.Sm)) {
                Label("No sessions yet", style = Type.Heading)
                Label("The sessions of your machines show here as they start.", color = palette.mute)
            }
        } else {
            Column(Modifier.fillMaxSize()) {
                LazyColumn(Modifier.weight(1f).fillMaxWidth(), contentPadding = PaddingValues(bottom = Space.Md)) {
                    // A usage limit several wait on is said once, over them all.
                    items(limits.lines, key = { "limit:${it.key}" }) { line ->
                        LimitLineCard(line, Modifier.animateItem(fadeInSpec = Motion.spec(Motion.ENTER), placementSpec = Motion.spec(Motion.PANEL), fadeOutSpec = Motion.spec(Motion.HOVER)))
                    }
                    // The Bots section heads the list (`docs/bots.md`, "In the window"), folded as the others.
                    if (view.bots.isNotEmpty()) {
                        item(key = "bots") {
                            BotsHeader(botsOpen, view.bots, Modifier.animateItem(fadeInSpec = Motion.spec(Motion.ENTER), placementSpec = Motion.spec(Motion.PANEL), fadeOutSpec = Motion.spec(Motion.HOVER))) {
                                folds.toggle(Folds.BOTS, default = true)
                            }
                        }
                    }
                    if (botsOpen) {
                        items(view.bots, key = { "bot:${it.machine}:${it.bot}" }) { bot ->
                            BotRow(
                                bot,
                                phone,
                                view.members.firstOrNull { it.name == bot.machine },
                                view.machines.firstOrNull { it.name == bot.machine },
                                zone,
                                Modifier.animateItem(fadeInSpec = Motion.spec(Motion.ENTER), placementSpec = Motion.spec(Motion.PANEL), fadeOutSpec = Motion.spec(Motion.HOVER)),
                                limited[limitId(bot.machine, bot.bot)],
                            ) { onOpen(bot.machine, bot.bot) }
                        }
                    }
                    items(tree.lines, key = { it.key }) { line ->
                        // A row inserted, removed or moved unfolds, folds away or slides, never jumps.
                        val move = Modifier.animateItem(
                            fadeInSpec = Motion.spec(Motion.ENTER),
                            placementSpec = Motion.spec(Motion.PANEL),
                            fadeOutSpec = Motion.spec(Motion.HOVER),
                        )
                        when (line) {
                            is Line.ProjectHeader -> ProjectHeader(line, move) {
                                folds.toggle(Folds.project(line.project), default = true)
                            }
                            is Line.Session -> SessionLine(
                                line,
                                view,
                                zone,
                                at,
                                onOpen,
                                onFold = { folds.toggle(Folds.lead(line.session), default = false) },
                                modifier = move,
                                limited = limited,
                            )
                            is Line.Routines -> RoutinesGroup(line, move)
                            is Line.Documents -> DocumentsHeader(line, move) {
                                folds.toggle(Folds.documents(line.project), default = false)
                            }
                            is Line.ClosedDocument -> ClosedDocumentRow(line.known, view, zone, now, move) {
                                // Its session is closed: there is no page to open it over but this one.
                                onDocument(line.known.machine, line.known.agent, line.known.document.id, false)
                            }
                            is Line.EndedProject, is Line.Unlisted -> {}
                        }
                    }
                }
                if (tree.endedCount > 0) {
                    EndedGroup(tree, folds, folds.isOpen(Folds.ENDED, default = false), view, zone, at, onOpen) {
                        folds.toggle(Folds.ENDED, default = false)
                    }
                }
            }
        }
    }
}

/** A press fades the fill in over [Motion.HOVER], as every interactive element of the window. */
@Composable
private fun pressFill(source: MutableInteractionSource, enabled: Boolean = true): androidx.compose.ui.graphics.Color {
    val palette = LocalPalette.current
    val pressed by source.collectIsPressedAsState()
    val fill by animateColorAsState(
        if (pressed && enabled) palette.sel else palette.bg.copy(alpha = 0f),
        Motion.spec(Motion.HOVER),
        label = "row fill",
    )
    return fill
}

/** "Bots": its chevron, and folded, the most urgent of what it hides (a question waiting). */
@Composable
private fun BotsHeader(open: Boolean, bots: List<org.flottille.core.Bot>, modifier: Modifier, onToggle: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val hidden = when {
        bots.any { it.waiting > 0 } -> Mark.Needs
        bots.any { it.state == "working" } -> Mark.Running
        else -> Mark.Rest
    }
    Row(
        modifier
            .fillMaxWidth()
            .background(pressFill(source))
            .testTag("bots")
            .semantics { stateDescription = if (open) "Unfolded" else "Folded" }
            .clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onToggle)
            .padding(start = 20.dp, end = Space.Lg, top = 7.dp, bottom = 7.dp),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Chevron(open)
        Label("Bots", style = Type.Label.copy(fontWeight = FontWeight.Medium), color = palette.mute)
        Label("${bots.size}", modifier = Modifier.weight(1f), style = Type.Small, color = palette.faint)
        AnimatedVisibility(!open && hidden != Mark.Rest, enter = fadeIn(Motion.spec(Motion.HOVER)), exit = fadeOut(Motion.spec(Motion.HOVER))) {
            MarkView(hidden, said = hidden.said, tag = "bots:mark", ago = "")
        }
    }
}

/**
 * A bot's row: its avatar, its name and its state said once (#2112, `docs/bots.md`, "In the
 * window"): a face says it alone, and the mark on the right says what a face cannot (the pulsing
 * dot while it needs the user, the dashed ring while its machine is off); another look says it by
 * that mark, a spinner while it works. No state in words: a screen reader hears it in the row's
 * description. A tap opens its page; an offline bot's row is greyed and still opens (its
 * conversation waits for its machine). The marks cross-fade.
 */
@Composable
private fun BotRow(
    bot: org.flottille.core.Bot,
    phone: org.flottille.core.Phone?,
    member: Member?,
    known: Machine?,
    zone: ZoneId,
    modifier: Modifier,
    /** What it says of its wait at a usage limit, while it waits. */
    limit: LimitRow?,
    onOpen: () -> Unit,
) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val ink by animateColorAsState(if (bot.state == "offline") palette.faint else palette.text, Motion.spec(Motion.PANEL), label = "bot ink")
    val said = buildString {
        append(botStateSaid(bot.state))
        if (bot.waiting > 0) append(" · ${bot.waiting} waiting")
        if (limit != null) append(" · ${limit.whole}")
    }
    Row(
        modifier
            .fillMaxWidth()
            .background(pressFill(source))
            .testTag("bot:${bot.machine}:${bot.bot}")
            .semantics(mergeDescendants = true) { stateDescription = said }
            .clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onOpen)
            .padding(start = 36.dp, end = Space.Lg, top = 7.dp, bottom = 7.dp),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        BotAvatar(phone, bot)
        Column(Modifier.weight(1f)) {
            Label(bot.name, style = Type.Body, color = ink)
            // Until when it waits, said here while it waits alone: the line unfolds and folds away.
            val until = limit?.said.orEmpty()
            var shownUntil by remember { mutableStateOf(until) }
            if (until.isNotEmpty()) shownUntil = until
            AnimatedVisibility(
                until.isNotEmpty(),
                enter = fadeIn(Motion.spec(Motion.PANEL)) + expandVertically(Motion.spec(Motion.PANEL)),
                exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
            ) {
                Crossfade(shownUntil, animationSpec = Motion.spec(Motion.HOVER), label = "bot wait") {
                    Label(it, Modifier.testTag("bot-waits:${bot.bot}"), style = Type.Small, color = palette.faint)
                }
            }
        }
        Crossfade(botMark(bot), animationSpec = Motion.spec(Motion.HOVER), label = "bot mark") {
            when (it) {
                BotMark.Off -> OffRing(Modifier.testTag("bot-off:${bot.bot}"))
                BotMark.Needs -> MarkView(Mark.Needs, said = Mark.Needs.said, tag = "bot-mark:${bot.bot}", ago = "")
                BotMark.Running -> MarkView(Mark.Running, said = Mark.Running.said, tag = "bot-mark:${bot.bot}", ago = "")
                BotMark.Limited -> MarkView(Mark.Limited, said = Mark.Limited.said, tag = "bot-mark:${bot.bot}", ago = "")
                BotMark.None -> Unit
            }
        }
        // The machine it runs on, the mark a session's row has (#2101): every machine is another
        // to the phone, which runs nothing.
        val on = known?.let { stateLine(it, zone).lowercase() } ?: "not known"
        MachineMark(member, badgeOf(known?.state), Modifier.testTag("bot-machine:${bot.bot}"), size = 22.dp, said = "${bot.machine}, $on")
    }
}

/** The one mark a bot's row ends with, as the window's: a face says working and at rest itself. */
private enum class BotMark { Off, Needs, Running, Limited, None }

private fun botMark(bot: org.flottille.core.Bot): BotMark =
    when {
        bot.state == "offline" -> BotMark.Off
        bot.waiting > 0 -> BotMark.Needs
        bot.state == "working" && bot.face == null -> BotMark.Running
        bot.state != "working" && bot.limit != null && bot.face == null -> BotMark.Limited
        else -> BotMark.None
    }

/** The mark of a bot whose machine is off: a dashed ring, as the window draws it. */
@Composable
private fun OffRing(modifier: Modifier) {
    val palette = LocalPalette.current
    Box(modifier.size(18.dp).semantics { contentDescription = "Off" }, contentAlignment = Alignment.Center) {
        Canvas(Modifier.size(8.dp)) {
            drawCircle(
                palette.faint,
                style = Stroke(1.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(2.dp.toPx(), 1.5.dp.toPx()))),
            )
        }
    }
}

@Composable
private fun ProjectHeader(line: Line.ProjectHeader, modifier: Modifier, onToggle: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    Row(
        modifier
            .fillMaxWidth()
            .background(pressFill(source))
            .testTag(line.key)
            .semantics { stateDescription = if (line.open) "Unfolded" else "Folded" }
            .clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onToggle)
            .padding(start = 20.dp, end = Space.Lg, top = 7.dp, bottom = 7.dp),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Chevron(line.open)
        Folder()
        Label(line.project, style = Type.Label.copy(fontWeight = FontWeight.Medium), color = palette.mute)
        Label("${line.count}", modifier = Modifier.weight(1f), style = Type.Small, color = palette.faint)
        // Folded, the project shows the most urgent of what it hides; open, its rows say it.
        AnimatedVisibility(
            !line.open && line.hidden != Mark.Rest,
            enter = fadeIn(Motion.spec(Motion.HOVER)),
            exit = fadeOut(Motion.spec(Motion.HOVER)),
        ) {
            MarkView(line.hidden, said = line.hidden.said, tag = "${line.key}:mark", ago = "")
        }
    }
}

/**
 * A project's Routines group: what its routines hold, said once. Its runs live in the window's
 * Routines tab, which the phone has not: the row reads, it opens nothing. It unfolds, folds away
 * and slides as every line of the list.
 */
@Composable
private fun RoutinesGroup(line: Line.Routines, modifier: Modifier) {
    val palette = LocalPalette.current
    Row(
        modifier
            .fillMaxWidth()
            .testTag(line.key)
            .semantics(mergeDescendants = true) {}
            .padding(start = 36.dp, end = Space.Lg, top = 7.dp, bottom = 7.dp),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Label(line.said, style = Type.Small, color = palette.mute)
    }
}

/** "Documents of closed sessions" and how many: a tap folds and unfolds them. */
@Composable
private fun DocumentsHeader(line: Line.Documents, modifier: Modifier, onToggle: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    Row(
        modifier
            .fillMaxWidth()
            .background(pressFill(source))
            .testTag(line.key)
            .semantics { stateDescription = if (line.open) "Unfolded" else "Folded" }
            .clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onToggle)
            .padding(start = 36.dp, end = Space.Lg, top = 7.dp, bottom = 7.dp),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Chevron(line.open)
        Label(CLOSED_DOCUMENTS, Modifier.weight(1f, fill = false), style = Type.Label, color = palette.mute)
        Label("${line.count}", style = Type.Small, color = palette.faint)
    }
}

/**
 * "Ended", pinned at the bottom of the tab: folded, it says how many; unfolded, its rows rise above
 * it, each saying its project and its machine, and it says once of each machine that is not online
 * that its ended sessions are not listed.
 */
@Composable
private fun EndedGroup(tree: Tree, folds: Folds, open: Boolean, view: PhoneView, zone: ZoneId, now: Long, onOpen: (String, String) -> Unit, onToggle: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val turn by animateFloatAsState(if (open) 90f else -90f, Motion.spec(Motion.PANEL), label = "ended chevron")
    Column(
        Modifier
            .fillMaxWidth()
            .drawBehind { drawLine(palette.line, Offset(0f, 0f), Offset(size.width, 0f), 1.dp.toPx()) }
            .background(palette.side),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .background(pressFill(source))
                .testTag("ended")
                .semantics { stateDescription = if (open) "Unfolded" else "Folded" }
                .clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onToggle)
                .padding(horizontal = Space.Lg, vertical = Space.Md),
            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Label("Ended", style = Type.Label.copy(fontWeight = FontWeight.SemiBold), color = palette.mute)
            Label("${tree.endedCount}", modifier = Modifier.weight(1f), style = Type.Label, color = palette.faint)
            Box(Modifier.rotate(turn - 90f)) { Chevron(true) }
        }
        AnimatedVisibility(
            open,
            enter = fadeIn(Motion.spec(Motion.PANEL)) + expandVertically(Motion.spec(Motion.PANEL)),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
        ) {
            LazyColumn(Modifier.fillMaxWidth().heightIn(max = 320.dp)) {
                items(tree.ended, key = { it.key }) { line ->
                    val move = Modifier.animateItem(
                        fadeInSpec = Motion.spec(Motion.ENTER),
                        placementSpec = Motion.spec(Motion.PANEL),
                        fadeOutSpec = Motion.spec(Motion.HOVER),
                    )
                    when (line) {
                        is Line.EndedProject -> Row(
                            move.fillMaxWidth().testTag(line.key).semantics(mergeDescendants = true) {}
                                .padding(start = 20.dp, end = Space.Lg, top = 7.dp, bottom = 3.dp),
                            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Folder()
                            Label(line.project, style = Type.Label.copy(fontWeight = FontWeight.Medium), color = palette.mute)
                        }
                        is Line.Session -> SessionLine(
                            line,
                            view,
                            zone,
                            now,
                            onOpen,
                            onFold = { folds.toggle(Folds.lead(line.session), default = false) },
                            modifier = move,
                        )
                        is Line.Unlisted -> Row(
                            move.fillMaxWidth().testTag(line.key).padding(horizontal = Space.Lg, vertical = Space.Sm),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            MachineIcon(line.member, offline = true)
                            Label(line.said, style = Type.Small, color = palette.faint)
                        }
                        else -> {}
                    }
                }
            }
        }
    }
}

@Composable
private fun SessionLine(
    line: Line.Session,
    view: PhoneView,
    zone: ZoneId,
    now: Long,
    onOpen: (String, String) -> Unit,
    onFold: () -> Unit,
    modifier: Modifier,
    /** What each row says of its wait at a usage limit, by [limitId]. */
    limited: Map<String, LimitRow> = emptyMap(),
) {
    val palette = LocalPalette.current
    val session = line.session
    val source = remember { MutableInteractionSource() }
    val ink by animateFloatAsState(if (line.offline) 0.45f else 1f, Motion.spec(Motion.PANEL), label = "row greyed")
    val pilot = line.leads.isNotEmpty()
    // A folded pilot shows the most urgent of its own state and its led sessions'.
    val mark = if (pilot && !line.open) strongest(listOf(session.mark()) + line.leads.map { it.mark() }) else session.mark()
    // The row says what the session is about, as the window's (#1450); a title the user gave
    // keeps the first line, and so does a pilot that leads a live session, whose second line sums
    // them up. A led session is a line of its pilot's Agents in the window: its own title alone.
    val ownTitle = line.led || view.leads(session)
    val said = session.aboutLine(leads = ownTitle)
    val first = FirstLine(said?.line ?: session.title.ifEmpty { "Untitled session" }, said?.free == true)
    // The key never goes on the first line, where it would push the words (#1513): it is the
    // mono word of the second line, as the window's; a row that keeps its own title has none.
    val key = session.subject?.key.orEmpty().takeUnless { ownTitle }.orEmpty()
    val id = "${session.machine}:${session.agent}"
    val connector = palette.line2
    val indent: Dp = if (line.led) 40.dp else 0.dp
    Box(
        modifier
            .fillMaxWidth()
            .drawBehind {
                if (!line.led) return@drawBehind
                // The line from the pilot down to each row it leads, as the window draws it.
                val x = 24.dp.toPx()
                val mid = size.height / 2
                val width = 1.5.dp.toPx()
                drawLine(connector, Offset(x, 0f), Offset(x, if (line.lastLed) mid else size.height), width)
                drawLine(connector, Offset(x, mid), Offset(x + 10.dp.toPx(), mid), width)
            },
    ) {
        Column(
            Modifier
                .padding(start = indent)
                .fillMaxWidth()
                .alpha(ink)
                .background(pressFill(source, enabled = !line.offline))
                .testTag(line.key)
                .semantics { if (line.offline) stateDescription = "Machine offline" }
                .clickable(
                    interactionSource = source,
                    indication = null,
                    enabled = !line.offline,
                    role = Role.Button,
                    onClick = { onOpen(session.machine, session.agent) },
                )
                .padding(start = if (line.led) 0.dp else Space.Lg, end = Space.Lg, top = 7.dp, bottom = 7.dp),
            verticalArrangement = Arrangement.spacedBy(1.dp),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                // The machine is a mark on the row, not a group of the list (#1249, #1522).
                val on = line.known?.let { stateLine(it, zone).lowercase() } ?: "not known"
                MachineMark(
                    line.member,
                    badgeOf(line.known?.state),
                    Modifier.testTag("on:$id"),
                    size = 22.dp,
                    said = "${session.machine}, $on",
                )
                Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
                    // The line that changes fades to the new one, its ink with it.
                    Crossfade(first, Modifier.weight(1f, fill = false), animationSpec = Motion.spec(Motion.HOVER), label = "row words") {
                        BasicText(
                            it.words,
                            Modifier.testTag("about:$id"),
                            style = Type.Body.copy(
                                color = if (it.faint) palette.faint else palette.text,
                                fontWeight = FontWeight.Medium,
                                fontSize = 14.sp,
                            ),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    // A pinned session's pin follows its words: it unfolds and fades in, folds away
                    // and fades out, its gap with it.
                    AnimatedVisibility(
                        session.pinned,
                        enter = fadeIn(Motion.spec(Motion.PANEL)) + expandHorizontally(Motion.spec(Motion.PANEL)),
                        exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkHorizontally(Motion.spec(Motion.PANEL)),
                    ) {
                        Glyph(
                            Icons.Pin,
                            palette.faint,
                            Modifier
                                .padding(start = Space.Sm)
                                .testTag("pinned:$id")
                                .semantics { contentDescription = PINNED },
                            size = 14.dp,
                        )
                    }
                }
                Crossfade(mark, animationSpec = Motion.spec(Motion.HOVER), label = "row mark") { shown ->
                    MarkView(shown, said = said(shown, view, session, line.leads, limited), tag = "mark:${session.machine}:${session.agent}", ago = ago(session.last, now))
                }
                if (pilot) FoldButton(session, line.open, onFold)
            }
            // The second line: the key of what it is about, then the launcher's count, or, for
            // any blocked row, pilot or not, whom it waits on, as the window's, or until when at its
            // usage limit, while no line says it for several. It unfolds when a first of them comes.
            val until = limited[id]?.said?.takeIf { it.isNotEmpty() && session.mark() == Mark.Limited }
            val waits = until?.let { Wait(it, limit = true) } ?: session.blocked?.takeIf { session.mark() != Mark.Limited }?.line()?.let { Wait(it, limit = false) }
            var shownWaits by remember { mutableStateOf(waits ?: Wait("", limit = false)) }
            if (waits != null) shownWaits = waits
            AnimatedVisibility(
                key.isNotEmpty() || pilot || waits != null,
                enter = fadeIn(Motion.spec(Motion.PANEL)) + expandVertically(Motion.spec(Motion.PANEL)),
                exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    KeyOnSecondLine(key, tag = "key:$id")
                    // The count gives way to the wait, and comes back when it ends: both fade.
                    AnimatedVisibility(
                        pilot && waits == null,
                        enter = fadeIn(Motion.spec(Motion.HOVER)),
                        exit = fadeOut(Motion.spec(Motion.HOVER)),
                    ) {
                        BasicText(leadsLine(line.leads, palette.faint, palette.wait), style = Type.Small, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    // Whom it waits on, in the `away` ink; the words fade as they change.
                    AnimatedVisibility(
                        waits != null,
                        Modifier.weight(1f, fill = false),
                        enter = fadeIn(Motion.spec(Motion.HOVER)),
                        exit = fadeOut(Motion.spec(Motion.HOVER)),
                    ) {
                        Crossfade(shownWaits, animationSpec = Motion.spec(Motion.HOVER), label = "row wait") {
                            BasicText(
                                it.words,
                                Modifier.testTag("waits:$id"),
                                style = Type.Small.copy(color = if (it.limit) palette.faint else palette.away),
                                // When it goes on is what the row is read for: never cut.
                                maxLines = if (it.limit) Int.MAX_VALUE else 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            }
        }
    }
}

/** What a row waits for, on its second line: whom, or a usage [limit]'s reset. */
private data class Wait(val words: String, val limit: Boolean)

/** A row's first words, [faint] when they say that the session holds nothing. */
private data class FirstLine(val words: String, val faint: Boolean)

/** How a key comes, goes and gives way to another: it fades, and its room widens or closes. */
@Composable
private fun KeyMotion(key: String, content: @Composable (String) -> Unit) {
    AnimatedContent(
        key,
        transitionSpec = {
            (fadeIn(Motion.spec(Motion.HOVER)) togetherWith fadeOut(Motion.spec(Motion.HOVER)))
                .using(SizeTransform { _, _ -> Motion.spec(Motion.PANEL) })
        },
        label = "row key",
    ) { if (it.isNotEmpty()) content(it) }
}

/** The key of what a session is about, a mono word before what else its second line says. */
@Composable
private fun KeyOnSecondLine(key: String, tag: String) = KeyMotion(key) {
    Label(
        it,
        Modifier.padding(end = Space.Sm).testTag(tag),
        style = Type.Small.copy(fontFamily = FontFamily.Monospace),
        color = LocalPalette.current.faint,
    )
}

/** What a pilot's row says of the sessions it leads: `leads 3 · 1 waiting`, the waiting ones in the colour of what needs the user. */
private fun leadsLine(leads: List<SessionRow>, faint: androidx.compose.ui.graphics.Color, wait: androidx.compose.ui.graphics.Color) =
    buildAnnotatedString {
        withStyle(SpanStyle(color = faint)) { append("leads ${leads.size}") }
        val waiting = leads.count { it.mark() == Mark.Needs }
        if (waiting > 0) {
            withStyle(SpanStyle(color = faint)) { append(" · ") }
            withStyle(SpanStyle(color = wait, fontWeight = FontWeight.Medium)) { append("$waiting waiting") }
        }
    }

private fun said(mark: Mark, view: PhoneView, session: SessionRow, leads: List<SessionRow>, limited: Map<String, LimitRow>): String =
    when (mark) {
        Mark.Limited -> (listOf(session) + leads).firstNotNullOfOrNull { limited[limitId(it.machine, it.agent)] }?.whole ?: mark.said
        // A folded pilot speaks for the led session that waits.
        Mark.Blocked -> (session.blocked ?: leads.firstNotNullOfOrNull { it.blocked })
            ?.let { "Blocked by ${it.who()}: ${it.why}" } ?: mark.said
        Mark.Needs -> when {
            view.requests.any { it.machine == session.machine && it.agent == session.agent } -> "Needs you: a permission"
            view.asks.any { it.machine == session.machine && it.agent == session.agent } -> "Needs you: a question"
            else -> "Needs you"
        }
        else -> mark.said
    }

/** The mark of a state: a spinner for a session that works, a pulsing dot for one that needs the user, the time of the last exchange at rest. */
@Composable
private fun MarkView(mark: Mark, said: String, tag: String, ago: String) {
    val palette = LocalPalette.current
    val described = Modifier.testTag(tag).semantics { contentDescription = said }
    when (mark) {
        Mark.Running -> {
            val turn by rememberInfiniteTransition(label = "spinner").animateFloat(
                0f,
                360f,
                infiniteRepeatable(tween(900, easing = LinearEasing)),
                label = "spinner turn",
            )
            Box(described.size(18.dp), contentAlignment = Alignment.Center) {
                Canvas(Modifier.size(12.dp).rotate(turn)) {
                    drawArc(palette.run, 0f, 270f, false, style = Stroke(2.dp.toPx(), cap = StrokeCap.Round))
                }
            }
        }
        Mark.Needs -> {
            val pulse by rememberInfiniteTransition(label = "pulse").animateFloat(
                1f,
                0.7f,
                infiniteRepeatable(tween(800, easing = Motion.EaseOut), RepeatMode.Reverse),
                label = "pulse size",
            )
            Box(described.size(18.dp), contentAlignment = Alignment.Center) {
                Box(Modifier.size(9.dp).scale(pulse).alpha(0.55f + 0.45f * (pulse - 0.7f) / 0.3f).background(palette.wait, CircleShape))
            }
        }
        // A person's silhouette (Lucide's `user-round`, as the window's mark), in the `away` ink.
        Mark.Blocked -> Box(described.size(18.dp), contentAlignment = Alignment.Center) {
            Person(palette.away, Modifier.size(14.dp))
        }
        Mark.Limited -> Box(described.size(18.dp), contentAlignment = Alignment.Center) {
            Glyph(Icons.Clock, palette.pend, size = 14.dp)
        }
        Mark.Ended -> Box(described.size(18.dp), contentAlignment = Alignment.Center) {
            Canvas(Modifier.size(9.dp)) { drawCircle(palette.faint, style = Stroke(1.5.dp.toPx())) }
        }
        Mark.Rest -> Box(described, contentAlignment = Alignment.Center) {
            Label(ago, style = Type.Small.copy(fontFamily = FontFamily.Default), color = palette.faint)
        }
    }
}

/** The button that folds or unfolds the sessions a pilot leads: its chevron turns over [Motion.PANEL]. */
@Composable
private fun FoldButton(session: SessionRow, open: Boolean, onFold: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Box(
        Modifier
            .size(28.dp)
            .background(pressFill(source), CircleShape)
            .testTag("fold:${session.machine}:${session.agent}")
            .semantics {
                contentDescription = if (open) "Hide the sessions it leads" else "Show the sessions it leads"
            }
            .clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onFold),
        contentAlignment = Alignment.Center,
    ) {
        Chevron(open)
    }
}

@Composable
private fun Chevron(open: Boolean) {
    val palette = LocalPalette.current
    val turn by animateFloatAsState(if (open) 90f else 0f, Motion.spec(Motion.PANEL), label = "chevron")
    Canvas(Modifier.size(13.dp).rotate(turn)) {
        val s = size.width / 24f
        val path = Path().apply {
            moveTo(9 * s, 6 * s)
            lineTo(15 * s, 12 * s)
            lineTo(9 * s, 18 * s)
        }
        drawPath(path, palette.faint, style = Stroke(1.8.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
    }
}

@Composable
private fun Folder() {
    val palette = LocalPalette.current
    Canvas(Modifier.size(13.dp)) {
        val s = size.width / 24f
        val path = Path().apply {
            moveTo(3 * s, 7 * s)
            quadraticTo(3 * s, 5 * s, 5 * s, 5 * s)
            lineTo(9 * s, 5 * s)
            lineTo(11 * s, 7 * s)
            lineTo(19 * s, 7 * s)
            quadraticTo(21 * s, 7 * s, 21 * s, 9 * s)
            lineTo(21 * s, 17 * s)
            quadraticTo(21 * s, 19 * s, 19 * s, 19 * s)
            lineTo(5 * s, 19 * s)
            quadraticTo(3 * s, 19 * s, 3 * s, 17 * s)
            close()
        }
        drawPath(path, palette.mute, style = Stroke(1.8.dp.toPx(), join = StrokeJoin.Round))
    }
}

/** A person's silhouette, the mark of a wait on someone else (Lucide's `user-round`). */
@Composable
fun Person(ink: androidx.compose.ui.graphics.Color, modifier: Modifier) {
    Canvas(modifier) {
        val s = size.width / 24f
        val stroke = Stroke(1.8.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round)
        drawCircle(ink, radius = 5 * s, center = Offset(12 * s, 8 * s), style = stroke)
        drawPath(
            Path().apply {
                moveTo(20 * s, 21 * s)
                arcTo(androidx.compose.ui.geometry.Rect(4 * s, 13 * s, 20 * s, 29 * s), 0f, -180f, false)
            },
            ink,
            style = stroke,
        )
    }
}
