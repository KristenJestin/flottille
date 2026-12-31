package org.flottille.app.ui

import androidx.activity.compose.BackHandler
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.core.animate
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.toRect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.GraphicsLayerScope
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import java.io.Serializable
import kotlin.coroutines.CoroutineContext
import kotlinx.coroutines.currentCoroutineContext
import org.flottille.app.face.LocalInSight

// How one moves in the app: pages over the first one, each from the right, or from the bottom for a form.
//
//   data class Notebook(val bot: String) : Page { @Composable override fun Content(back: () -> Unit) { … } }
//   LocalPages.current.open(Notebook("b1"))
//
// A page is a value that draws itself, so nothing lists them and none knows the others. Those under the
// one in sight stay as they were left, words and scroll included; what is to outlive a rotation or the
// process is in `rememberSaveable`, or in the drafts. A sheet is `Sheet` (`Sheet.kt`), in the page it is of.

/** A page: what it shows, kept through a rotation and the end of the process, and how it is drawn. */
interface Page : Serializable {
    /** A form: it rises from the bottom, over what is under it, which stays in sight at the top. */
    val rises: Boolean get() = false

    /** Draws it; [back] leaves this page, wherever it is by then. */
    @Composable
    fun Content(back: () -> Unit)
}

/** What slides in and out of the screen, and follows the finger between: [at] is 0 in its place, 1 out of sight. */
@Stable
internal class Slide(at: Float) {
    var at by mutableFloatStateOf(at)
        private set

    /** The finger has it. */
    var held by mutableStateOf(false)
        private set

    /** The finger is at [to]; with the system's animations off nothing moves until it lets go. */
    fun follow(to: Float, motion: CoroutineContext) {
        held = true
        if (motion[MotionDurationScale]?.scaleFactor != 0f) at = to.coerceIn(0f, 1f)
    }

    fun letGo() {
        held = false
    }

    /** Brings it to its place, or [out], from where it is; [onThere] once it is. */
    @Composable
    fun Goes(out: Boolean, onThere: () -> Unit = {}) {
        LaunchedEffect(out, held) {
            if (held) return@LaunchedEffect
            val to = if (out) 1f else 0f
            if (at != to) animate(at, to, animationSpec = Motion.spec(Motion.PANEL)) { value, _ -> at = value }
            onThere()
        }
    }

    /** Android's own back: it follows the gesture, comes back when it is given up, and [onBack] once it is done. */
    @Composable
    fun FollowsBack(enabled: Boolean, onBack: () -> Unit) {
        val done by rememberUpdatedState(onBack)
        PredictiveBackHandler(enabled) { gesture ->
            try {
                gesture.collect { follow(it.progress, currentCoroutineContext()) }
                done()
            } finally {
                letGo()
            }
        }
    }
}

/** A page of the stack; [id] is its own, two pages may be of one value. */
@Stable
internal class Opened(val id: Int, val page: Page, at: Float) {
    val slide = Slide(at)

    /** It goes away, still drawn. */
    var leaving by mutableStateOf(false)

    /** It gives way to the page over it, and goes once that one is in: no way back leads to it. */
    var replaced by mutableStateOf(false)

    /** It hides all that is under it. */
    val whole get() = !leaving && !slide.held && slide.at == 0f
}

/** The pages open over the first one, the last one in sight. */
@Stable
class Pages internal constructor(opened: List<Opened>) {
    constructor(vararg pages: Page) : this(pages.mapIndexed { id, page -> Opened(id, page, 0f) })

    internal val all = mutableStateListOf<Opened>().apply { addAll(opened) }
    private var next = (opened.maxOfOrNull { it.id } ?: -1) + 1
    private val kept get() = all.filter { !it.leaving && !it.replaced }

    /** The page in sight; none, the first one is. */
    val top: Page? get() = shown?.page
    internal val shown get() = kept.lastOrNull()

    /** Opens [page] over the others; one that is open already is gone back to. */
    fun open(page: Page) {
        val there = kept.lastOrNull { it.page == page }
        if (there != null) leaveOver(there) else all.add(Opened(next++, page, 1f))
    }

    /** Opens [page] in place of the one in sight, which made it: no way back leads to that one. */
    fun openInstead(page: Page) = opening(page) { listOfNotNull(it.lastOrNull()) }

