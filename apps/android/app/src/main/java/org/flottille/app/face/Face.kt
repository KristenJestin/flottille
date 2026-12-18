package org.flottille.app.face

import androidx.compose.animation.core.withInfiniteAnimationFrameNanos
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size as sized
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.ceil
import kotlinx.coroutines.delay

/**
 * What a face remembers: its life, its time 0 (its first frame), its time now, and the drawing on
 * screen. Only the drawing is state, read by the canvas alone: a frame of the face draws it again
 * and nothing around it is composed or laid out again.
 */
private class FaceHolder(val life: Life) {
    var epoch: Long = -1
    var t: Double = 0.0
    var drawing: Drawing? by mutableStateOf(null)
    var still = false
    var alive = false

    fun tick(nanos: Long) {
        if (epoch < 0) epoch = nanos
        t = (nanos - epoch) / 1e9
        drawing = life.draw(t, still, alive && !still)
    }
}

/** The 0–255 sRGB of a colour. */
private fun rgbOf(colour: Color): DoubleArray =
    doubleArrayOf(colour.red * 255.0, colour.green * 255.0, colour.blue * 255.0)

private fun colourOf(rgb: DoubleArray, alpha: Double): Color =
    Color((rgb[0] / 255.0).toFloat(), (rgb[1] / 255.0).toFloat(), (rgb[2] / 255.0).toFloat(), alpha.toFloat().coerceIn(0f, 1f))

/**
 * A face (`docs/bots.md`, "Its face"): round eyes on a chosen [head], filled with [colour], whose
 * [expression] follows a state; the window's (`crates/flottille-window/src/face`), its numbers,
 * its timing and its life. Build it with the expression of the moment: a change starts from what
 * is on screen, with anticipation and overshoot; a new head morphs and a new colour eases in over
 * the theme's cross-fade.
 *
 * Still by default (a row of a list): it blinks, now and then glances with its head following,
 * and changes, and asks for frames only while it moves; between, a timer wakes it for its next
 * event. [alive] (a page's header) adds its idle life, seeded by [id], that never loops visibly,
 * and draws every frame. Each frame draws the canvas again and nothing else of the screen. With
 * reduced motion (the system's animations off), an expression is a still and a change jumps.
 *
 * [id] is the stable identity of what the face stands for, never a place in a list: its life is
 * seeded by it. The face is labelled with its expression.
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
) {
    val rgb = rgbOf(colour)
    val holder = remember(id, size) { FaceHolder(Life(seedOf(id), expression, head, rgb, size)) }
    LaunchedEffect(holder, expression, head, colour, alive) {
        val still = coroutineContext[MotionDurationScale]?.scaleFactor == 0f
        holder.still = still
        holder.alive = alive
        withFrameNanos { nanos ->
            if (holder.epoch < 0) holder.epoch = nanos
            val t = (nanos - holder.epoch) / 1e9
            holder.life.set(expression, t, alive && !still, still)
            holder.life.setHead(head, t, still)
            holder.life.setColour(rgb, t, still)
            holder.tick(nanos)
        }
        if (still) return@LaunchedEffect
        while (true) {
            val life = holder.life
            if (life.moving(holder.t, alive)) {
                // What moves for ever (an alive face's life, a loading) is an infinite animation,
                // which a test's clock does not wait for.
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
    Canvas(modifier.sized(side).semantics { contentDescription = expression.label }) {
        holder.drawing?.let { paint(it) }
    }
}

private fun DrawScope.paint(drawing: Drawing) {
    val alpha = drawing.alpha
    if (alpha <= 0.0) return
    val left = VIEW[0]
    val top = VIEW[1]
    val unit = minOf(size.width, size.height) / VIEW[2]
    fun fill(points: List<P>, colour: Color) {
        if (points.size < 3) return
        val path = Path()
        points.forEachIndexed { i, p ->
            val at = drawing.place(p)
            val x = ((at.x - left) * unit).toFloat()
            val y = ((at.y - top) * unit).toFloat()
            if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
        }
        path.close()
        drawPath(path, colour)
    }
    val white = doubleArrayOf(255.0, 255.0, 255.0)
    fill(drawing.head, colourOf(drawing.rgb, alpha))
    for ((slice, share) in drawing.shimmer) fill(slice, colourOf(white, share * alpha))
    for (eye in drawing.eyes) fill(eye, colourOf(EYE_INK, alpha))
    for ((glint, share, _) in drawing.glints) fill(glint, colourOf(white, share * alpha))
}
