package org.flottille.app

import android.text.format.DateFormat
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.FButton
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Height
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.LimitAct
import org.flottille.core.LimitBarSaid
import org.flottille.core.LimitLine
import org.flottille.core.LimitWaiter
import org.flottille.core.LimitsSaid
import org.flottille.core.Phone
import org.flottille.core.PhoneException
import org.flottille.core.PhoneView
import org.flottille.core.Room
import org.flottille.core.WaitingThing

// The usage limits on the phone (`docs/design.md` §5.9): the bar over a composer, the one line of a
// limit several wait on. Their words, and what the bar says when, are the core's.

/** The day it is on the clock of [zone]. */
private fun dayOf(at: Long, zone: ZoneId): LocalDate = Instant.ofEpochMilli(at).atZone(zone).toLocalDate()

/**
 * The time, read again by whoever shows it once another day begins, at midnight on the clock of [zone]
 * or as the app comes back after it: what said `tomorrow` says `at`. Nothing polls.
 */
@Composable
internal fun rememberNow(now: () -> Long, zone: ZoneId): Long {
    var day by remember(zone) { mutableStateOf(dayOf(now(), zone)) }
    val read by rememberUpdatedState(now)
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(zone, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                val at = read()
                day = dayOf(at, zone)
                delay(day.plusDays(1).atStartOfDay(zone).toInstant().toEpochMilli() - at)
            }
        }
    }
    // The day is what draws it again; the time is the one of now.
    return day.let { now() }
}

/** Whether the phone counts its hours by twelve. */
@Composable
private fun twelveHours(): Boolean = !DateFormat.is24HourFormat(LocalContext.current)

/**
 * What a usage limit says over the composer of the page [key], [limit] as the core holds it, [whom] the bot whose
 * page it is (empty for a session's): that it is reached and when it goes on, with the user's choice, or `Try now`
 * when nobody knows when; for a moment, that it is over; near it, one quiet line that is closed once. A viewer
 * reads it, and only closes that line. A machine that is off takes no choice: [offline] says why. [onMore] opens where
 * else the session may go on; none while it may not.
 *
 * The bar unfolds from the composer and folds back into it, its last words with it; its ground, its edge and its
 * icon go from one state to another, its words and its button fade as they change, and what waits is counted over it,
 * which unfolds to the list of it.
 */
@Composable
internal fun LimitBar(
    phone: Phone,
    key: SessionKey,
    limit: String?,
    whom: String,
    readOnly: Boolean,
    offline: String?,
    now: Long,
    zone: ZoneId,
    onToast: (String) -> Unit,
    onMore: (() -> Unit)? = null,
) {
    val scope = rememberCoroutineScope()
    val twelve = twelveHours()
    val said = remember(limit, whom, dayOf(now, zone), zone, twelve) { limit?.let { phone.limitBarSaid(it, whom, now, zone, twelve) } }
    var last by remember(key) { mutableStateOf(said) }
    if (said != null) last = said
    // A lambda, never a reference to a function: one is the same whatever it holds, and [Bar] would keep the first.
    val act: (LimitAct) -> Unit = { act ->
        when {
            act == LimitAct.Close -> phone.closeLimit()
            offline != null -> onToast(offline)
            else -> scope.launch {
                try {
                    if (act == LimitAct.Try) phone.quotaTry(key.machine, key.agent) else phone.quotaResume(key.machine, key.agent, act == LimitAct.Resume)
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (refused: PhoneException) {
                    onToast(refused.why)
                }
            }
        }
    }
    Column(Modifier.fillMaxWidth()) {
        Waiting(key, said?.waiting) {
            offline?.let { throw PhoneException(it) }
            phone.waiting(key.machine, key.agent, now, zone, twelve)
        }
        AnimatedVisibility(
            visible = said != null,
            modifier = Modifier.testTag("limit-fold"),
            enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER), expandFrom = Alignment.Top),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL), shrinkTowards = Alignment.Top),
        ) {
            last?.let { Bar(it, readOnly, act, onMore.takeIf { said?.trying == false && !said.over && said.act != LimitAct.Close }) }
        }
    }
}

/**
 * What came meanwhile, counted over the bar: it unfolds with the first and folds away with the last. A tap unfolds
 * the list of it, [read] again as its count changes, whose things come and go one by one.
 */
