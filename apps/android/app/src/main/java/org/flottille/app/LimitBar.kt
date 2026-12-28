package org.flottille.app

import android.text.format.DateFormat
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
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
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Said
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
 * reads it, and only closes that line. A machine that is off takes no choice: [offline] says why.
 *
 * The bar unfolds from the composer and folds back into it, its last words with it; its ground, its edge and its
 * icon go from one state to another, its words and its button fade as they change, and what waits is counted over it.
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
) {
    val scope = rememberCoroutineScope()
    val twelve = twelveHours()
    val said = remember(limit, whom, dayOf(now, zone), zone, twelve) { limit?.let { phone.limitBarSaid(it, whom, now, zone, twelve) } }
    var last by remember(key) { mutableStateOf(said) }
    if (said != null) last = said
    // Near the limit, a figure that asks nothing: read in its place.
    Said(said?.takeIf { it.act != LimitAct.Close }?.words, atOnce = false)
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
        Waiting(said?.waiting)
        AnimatedVisibility(
            visible = said != null,
            modifier = Modifier.testTag("limit-fold"),
            enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER), expandFrom = Alignment.Top),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL), shrinkTowards = Alignment.Top),
        ) {
            last?.let { Bar(it, readOnly, act) }
        }
    }
}

/** What came meanwhile, counted over the bar: it unfolds with the first and folds away with the last. */
@Composable
private fun Waiting(said: String?) {
    val palette = LocalPalette.current
    var shown by remember { mutableStateOf(said.orEmpty()) }
    if (said != null) shown = said
    AnimatedVisibility(
        visible = said != null,
        enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
        exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
    ) {
        Box(Modifier.fillMaxWidth().padding(start = Space.Lg, end = Space.Lg, bottom = Space.Sm), contentAlignment = Alignment.Center) {
            Crossfade(shown, animationSpec = Motion.spec(Motion.HOVER), label = "limit waiting") {
                Label(it, Modifier.testTag("limit-waiting"), style = Type.Small.copy(textAlign = TextAlign.Center), color = palette.mute)
            }
        }
    }
}

/** How round the bar's top is. */
private val Round = 10.dp

@Composable
private fun Bar(bar: LimitBarSaid, readOnly: Boolean, onAct: (LimitAct) -> Unit) {
    val palette = LocalPalette.current
    val closes = bar.act == LimitAct.Close
    val tone = if (bar.over) palette.ok else palette.pend
    val fill by moving(if (bar.quiet) palette.card else lerp(palette.bg, tone, 0.09f), "limit fill")
    val edge by moving(if (bar.quiet) palette.line2 else lerp(palette.line, tone, 0.32f), "limit edge")
    val ink by moving(if (bar.quiet) palette.faint else tone, "limit icon")
    Row(
        Modifier
            // A little in from the composer it stands on.
            .padding(horizontal = 14.dp)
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
            .padding(start = Space.Md, top = 3.dp, end = Space.Xs, bottom = 3.dp),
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
                    },
                    animationSpec = Motion.spec(Motion.HOVER),
                    label = "limit words",
                ) { (title, detail) ->
                    Column {
                        Box(Modifier.heightIn(min = LINE), contentAlignment = Alignment.CenterStart) {
                            Label(title, Modifier.testTag("limit-title"), style = style, color = if (closes) palette.mute else palette.text)
                        }
                        if (detail.isNotEmpty()) {
                            Label(detail, Modifier.padding(end = Space.Sm, bottom = 5.dp).testTag("limit-detail"), style = Type.Label, color = palette.mute)
                        }
                    }
                }
            },
            button = {
                val act = bar.act
                if (act != null && (closes || !readOnly)) {
                    if (closes) {
                        IconButton(Icons.Close, bar.button, { onAct(act) }, Modifier.testTag("limit-close"), size = LINE)
                    } else {
                        FButton(bar.button, { onAct(act) }, Modifier.testTag("limit-act"), kind = ButtonKind.Ghost, enabled = bar.enabled, compact = true)
                    }
                }
            },
        )
    }
}

/** The height of the bar's first line, its button's too: a tap reaches it over 48 dp, as Compose widens it. */
private val LINE = 32.dp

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

/** The one line of a limit several wait on, over them all: whose it is, who waits, until when. Its words fade as they change. */
@Composable
internal fun LimitLineCard(line: LimitLine, modifier: Modifier) {
    val palette = LocalPalette.current
    val shape = RoundedCornerShape(8.dp)
    Row(
        modifier
            .fillMaxWidth()
            .padding(horizontal = Space.Lg)
            .padding(bottom = Space.Sm)
            .background(lerp(palette.bg, palette.pend, 0.07f), shape)
            .border(1.dp, lerp(palette.line, palette.pend, 0.3f), shape)
            .testTag("limit-line:${line.key}")
            .semantics(mergeDescendants = true) {}
            .animateContentSize(Motion.spec(Motion.PANEL))
            .padding(horizontal = 10.dp, vertical = Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
    ) {
        Glyph(Icons.Clock, palette.pend, Modifier.padding(top = 2.dp), size = 14.dp)
        Column(Modifier.weight(1f)) {
            Label(line.title, style = Type.Label.copy(fontWeight = FontWeight.Medium))
            for (words in listOf(line.who, line.until)) {
                Crossfade(words, animationSpec = Motion.spec(Motion.HOVER), label = "limit line") {
                    Label(it, style = Type.Small, color = palette.mute)
                }
            }
        }
    }
}
