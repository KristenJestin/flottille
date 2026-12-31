package org.flottille.app

import android.content.Context
import android.graphics.BitmapFactory
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.rememberTransition
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.Image
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Placeable
import androidx.compose.ui.layout.layoutId
import androidx.compose.ui.platform.LocalContext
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
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch
import org.flottille.app.face.Face
import org.flottille.app.face.LocalInSight
import org.flottille.app.ui.FButton
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Height
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Palette
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.Bot
import org.flottille.core.Entry
import org.flottille.core.FaceLife
import org.flottille.core.FaceLook
import org.flottille.core.FileLink
import org.flottille.core.Phone
import org.flottille.core.PhoneException
import org.flottille.core.SessionRow
import org.flottille.core.Task
import org.flottille.core.TaskSession

/** A bot's state as the window's row says it (`docs/bots.md`, "In the window"). */
internal fun botStateSaid(state: String): String =
    when (state) {
        "working" -> "in a turn"
        "offline" -> "offline"
        else -> "at rest"
    }

/** The colour of a look, `#rrggbb`; none for another look. */
private fun lookColour(colour: String): Color? =
    colour.removePrefix("#").takeIf { it.length == 6 }?.toLongOrNull(16)?.let { Color(0xFF000000 or it) }

/**
 * A bot's avatar: its face when its look is one, else its picture or its colour; a new look
 * cross-fades in over the one leaving. [listening] while a message sent to it waits to be read. Its
 * faces, wherever they are, are one life.
 */
@Composable
internal fun BotAvatar(phone: Phone?, bot: Bot, size: Dp = 22.dp, modifier: Modifier = Modifier, listening: Boolean = false) {
    Crossfade(bot.face != null, modifier, animationSpec = Motion.spec(Motion.PANEL), label = "avatar look") { isFace ->
        if (isFace) {
            // The face leaving keeps its look.
            var look by remember { mutableStateOf(bot.face ?: FaceLook()) }
            bot.face?.let { look = it }
            Face(
                id = "bot-face-${bot.machine}-${bot.bot}",
                look = look,
                expression = FaceLife.expression(bot.expression, listening),
                side = size,
                modifier = Modifier.testTag("bot-face:${bot.bot}"),
                since = bot.unreadSince,
                reaction = bot.reaction,
            )
        } else {
            PlainAvatar(phone, bot, size)
        }
    }
}

/** A bot's avatar that stands still, whatever its bot does: of a list, or of a choice. */
@Composable
internal fun StillAvatar(phone: Phone?, bot: Bot, size: Dp) =
    CompositionLocalProvider(LocalInSight provides false) { BotAvatar(phone, bot, size) }

/**
 * A bot's avatar when its look is no face: its picture, read from its machine, fading in over its
 * colour once it is in; else its colour (a quiet one for an icon look) with its initial. An offline
 * bot's fades back.
 */
@Composable
private fun PlainAvatar(phone: Phone?, bot: Bot, size: Dp, modifier: Modifier = Modifier) {
    val palette = LocalPalette.current
    val fill by animateColorAsState(lookColour(bot.colour) ?: palette.mute, Motion.spec(Motion.PANEL), label = "avatar fill")
    val dim by animateFloatAsState(if (bot.state == "offline") 0.45f else 1f, Motion.spec(Motion.PANEL), label = "avatar dim")
    val picture by produceState<ImageBitmap?>(null, bot.machine, bot.bot, bot.picture) {
        value = if (!bot.picture || phone == null) {
            null
        } else {
            try {
                val bytes = phone.botPicture(bot.machine, bot.bot)
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
            } catch (refused: PhoneException) {
                null
            }
        }
    }
    Box(
        modifier
            .size(size)
            .alpha(dim)
            .clip(CircleShape)
            .background(fill)
            .testTag("bot-avatar:${bot.bot}"),
        contentAlignment = Alignment.Center,
    ) {
        Crossfade(picture, animationSpec = Motion.spec(Motion.ENTER), label = "avatar picture") { shown ->
            if (shown != null) {
                Image(shown, null, Modifier.size(size), contentScale = ContentScale.Crop)
            } else {
                BasicText(
                    bot.name.take(1).uppercase(),
                    style = Type.Small.copy(fontSize = (size.value * 0.5f).sp, fontWeight = FontWeight.SemiBold, color = palette.bg),
                )
            }
        }
    }
}

