package org.flottille.app.face

import androidx.compose.animation.core.withInfiniteAnimationFrameNanos
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size as sized
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Canvas as PictureCanvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.semantics.SemanticsPropertyReceiver
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import org.flottille.core.BotReaction
import org.flottille.core.FaceDrawing
import org.flottille.core.FaceLife
import org.flottille.core.FaceLook
import org.flottille.core.FaceTick

/** What a face says, by its expression's name, for the tests: a screen reader hears the state in words beside it. */
val FaceExpressionKey = SemanticsPropertyKey<String>("FaceExpression")
private var SemanticsPropertyReceiver.faceExpression by FaceExpressionKey

/** What a face looks like, for the tests. */
val FaceLookKey = SemanticsPropertyKey<FaceLook>("FaceLook")
private var SemanticsPropertyReceiver.faceLook by FaceLookKey

/** Told of each tick a face asks its life for: the tests count them, and what they draw. None in the app. */
internal val LocalFaceTicks = staticCompositionLocalOf<((FaceTick) -> Unit)?> { null }

/** Whether what is composed here is in sight, and not a page behind another. */
val LocalInSight = compositionLocalOf { true }

/**
 * The time between two ticks, in ns: a face is drawn thirty times a second at most, whatever the
 * screen's rate, and all of them on the same ticks (the window's `clock.rs`); at every other one while
 * what moves is slow.
 */
private const val TICK = 33_333_334L

/** How long before its tick a face waits for the screen's frames again: a delay ends a little late. */
private const val EARLY = 4_000_000L

/** A life the faces of one id draw, each at its own size: they do the same at the same moment. */
private class Lived(val life: FaceLife) {
    /** Its time 0, in the time of the screen's frames: the first frame of its first face. */
    var epoch: Long = -1

    /** Its time as a face last drew it. */
    var t: Double = 0.0

    /** The last reaction it was given: one that came before its first face was composed is not played. */
    var reacted: Long? = null

    /** How many faces draw it: it goes with the last. */
    var faces = 0
}

/** The lives of the faces composed, by their id. Read and written on the main thread alone. */
private val lives = HashMap<String, Lived>()

/**
 * A drawing as paths, each filled in its colour, in a square of [side] px, kept from one drawing to the
 * next: they are rewound, not made again. They are in px, and the canvas is not scaled: Android's
 * renderer rounds a path's points to a quarter of its own unit, which would dent one in the face's.
 */
private class Painted(private val side: Float) {
    private val paths = ArrayList<Path>()
    private val paint = Paint()
    private var drawing: FaceDrawing? = null

    fun set(drawing: FaceDrawing) {
        this.drawing = drawing
        val unit = side / drawing.side
        while (paths.size < drawing.fills.size) paths.add(Path())
        for ((fill, path) in drawing.fills.zip(paths)) {
            path.rewind()
            path.fillType = PathFillType.EvenOdd
            for (points in fill.outlines) {
                for (i in points.indices step 2) {
                    val x = points[i] * unit
                    val y = points[i + 1] * unit
                    if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
                }
                path.close()
            }
        }
    }

    fun on(canvas: PictureCanvas) {
        val drawing = drawing ?: return
        if (drawing.dim < 1f) canvas.saveLayer(Rect(0f, 0f, side, side), Paint().apply { alpha = drawing.dim })
        for ((fill, path) in drawing.fills.zip(paths)) {
            paint.color = Color(fill.colour)
            canvas.drawPath(path, paint)
        }
        if (drawing.dim < 1f) canvas.restore()
    }
}

/**
 * What a face remembers: the life it draws, and what is on screen. Only [version] is state, read by the
 * canvas alone: a frame of the face draws its layer again and nothing around it is composed or laid out
 * again. A tick on which nothing moved draws nothing.
 */
private class FaceHolder(val lived: Lived, private val side: Float, px: Float) {
    val life = lived.life
    val painted = Painted(px)

    /** When it was last drawn, in the time of the screen's frames. */
    var drawn: Long = 0
    var still = false
    var ticks: ((FaceTick) -> Unit)? = null
    var version by mutableIntStateOf(0)
        private set
    private var drawings = 0

    /** The last reaction that came while it was out of sight: it is not played as it is seen again. */
    var missed: Long? = null

    /** What the life said last: the first is there for the first frame, what its other faces show. */
    var last: FaceTick = life.tick(side, lived.t, still = false, has = 0).also(::show)
        private set

    fun at(nanos: Long): Double {
        if (lived.epoch < 0) lived.epoch = nanos
        return (nanos - lived.epoch) / 1e9
    }

    /**
     * Draws the face at the first tick after [from], a time of the screen's frames. [waits]: with a delay
     * until then, not by asking each frame of the screen (a change does ask them: it ends, and a test's
     * clock waits for it). [lasting]: an act, an infinite animation, which a test's clock does not wait
     * for.
     */
    suspend fun drawAfter(from: Long, waits: Boolean, lasting: Boolean) {
        val pace = if (last.atEase) TICK * 2 else TICK
        val at = (from / pace + 1) * pace
        if (waits) delay(((at - drawn - EARLY) / 1_000_000).coerceAtLeast(0))
        val frame = { nanos: Long ->
            val due = nanos >= at
            if (due) tick(nanos)
            due
        }
        while (!(if (lasting) withInfiniteAnimationFrameNanos(frame) else withFrameNanos(frame))) Unit
    }

