package org.flottille.app

import android.app.Activity
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animate
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.dismiss
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import androidx.core.view.WindowCompat
import androidx.lifecycle.ViewModel
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Palette
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type

/** The corners of a picture where it stands in a message. */
internal val CORNER = 12.dp

/** How far a double tap zooms. */
private const val ZOOM = 2.5f

/** How far a picture is dragged before it goes back to its place once let go. */
private val LET_GO = 90.dp

/** How far it is dragged for what is behind it to show the most, and how dark that stays. */
private val DIM_OVER = 400.dp
private const val DIMMEST = 0.3f

/** A picture open over the app: the picture [number] of the [of] its message has, [name] when it is known, and the place it grew [from]. */
class OpenPicture(val image: ImageBitmap, val number: Int, val of: Int, val name: String, val from: String) {
    /** Whether it filled the screen already: made again (a rotation), it does not grow again. */
    internal var grown = false
}

/**
 * The picture open over the whole app, and where the pictures of the messages stand, which one grows
 * from and goes back to. A model, which a rotation keeps: a picture is turned to be seen larger.
 */
class PictureViewer : ViewModel() {
    var shown by mutableStateOf<OpenPicture?>(null)
        private set
    internal var closing by mutableStateOf(false)
        private set
    private val places = mutableMapOf<String, LayoutCoordinates>()

    fun open(picture: OpenPicture) {
        closing = false
        shown = picture
    }

    /** Sends the picture back to its place. */
    fun close() {
        closing = shown != null
    }

    internal fun closed() {
        shown = null
        closing = false
    }

    internal fun stands(spot: String, at: LayoutCoordinates) {
        places[spot] = at
    }

    internal fun left(spot: String, at: LayoutCoordinates?) {
        if (places[spot] === at) places -= spot
    }

    /** Where [spot] is now, whole even when it is partly scrolled away; null when it is drawn no more. */
    internal fun place(spot: String): Rect? = places[spot]?.takeIf { it.isAttached }?.let { Rect(it.positionInRoot(), it.size.toSize()) }

    internal fun inSight(spot: String): Boolean = places[spot]?.takeIf { it.isAttached }?.boundsInRoot()?.isEmpty == false
}

/** The app's viewer (`FlottilleApp`), which the pictures of the messages open in. */
val LocalPictureViewer = staticCompositionLocalOf { PictureViewer() }

/** Tells [viewer] where the picture [spot] stands. */
internal fun Modifier.placed(viewer: PictureViewer, spot: String): Modifier = composed {
    val at = remember(viewer, spot) { arrayOf<LayoutCoordinates?>(null) }
    DisposableEffect(viewer, spot) { onDispose { viewer.left(spot, at[0]) } }
    Modifier.onGloballyPositioned {
        at[0] = it
        viewer.stands(spot, it)
    }
}

/**
 * A picture over the whole screen, the system's bars included (#2462): it grows from its place in the
 * message, and goes back there with its cross, Back or a drag. A double tap zooms and one tap hides or
 * shows its bar. Drawn over the app's own page, on black in both themes.
 */
@Composable
internal fun PictureLayer(viewer: PictureViewer) {
    val open = viewer.shown ?: return
    key(open) {
        CompositionLocalProvider(LocalPalette provides Palette.Dark) { Opened(viewer, open) }
    }
}