/** A press fades the fill in over [Motion.HOVER]. */
@Composable
internal fun pressed(source: MutableInteractionSource): Color {
    val palette = LocalPalette.current
    val down by source.collectIsPressedAsState()
    val fill by animateColorAsState(if (down) palette.sel else palette.sel.copy(alpha = 0f), Motion.spec(Motion.HOVER), label = "press fill")
    return fill
}

private fun stateInk(state: String, palette: Palette): Color =
    when (state) {
        "waiting_for_you" -> palette.waitInk
        "done" -> palette.ok
        "dropped" -> palette.faint
        "in_progress" -> palette.text
        else -> palette.mute
    }

/** Whether [Task.said] is whom it waits for: the user, when it waits for them too, comes first. */
private fun waits(task: Task): Boolean = task.waitsFor != null && task.state != "waiting_for_you"

/** An open task's state as the rail says it (the window's `task_rail_state`). */
internal fun railSaid(task: Task): String {
    val days = task.stuckDays
    return when {
        task.state == "waiting_for_you" -> "Waiting for you"
        waits(task) -> task.said
        days != null -> if (days == 1L) "Stuck 1 day" else "Stuck $days days"
        task.state == "in_progress" -> "In progress"
        else -> "To do"
    }
}

/** Where an open task stands in the rail: waiting for the user, waiting for someone else, in progress, to do (the window's groups, `task_rail_group`). */
internal fun railRank(task: Task): Int =
    when {
        task.state == "waiting_for_you" -> 0
        waits(task) -> 1
        task.state == "in_progress" -> 2
        else -> 3
    }

/** Whether a task waits for nobody and does not move: its mark is a dot in the ink of a failure. */
private fun stuck(task: Task): Boolean = task.stuckDays != null && railRank(task) > 1

private fun railInk(task: Task, palette: Palette): Color =
    when {
        stuck(task) -> palette.fail
        railRank(task) == 0 -> palette.waitInk
        railRank(task) == 1 -> palette.away
        railRank(task) == 2 -> palette.text
        else -> palette.faint
    }

/**
 * Whom a task waits for, in the ink of a session's row that does: the names whole, on as many lines
 * as they take, and what for on one line, cut.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WaitsWords(said: String, modifier: Modifier = Modifier) {
    val style = Type.Small.copy(color = LocalPalette.current.away)
    FlowRow(modifier.semantics(mergeDescendants = true) {}, horizontalArrangement = Arrangement.spacedBy(Space.Xs)) {
        BasicText("${said.substringBefore(" · ")} ·", Modifier.testTag("waits-names"), style = style)
        BasicText(said.substringAfter(" · "), Modifier.testTag("waits-why"), style = style, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** What the rail holds, as its button says it (the window's `rail_counts`): `2 tasks · 1 agent`. */
internal fun railCounts(tasks: Int, agents: Int): String {
    fun counted(n: Int, word: String) = "$n $word${if (n == 1) "" else "s"}"
    val said = if (tasks == 0) "No task" else counted(tasks, "task")
    return if (agents == 0) said else "$said · ${counted(agents, "agent")}"
}

/**
 * The bot's agents its rail lists: those it started that still run, here or on another machine;
 * never a session it leads nor what is under one.
 */
internal fun runningAgents(children: List<org.flottille.core.Child>, bot: String): List<org.flottille.core.Child> =
    children.filter { it.parent == bot && !it.led && !it.doing.startsWith("ended") && !it.doing.startsWith("failed") }

/**
 * A bot's rail, the window's, as a sheet from its page's header (`docs/bots.md`, "Its rail"): its
 * open tasks, what waits for the user first, then its agents. Its sections are unfolded at first and
 * all in sight at once, each scrolling inside past its share of the sheet; each task is folded under
 * its line. A section the user folds stays so for that bot. What it listens to is a third, there only
 * while it listens to something.
 */
