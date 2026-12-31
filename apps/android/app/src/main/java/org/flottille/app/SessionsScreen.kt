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
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.time.ZoneId
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Height
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Mono
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.Bot
import org.flottille.core.FlottilleCore
import org.flottille.core.LimitRow
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Member
import org.flottille.core.PhoneView
import org.flottille.core.SessionRow

/** A session's mark: the state is the row's mark, so a row never moves when it changes. */
internal enum class Mark(val said: String) { Needs("Needs you"), Running("Running"), Limited("Waits for its usage limit"), Blocked("Blocked"), Rest("Idle"), Ended("Ended") }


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

/** What the list holds under the bots, in the order it is drawn. */
internal sealed interface Line {
    val key: String

    /** The heading of what one folds: how many it holds, and folded, the most urgent of what it hides. */
    data class Heading(val title: String, val count: Int, val open: Boolean, val hidden: Mark, val fold: String, val openAtFirst: Boolean) : Line {
        override val key get() = fold
    }

    /** What waits on the page [of] a caller that no machine lists. */
    data class Unlisted(val of: SessionKey, val member: Member?) : Line {
        override val key get() = "unlisted:${of.machine}:${of.agent}"
    }

    /**
     * What a project's routines hold, under the sessions, while they run or have a result not opened
     * (#1893), in the window's words.
     */
    data class Routines(val project: String, val said: String) : Line {
        override val key get() = "routines:$project"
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
        /** Its project, on its second line; empty where a heading says it. */
        val project: String = "",
    ) : Line {
        override val key get() = "session:${session.machine}:${session.agent}"
    }

    /** What "Ended" says once of a machine whose ended sessions it cannot list. */
    data class EndedElsewhere(val machine: String, val member: Member?, val said: String) : Line {
        override val key get() = "ended-elsewhere:$machine"
    }
}

/**
 * What the first page has folded, kept on the phone as the window keeps its list's: the user's sessions,
 * each launcher, the "Ended" group. A node that was never folded or unfolded keeps its default: the
 * sessions open, a launcher and "Ended" folded. The sections of the bots' rails are kept so under a [name] of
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
        fun lead(session: SessionRow) = "lead:${session.machine}:${session.agent}"

        const val ENDED = "ended"

        const val OWN = "own"
    }
}

/** The sessions' rows, each carrying its machine's mark. */
private class Places(view: PhoneView) {
    val machines = view.machines.associateBy { it.name }
    val members = view.members.associateBy { it.name }

