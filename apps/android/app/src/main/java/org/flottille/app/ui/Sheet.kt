package org.flottille.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import org.flottille.app.face.LocalInSight

/** The sheets open in a page, by when each was opened: the last one is in front. */
@Stable
internal class Sheets {
    private val open = mutableStateMapOf<Any, Int>()

    /** The one in sight: the others wait under the screen for it to close. */
    val front: Any? get() = open.maxByOrNull { it.value }?.key

    /** [sheet] opens over the others, or where it was ([rank]) before the page was made again; its rank. */
    fun opened(sheet: Any, rank: Int): Int {
        val its = if (rank > 0) rank else (open.values.maxOrNull() ?: 0) + 1
        open[sheet] = its
        return its
    }

    fun closed(sheet: Any) {
        open.remove(sheet)
    }
}

/** How far down a sheet is dragged before it closes once let go. */
private val LET_GO = 90.dp

/**
 * A panel that rises from the bottom over a scrim, over [Motion.PANEL], and goes down again: the
 * tree of a session, the choice of its mode. It stands at the end of the page it is of, whatever else may
 * open there: a second sheet takes the place of the one in sight, which goes down as it was and is given
 * back when that one closes. [onClose] is its Close button, the scrim's tap, its head dragged down and
 * Android's Back, unless [onBack] goes back within the panel; [aside] a word said beside the title
 * (`Read only`). [tag] names the panel for the tests.
 */
@Composable
fun Sheet(
    visible: Boolean,
    title: String,
    tag: String,
    onClose: () -> Unit,
    aside: String? = null,
    onBack: (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val palette = LocalPalette.current
    val focus = LocalFocusManager.current
    val sheets = LocalLayer.current.sheets
    val close by rememberUpdatedState(onClose)
    val me = remember { Any() }
    val slide = remember { Slide(if (visible) 0f else 1f) }
    var rank by rememberSaveable { mutableIntStateOf(0) }
    DisposableEffect(visible, sheets) {
        if (visible) {
            // The keyboard was what is under it's, and would leave it no room.
            if (rank == 0) focus.clearFocus()
            rank = sheets.opened(me, rank)
        } else {
            rank = 0
        }
        onDispose { sheets.closed(me) }
    }
    val behind = visible && sheets.front.let { it != null && it !== me }
    val out = !visible || behind
    slide.Goes(out)
    val gone by remember { derivedStateOf { slide.at == 1f && !slide.held } }
    if (!visible && gone) return
    val scope = rememberCoroutineScope()
    slide.FollowsBack(enabled = !out && onBack == null && LocalLayer.current.onTop) { close() }
    OnBack(enabled = !out && onBack != null) { onBack?.invoke() }
    // Under the screen, it is neither touched nor read, and what it holds stays.
    val away = behind && gone
    Box(
        Modifier
            .fillMaxSize()
            .layout { measurable, constraints ->
                val sheet = measurable.measure(constraints)
                layout(sheet.width, sheet.height) { if (!away) sheet.place(0, 0) }
            }
            .then(if (away) Modifier.clearAndSetSemantics {} else Modifier)
            .scrim({ 1f - slide.at }, palette.scrim) { if (!out) close() },
        contentAlignment = Alignment.BottomCenter,
    ) {
        var tall by remember { mutableIntStateOf(0) }
        Column(
            Modifier
                .fillMaxWidth()
                .graphicsLayer { translationY = slide.at * size.height }
                .underToasts(tallest = 600.dp)
                .onSizeChanged { tall = it.height }
                .edged(palette.line)
                // Down to the edge of the screen, under the system's bar.
                .drawBehind { drawRect(palette.bg, topLeft = Offset(0f, size.height), size = size) }
                .background(palette.bg, RoundedCornerShape(topStart = Radius.Sheet, topEnd = Radius.Sheet))
                // A tap on the panel is not one on the scrim; its rows stay their own.
                .takesTaps(leaving = out)
                .testTag(tag)
                .navigationBarsPadding()
                .padding(bottom = Space.Lg),
        ) {
            Column(
                Modifier.pointerInput(Unit) {
                    var down = 0f
                    detectVerticalDragGestures(
                        onDragStart = { down = 0f },
                        onDragEnd = {
                            if (down > LET_GO.toPx()) close()
                            slide.letGo()
                        },
                        onDragCancel = { slide.letGo() },
                    ) { change, by ->
                        change.consume()
                        down += by
                        slide.follow(down / maxOf(tall, 1), scope.coroutineContext)
                    }
                },
            ) {
                Box(Modifier.fillMaxWidth().padding(top = Space.Sm), contentAlignment = Alignment.Center) {
                    Box(Modifier.size(width = 38.dp, height = 4.dp).background(palette.line2, CircleShape))
                }
                Row(
                    Modifier.fillMaxWidth().padding(start = Space.Xl, end = Space.Sm),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Label(title, style = Type.Title, modifier = Modifier.weight(1f))
                    if (aside != null) Label(aside, style = Type.Small, color = palette.faint)
                    IconButton(Icons.Close, "Close", onClose)
                }
            }
            CompositionLocalProvider(LocalInSight provides (LocalInSight.current && !away)) { content() }
        }
    }
}
