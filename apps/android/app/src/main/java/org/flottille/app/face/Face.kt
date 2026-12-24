package org.flottille.app.face

import androidx.compose.animation.core.withInfiniteAnimationFrameNanos
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size as sized
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Canvas as PictureCanvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.semantics.SemanticsPropertyReceiver
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import org.flottille.app.shadeOf
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest

/** What a face says, for the tests: a screen reader hears it only where [Face]'s `label` is on. */
val FaceExpressionKey = SemanticsPropertyKey<String>("FaceExpression")
private var SemanticsPropertyReceiver.faceExpression by FaceExpressionKey

/** Whether a face has a mouth, for the tests. */
val FaceMouthKey = SemanticsPropertyKey<Boolean>("FaceMouth")
private var SemanticsPropertyReceiver.faceMouth by FaceMouthKey

/** Told of each drawing a face builds: the tests count them. None in the app. */
internal val LocalFaceFrames = staticCompositionLocalOf<((Drawing) -> Unit)?> { null }

/** Something of a bot's that went well, or wrong when [error]: its face plays it once, over its state. [nth] tells it from the one before. */
data class Reaction(val error: Boolean, val nth: Long)

/** A filled outline of a drawing, kept from frame to frame: its path is rewound, not made again. */
private class Fill {
    val path = Path().apply { fillType = PathFillType.EvenOdd }
    var colour = Color.Transparent

    fun set(outlines: List<List<P>>, drawing: Drawing, colour: Color) {
        path.rewind()
        path.fillType = PathFillType.EvenOdd
        for (points in outlines) {
            points.forEachIndexed { i, p ->
                val at = drawing.place(p)
                val x = (at.x - VIEW[0]).toFloat()
                val y = (at.y - VIEW[1]).toFloat()
                if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
            }
            path.close()
        }
        this.colour = colour
    }
}

/** How long after it was due a face is drawn again to have been out of sight. */
private const val AWAY = 1.0

/**
 * The time between two ticks, in ns: a face is drawn thirty times a second at most, whatever the
 * screen's rate, and all of them on the same ticks (the window's `clock.rs`).
 */
private const val TICK = 33_333_334L

/** How long before its tick a face waits for the screen's frames again: a delay ends a little late. */
private const val EARLY = 4_000_000L

private val WHITE = doubleArrayOf(255.0, 255.0, 255.0)

/** The 0–255 sRGB of a colour. */
private fun rgbOf(colour: Color): DoubleArray =
    doubleArrayOf(colour.red * 255.0, colour.green * 255.0, colour.blue * 255.0)

private fun colourOf(rgb: DoubleArray, alpha: Double): Color =
    Color((rgb[0] / 255.0).toFloat(), (rgb[1] / 255.0).toFloat(), (rgb[2] / 255.0).toFloat(), alpha.toFloat().coerceIn(0f, 1f))

/**
 * The shade of a face's colour as its look says it: a name of the palette in its own shade, any
 * `#rrggbb` in the shade [freeShade] gives it (the window's `face_shade`).
 */
fun faceShadeOf(colour: String): Color {
    val hex = colour.removePrefix("#")
    if (colour.startsWith("#") && hex.length == 6 && hex.all { it.isDigit() || it.lowercaseChar() in 'a'..'f' }) {
        val v = hex.toLong(16)
        val rgb = doubleArrayOf(((v shr 16) and 0xff).toDouble(), ((v shr 8) and 0xff).toDouble(), (v and 0xff).toDouble())
        return colourOf(freeShade(rgb), 1.0)
    }
    return shadeOf(colour)
}

/** A life the faces of one id draw, each at its own size: they do the same at the same moment. */
private class Lived(val life: Life) {
    /** Its time 0, in the time of the screen's frames: the first frame of its first face. */
    var epoch: Long = -1

    /** Its time as a face last drew it. */
    var t: Double = 0.0

