package org.flottille.app.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.StartOffset
import androidx.compose.animation.core.StartOffsetType
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

// A page of rows: its head, its groups, their rows, and the line that fills under one.

/** From a row's edge to its words, inside the group's own border. */
private val Side = Space.Lg

private val GroupShape = RoundedCornerShape(Radius.Card)

/** How many lines of the first page something waits on, which Back says on the pages over it. */
val LocalWaiting = compositionLocalOf { 0 }

/** Back, and [waiting], how many lines wait for the user behind it, which comes and goes in its corner. */
@Composable
fun Back(onBack: () -> Unit, tag: String, waiting: Int = LocalWaiting.current) {
    val palette = LocalPalette.current
    val shown by animateFloatAsState(if (waiting > 0) 1f else 0f, Motion.spec(Motion.ENTER), label = "waiting badge")
    // The last count stays while it goes.
    var last by remember { mutableStateOf(waiting) }
    if (waiting > 0) last = waiting
    Box {
        IconButton(
            Icons.Back,
            "Back",
            onBack,
            Modifier.testTag(tag).semantics { if (waiting > 0) stateDescription = if (waiting == 1) "1 waits for you" else "$waiting wait for you" },
        )
        if (shown > 0f) {
            Box(
                Modifier
                    .align(Alignment.TopEnd)
                    .graphicsLayer {
                        scaleX = shown
                        scaleY = shown
                        alpha = shown
                    }
                    .heightIn(min = 18.dp)
                    .widthIn(min = 18.dp)
                    .background(palette.wait, CircleShape)
                    .padding(horizontal = Space.Xs)
                    .testTag("back-waiting"),
                contentAlignment = Alignment.Center,
            ) { Label("$last", style = Type.Small, color = palette.onAcc) }
        }
    }
}

/** The head of a page: Back, and its title. */
@Composable
fun PageHead(onBack: () -> Unit, tag: String, title: @Composable () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(start = Space.Tight, top = Space.Md, end = Space.Lg, bottom = Space.Md),
        horizontalArrangement = Arrangement.spacedBy(Space.Xs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Back(onBack, tag)
        Box(Modifier.weight(1f)) { title() }
    }
}

/** The head of a form: its way out, and its title. */
@Composable
fun FormHead(title: String, onClose: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(start = Space.Sm, top = Space.Sm, end = Space.Lg, bottom = Space.Xs),
        horizontalArrangement = Arrangement.spacedBy(Space.Xs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(Icons.Close, "Close", onClose)
        Label(title, Modifier.weight(1f), Type.Title)
    }
}

/** Rows that belong together, on one quiet card, their [label] over it. */
@Composable
fun Group(modifier: Modifier = Modifier, label: String? = null, content: @Composable ColumnScope.() -> Unit) {
    val palette = LocalPalette.current
    Column(modifier.fillMaxWidth()) {
        if (label != null) {
            Label(label, Modifier.padding(start = Space.Lg, end = Space.Lg, bottom = Space.Sm), Type.Heading, palette.mute)
        }
        Column(
            Modifier.fillMaxWidth().clip(GroupShape).background(palette.card).border(1.dp, palette.line, GroupShape).padding(1.dp),
            content = content,
        )
    }
}

/**
 * A row of a [Group]: what it says, and at its [end] a value, a button, or where it leads. With [onClick]
 * the whole row is the control, and its fill fades over [Motion.HOVER] as it is pressed; one that is
 * [chosen] or not is a choice among its group's, one that is [switched] or not a switch. A hair line parts it from the row before, unless it
 * is the [first].
 */
@Composable
fun GroupRow(
    modifier: Modifier = Modifier,
    first: Boolean = false,
    onClick: (() -> Unit)? = null,
    enabled: Boolean = true,
    chosen: Boolean? = null,
    switched: Boolean? = null,
    unfolded: Boolean? = null,
    inset: Dp = 0.dp,
    minHeight: Dp = 52.dp,
    end: @Composable RowScope.() -> Unit = {},
    says: @Composable ColumnScope.() -> Unit,
) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val fill by animateColorAsState(if (pressed) palette.sel else palette.sel.copy(alpha = 0f), Motion.spec(Motion.HOVER), label = "row fill")
    val shown by animateFloatAsState(if (enabled) 1f else 0.45f, Motion.spec(Motion.HOVER), label = "row enabled")
    Box(
        modifier
            .fillMaxWidth()
            .background(fill)
            .semantics {
                if (chosen != null) selected = chosen
                if (unfolded != null) stateDescription = if (unfolded) "Unfolded" else "Folded"
            }
            .then(
                if (onClick == null) {
                    Modifier
                } else if (switched != null) {
                    Modifier.toggleable(switched, source, indication = null, enabled = enabled, role = Role.Switch) { onClick() }
                } else {
                    val role = if (chosen == null) Role.Button else Role.RadioButton
                    Modifier.clickable(source, indication = null, enabled = enabled, role = role, onClick = onClick)
                },
            ),
    ) {
        if (!first) Box(Modifier.padding(horizontal = Side).fillMaxWidth().height(1.dp).background(palette.line))
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = minHeight)
                .alpha(shown)
                .padding(start = Side + inset, top = Space.Snug, end = Side, bottom = Space.Snug),
            horizontalArrangement = Arrangement.spacedBy(Space.Md),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f), content = says)
            Row(horizontalArrangement = Arrangement.spacedBy(Space.Tight), verticalAlignment = Alignment.CenterVertically, content = end)
        }
    }
}