@Composable
private fun Waiting(key: SessionKey, said: String?, read: suspend () -> List<WaitingThing>) {
    val palette = LocalPalette.current
    var shown by remember { mutableStateOf(said.orEmpty()) }
    if (said != null) shown = said
    var open by remember(key) { mutableStateOf(false) }
    var things by remember(key) { mutableStateOf(emptyList<WaitingThing>()) }
    var refused by remember(key) { mutableStateOf<String?>(null) }
    val reads by rememberUpdatedState(read)
    LaunchedEffect(key, open, said) {
        if (!open || said == null) return@LaunchedEffect
        try {
            things = reads()
            refused = null
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (why: PhoneException) {
            refused = why.why
        }
    }
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val ink by animateColorAsState(if (pressed) palette.text else palette.mute, Motion.spec(Motion.HOVER), label = "limit waiting ink")
    val turn by animateFloatAsState(if (open) 90f else 0f, Motion.spec(Motion.PANEL), label = "limit waiting chevron")
    AnimatedVisibility(
        visible = said != null,
        enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
        exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
    ) {
        Column(Modifier.fillMaxWidth().padding(start = Space.Lg, end = Space.Lg, bottom = Space.Sm), horizontalAlignment = Alignment.CenterHorizontally) {
            Row(
                Modifier
                    .clickable(interactionSource = source, indication = null, role = Role.Button) { open = !open }
                    .testTag("limit-waiting-open")
                    .semantics { stateDescription = if (open) "Unfolded" else "Folded" }
                    .heightIn(min = Height.Target)
                    .padding(vertical = Space.Xs),
                horizontalArrangement = Arrangement.spacedBy(Space.Xs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Crossfade(shown, Modifier.weight(1f, fill = false), animationSpec = Motion.spec(Motion.HOVER), label = "limit waiting") {
                    Label(it, Modifier.testTag("limit-waiting"), style = Type.Small.copy(textAlign = TextAlign.Center), color = ink)
                }
                Box(Modifier.rotate(turn)) { Glyph(Icons.Chevron, palette.faint, size = 12.dp) }
            }
            AnimatedVisibility(
                visible = open && (things.isNotEmpty() || refused != null),
                enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
                exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
            ) {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .padding(top = Space.Xs)
                        .heightIn(max = 240.dp)
                        .background(palette.card, RoundedCornerShape(Radius.Line))
                        .border(1.dp, palette.line, RoundedCornerShape(Radius.Line))
                        .animateContentSize(Motion.spec(Motion.PANEL))
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = Space.Md, vertical = Space.Xs)
                        .testTag("limit-waiting-list"),
                ) {
                    refused?.let { Label(it, Modifier.padding(vertical = Space.Xs), style = Type.Small, color = palette.mute) }
                    Unfolding(things, id = { it.id }) { thing ->
                        Column(Modifier.fillMaxWidth().padding(vertical = Space.Xs).testTag("limit-waiting:${thing.id}").semantics(mergeDescendants = true) {}) {
                            Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm)) {
                                Label(thing.who, Modifier.weight(1f), style = Type.Small.copy(fontWeight = FontWeight.Medium))
                                Label(thing.at, style = Type.Small, color = palette.faint)
                            }
                            Label(thing.said, style = Type.Small, color = palette.mute)
                        }
                    }
                }
            }
        }
    }
}

/** Where a session may go on, one entry each: `Continue on Claude · home`, and how much of it is used under it. */
@Composable
internal fun Rooms(rooms: List<Room>, tag: String, onGo: (Room) -> Unit) {
    Unfolding(rooms, id = { "${it.provider}:${it.account}" }) { room ->
        val palette = LocalPalette.current
        val source = remember { MutableInteractionSource() }
        val pressed by source.collectIsPressedAsState()
        val fill by animateColorAsState(if (pressed) palette.card2 else palette.card2.copy(alpha = 0f), Motion.spec(Motion.HOVER), label = "room fill")
        Row(
            Modifier
                .fillMaxWidth()
                .background(fill)
                .clickable(interactionSource = source, indication = null, role = Role.Button) { onGo(room) }
                .testTag("$tag:${room.provider}:${room.account}")
                .padding(horizontal = Space.Xl, vertical = Space.Md),
            horizontalArrangement = Arrangement.spacedBy(Space.Md),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Glyph(Icons.Swap, palette.mute, size = 16.dp)
            Column(Modifier.weight(1f)) {
                Label(room.label)
                Label(room.detail, style = Type.Small, color = palette.mute)
            }
        }
    }
}

/** How round the bar's top is. */
private val Round = Radius.Card