@Composable
internal fun BotRail(
    tasks: List<Task>,
    children: List<org.flottille.core.Child>,
    bot: String,
    listening: Listening,
    onOpen: (String, String) -> Unit,
    onLink: (String) -> Unit = {},
    onFile: (FileLink) -> Unit = {},
    /** The sessions it leads that no open task has: they are no line of the first page. */
    sessions: List<SessionRow> = emptyList(),
) {
    val palette = LocalPalette.current
    val open = tasks.filter { it.open }.withIndex().sortedWith(compareBy<IndexedValue<Task>>({ railRank(it.value) }, { it.index })).map { it.value }
    val agents = runningAgents(children, bot)
    val sections = listOf(
        RailPart("Tasks", open.size, "rail-tasks") {
            Folding(open.isEmpty()) {
                Label("No open task.", Modifier.padding(horizontal = Space.Sm, vertical = Space.Xs), style = Type.Small, color = palette.faint)
            }
            Column(Modifier.fillMaxWidth().testTag("bot-tasks"), verticalArrangement = Arrangement.spacedBy(Space.Hair)) {
                Unfolding(open, id = { "${it.id}" }) { TaskLine(it, onOpen, onLink, onFile) }
            }
        },
        RailPart("Agents", agents.size, "rail-agents") {
            Folding(agents.isEmpty()) {
                Label("No agent running.", Modifier.padding(horizontal = Space.Sm, vertical = Space.Xs), style = Type.Small, color = palette.faint)
            }
            Unfolding(agents, id = { it.agent }) { AgentLine(it) }
        },
        RailPart("Sessions", sessions.size, "rail-sessions", present = sessions.isNotEmpty()) {
            Unfolding(sessions, id = { "${it.machine}:${it.agent}" }) { row ->
                val doing = if (row.ended()) "ended" else if (row.waiting) "waits for you" else if (row.state == "working") "working" else "at rest"
                SessionOfTask(0, TaskSession(row.machine, row.agent, row.title.ifEmpty { "Untitled session" }, row.state, doing), onOpen, tag = "bot-session")
            }
        },
        RailPart("Listens to", listening.listens.size, "rail-listens", present = listening.listens.isNotEmpty()) { ListenLines(listening) },
    )
    RailSections(sections, bot, Modifier.fillMaxWidth().padding(horizontal = Space.Lg).testTag("bot-rail"))
}

/** A section of the rail: its name, how many it holds and what is under it; it unfolds as it becomes [present], and folds away. */
private class RailPart(val title: String, val count: Int, val tag: String, val present: Boolean = true, val content: @Composable () -> Unit)

/** The folds of the bots' rails, kept on the phone under `<section>:<bot>`. */
private const val RAIL_FOLDS = "rail-sections"

/** The bot [bot] was removed: the folds of its rail go with it. */
internal fun forgetRail(context: Context, bot: String) = Folds(context, RAIL_FOLDS).forget { it.endsWith(":$bot") }

/** The sections one under the other, sharing the height there is; which are folded is kept on the phone, for each bot. */
@Composable
private fun RailSections(sections: List<RailPart>, bot: String, modifier: Modifier) {
    val context = LocalContext.current
    val folds = remember(context) { Folds(context, RAIL_FOLDS) }
    val opens = sections.map { folds.isOpen("${it.tag}:$bot", default = true) }
    val unfolded = sections.mapIndexed { at, part ->
        animateFloatAsState(if (opens[at] && part.present) 1f else 0f, Motion.spec(Motion.PANEL), label = "${part.tag} unfolded")
    }
    Layout(
        content = {
            sections.forEachIndexed { at, part ->
                // Folded, nothing of it is drawn.
                val drawn by remember(unfolded[at]) { derivedStateOf { unfolded[at].value > 0f } }
                Box(Modifier.layoutId(at to false)) {
                    Folding(part.present) {
                        RailHeading(part, opens[at]) { folds.toggle("${part.tag}:$bot", default = true) }
                    }
                }
                if (opens[at] && part.present || drawn) {
                    val scroll = rememberScrollState()
                    Column(
                        Modifier
                            .layoutId(at to true)
                            .testTag("${part.tag}-body")
                            .graphicsLayer { alpha = unfolded[at].value }
                            .edges(scroll, LocalPalette.current.bg)
                            .verticalScroll(scroll),
                    ) { part.content() }
                }
            }
        },
        modifier = modifier,
    ) { measurables, constraints ->
        val width = constraints.maxWidth
        val headings = sections.indices.map { at ->
            measurables.first { it.layoutId == at to false }.measure(Constraints.fixedWidth(width))
        }
        val lists = sections.indices.map { at -> measurables.find { it.layoutId == at to true } }
        // The shortest first: each takes what it measures, up to an even share of what is left, and
        // leaves the rest to the others. What unfolds in a list says the height it has now
        // ([Folding]), so the shares follow it as it goes. A section that folds gives its own as it does.
        val drawn = arrayOfNulls<Placeable>(lists.size)
        var left = (constraints.maxHeight - headings.sumOf { it.height }).coerceAtLeast(0).toFloat()
        var open = unfolded.map { it.value }.sum()
        lists.indices
            .filter { lists[it] != null && unfolded[it].value > 0f }
            .map { it to lists[it]!!.maxIntrinsicHeight(width).toFloat() }
            .sortedBy { it.second }
            .forEach { (at, wanted) ->
                val t = unfolded[at].value
                val share = left / open
                val most = if (t < 1f) minOf(wanted, share) * t else share
                val placed = lists[at]!!.measure(Constraints(width, width, 0, most.toInt()))
                drawn[at] = placed
                left -= placed.height
                open -= t
            }
        layout(width, headings.sumOf { it.height } + drawn.sumOf { it?.height ?: 0 }) {
            var top = 0
            headings.forEachIndexed { at, heading ->
                heading.place(0, top)
                top += heading.height
                drawn[at]?.place(0, top)
                top += drawn[at]?.height ?: 0
            }
        }
    }
}