    /** The time of the screen's frames at [t], one of the face's own. */
    fun nanosOf(t: Double): Long = lived.epoch + (t * 1e9).toLong()

    fun tick(nanos: Long) {
        drawn = nanos
        lived.t = at(nanos)
        last = life.tick(side, lived.t, still, last.nth).also(::show)
    }

    private fun show(tick: FaceTick) {
        tick.drawing?.let {
            painted.set(it)
            // Never read here: the first is made while the face is composed, which would then follow it.
            drawings += 1
            version = drawings
        }
        ticks?.invoke(tick)
    }
}

/** A face still, [side] px a side, as a picture: a notification's, where nothing is composed. */
fun facePicture(look: FaceLook, expression: String, side: Int): ImageBitmap {
    val picture = ImageBitmap(side, side)
    FaceLife("picture", expression, look).tick(PICTURE, 0.0, still = true, has = 0).drawing?.let {
        Painted(side.toFloat()).apply { set(it) }.on(PictureCanvas(picture))
    }
    return picture
}

/**
 * A face at rest, for a choice among many: drawn once for its [look], it asks for nothing. Its name is for
 * what holds it to say.
 */
@Composable
fun StillFace(look: FaceLook, side: Dp, modifier: Modifier = Modifier) {
    val px = with(LocalDensity.current) { side.toPx() }
    val painted = remember(look, px) {
        Painted(px).also { painted ->
            FaceLife("still", "awake", look).tick(side.value, 0.0, still = true, has = 0).drawing?.let(painted::set)
        }
    }
    Canvas(modifier.sized(side)) { drawIntoCanvas(painted::on) }
}

/** The size a picture is tuned for, in dp: the largest. */
private const val PICTURE = 128f

/**
 * A face (`docs/bots.md`, "Its face") of [look], whose [expression] (by name) follows a state. What it is
 * over time is the one model's ([FaceLife]): this asks it for its outlines and fills them. Build it with
 * the expression and the look of the moment: a change starts from what is on screen.
 *
 * It lives by acts drawn by chance from its [id], and is drawn only while it moves, thirty times a second
 * at most and fifteen in a slow act; between, a timer wakes it for its next event, cancelled with it when
 * it leaves. One out of sight (scrolled away, on a page behind another, on a screen not shown) asks for
 * nothing. A frame draws the face's own layer again and nothing else of the screen. With the system's
 * animations off, an expression is a still and a change jumps; turned off while it lives, it stops.
 *
 * [since] is when an unread message came, in ms after the epoch: its face is tired ten minutes after,
 * whenever it was first drawn. [reaction] is the last thing that went well or wrong, played once as it
 * comes.
 *
 * [id] is the stable identity of what the face stands for, never a place in a list: its life is
 * seeded by it, and the faces of one id are one life, each at its own size ([side], which tunes it); one
 * that comes into sight joins what the others do.
 */
@Composable
fun Face(
    id: String,
    look: FaceLook,
    expression: String,
    side: Dp,
    modifier: Modifier = Modifier,
    since: Long? = null,
    reaction: BotReaction? = null,
) {
    val px = with(LocalDensity.current) { side.toPx() }
    // A first look is simply there.
    val holder = remember(id, side, px) {
        val lived = lives.getOrPut(id) { Lived(FaceLife(id, expression, look)).apply { reacted = reaction?.nth } }
        FaceHolder(lived, side.value, px)
    }
    DisposableEffect(holder) {
        val lived = holder.lived
        // The last face of it may leave as this one comes.
        lives[id] = lived
        lived.faces += 1
        onDispose {
            lived.faces -= 1
            if (lived.faces == 0) lives.remove(id, lived)
        }
    }
    holder.ticks = LocalFaceTicks.current
    var placed by remember { mutableStateOf(true) }
    val seen = placed && LocalInSight.current
    LaunchedEffect(holder, expression, look, since, reaction, seen) {
        if (!seen) {
            holder.missed = reaction?.nth
            return@LaunchedEffect
        }
        val scale = coroutineContext[MotionDurationScale]
        // Read as state: the system's animations turned off while the face lives stop it.
        snapshotFlow { scale?.scaleFactor == 0f }.collectLatest { still ->
            holder.still = still
            // The first frame anchors the face's time; a change starts on the frame it is seen.
            withFrameNanos { nanos ->
                val t = holder.at(nanos)
                val age = since?.let { (System.currentTimeMillis() - it).coerceAtLeast(0) / 1000.0 } ?: 0.0
                holder.life.tell(expression, t - age, look, t, still)
                if (reaction != null && holder.lived.reacted != reaction.nth && holder.missed != reaction.nth) {
                    holder.lived.reacted = reaction.nth
                    holder.life.react(reaction.error, t, still)
                }
                holder.tick(nanos)
            }
            while (true) {
                val last = holder.last
                if (last.moves) {
                    holder.drawAfter(holder.drawn, waits = !last.changes, lasting = !last.changes)
                } else {
                    // The tick at or after its next event.
                    holder.drawAfter(holder.nanosOf(last.next ?: break), waits = true, lasting = false)
                }
            }
        }
    }
    Canvas(
        modifier
            .sized(side)
            .onGloballyPositioned { placed = !it.boundsInWindow().isEmpty }
            .graphicsLayer()
            .semantics {
                faceExpression = expression
                faceLook = look
            },
    ) {
        // Read here alone: a new drawing invalidates this layer's drawing, nothing else.
        if (holder.version == 0) return@Canvas
        drawIntoCanvas(holder.painted::on)
    }
}