    /** Opens [page] straight over the first page, whatever was open: its way back leads home. */
    fun openFromHome(page: Page) = opening(page) { it }

    private fun opening(page: Page, gone: (List<Opened>) -> List<Opened>) {
        val before = gone(kept)
        open(page)
        val opened = shown
        before.filter { it !== opened && !it.leaving }.forEach { it.replaced = true }
        if (opened?.whole == true) settled()
    }

    /** Nothing is open any more, at once. */
    fun clear() = all.clear()

    internal fun close(page: Opened) {
        if (page.leaving) return
        if (page !== shown) {
            all.remove(page)
            return
        }
        settled()
        page.leaving = true
    }

    /** The one in sight leaves, those between it and [there] with it, never seen. */
    private fun leaveOver(there: Opened) {
        settled()
        val over = kept.takeLastWhile { it !== there }
        all.removeAll(over.dropLast(1))
        over.lastOrNull()?.leaving = true
    }

    /** [page] is where it went: out, it is no more; in, what gave way to it goes. */
    internal fun there(page: Opened) {
        if (page.leaving) all.remove(page) else if (page === shown) settled()
    }

    private fun settled() {
        all.removeAll { it.replaced }
    }

    companion object {
        /** The pages and their numbers, by which what each kept is found again. */
        val Saver = listSaver<Pages, Any>(
            save = { pages -> pages.kept.flatMap { listOf(it.id, it.page) } },
            restore = { saved -> Pages(saved.chunked(2).map { (id, page) -> Opened(id as Int, page as Page, 0f) }) },
        )
    }
}

/** The app's [Pages]. */
val LocalPages = compositionLocalOf { Pages() }

/** The page something is drawn in: whether it is the one in sight, and the sheets open in it. */
internal class Layer(val onTop: Boolean = true, val sheets: Sheets = Sheets())

internal val LocalLayer = compositionLocalOf { Layer() }

/** Android's Back for what is open within a page, while that page is the one in sight. */
@Composable
fun OnBack(enabled: Boolean = true, onBack: () -> Unit) = BackHandler(enabled && LocalLayer.current.onTop, onBack)

/** How far the page under another one steps aside, of the width, and how small it gets under a form. */
private const val ASIDE = 0.26f
private const val SMALLER = 0.05f

/** What is left in sight over a form, under the system's bar. */
private val PEEK = 6.dp

/** The first page, [home], and the [pages] over it. */
@Composable
fun PageStack(pages: Pages, home: @Composable () -> Unit) {
    val palette = LocalPalette.current
    CompositionLocalProvider(LocalPages provides pages) {
        Box(Modifier.fillMaxSize().background(palette.side)) {
            Under(pages, null) {
                Box(Modifier.fillMaxSize().background(palette.side).windowInsetsPadding(WindowInsets.safeDrawing)) { home() }
            }
            pages.all.toList().forEach { opened -> key(opened.id) { Over(pages, opened) } }
        }
    }
}

/** A page of the stack, which slides in and out. */
@Composable
private fun Over(pages: Pages, opened: Opened) {
    val palette = LocalPalette.current
    val focus = LocalFocusManager.current
    val slide = opened.slide
    slide.Goes(out = opened.leaving) { pages.there(opened) }
    // Before what the page holds: what is open in it goes first.
    slide.FollowsBack(enabled = pages.shown === opened) { pages.close(opened) }
    // The keyboard was the other page's.
    DisposableEffect(opened.leaving) {
        focus.clearFocus()
        onDispose {}
    }
    Under(pages, opened) {
        if (opened.page.rises) {
            Box(Modifier.fillMaxSize().scrim({ 1f - slide.at }, palette.scrim) { pages.close(opened) }) {
                Box(
                    Modifier
                        .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top))
                        .padding(top = PEEK)
                        .graphicsLayer { translationY = slide.at * size.height }
                        .edged(palette.line)
                        // Cut as it is drawn, not as a layer: a tap would be looked for in the shape, which the
                        // tests' drawing (Robolectric's, unless it is the native one) cannot tell.
                        .drawWithCache {
                            val corner = CornerRadius(Radius.Sheet.toPx())
                            val shape = Path().apply { addRoundRect(RoundRect(size.toRect(), topLeft = corner, topRight = corner)) }
                            onDrawWithContent { clipPath(shape) { this@onDrawWithContent.drawContent() } }
                        },
                ) { Ground(opened, pages) }
            }
        } else {
            Box(
                Modifier.graphicsLayer {
                    translationX = slide.at * size.width
                    shadowElevation = 14.dp.toPx()
                    ambientShadowColor = palette.shade
                    spotShadowColor = palette.shade
                    clip = true
                },
            ) { Ground(opened, pages) }
        }
    }
}