/** The rows fade into [surface] at an edge that hides some of them, the more so the more it hides. */
private fun Modifier.edges(scroll: ScrollState, surface: Color): Modifier = drawWithContent {
    drawContent()
    val edge = 16.dp.toPx()
    val above = (scroll.value / edge).coerceIn(0f, 1f)
    val below = ((scroll.maxValue - scroll.value) / edge).coerceIn(0f, 1f)
    val clear = surface.copy(alpha = 0f)
    if (above > 0f) {
        drawRect(Brush.verticalGradient(listOf(surface.copy(alpha = above), clear), 0f, edge), size = Size(size.width, edge))
    }
    if (below > 0f) {
        val top = size.height - edge
        drawRect(Brush.verticalGradient(listOf(clear, surface.copy(alpha = below)), top, size.height), Offset(0f, top), Size(size.width, edge))
    }
}

/** The heading of a section: its name, its count, which stays when it is folded, and a chevron; a tap folds or unfolds it. */
@Composable
private fun RailHeading(part: RailPart, unfolded: Boolean, onToggle: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val turn by animateFloatAsState(if (unfolded) 90f else 0f, Motion.spec(Motion.PANEL), label = "section chevron")
    Row(
        Modifier
            .fillMaxWidth()
            .background(pressed(source), RoundedCornerShape(Radius.Line))
            .testTag(part.tag)
            .semantics { stateDescription = if (unfolded) "Unfolded" else "Folded" }
            .clickable(interactionSource = source, indication = null, role = Role.Button) { onToggle() }
            .heightIn(min = Height.Target)
            .padding(horizontal = Space.Sm, vertical = Space.Snug),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.rotate(turn)) { Glyph(Icons.Chevron, palette.faint, size = 12.dp) }
        Label(part.title.uppercase(), style = Type.Small.copy(fontWeight = FontWeight.Medium), color = palette.mute)
        Crossfade(if (part.count == 0) "" else "${part.count}", animationSpec = Motion.spec(Motion.HOVER), label = "section count") {
            Label(it, Modifier.testTag("${part.tag}-count"), style = Type.Small, color = palette.faint)
        }
    }
}