    /** When it was due to be drawn again: seen long after, it was out of sight meanwhile. */
    var due: Double = 0.0

    /** The last reaction it was given: one that came before its first face was composed is not played. */
    var reacted: Long? = null

    /** How many faces draw it: it goes with the last. */
    var faces = 0
}

/** The lives of the faces composed, by their id. Read and written on the main thread alone. */
private val lives = HashMap<String, Lived>()

/**
 * What a face remembers: the life it draws, its time now, the sketch on
 * screen and its outlines as paths, in units of the face's view. Only [version] is state, read by
 * the canvas alone: a frame of the face draws its layer again and nothing around it is composed or
 * laid out again. A frame whose sketch did not change builds nothing and draws nothing.
 */
private class FaceHolder(val lived: Lived, private val size: FaceSize) {
    val life = lived.life

    /** When it was last drawn, in the time of the screen's frames. */
    var drawn: Long = 0
    var t: Double = 0.0
    var still = false
    var frames: ((Drawing) -> Unit)? = null
    var version by mutableIntStateOf(0)

    private var sketch: Sketch? = null
    private val fills = ArrayList<Fill>()
    private var shown = 0

    init {
        // The first drawing is there for the first frame, before any frame of the face's own: what
        // the others of its life show.
        life.tune(size)
        show(life.sketch(lived.t, false))
    }

    fun fills(): List<Fill> = fills.subList(0, shown)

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
        val at = (from / TICK + 1) * TICK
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
        t = at(nanos)
        life.tune(size)
        // What it missed while no frame came is not played at once.
        if (!still && t > lived.due + AWAY) life.wake(t)
        life.settle(t, still)
        show(life.sketch(t, still))
        lived.t = t
        lived.due = if (!still && life.moving(t)) t else life.nextEvent(t, still) ?: Double.POSITIVE_INFINITY
    }

    private fun show(next: Sketch) {
        if (next == sketch) return
        sketch = next
        val drawing = life.build(next)
        val alpha = drawing.alpha
        shown = 0
        fun add(outlines: List<List<P>>, colour: Color) {
            if (outlines[0].size < 3 || alpha <= 0.0) return
            if (shown == fills.size) fills.add(Fill())
            fills[shown].set(outlines, drawing, colour)
            shown += 1
        }
        add(drawing.ground(), colourOf(drawing.rgb, alpha))
        for (eye in drawing.eyes) add(listOf(eye), colourOf(EYE_INK, alpha))
        for ((glint, share, _) in drawing.glints) add(listOf(glint), colourOf(WHITE, share * alpha))
        val (ink, share) = drawing.mouthInk()
        add(listOf(drawing.mouth), colourOf(ink, share * alpha))
        version += 1
        frames?.invoke(drawing)
    }
}

/** A face still, [side] px a side, as a picture: a notification's, where nothing is composed. */
fun facePicture(head: Head, colour: Color, expression: Expression, mouth: Boolean, side: Int): ImageBitmap {
    val life = Life(seedOf("picture"), expression, head, rgbOf(colour), FaceSize.Large).apply { setMouth(mouth, 0.0, true) }
    val holder = FaceHolder(Lived(life), FaceSize.Large)
    holder.still = true
    holder.tick(0)
    val picture = ImageBitmap(side, side)
    val canvas = PictureCanvas(picture)
    val unit = (side / VIEW[2]).toFloat()
    canvas.scale(unit, unit)
    val paint = Paint()
    for (fill in holder.fills()) {
        paint.color = fill.colour
        canvas.drawPath(fill.path, paint)
    }
    return picture
}