@Composable
private fun Bar(bar: LimitBarSaid, readOnly: Boolean, onAct: (LimitAct) -> Unit, onMore: (() -> Unit)?) {
    val palette = LocalPalette.current
    val closes = bar.act == LimitAct.Close
    val tone = if (bar.over) palette.ok else palette.pend
    val fill by moving(if (bar.quiet) palette.card else lerp(palette.bg, tone, 0.09f), "limit fill")
    val edge by moving(if (bar.quiet) palette.line2 else lerp(palette.line, tone, 0.32f), "limit edge")
    val ink by moving(if (bar.quiet) palette.faint else tone, "limit icon")
    Row(
        Modifier
            // A little in from the composer it stands on.
            .padding(horizontal = Space.Roomy)
            .fillMaxWidth()
            .background(fill, RoundedCornerShape(topStart = Round, topEnd = Round))
            // Its bottom edge is the composer's.
            .drawWithContent {
                drawContent()
                val line = 1.dp.toPx()
                clipRect {
                    drawRoundRect(
                        edge,
                        androidx.compose.ui.geometry.Offset(line / 2, line / 2),
                        Size(size.width - line, size.height + 2 * Round.toPx()),
                        CornerRadius(Round.toPx()),
                        style = Stroke(line),
                    )
                }
            }
            .testTag("limit-bar")
            .animateContentSize(Motion.spec(Motion.PANEL))
            .padding(start = Space.Md, end = Space.Xs),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
    ) {
        Box(Modifier.heightIn(min = LINE), contentAlignment = Alignment.Center) {
            Crossfade(if (bar.trying) 0 else if (bar.over) 1 else 2, animationSpec = Motion.spec(Motion.HOVER), label = "limit icon") {
                Box(Modifier.size(15.dp), contentAlignment = Alignment.Center) {
                    when (it) {
                        0 -> Spinner()
                        1 -> Glyph(Icons.Check, ink, size = 15.dp)
                        else -> Glyph(Icons.Gauge, ink, size = 15.dp)
                    }
                }
            }
        }
        val style = Type.Label.copy(fontWeight = if (closes) FontWeight.Normal else FontWeight.Medium)
        val measurer = rememberTextMeasurer()
        val title = remember(bar.title, style, measurer) { measurer.measure(bar.title, style, softWrap = false) }.size.width
        BesideOrUnder(
            title,
            Modifier.weight(1f),
            words = {
                Crossfade(
                    bar.title to bar.detail,
                    Modifier.fillMaxWidth().testTag("limit-said").semantics(mergeDescendants = true) {
                        contentDescription = bar.words
                        liveRegion = LiveRegionMode.Polite
                    },
                    animationSpec = Motion.spec(Motion.HOVER),
                    label = "limit words",
                ) { (title, detail) ->
                    Column {
                        Box(Modifier.heightIn(min = LINE), contentAlignment = Alignment.CenterStart) {
                            Label(title, Modifier.testTag("limit-title"), style = style, color = if (closes) palette.mute else palette.text)
                        }
                        if (detail.isNotEmpty()) {
                            Label(detail, Modifier.padding(end = Space.Sm, bottom = Space.Xs).testTag("limit-detail"), style = Type.Label, color = palette.mute)
                        }
                    }
                }
            },
            button = {
                val act = bar.act
                if (act != null && (closes || !readOnly)) {
                    if (closes) {
                        IconButton(Icons.Close, bar.button, { onAct(act) }, Modifier.testTag("limit-close"))
                    } else {
                        FButton(bar.button, { onAct(act) }, Modifier.testTag("limit-act"), kind = ButtonKind.Ghost, enabled = bar.enabled, compact = true)
                    }
                }
            },
        )
        Folded(onMore) { more -> IconButton(Icons.More, "Where it can go on", more, Modifier.testTag("limit-more")) }
    }
}

/** [content] of what is there, which unfolds as it comes and folds away as it goes. */
@Composable
private fun <T : Any> Folded(what: T?, content: @Composable (T) -> Unit) {
    var last by remember { mutableStateOf(what) }
    if (what != null) last = what
    AnimatedVisibility(
        visible = what != null,
        enter = fadeIn(Motion.spec(Motion.ENTER)) + expandHorizontally(Motion.spec(Motion.ENTER)),
        exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkHorizontally(Motion.spec(Motion.PANEL)),
    ) { last?.let { content(it) } }
}

/** The height of the bar's first line, its button's too. */
private val LINE = Height.Target

@Composable
private fun moving(to: Color, label: String) = animateColorAsState(to, Motion.spec(Motion.PANEL), label = label)

/**
 * [words] over the whole width, and [button] at the end of their first line when the title, [title] pixels
 * wide, leaves it the room; else under them, at the end: at a large text size nothing is cut.
 */