/** An agent of the bot's in its rail: the short name the bot gave it, and what it does. */
@Composable
private fun AgentLine(agent: org.flottille.core.Child) {
    val palette = LocalPalette.current
    Column(Modifier.fillMaxWidth().testTag("rail-agent:${agent.agent}").padding(horizontal = Space.Sm, vertical = Space.Tight)) {
        BasicText(
            agent.title.ifEmpty { agent.agent },
            style = Type.Label.copy(fontWeight = FontWeight.SemiBold, color = palette.text),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        Crossfade(agent.doing, animationSpec = Motion.spec(Motion.HOVER), label = "agent doing") {
            Label(it, style = Type.Small, color = palette.faint)
        }
    }
}

/** [content], unfolding and fading in when it becomes [visible], folding away when it no longer is. */
@Composable
internal fun Folding(visible: Boolean, content: @Composable () -> Unit) {
    val state = remember { MutableTransitionState(visible) }
    state.targetState = visible
    Folding(state, content)
}

/**
 * The same, by its state. `AnimatedVisibility` says its whole height to who asks before measuring it,
 * as the rail's sections do to share theirs: this one says the height it has now.
 */
@Composable
private fun Folding(state: MutableTransitionState<Boolean>, content: @Composable () -> Unit) {
    val shown = rememberTransition(state, label = "fold").animateFloat(
        transitionSpec = { Motion.spec(if (targetState) Motion.ENTER else Motion.PANEL) },
        label = "folded",
    ) { if (it) 1f else 0f }
    if (state.isIdle && !state.currentState) return
    Layout(content, Modifier.clipToBounds().graphicsLayer { alpha = shown.value }) { measurables, constraints ->
        val placed = measurables.map { it.measure(constraints.copy(minHeight = 0)) }
        layout(placed.maxOfOrNull { it.width } ?: 0, ((placed.maxOfOrNull { it.height } ?: 0) * shown.value).toInt()) {
            placed.forEach { it.place(0, 0) }
        }
    }
}

/**
 * Rows that unfold and fade in as they come, and fold away and fade out as they leave, a row leaving
 * drawn as it last was until its fold ends. Those there when it is first drawn are simply there.
 * One that comes goes under the others, or over them when the [newestFirst] is.
 */
@Composable
internal fun <T> Unfolding(items: List<T>, id: (T) -> String, newestFirst: Boolean = false, row: @Composable (T) -> Unit) {
    val ids = items.map(id).toSet()
    val first = remember { ids }
    // What each row last was and the order the rows came in.
    val last = remember { mutableMapOf<String, T>() }
    val order = remember { mutableListOf<String>() }
    val shown = remember { mutableMapOf<String, MutableTransitionState<Boolean>>() }
    (if (newestFirst) items.asReversed() else items).forEach {
        last[id(it)] = it
        if (id(it) !in order) order.add(if (newestFirst) 0 else order.size, id(it))
    }
    order.toList().forEach { each ->
        key(each) {
            val state = shown.getOrPut(each) { MutableTransitionState(each in first) }
            state.targetState = each in ids
            Folding(state) {
                last[each]?.let { row(it) }
            }
        }
    }
}

/**
 * One open task in the rail: its state's mark, its title, its ticket and pull request and its
 * state; a tap unfolds its sessions under it, folded at first.
 */
@Composable
private fun TaskLine(task: Task, onOpen: (String, String) -> Unit, onLink: (String) -> Unit, onFile: (FileLink) -> Unit) {
    val palette = LocalPalette.current
    var unfolded by remember(task.id) { mutableStateOf(false) }
    val source = remember { MutableInteractionSource() }
    val ink by animateColorAsState(railInk(task, palette), Motion.spec(Motion.PANEL), label = "task state ink")
    val dot by animateColorAsState(if (railRank(task) == 0) palette.wait else railInk(task, palette), Motion.spec(Motion.PANEL), label = "task dot")
    val turn by animateFloatAsState(if (unfolded) 90f else 0f, Motion.spec(Motion.PANEL), label = "task chevron")
    val refs = (task.tickets + task.pulls).joinToString(", ")
    Column(Modifier.fillMaxWidth().testTag("task:${task.id}")) {
        Row(
            Modifier
                .fillMaxWidth()
                .background(pressed(source), RoundedCornerShape(Radius.Line))
                .semantics { stateDescription = if (unfolded) "Unfolded" else "Folded" }
                .clickable(interactionSource = source, indication = null, role = Role.Button) { unfolded = !unfolded }
                .heightIn(min = Height.Line)
                .padding(horizontal = Space.Sm, vertical = Space.Tight),
            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // Its state's mark: the spinner while it is in progress, a person while it waits for
            // someone else, a dot in its state's ink else.
            Crossfade(railRank(task).takeIf { (it == 1 || it == 2) && !stuck(task) }, animationSpec = Motion.spec(Motion.HOVER), label = "task mark") { rank ->
                when (rank) {
                    2 -> Spinner()
                    1 -> Person(palette.away, Modifier.testTag("task-person:${task.id}").size(12.dp))
                    else -> Box(Modifier.size(7.dp).background(dot, CircleShape))
                }
            }
            Column(Modifier.weight(1f)) {
                Crossfade(task.title, animationSpec = Motion.spec(Motion.HOVER), label = "task title") {
                    BasicText(it, style = Type.Label.copy(color = palette.text), maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm)) {
                    // Its tickets and pull requests; one whose page is known opens it.
                    Crossfade(refs, animationSpec = Motion.spec(Motion.HOVER), label = "task refs") { _ ->
                        Row {
                            (task.tickets + task.pulls).forEachIndexed { at, ref ->
                                val page = task.pages[ref]
                                Label(
                                    if (at == 0) ref else ", $ref",
                                    if (page != null) Modifier.testTag("task-ref:${task.id}:$ref").clickable(role = Role.Button) { onLink(page) } else Modifier.testTag("task-ref:${task.id}:$ref"),
                                    style = Type.Small,
                                    color = if (page != null) palette.text else palette.faint,
                                )
                            }
                        }
                    }
                    Crossfade(railSaid(task).takeUnless { waits(task) }, animationSpec = Motion.spec(Motion.HOVER), label = "task state") {
                        if (it != null) Label(it, Modifier.testTag("task-state:${task.id}"), style = Type.Small, color = ink)
                    }
                }
                // Whom it waits for takes the place of its state, on a line of its own.
                Unfolding(listOf(task).filter(::waits), id = { "waits" }) {
                    Crossfade(it.said, animationSpec = Motion.spec(Motion.HOVER), label = "task waits") { said ->
                        WaitsWords(said, Modifier.testTag("task-waits:${task.id}"))
                    }
                }
            }
            Box(Modifier.rotate(turn)) { Glyph(Icons.Chevron, palette.faint, size = 12.dp) }
        }
        Folding(unfolded) {
            Column(Modifier.padding(start = 26.dp).testTag("task-sessions:${task.id}")) {
                Folding(task.sessions.isEmpty() && task.watches.isEmpty() && task.proof.isEmpty()) {
                    Label("No session yet.", Modifier.padding(vertical = Space.Xs), style = Type.Small, color = palette.faint)
                }
                Unfolding(task.sessions, id = { "${it.machine}:${it.agent}" }) { SessionOfTask(task.id, it, onOpen, tag = "task-session") }
                Unfolding(task.watches, id = { it }) { watch ->
                    Row(
                        Modifier.padding(horizontal = Space.Xs, vertical = Space.Xs),
                        horizontalArrangement = Arrangement.spacedBy(Space.Tight),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Glyph(Icons.Eye, palette.faint, size = 13.dp)
                        Label("Watching $watch", Modifier.testTag("task-watch:${task.id}:$watch"), style = Type.Small, color = palette.mute)
                    }
                }
                Unfolding(listOf(task).filter { it.proof.isNotEmpty() }, id = { "proof" }) {
                    ProofLine(it, onLink, onFile, "task-proof:${task.id}", Modifier.padding(horizontal = Space.Xs, vertical = Space.Xs))
                }
            }
        }
    }
}

/** What proves a task, after its word: a tap opens its link, or the copy its machine sends of its file. */
@Composable
private fun ProofLine(task: Task, onLink: (String) -> Unit, onFile: (FileLink) -> Unit, tag: String, modifier: Modifier = Modifier) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val file = task.proofFile
    val web = task.proof.startsWith("https://") || task.proof.startsWith("http://")
    val opens = if (web || file != null) {
        Modifier
            .background(pressed(source), RoundedCornerShape(Radius.Small))
            .clickable(interactionSource = source, indication = null, role = Role.Button) { if (file != null) onFile(file) else onLink(task.proof) }
    } else {
        Modifier
    }
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(Space.Xs)) {
        Label("Proof:", style = Type.Small, color = palette.mute)
        Crossfade(task.proof, animationSpec = Motion.spec(Motion.HOVER), label = "proof") {
            Label(it, opens.testTag(tag), style = Type.Small, color = if (web || file != null) palette.text else palette.mute)
        }
    }
}