/** The value of a row, at its end: another one fades in its place. */
@Composable
fun Value(text: String, modifier: Modifier = Modifier, align: TextAlign = TextAlign.Start) {
    val palette = LocalPalette.current
    Crossfade(text, modifier, Motion.spec(Motion.ENTER), label = "row value") { Label(it, style = Type.Body.copy(textAlign = align), color = palette.mute) }
}

/** The row leads somewhere; [turned], what it holds is unfolded under it. */
@Composable
fun Leads(turned: Boolean = false) {
    val turn by animateFloatAsState(if (turned) 90f else 0f, Motion.spec(Motion.PANEL), label = "row chevron")
    Glyph(Icons.Chevron, LocalPalette.current.faint, Modifier.rotate(turn), size = 14.dp)
}

/** The mark of the choice of its group, which grows in and fades out. */
@Composable
fun Ticked(on: Boolean) {
    val shown by animateFloatAsState(if (on) 1f else 0f, Motion.spec(Motion.PANEL), label = "row tick")
    Glyph(
        Icons.Check,
        LocalPalette.current.text,
        Modifier.graphicsLayer {
            alpha = shown
            scaleX = 0.7f + 0.3f * shown
            scaleY = scaleX
        },
        size = 18.dp,
    )
}

/** What unfolds while [value] is there, and folds away still drawn from the last one. */
@Composable
fun <T : Any> Unfolding(value: T?, modifier: Modifier = Modifier, content: @Composable (T) -> Unit) {
    var last by remember { mutableStateOf(value) }
    if (value != null) last = value
    AnimatedVisibility(
        value != null,
        modifier,
        enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
        exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
    ) { last?.let { content(it) } }
}

/**
 * Words that fade into the next ones as the [moment] they say changes; within one (a count that grows),
 * they simply change.
 */
@Composable
fun FadingWords(words: String, moment: Any, modifier: Modifier = Modifier, style: TextStyle = Type.Body, color: Color = LocalPalette.current.text) {
    val said = remember { mutableMapOf<Any, Pair<String, Color>>() }
    said[moment] = words to color
    Crossfade(moment, modifier, Motion.spec(Motion.ENTER), label = "words") { shown ->
        val (text, ink) = if (shown == moment) words to color else said.getValue(shown)
        Label(text, style = style, color = ink)
    }
}

/** What breathes while something is waited for, as an opacity: whole while [on] is false, and with no motion. */
@Composable
fun breathing(on: Boolean): Float {
    if (!on) return 1f
    val half = Motion.BREATHE / 2
    // It starts whole, and is left whole when the phone moves nothing.
    val breath by rememberInfiniteTransition(label = "breath").animateFloat(
        initialValue = 0.35f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(Motion.spec(half), RepeatMode.Reverse, StartOffset(half, StartOffsetType.FastForward)),
        label = "breath",
    )
    return breath
}

/**
 * The line at the edge of what goes on: it fills with [done] (0 to 1), a slow light passing over it,
 * and breathes, whole, while [waits]. Neither: it fades out.
 */
@Composable
fun FillingLine(done: Float?, waits: Boolean, modifier: Modifier = Modifier) {
    val palette = LocalPalette.current
    AnimatedVisibility(waits || done != null, modifier, enter = fadeIn(Motion.spec(Motion.PANEL)), exit = fadeOut(Motion.spec(Motion.PANEL))) {
        // Each line starts from what it is first given; fading out, it keeps the last.
        var last by remember { mutableStateOf(0f) }
        if (waits) last = 1f else if (done != null) last = done
        val width by animateFloatAsState(last, tween(Motion.PANEL, easing = LinearEasing), label = "line width")
        val breath = breathing(waits)
        // It goes on in blue, and is orange while it waits for the user.
        val ink by animateColorAsState(if (waits) palette.wait else palette.run, Motion.spec(Motion.PANEL), label = "line ink")
        val light by rememberInfiniteTransition(label = "light").animateFloat(
            initialValue = 0f,
            targetValue = 1f,
            animationSpec = infiniteRepeatable(tween(Motion.SHEEN, easing = Motion.EaseOut)),
            label = "light",
        )
        Canvas(
            Modifier.fillMaxWidth().height(2.dp).semantics {
                if (!waits && done != null) progressBarRangeInfo = ProgressBarRangeInfo(done, 0f..1f)
            },
        ) {
            val filled = Size(size.width * width, size.height)
            drawRect(palette.line2)
            drawRect(ink, size = filled, alpha = breath)
            if (!waits && filled.width > 0) {
                // From before its start to after its end.
                val at = filled.width * (2 * light - 1)
                val glow = palette.bg.copy(alpha = 0.55f)
                val none = palette.bg.copy(alpha = 0f)
                val from = at.coerceAtLeast(0f)
                val to = (at + filled.width).coerceAtMost(filled.width)
                if (to > from) {
                    drawRect(Brush.horizontalGradient(listOf(none, glow, none), startX = at, endX = at + filled.width), Offset(from, 0f), Size(to - from, size.height))
                }
            }
        }
    }
}