/**
 * A face (`docs/bots.md`, "Its face"): round eyes on a chosen [head], filled with [colour], whose
 * [expression] follows a state; the window's (`crates/flottille-window/src/face`), its numbers,
 * its timing and its life. Build it with the expression of the moment: a change starts from what
 * is on screen, with anticipation and overshoot; a new head morphs and a new colour eases in over
 * the theme's cross-fade.
 *
 * It lives by acts drawn by chance from its [id] (Acts.kt), wherever it is, and is drawn only while it
 * moves, thirty times a second at most; between, a timer wakes it for its next event, cancelled with
 * it when it leaves, and a row scrolled out of its list, or a screen not shown, draws nothing. A frame draws the face's own layer again
 * and nothing else of the screen. With the system's animations off, an expression is a still and a change
 * jumps; turned off while it lives, it stops.
 *
 * [since] is when an unread message came, in ms after the epoch: its face is tired ten minutes after,
 * whenever it was first drawn. [reaction] is the last thing that went well or wrong, played once as it
 * comes.
 *
 * [id] is the stable identity of what the face stands for, never a place in a list: its life is
 * seeded by it, and the faces of one id are one life, each at its own size; one that comes into sight
 * joins what the others do. [label] says its expression to a screen reader; off where the state is said beside
 * it already (a bot's row, its page's header). [mouth] gives it a mouth, each expression's own with
 * its own motion; turned on or off, it grows in or out while the eyes make room.
 */
@Composable
fun Face(
    id: String,
    head: Head,
    colour: Color,
    expression: Expression,
    modifier: Modifier = Modifier,
    size: FaceSize = FaceSize.Small,
    side: Dp = size.side.dp,
    label: Boolean = true,
    mouth: Boolean = false,
    since: Long? = null,
    reaction: Reaction? = null,
) {
    val rgb = rgbOf(colour)
    // A first look is simply there, its mouth with it.
    val holder = remember(id, size) {
        val lived = lives.getOrPut(id) {
            Lived(Life(seedOf(id), expression, head, rgb, size).apply { setMouth(mouth, 0.0, true) }).apply { reacted = reaction?.nth }
        }
        FaceHolder(lived, size)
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
    holder.frames = LocalFaceFrames.current
    LaunchedEffect(holder, expression, head, colour, mouth, since, reaction) {
        val scale = coroutineContext[MotionDurationScale]
        // Read as state: the system's animations turned off while the face lives stop it.
        snapshotFlow { scale?.scaleFactor == 0f }.collectLatest { still ->
            holder.still = still
            val life = holder.life
            // The first frame anchors the face's time; a change starts on the frame it is seen.
            withFrameNanos { nanos ->
                val t = holder.at(nanos)
                val age = since?.let { (System.currentTimeMillis() - it).coerceAtLeast(0) / 1000.0 } ?: 0.0
                life.settle(t, still)
                life.say(expression, t - age, t, still)
                if (reaction != null && holder.lived.reacted != reaction.nth) {
                    holder.lived.reacted = reaction.nth
                    life.react(if (reaction.error) Expression.Error else Expression.Done, t, still)
                }
                life.setHead(head, t, still)
                life.setColour(rgb, t, still)
                life.setMouth(mouth, t, still)
                holder.tick(nanos)
            }
            while (true) {
                if (!still && life.moving(holder.t)) {
                    val changing = life.changing(holder.t)
                    holder.drawAfter(holder.drawn, waits = !changing, lasting = !changing)
                } else {
                    val next = life.nextEvent(holder.t, still) ?: break
                    // The tick at or after it.
                    holder.drawAfter(holder.nanosOf(next), waits = true, lasting = false)
                }
            }
        }
    }
    Canvas(
        modifier
            .sized(side)
            .graphicsLayer()
            .semantics {
                faceExpression = expression.name
                faceMouth = mouth
                if (label) contentDescription = expression.label
            },
    ) {
        // Read here alone: a new drawing invalidates this layer's drawing, nothing else.
        if (holder.version < 0) return@Canvas
        val unit = (minOf(this.size.width, this.size.height) / VIEW[2]).toFloat()
        scale(unit, unit, pivot = Offset.Zero) {
            for (fill in holder.fills()) drawPath(fill.path, fill.colour)
        }
    }
}