/** A session attached to a task: its title and what it is now; a tap opens its page on its machine. */
@Composable
private fun SessionOfTask(task: Long, session: TaskSession, onOpen: (String, String) -> Unit, tag: String) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    Row(
        Modifier
            .fillMaxWidth()
            .background(pressed(source), RoundedCornerShape(Radius.Small))
            .testTag("$tag:$task:${session.agent}")
            .semantics(mergeDescendants = true) { contentDescription = "${session.title.ifEmpty { session.agent }} · ${session.facts}" }
            .clickable(interactionSource = source, indication = null, role = Role.Button) { onOpen(session.machine, session.agent) }
            .heightIn(min = Height.Target)
            .padding(horizontal = Space.Xs, vertical = Space.Xs),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        BasicText(
            session.title.ifEmpty { session.agent },
            Modifier.weight(1f, fill = false),
            style = Type.Small.copy(color = palette.text),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        Crossfade(session.facts, animationSpec = Motion.spec(Motion.HOVER), label = "session facts") {
            Label(it, style = Type.Small, color = palette.mute)
        }
    }
}

/**
 * A task's card in the bot's conversation, drawn from the task as it is now, so that it updates in
 * place: its title, its state, the count of its sessions and each of them, its proof or its reason.
 * Until the tasks are read, its state and its count are skeletons. Each line that changes
 * cross-fades.
 */
