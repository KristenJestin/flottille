package org.flottille.app.face

import androidx.compose.animation.core.withInfiniteAnimationFrameNanos
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size as sized
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.semantics.SemanticsPropertyReceiver
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.ceil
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

/** A filled outline of a drawing, kept from frame to frame: its path is rewound, not made again. */
private class Fill {
    val path = Path()
    var colour = Color.Transparent

    fun set(points: List<P>, drawing: Drawing, colour: Color) {
        path.rewind()
        points.forEachIndexed { i, p ->
            val at = drawing.place(p)
            val x = (at.x - VIEW[0]).toFloat()
            val y = (at.y - VIEW[1]).toFloat()
            if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
        }
        path.close()
        this.colour = colour
    }
}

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

/**
 * What a face remembers: its life, its time 0 (its first frame), its time now, the sketch on
 * screen and its outlines as paths, in units of the face's view. Only [version] is state, read by
 * the canvas alone: a frame of the face draws its layer again and nothing around it is composed or
 * laid out again. A frame whose sketch did not change builds nothing and draws nothing.
 */
private class FaceHolder(val life: Life, var alive: Boolean) {
    var epoch: Long = -1
    var t: Double = 0.0
    var still = false
    var frames: ((Drawing) -> Unit)? = null
    var version by mutableIntStateOf(0)
    private var sketch: Sketch? = null
    private val fills = ArrayList<Fill>()
    private var shown = 0

    init {
        // The first drawing is there for the first frame, before any frame of the face's own.
        show(life.sketch(0.0, false, alive))
    }

    fun fills(): List<Fill> = fills.subList(0, shown)

    fun at(nanos: Long): Double {
        if (epoch < 0) epoch = nanos
        return (nanos - epoch) / 1e9
    }

    fun tick(nanos: Long) {
        t = at(nanos)
        show(life.sketch(t, still, alive && !still))
    }

    private fun show(next: Sketch) {
        if (next == sketch) return
        sketch = next
        val drawing = life.build(next)
        val alpha = drawing.alpha
        shown = 0
        fun add(points: List<P>, colour: Color) {
            if (points.size < 3 || alpha <= 0.0) return
            if (shown == fills.size) fills.add(Fill())
            fills[shown].set(points, drawing, colour)
            shown += 1
        }
        add(drawing.head, colourOf(drawing.rgb, alpha))
        for ((slice, share) in drawing.shimmer) add(slice, colourOf(WHITE, share * alpha))
        for (eye in drawing.eyes) add(eye, colourOf(EYE_INK, alpha))
        for ((glint, share, _) in drawing.glints) add(glint, colourOf(WHITE, share * alpha))
        add(drawing.mouth, colourOf(EYE_INK, drawing.mouthAlpha * alpha))
        version += 1
        frames?.invoke(drawing)
    }
}

/** A face still, [side] px a side, as a picture: a notification's, where nothing is composed. */
fun facePicture(head: Head, colour: Color, expression: Expression, mouth: Boolean, side: Int): ImageBitmap {
    val life = Life(seedOf("picture"), expression, head, rgbOf(colour), FaceSize.Large).apply { setMouth(mouth, 0.0, true) }
    val holder = FaceHolder(life, alive = false)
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
 * Still by default (a row of a list): it blinks, now and then glances with its head following,
 * and changes, and asks for frames only while it moves; between, a timer wakes it for its next
 * event, cancelled with it when it leaves. [alive] (a page's header) adds its idle life, seeded by
 * [id], that never loops visibly, and draws every frame. A frame draws the face's own layer again
 * and nothing else of the screen. With the system's animations off, an expression is a still and a
 * change jumps; turned off while it lives, it stops.
 *
 * [id] is the stable identity of what the face stands for, never a place in a list: its life is
 * seeded by it. [label] says its expression to a screen reader; off where the state is said beside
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
    alive: Boolean = false,
    label: Boolean = true,
    mouth: Boolean = false,
) {
    val rgb = rgbOf(colour)
    // A first look is simply there, its mouth with it.
    val holder = remember(id, size) { FaceHolder(Life(seedOf(id), expression, head, rgb, size).apply { setMouth(mouth, 0.0, true) }, alive) }
    holder.frames = LocalFaceFrames.current
    LaunchedEffect(holder, expression, head, colour, alive, mouth) {
        val scale = coroutineContext[MotionDurationScale]
        // Read as state: the system's animations turned off while the face lives stop it.
        snapshotFlow { scale?.scaleFactor == 0f }.collectLatest { still ->
            holder.still = still
            holder.alive = alive
            val life = holder.life
            // The first frame anchors the face's time; a change starts on the frame it is seen.
            if (holder.epoch < 0 || still || life.state != expression || !life.headIs(head) || !life.colourIs(rgb) || !life.mouthIs(mouth)) {
                withFrameNanos { nanos ->
                    val t = holder.at(nanos)
                    life.set(expression, t, alive && !still, still)
                    life.setHead(head, t, still)
                    life.setColour(rgb, t, still)
                    life.setMouth(mouth, t, still)
                    holder.tick(nanos)
                }
            }
            if (still) return@collectLatest
            while (true) {
                if (life.moving(holder.t, alive)) {
                    // What moves for ever (an alive face's life, a loading) is an infinite
                    // animation, which a test's clock does not wait for.
                    if (life.endless(alive)) {
                        withInfiniteAnimationFrameNanos(holder::tick)
                    } else {
                        withFrameNanos(holder::tick)
                    }
                } else {
                    val next = life.nextEvent() ?: break
                    // Whole milliseconds, rounded up: never a wait of nothing.
                    delay(ceil((next - holder.t) * 1000.0).toLong().coerceAtLeast(1))
                    withFrameNanos(holder::tick)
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