@Composable
private fun Ground(opened: Opened, pages: Pages) {
    Box(Modifier.fillMaxSize().background(LocalPalette.current.bg).takesTaps(leaving = opened.leaving).windowInsetsPadding(WindowInsets.safeDrawing)) {
        opened.page.Content { pages.close(opened) }
    }
}

/**
 * What [opened] is drawn in (none: the first page), under those over it: it steps aside and darkens as the
 * next one comes. Hidden whole, it is neither drawn, touched nor read, and what it holds stays.
 */
@Composable
private fun Under(pages: Pages, opened: Opened?, content: @Composable BoxScope.() -> Unit) {
    val palette = LocalPalette.current
    val over by remember(pages, opened) { derivedStateOf { pages.all.toList().let { it.drop(it.indexOf(opened) + 1) } } }
    val behind by remember(pages, opened) { derivedStateOf { over.any { it.whole } } }
    // A form leaves the page under it in sight.
    val hidden by remember(pages, opened) { derivedStateOf { over.any { it.whole && !it.page.rises } } }
    val sheets = remember { Sheets() }
    val onTop = pages.shown === opened
    val layer = remember(onTop) { Layer(onTop, sheets) }
    fun GraphicsLayerScope.aside() {
        val next = over.firstOrNull() ?: return
        val by = 1f - next.slide.at
        if (!next.page.rises) {
            translationX = -ASIDE * by * size.width
        } else if (opened == null) {
            scaleX = 1f - SMALLER * by
            scaleY = scaleX
        }
    }
    Box(
        Modifier
            .fillMaxSize()
            .layout { measurable, constraints ->
                val page = measurable.measure(constraints)
                layout(page.width, page.height) { if (!hidden) page.placeWithLayer(0, 0) { aside() } }
            }
            .drawWithContent {
                drawContent()
                val next = over.firstOrNull()
                if (next != null && !next.page.rises) drawRect(palette.scrim, alpha = 1f - next.slide.at)
            }
            .then(if (hidden) Modifier.clearAndSetSemantics {} else Modifier),
    ) {
        CompositionLocalProvider(LocalLayer provides layer, LocalInSight provides (LocalInSight.current && !behind)) { content() }
    }
}

/** The dark over what is under a sheet or a form, as strong as [by], over the system's bars too; a tap on it is [onTap]. */
@Composable
internal fun Modifier.scrim(by: () -> Float, colour: Color, onTap: () -> Unit): Modifier {
    val tapped by rememberUpdatedState(onTap)
    // The page has the bars' room around it: the dark goes past its edges, and the screen's cut it.
    return drawBehind { drawRect(colour, topLeft = Offset(-size.width, -size.height), size = size * 3f, alpha = by()) }
        // A tap with no semantics: a clickable scrim would merge the panel into itself, and its own
        // button is the way out for a screen reader.
        .pointerInput(Unit) { detectTapGestures { tapped() } }
}

/** The hair line over what rises from the bottom, along its corners. */
internal fun Modifier.edged(colour: Color): Modifier = drawBehind {
    translate(top = -1.dp.toPx()) { drawRoundRect(colour, cornerRadius = CornerRadius(Radius.Sheet.toPx())) }
}

/** No tap goes through to what is under; [leaving], it takes them all: a second tap on Back is not the next page's. */
@Composable
internal fun Modifier.takesTaps(leaving: Boolean): Modifier = pointerInput(leaving) {
    if (!leaving) return@pointerInput detectTapGestures { }
    awaitPointerEventScope {
        while (true) awaitPointerEvent(PointerEventPass.Initial).changes.forEach { it.consume() }
    }
}