@Composable
internal fun TaskCard(
    entry: Entry,
    task: Task?,
    read: Boolean,
    onOpen: (String, String) -> Unit,
    onLink: (String) -> Unit,
    onFile: (FileLink) -> Unit,
) {
    val palette = LocalPalette.current
    val known = task.takeIf { read }
    val ink by animateColorAsState(stateInk(known?.state.orEmpty(), palette), Motion.spec(Motion.PANEL), label = "card state ink")
    Column(
        Modifier
            .fillMaxWidth()
            .background(palette.card, RoundedCornerShape(Radius.Card))
            .testTag("task-card:${entry.task}")
            .padding(horizontal = Space.Md, vertical = Space.Snug),
        verticalArrangement = Arrangement.spacedBy(Space.Tight),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalAlignment = Alignment.CenterVertically) {
            Crossfade(known?.title ?: entry.text, Modifier.weight(1f), animationSpec = Motion.spec(Motion.HOVER), label = "card title") {
                BasicText(it, style = Type.Label.copy(fontWeight = FontWeight.SemiBold, color = palette.text))
            }
            // Whom it waits for is said under its title, in place of its state unless the user comes first.
            Crossfade(known?.let { if (waits(it)) "" else it.said }, animationSpec = Motion.spec(Motion.HOVER), label = "card state") { said ->
                if (said == null) {
                    Skeleton(Modifier.testTag("task-card-pending:${entry.task}").width(64.dp).height(12.dp))
                } else if (said.isNotEmpty()) {
                    Label(said, Modifier.testTag("task-card-state:${entry.task}"), style = Type.Small, color = ink)
                }
            }
        }
        Unfolding(listOfNotNull(known?.waitsFor), id = { "waits" }) { wait ->
            Row(horizontalArrangement = Arrangement.spacedBy(Space.Tight)) {
                Person(palette.away, Modifier.size(14.dp))
                Crossfade(wait.line().replaceFirstChar(Char::uppercase), animationSpec = Motion.spec(Motion.HOVER), label = "card waits") { said ->
                    WaitsWords(said, Modifier.testTag("task-card-waits:${entry.task}"))
                }
            }
        }
        Crossfade(known?.line, animationSpec = Motion.spec(Motion.HOVER), label = "card count") { line ->
            if (line == null) Skeleton(Modifier.width(180.dp).height(10.dp)) else Label(line, style = Type.Small, color = palette.mute)
        }
        Unfolding(known?.sessions.orEmpty(), id = { "${it.machine}:${it.agent}" }) { SessionOfTask(entry.task, it, onOpen, tag = "card-session") }
        Unfolding(listOfNotNull(known).filter { it.proof.isNotEmpty() }, id = { "proof" }) {
            ProofLine(it, onLink, onFile, "task-card-end:${entry.task}")
        }
        val end = known?.takeIf { it.proof.isEmpty() }?.reason.orEmpty()
        AnimatedVisibility(
            visible = end.isNotEmpty(),
            enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
        ) {
            var said by remember { mutableStateOf(end) }
            if (end.isNotEmpty()) said = end
            Crossfade(said, animationSpec = Motion.spec(Motion.HOVER), label = "card end") {
                Label(it, Modifier.testTag("task-card-end:${entry.task}"), style = Type.Small, color = palette.mute)
            }
        }
    }
}

/** The button of a dropped task's line that gives the task back to its bot. */
internal const val PUT_IT_BACK = "Put it back"