    fun row(session: SessionRow, leads: List<SessionRow> = emptyList(), open: Boolean = false, led: Boolean = false, lastLed: Boolean = false, project: String = "") =
        Line.Session(
            session,
            offline = machines[session.machine]?.state != MachineState.Online,
            known = machines[session.machine],
            member = members[session.machine],
            leads = leads,
            open = open,
            led = led,
            lastLed = lastLed,
            project = project,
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
private fun lay(roots: List<SessionRow>, launches: Launches, places: Places, folds: Folds, project: (SessionRow) -> String = { "" }): List<Line.Session> {
    val out = mutableListOf<Line.Session>()
    for (root in roots) {
        val leads = launches.leads(root)
        val open = leads.isNotEmpty() && folds.isOpen(Folds.lead(root), default = false)
        out += places.row(root, leads, open, project = project(root))
        if (open) leads.forEachIndexed { i, led -> out += places.row(led, led = true, lastLed = i == leads.lastIndex) }
    }
    return out
}

/** Newest first by [time]; a tie by the machine and the id, which never change: what lists them never moves them. */
private fun newest(time: (SessionRow) -> Long) =
    compareByDescending(time).thenBy<SessionRow> { it.machine }.thenBy { it.agent }

/**
 * The lines under the bots: what waits of a caller no machine lists, then the user's sessions, of every
 * project and machine in one list, newest first: what a session reports never moves its row (#1694). A
 * bot's sessions are on its page. The ended ones are folded at the foot, by project.
 */
internal fun homeLines(view: PhoneView, folds: Folds, zone: ZoneId): List<Line> {
    val places = Places(view)
    val own = view.projects.sortedBy { it.name }.map { it.copy(sessions = it.sessions.filter { row -> row.bot.isEmpty() }) }
    val launches = Launches(own.flatMap { it.sessions })
    val named = own.flatMap { project -> project.sessions.map { (it.machine to it.agent) to project.name } }.toMap()
    fun hidden(rows: List<SessionRow>) = strongest((rows + rows.flatMap(launches::leads)).map { it.mark() })
    return buildList {
        view.unlistedPages().forEach { add(Line.Unlisted(it, places.members[it.machine])) }
        val live = own.flatMap { it.sessions }.filter { !it.ended() && launches.isRow(it) }.sortedWith(newest { it.created })
        val routines = own.filter { it.routines.isNotEmpty() }
        if (live.isNotEmpty() || routines.isNotEmpty()) {
            val open = folds.isOpen(Folds.OWN, default = true)
            add(Line.Heading("Your sessions", live.size, open, hidden(live), Folds.OWN, openAtFirst = true))
            if (open) {
                addAll(lay(live, launches, places, folds) { named.getValue(it.machine to it.agent) })
                routines.forEach { add(Line.Routines(it.name, it.routines)) }
            }
        }
        val ended = own.map { project -> project.name to project.sessions.filter { it.ended() && launches.isRow(it) }.sortedWith(newest { it.last }) }
            .filter { it.second.isNotEmpty() }
        if (ended.isEmpty()) return@buildList
        val open = folds.isOpen(Folds.ENDED, default = false)
        val rows = ended.flatMap { it.second }
        // A live session is there under a launcher that ended: what waits of it is said on the heading.
        add(Line.Heading("Ended", rows.size, open, hidden(rows).takeIf { it == Mark.Needs } ?: Mark.Rest, Folds.ENDED, openAtFirst = false))
        if (!open) return@buildList
        ended.forEach { (project, sessions) ->
            add(Line.EndedProject(project))
            addAll(lay(sessions, launches, places, folds))
        }
        // A machine that is not online cannot list its ended sessions: said once.
        view.machines.filter { it.state != MachineState.Online }.forEach {
            val why = if (it.state == MachineState.Offline) "is ${stateLine(it, zone).lowercase()}" else "needs an update"
            add(Line.EndedElsewhere(it.name, places.members[it.name], "${it.name} $why: its ended sessions are not listed"))
        }
    }
}

/** A line of the first page, whichever it is; [waiting] are the pages something waits on. */
@Composable
internal fun HomeLine(
    app: App,
    line: Line,
    folds: Folds,
    now: Long,
    limited: Map<String, LimitRow>,
    waiting: Set<SessionKey>,
    onOpen: (String, String) -> Unit,
    modifier: Modifier,
) {
    val palette = LocalPalette.current
    when (line) {
        is Line.Heading -> Heading(line, modifier) { folds.toggle(line.fold, line.openAtFirst) }
        is Line.Unlisted -> UnlistedLine(line, modifier) { onOpen(line.of.machine, line.of.agent) }
        is Line.Session -> SessionLine(
            line, app.view, app.zone, now, onOpen,
            onFold = { folds.toggle(Folds.lead(line.session), default = false) },
            modifier = modifier,
            limited = limited,
            waits = SessionKey(line.session.machine, line.session.agent) in waiting,
        )
        is Line.Routines -> RoutinesLine(line, modifier)
        is Line.EndedProject -> Row(
            modifier.fillMaxWidth().testTag(line.key).semantics(mergeDescendants = true) {}
                .padding(start = Space.Xl, end = Space.Lg, top = Space.Sm, bottom = Space.Xs),
            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ProjectMark(line.project, 18.dp)
            Label(line.project, style = Type.Label.copy(fontWeight = FontWeight.Medium), color = palette.mute)
        }
        is Line.EndedElsewhere -> Row(
            modifier.fillMaxWidth().testTag(line.key).padding(horizontal = Space.Lg, vertical = Space.Sm),
            horizontalArrangement = Arrangement.spacedBy(Space.Tight),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            MachineIcon(line.member, offline = true)
            Label(line.said, style = Type.Small, color = palette.faint)
        }
    }
}

/** What waits, asked by a session that no machine of the user's lists: nothing else of the page has it. */
@Composable
private fun UnlistedLine(line: Line.Unlisted, modifier: Modifier, onOpen: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Row(
        modifier
            .fillMaxWidth()
            .background(pressFill(source))
            .testTag(line.key)
            .semantics(mergeDescendants = true) {}
            .clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onOpen)
            .heightIn(min = Height.Line)
            .padding(horizontal = Space.Lg, vertical = Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        MachineIcon(line.member, offline = false)
        Label("A session of ${line.of.machine}", Modifier.weight(1f))
        MarkView(Mark.Needs, said = Mark.Needs.said, tag = "${line.key}:mark", ago = "")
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

/** A heading: its name, its count and its chevron, and folded, the most urgent of what it hides. */
@Composable
private fun Heading(line: Line.Heading, modifier: Modifier, onToggle: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    Row(
        modifier
            .fillMaxWidth()
            .background(pressFill(source))
            .testTag(line.key)
            .semantics(mergeDescendants = true) { stateDescription = if (line.open) "Unfolded" else "Folded" }
            .clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onToggle)
            .heightIn(min = Height.Target)
            .padding(start = Space.Xl, end = Space.Lg, top = Space.Sm, bottom = Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Label(line.title, style = Type.Label.copy(fontWeight = FontWeight.Medium), color = palette.mute)
        Label("${line.count}", style = Type.Label, color = palette.faint)
        Chevron(line.open)
        Box(Modifier.weight(1f))
        AnimatedVisibility(!line.open && line.hidden != Mark.Rest, enter = fadeIn(Motion.spec(Motion.HOVER)), exit = fadeOut(Motion.spec(Motion.HOVER))) {
            MarkView(line.hidden, said = line.hidden.said, tag = "${line.key}:mark", ago = "")
        }
    }
}

/** The seat of a bot's face on its line, and the face, past its seat so that its moves have room. */
private val SEAT = 56.dp
private val FACE = 66.dp

/**
 * A bot's line: its face, its name, the machine it runs on and when it last spoke; under them its last
 * words, in the text's ink until they are seen, and one mark (#2112): the dot while something waits for
 * the user, the dashed ring while its machine is off. While it waits at its usage limit, until when
 * takes the place of its words. Its state is its face's to say, and a screen reader's by the line's description. A bot
 * whose machine is off is paler and still opens.
 */
@Composable
internal fun BotRow(
    app: App,
    bot: Bot,
    now: Long,
    /** What it says of its wait at a usage limit, while it waits. */
    limit: LimitRow?,
    waits: Boolean,
    modifier: Modifier,
    onOpen: () -> Unit,
) {
    val palette = LocalPalette.current
    val view = app.view
    val known = view.machines.firstOrNull { it.name == bot.machine }
    val source = remember { MutableInteractionSource() }
    val needs = waits || bot.waiting > 0
    val unread = bot.unreadSince != null
    val sessions = view.projects.flatMap { it.sessions }.count { it.bot == bot.bot && it.botMachine == bot.machine && !it.ended() }
    val words = limit?.said.orEmpty().ifEmpty { bot.lastSaid }.ifEmpty { if (sessions == 0) "" else if (sessions == 1) "1 session" else "$sessions sessions" }
    val ink by animateColorAsState(if (bot.state == "offline") palette.faint else palette.text, Motion.spec(Motion.PANEL), label = "bot ink")
    val under by animateColorAsState(if (needs || unread) palette.text else palette.mute, Motion.spec(Motion.PANEL), label = "bot words ink")
    val said = buildString {
        append(botStateSaid(bot.state))
        if (needs) append(" · waits for you")
        if (unread) append(" · not seen")
        if (limit != null) append(" · ${limit.whole}")
    }
    Row(
        modifier
            .fillMaxWidth()
            .background(pressFill(source))
            .testTag("bot:${bot.machine}:${bot.bot}")
            .semantics(mergeDescendants = true) { stateDescription = said }
            .clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onOpen)
            .heightIn(min = 80.dp)
            .padding(start = Space.Xl, end = Space.Lg, top = Space.Sm, bottom = Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(Space.Roomy),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(SEAT), contentAlignment = Alignment.Center) {
            val side = if (bot.face != null) FACE else SEAT
            BotAvatar(app.phone, bot, side, Modifier.requiredSize(side))
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.Hair)) {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                    BasicText(bot.name, Modifier.weight(1f, fill = false), style = Type.Name.copy(color = ink), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    // The machine it runs on, the mark a session's row has (#2101): every machine is
                    // another to the phone, which runs nothing.
                    val on = known?.let { stateLine(it, app.zone).lowercase() } ?: "not known"
                    MachineMark(
                        view.members.firstOrNull { it.name == bot.machine },
                        badgeOf(known?.state),
                        Modifier.testTag("bot-machine:${bot.bot}"),
                        size = 18.dp,
                        said = "${bot.machine}, $on",
                    )
                }
                if (bot.lastAt > 0) {
                    val twelve = twelveHours()
                    Label(
                        remember(bot.lastAt, now, twelve) { FlottilleCore.timeBrief(bot.lastAt, now, app.zone, twelve) },
                        Modifier.testTag("bot-at:${bot.bot}"),
                        style = Type.Label,
                        color = palette.faint,
                    )
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                Crossfade(words, Modifier.weight(1f), animationSpec = Motion.spec(Motion.HOVER), label = "bot words") {
                    BasicText(
                        it,
                        Modifier.testTag(if (limit?.said.isNullOrEmpty()) "bot-words:${bot.bot}" else "bot-waits:${bot.bot}"),
                        style = Type.Label.copy(color = under),
                        // When it goes on is what the line is read for: never cut.
                        maxLines = if (limit?.said.isNullOrEmpty()) 1 else Int.MAX_VALUE,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Crossfade(botMark(bot, needs), animationSpec = Motion.spec(Motion.HOVER), label = "bot mark") {
                    when (it) {
                        BotMark.Off -> OffRing(Modifier.testTag("bot-off:${bot.bot}"))
                        BotMark.Needs -> MarkView(Mark.Needs, said = Mark.Needs.said, tag = "bot-mark:${bot.bot}", ago = "")
                        BotMark.Running -> MarkView(Mark.Running, said = Mark.Running.said, tag = "bot-mark:${bot.bot}", ago = "")
                        BotMark.Limited -> MarkView(Mark.Limited, said = Mark.Limited.said, tag = "bot-mark:${bot.bot}", ago = "")
                        // Orange is for what waits: a message not seen is a dot in the text's ink.
                        BotMark.Unread -> Box(Modifier.testTag("bot-unread:${bot.bot}").size(18.dp).semantics { contentDescription = "Not seen" }, contentAlignment = Alignment.Center) {
                            Box(Modifier.size(9.dp).background(palette.text, CircleShape))
                        }
                        BotMark.None -> Unit
                    }
                }
            }
        }
    }
}

/** The one mark a bot's row ends with, as the window's: a face says working and at rest itself. */
private enum class BotMark { Off, Needs, Running, Limited, Unread, None }

private fun botMark(bot: Bot, needs: Boolean): BotMark =
    when {
        // What waits is seen whatever its machine is.
        needs -> BotMark.Needs
        bot.state == "offline" -> BotMark.Off
        bot.state == "working" && bot.face == null -> BotMark.Running
        bot.state != "working" && bot.limit != null && bot.face == null -> BotMark.Limited
        bot.unreadSince != null -> BotMark.Unread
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

/**
 * What a project's routines hold, under its name, said once. Its runs live in the window's
 * Routines tab, which the phone has not: the row reads, it opens nothing. It unfolds, folds away
 * and slides as every line of the list.
 */
@Composable
private fun RoutinesLine(line: Line.Routines, modifier: Modifier) {
    val palette = LocalPalette.current
    Row(
        modifier
            .fillMaxWidth()
            .testTag(line.key)
            .semantics(mergeDescendants = true) {}
            .padding(start = Space.Xl, end = Space.Lg, top = Space.Sm, bottom = Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        ProjectMark(line.project, 18.dp)
        Label(line.project, style = Type.Label, color = palette.mute)
        Label(line.said, style = Type.Small, color = palette.mute)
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
    /** Something waits on its page: it opens then even while its machine is off. */
    waits: Boolean = false,
) {
    val palette = LocalPalette.current
    val session = line.session
    val source = remember { MutableInteractionSource() }
    val ink by animateFloatAsState(if (line.offline) 0.45f else 1f, Motion.spec(Motion.PANEL), label = "row greyed")
    val pilot = line.leads.isNotEmpty()
    val needs = waits || session.waiting
    val opens = !line.offline || needs
    val own = if (waits && !session.ended()) Mark.Needs else session.mark()
    // A folded pilot shows the most urgent of its own state and its led sessions'.
    val mark = if (pilot && !line.open) strongest(listOf(own) + line.leads.map { it.mark() }) else own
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
                .background(pressFill(source, enabled = opens))
                .testTag(line.key)
                .semantics { if (line.offline) stateDescription = "Machine offline" }
                .clickable(
                    interactionSource = source,
                    indication = null,
                    enabled = opens,
                    role = Role.Button,
                    onClick = { onOpen(session.machine, session.agent) },
                )
                .heightIn(min = Height.Line)
                .padding(start = if (line.led) 0.dp else Space.Lg, end = Space.Lg, top = Space.Xs, bottom = Space.Xs),
            verticalArrangement = Arrangement.spacedBy(1.dp, Alignment.CenterVertically),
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
                            style = Type.Body.copy(color = when { it.faint -> palette.faint; needs -> palette.text; else -> palette.mute }),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    // "Kept open" follows a pinned session's words: it unfolds and fades in, folds away
                    // and fades out, its gap with it.
                    AnimatedVisibility(
                        session.pinned,
                        enter = fadeIn(Motion.spec(Motion.PANEL)) + expandHorizontally(Motion.spec(Motion.PANEL)),
                        exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkHorizontally(Motion.spec(Motion.PANEL)),
                    ) {
                        Label(
                            KEPT_OPEN,
                            Modifier
                                .padding(start = Space.Sm)
                                .testTag("pinned:$id")
                                .semantics { contentDescription = PINNED },
                            style = Type.Small,
                            color = palette.faint,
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
            val wait = until?.let { Wait(it, limit = true) } ?: session.blocked?.takeIf { session.mark() != Mark.Limited }?.line()?.let { Wait(it, limit = false) }
            var shownWaits by remember { mutableStateOf(wait ?: Wait("", limit = false)) }
            if (wait != null) shownWaits = wait
            AnimatedVisibility(
                key.isNotEmpty() || line.project.isNotEmpty() || pilot || wait != null,
                enter = fadeIn(Motion.spec(Motion.PANEL)) + expandVertically(Motion.spec(Motion.PANEL)),
                exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
            ) {
                // Under the words, past the machine's mark.
                Row(Modifier.padding(start = 22.dp + Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                    KeyOnSecondLine(key, tag = "key:$id")
                    if (line.project.isNotEmpty()) {
                        Label(line.project, Modifier.padding(end = Space.Sm).testTag("project-of:$id"), style = Type.Small, color = palette.faint)
                    }
                    // The count gives way to the wait, and comes back when it ends: both fade.
                    AnimatedVisibility(
                        pilot && wait == null,
                        enter = fadeIn(Motion.spec(Motion.HOVER)),
                        exit = fadeOut(Motion.spec(Motion.HOVER)),
                    ) {
                        BasicText(leadsLine(line.leads, palette.faint, palette.waitInk), style = Type.Small, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    // Whom it waits on, in the `away` ink; the words fade as they change.
                    AnimatedVisibility(
                        wait != null,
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
        style = Type.Small.copy(fontFamily = Mono),
        color = LocalPalette.current.faint,
    )
}

private fun childSessions(count: Int) = if (count == 1) "1 child session" else "$count child sessions"

/** What a pilot's row says of the sessions it leads: `3 child sessions · 1 waiting`, the waiting ones in the colour of what needs the user. */
private fun leadsLine(leads: List<SessionRow>, faint: androidx.compose.ui.graphics.Color, wait: androidx.compose.ui.graphics.Color) =
    buildAnnotatedString {
        withStyle(SpanStyle(color = faint)) { append(childSessions(leads.size)) }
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
            Label(ago, style = Type.Small, color = palette.faint)
        }
    }
}

/** The button that folds or unfolds the sessions a pilot leads: its chevron turns over [Motion.PANEL]. */
@Composable
private fun FoldButton(session: SessionRow, open: Boolean, onFold: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Box(
        Modifier
            .size(Height.Target)
            .background(pressFill(source), CircleShape)
            .testTag("fold:${session.machine}:${session.agent}")
            .semantics {
                contentDescription = if (open) "Hide its child sessions" else "Show its child sessions"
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