@Composable
private fun Opened(viewer: PictureViewer, open: OpenPicture) {
    val palette = LocalPalette.current
    val scope = rememberCoroutineScope()
    val grow = remember { Animatable(if (open.grown) 1f else 0f) }
    var zoom by remember { mutableFloatStateOf(1f) }
    var moved by remember { mutableStateOf(Offset.Zero) }
    // What a double tap goes to, said while it is on its way.
    var zoomed by remember { mutableStateOf(false) }
    // It fades in as the picture grows.
    var bar by remember { mutableStateOf(open.grown) }
    val settling = remember { arrayOf<Job?>(null) }
    val title = if (open.of > 1) "Image ${open.number} of ${open.of}" else "Image ${open.number}"

    fun settle(toZoom: Float, to: Offset) {
        settling[0]?.cancel()
        settling[0] = scope.launch {
            val (fromZoom, from) = zoom to moved
            animate(0f, 1f, animationSpec = Motion.spec(Motion.PANEL)) { at, _ ->
                zoom = fromZoom + (toZoom - fromZoom) * at
                moved = lerp(from, to, at)
            }
        }
    }

    /** The picture whole on a [screen], as it is zoomed and moved. */
    fun whole(screen: Size, zoom: Float, moved: Offset): Rect {
        val fit = minOf(screen.width / open.image.width, screen.height / open.image.height) * zoom
        val size = Size(open.image.width * fit, open.image.height * fit)
        return Rect(Offset((screen.width - size.width) / 2, (screen.height - size.height) / 2) + moved, size)
    }

    /** [moved], kept where a picture zoomed still fills what it can of the [screen]. */
    fun held(screen: Size, zoom: Float, moved: Offset): Offset {
        val size = whole(screen, zoom, Offset.Zero).size
        val (x, y) = maxOf(0f, (size.width - screen.width) / 2) to maxOf(0f, (size.height - screen.height) / 2)
        return Offset(moved.x.coerceIn(-x, x), moved.y.coerceIn(-y, y))
    }

    fun turnZoom(screen: Size, at: Offset) {
        zoomed = !zoomed
        // What was tapped stays under the finger, as far as the picture's edges let it.
        val centre = Offset(screen.width / 2, screen.height / 2)
        if (zoomed) settle(ZOOM, held(screen, ZOOM, (centre - at) * (ZOOM - 1))) else settle(1f, Offset.Zero)
    }

    LaunchedEffect(viewer.closing) {
        if (viewer.closing) {
            settling[0]?.cancel()
            grow.animateTo(0f, Motion.spec(Motion.PANEL))
            viewer.closed()
        } else if (!open.grown) {
            bar = true
            grow.animateTo(1f, Motion.spec(Motion.PANEL))
            open.grown = true
        }
    }
    BackHandler { viewer.close() }
    // The system's bars are over black: their icons are light while it is open.
    val view = LocalView.current
    DisposableEffect(view) {
        val window = (view.context as? Activity)?.window
        val bars = window?.let { WindowCompat.getInsetsController(it, view) }
        val (status, navigation) = bars?.isAppearanceLightStatusBars to bars?.isAppearanceLightNavigationBars
        bars?.isAppearanceLightStatusBars = false
        bars?.isAppearanceLightNavigationBars = false
        onDispose {
            bars?.isAppearanceLightStatusBars = status == true
            bars?.isAppearanceLightNavigationBars = navigation == true
        }
    }

    Box(Modifier.fillMaxSize().testTag("picture-viewer").semantics { paneTitle = title }) {
        Box(
            Modifier
                .fillMaxSize()
                .drawBehind {
                    val dim = if (zoomed) 1f else maxOf(DIMMEST, 1f - abs(moved.y) / DIM_OVER.toPx())
                    drawRect(Color.Black, alpha = grow.value * dim)
                }
                .pointerInput(open) {
                    detectTapGestures(
                        onDoubleTap = { at -> if (!viewer.closing) turnZoom(size.toSize(), at) },
                        onTap = { bar = !bar },
                    )
                }
                .pointerInput(open) {
                    val back = {
                        if (!zoomed && !viewer.closing) {
                            if (abs(moved.y) > LET_GO.toPx()) viewer.close() else settle(1f, Offset.Zero)
                        }
                    }
                    detectDragGestures(onDragEnd = back, onDragCancel = back) { change, by ->
                        change.consume()
                        if (viewer.closing) return@detectDragGestures
                        settling[0]?.cancel()
                        // A finger may catch the zoom on its way: it is whole or it is zoomed.
                        zoom = if (zoomed) ZOOM else 1f
                        moved = if (zoomed) held(size.toSize(), zoom, moved + by) else Offset(0f, moved.y + by.y)
                    }
                }
                .testTag("picture-surface")
                .semantics {
                    contentDescription = pictureSaid(open.number, open.name)
                    role = Role.Image
                    stateDescription = if (zoomed) "Zoomed in" else "Whole"
                    onClick(if (bar) "Hide the bar" else "Show the bar") {
                        bar = !bar
                        true
                    }
                    dismiss {
                        viewer.close()
                        true
                    }
                    customActions = listOf(
                        CustomAccessibilityAction(if (zoomed) "Zoom out" else "Zoom in") {
                            val screen = Size(view.width.toFloat(), view.height.toFloat())
                            turnZoom(screen, Offset(screen.width / 2, screen.height / 2))
                            true
                        },
                    )
                },
        ) {
            Image(
                open.image,
                null,
                Modifier
                    .layout { measurable, limits ->
                        val whole = whole(Size(limits.maxWidth.toFloat(), limits.maxHeight.toFloat()), zoom, moved)
                        val place = viewer.place(open.from)
                        val at = if (place == null) whole else lerp(place, whole, grow.value)
                        val drawn = measurable.measure(Constraints.fixed(at.width.roundToInt().coerceAtLeast(1), at.height.roundToInt().coerceAtLeast(1)))
                        layout(limits.maxWidth, limits.maxHeight) { drawn.place(at.left.roundToInt(), at.top.roundToInt()) }
                    }
                    .graphicsLayer {
                        // Its place is drawn no more: it fades where it is.
                        if (viewer.place(open.from) == null) alpha = grow.value
                        clip = true
                        shape = RoundedCornerShape(CORNER * (1f - grow.value))
                    }
                    .testTag("picture-open"),
                contentScale = ContentScale.Crop,
            )
        }
        AnimatedVisibility(
            visible = bar && !viewer.closing,
            enter = fadeIn(Motion.spec(Motion.PANEL)),
            exit = fadeOut(Motion.spec(Motion.HOVER)),
        ) {
            Row(
                Modifier
                    .fillMaxWidth()
                    // A picture as tall as the screen goes under the bar, whose words stay readable.
                    .background(Brush.verticalGradient(listOf(Color.Black.copy(alpha = 0.7f), Color.Transparent)))
                    .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
                    .testTag("picture-bar")
                    .padding(horizontal = Space.Sm, vertical = Space.Snug),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(Icons.Close, "Close", { viewer.close() }, modifier = Modifier.testTag("picture-close"))
                Column(Modifier.weight(1f).padding(start = Space.Xs)) {
                    BasicText(title, style = Type.Body.copy(color = palette.text), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (open.name.isNotEmpty()) {
                        BasicText(open.name, style = Type.Label.copy(color = palette.mute), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}