/**
 * The line that says a task its bot dropped (#2642): [Entry.summary] says it and what its task is now
 * (`Removed from the tasks: Alert when the API is down`); a tap unfolds [Entry.text], its reason, the
 * tickets and pull requests of [task] and, while it is dropped still, Put it back, which hands
 * [Task.putBack] to [onPutBack] and is dimmed while it goes. [onPutBack] says whether it was sent.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun DroppedLine(entry: Entry, task: Task?, onLink: (String) -> Unit, onPutBack: suspend (String) -> Boolean) {
    val palette = LocalPalette.current
    val scope = rememberCoroutineScope()
    var unfolded by remember(entry.seq) { mutableStateOf(false) }
    // Dimmed until its task is read again: the bot reopens it, or does not.
    var putting by remember(task?.state) { mutableStateOf(false) }
    val source = remember { MutableInteractionSource() }
    val turn by animateFloatAsState(if (unfolded) 90f else 0f, Motion.spec(Motion.PANEL), label = "dropped chevron")
    // An event of before says its line alone.
    val said = entry.summary.ifEmpty { entry.text }
    Column(Modifier.fillMaxWidth().testTag("dropped:${entry.task}")) {
        Row(
            Modifier
                .fillMaxWidth()
                .background(pressed(source), RoundedCornerShape(Radius.Line))
                .semantics(mergeDescendants = true) {
                    contentDescription = said
                    stateDescription = if (unfolded) "Unfolded" else "Folded"
                }
                .clickable(interactionSource = source, indication = null, role = Role.Button) { unfolded = !unfolded }
                .heightIn(min = Height.Target)
                .padding(horizontal = Space.Sm, vertical = Space.Snug)
                .testTag("dropped-line:${entry.task}"),
            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        ) {
            Box(Modifier.padding(top = Space.Xs).rotate(turn)) { Glyph(Icons.Chevron, palette.faint, size = 12.dp) }
            Crossfade(said, Modifier.weight(1f), animationSpec = Motion.spec(Motion.HOVER), label = "dropped said") { words ->
                // Its lead is quiet, its title is not.
                val cut = if (entry.summary.isEmpty()) -1 else words.indexOf(": ")
                BasicText(
                    buildAnnotatedString {
                        if (cut < 0) {
                            append(words)
                        } else {
                            append(words.substring(0, cut + 1))
                            withStyle(SpanStyle(fontWeight = FontWeight.Medium, color = palette.text)) { append(words.substring(cut + 1)) }
                        }
                    },
                    style = Type.Small.copy(color = palette.mute),
                )
            }
        }
        Folding(unfolded) {
            Column(Modifier.padding(start = 26.dp, bottom = Space.Xs)) {
                val refs = task?.let { it.tickets + it.pulls }.orEmpty()
                FlowRow(Modifier.testTag("dropped-why:${entry.task}"), horizontalArrangement = Arrangement.spacedBy(Space.Xs)) {
                    if (entry.text.isNotEmpty() && entry.summary.isNotEmpty()) Label(entry.text, style = Type.Small, color = palette.mute)
                    if (entry.text.isNotEmpty() && entry.summary.isNotEmpty() && refs.isNotEmpty()) Label("·", style = Type.Small, color = palette.faint)
                    refs.forEachIndexed { at, ref ->
                        val page = task?.pages?.get(ref)
                        Label(
                            if (at + 1 < refs.size) "$ref," else ref,
                            if (page != null) Modifier.testTag("dropped-ref:${entry.task}:$ref").clickable(role = Role.Button) { onLink(page) } else Modifier.testTag("dropped-ref:${entry.task}:$ref"),
                            style = Type.Small,
                            color = if (page != null) palette.text else palette.mute,
                        )
                    }
                }
                // It folds away and fades out, its gap with it, once the task is open again.
                val offers = task != null && task.state == "dropped"
                Folding(offers) {
                    Box(Modifier.padding(top = Space.Sm)) {
                        FButton(
                            PUT_IT_BACK,
                            {
                                if (!putting && task != null) {
                                    putting = true
                                    scope.launch { if (!onPutBack(task.putBack)) putting = false }
                                }
                            },
                            Modifier.testTag("dropped-put-back:${entry.task}"),
                            enabled = !putting && offers,
                        )
                    }
                }
            }
        }
    }
}

/** What is not read yet: a quiet bar where its words will be, which fades into them. */
@Composable
private fun Skeleton(modifier: Modifier) {
    val palette = LocalPalette.current
    Box(modifier.background(palette.line, RoundedCornerShape(Radius.Small)))
}