@Composable
private fun BesideOrUnder(title: Int, modifier: Modifier, words: @Composable () -> Unit, button: @Composable () -> Unit) {
    Layout(contents = listOf(words, button), modifier = modifier) { (words, button), constraints ->
        val width = constraints.maxWidth
        val end = button.firstOrNull()?.measure(Constraints(maxWidth = width))
        val said = words.first().measure(Constraints(maxWidth = width))
        val beside = end == null || title + Space.Sm.roundToPx() + end.width <= width
        val height = if (beside) maxOf(said.height, end?.height ?: 0) else said.height + (end?.height ?: 0)
        layout(width, height) {
            said.placeRelative(0, 0)
            end?.placeRelative(width - end.width, if (beside) 0 else said.height)
        }
    }
}

/** Names a row of the list to what says its limit. */
internal fun limitId(machine: String, agent: String) = "$machine:$agent"

/** What the list says of the usage limits the sessions and the bots of [view] wait on. */
@Composable
internal fun rememberLimits(phone: Phone?, view: PhoneView, now: Long, zone: ZoneId): LimitsSaid {
    val twelve = twelveHours()
    val waiters = view.projects.flatMap { it.sessions }.filter { !it.ended() }
        .mapNotNull { row -> row.limit?.let { LimitWaiter(limitId(row.machine, row.agent), it) } } +
        view.bots.mapNotNull { bot -> bot.limit?.let { LimitWaiter(limitId(bot.machine, bot.bot), it, bot.name) } }
    return remember(waiters, dayOf(now, zone), zone, twelve) {
        if (phone == null || waiters.isEmpty()) LimitsSaid() else phone.limitsSaid(waiters, now, zone, twelve)
    }
}

/**
 * The one line of a limit several wait on, over them all: whose it is, who waits, until when. Its words fade as they
 * change. A tap unfolds how much of every account and provider is used, while there are several.
 */
@Composable
internal fun LimitLineCard(line: LimitLine, modifier: Modifier) {
    val palette = LocalPalette.current
    val shape = RoundedCornerShape(Radius.Line)
    var open by rememberSaveable(line.key) { mutableStateOf(false) }
    val unfolds = line.rooms.isNotEmpty()
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val fill by animateColorAsState(lerp(palette.bg, palette.pend, if (pressed) 0.12f else 0.07f), Motion.spec(Motion.HOVER), label = "limit line fill")
    val turn by animateFloatAsState(if (open) 90f else 0f, Motion.spec(Motion.PANEL), label = "limit line chevron")
    Row(
        modifier
            .fillMaxWidth()
            .padding(horizontal = Space.Lg)
            .padding(bottom = Space.Sm)
            .background(fill, shape)
            .border(1.dp, lerp(palette.line, palette.pend, 0.3f), shape)
            .then(if (unfolds) Modifier.clickable(interactionSource = source, indication = null, role = Role.Button) { open = !open } else Modifier)
            .testTag("limit-line:${line.key}")
            .semantics(mergeDescendants = true) {}
            .animateContentSize(Motion.spec(Motion.PANEL))
            .then(if (unfolds) Modifier.heightIn(min = Height.Target) else Modifier)
            .padding(horizontal = Space.Snug, vertical = Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
    ) {
        Glyph(Icons.Clock, palette.pend, Modifier.padding(top = Space.Hair), size = 14.dp)
        Column(Modifier.weight(1f)) {
            Label(line.title, style = Type.Label.copy(fontWeight = FontWeight.Medium))
            for (words in listOf(line.who, line.until)) {
                Crossfade(words, animationSpec = Motion.spec(Motion.HOVER), label = "limit line") {
                    Label(it, style = Type.Small, color = palette.mute)
                }
            }
            AnimatedVisibility(
                visible = open && unfolds,
                enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
                exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
            ) {
                Column(Modifier.padding(top = Space.Sm).testTag("limit-line-rooms:${line.key}"), verticalArrangement = Arrangement.spacedBy(Space.Sm)) {
                    line.rooms.forEach { Usage(it) }
                }
            }
        }
        if (unfolds) Box(Modifier.padding(top = Space.Xs).rotate(turn)) { Glyph(Icons.Chevron, palette.faint, size = 12.dp) }
    }
}

/** How much of an account is used: its name, the words, and its bar when it is known, which moves as it does. */
@Composable
private fun Usage(room: Room) {
    val palette = LocalPalette.current
    val used by animateFloatAsState((room.percent ?: 0) / 100f, Motion.spec(Motion.PANEL), label = "account used")
    Column(verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm)) {
            Label(room.title, Modifier.weight(1f), style = Type.Small, color = palette.mute)
            Label(room.used, style = Type.Small, color = palette.mute)
        }
        if (room.percent != null) {
            Box(Modifier.fillMaxWidth().height(3.dp).background(palette.line2, CircleShape)) {
                Box(Modifier.fillMaxWidth(used).height(3.dp).background(palette.mute, CircleShape))
            }
        }
    }
}
