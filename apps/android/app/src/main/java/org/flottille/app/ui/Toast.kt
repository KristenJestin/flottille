package org.flottille.app.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.offset
import kotlin.math.max

/**
 * Where a toast stands (#2576): over the controls at the bottom of the screen, never on them. The
 * screens say where theirs start, by [toastOver] and [toastAbove]; the toast stands over the highest.
 */
class ToastPlace {
    /** The bottom of the screen, above the system's bar and the keyboard, and the room over it. */
    internal var floor by mutableFloatStateOf(0f)
    internal var tall by mutableIntStateOf(0)

    /** How high the toast is now, as it unfolds and folds away. */
    internal var height by mutableIntStateOf(0)

    /** The edges it stands over, from the top of the screen: of the pages, and of the open sheets. */
    internal val pages = mutableStateMapOf<Any, Float>()
    internal val sheets = mutableStateMapOf<Any, Float>()

    /** How far the highest of [edges] is over the bottom of the screen. */
    internal fun lift(edges: Map<Any, Float>): Float = edges.values.minOrNull()?.let { (floor - it).coerceAtLeast(0f) } ?: 0f

    /** The room the toast takes, with the gap over and under it, which come and go with it. */
    internal fun room(density: Density): Int = height + minOf(height, with(density) { Space.Lg.roundToPx() } * 2)
}

/** The app's [ToastPlace]. */
val LocalToastPlace = staticCompositionLocalOf { ToastPlace() }

/** A result, as a toast that says [words], drawn over the screens: it moves with what it stands over. */
@Composable
fun ToastOver(words: String?, failed: Boolean) {
    val place = LocalToastPlace.current
    val lift by animateFloatAsState(max(place.lift(place.pages), place.lift(place.sheets)), Motion.spec(Motion.PANEL), label = "toast lift")
    Box(
        Modifier.fillMaxSize().onGloballyPositioned {
            place.floor = it.positionInRoot().y + it.size.height
            place.tall = it.size.height
        },
    ) {
        Box(
            Modifier
                .align(Alignment.BottomCenter)
                .offset {
                    // A sheet that rises pushes it: it is never behind the sheet's own edge.
                    val up = Space.Lg.roundToPx() + max(lift, place.lift(place.sheets)).toInt()
                    IntOffset(0, -up.coerceAtMost((place.tall - place.height).coerceAtLeast(0)))
                }
                .padding(horizontal = Space.Lg)
                .onSizeChanged { place.height = it.height },
        ) { Message(words, tag = "toast", failed = failed) }
        Said(words, failed)
    }
}

/**
 * What a screen reader says of the toast as it comes (#2594): a failure at once, a success after what
 * is being said. It is always there, as only a change of a region already there is announced; and
 * apart from the toast, as one that unfolds, folds away or moves would be announced again each time.
 */
@Composable
private fun Said(words: String?, failed: Boolean) {
    Box(
        // Nothing is drawn, but a region with no size is no region.
        Modifier.size(1.dp).semantics {
            liveRegion = if (words != null && failed) LiveRegionMode.Assertive else LiveRegionMode.Polite
            if (words != null) contentDescription = words
        },
    )
}

/**
 * The part of a page over its controls at the bottom (a composer, a bar of buttons): the toast
 * stands at the bottom of it, and what it holds makes room meanwhile, so that the last of it stays
 * in sight. A page that is no longer [shown] has no say.
 */
@Composable
fun Modifier.toastOver(shown: Boolean = true): Modifier {
    val place = LocalToastPlace.current
    return edge(place, place.pages, shown) { it.size.height.toFloat() }.layout { measurable, constraints ->
        // None to make for a toast that a sheet holds higher.
        val higher = (place.lift(place.sheets) - place.lift(place.pages)).coerceAtLeast(0f).toInt()
        val room = (place.room(this) - higher).coerceIn(0, constraints.maxHeight)
        val held = measurable.measure(constraints.offset(vertical = -room))
        layout(held.width, held.height + room) { held.place(0, 0) }
    }
}

/**
 * A panel at the bottom of the screen, [tallest] at most: the toast stands over it. One that leaves
 * no room over it gives the toast its room while it is there, so its title and Close stay in sight.
 */
@Composable
internal fun Modifier.toastAbove(tallest: Dp): Modifier {
    val place = LocalToastPlace.current
    return edge(place, place.sheets, true) { 0f }.layout { measurable, constraints ->
        val most = minOf(tallest.roundToPx(), constraints.maxHeight - place.room(this)).coerceAtLeast(0)
        val panel = measurable.measure(constraints.copy(minHeight = 0, maxHeight = most))
        layout(panel.width, panel.height) { panel.place(0, 0) }
    }
}

/** Keeps in [edges] where this is on the screen, [down] from its own top, while it is [shown]. */
@Composable
private fun Modifier.edge(
    place: ToastPlace,
    edges: MutableMap<Any, Float>,
    shown: Boolean,
    down: (LayoutCoordinates) -> Float,
): Modifier {
    val mine = remember { Any() }
    DisposableEffect(place, shown) { onDispose { edges.remove(mine) } }
    return if (shown) onGloballyPositioned { edges[mine] = it.positionInRoot().y + down(it) } else this
}
