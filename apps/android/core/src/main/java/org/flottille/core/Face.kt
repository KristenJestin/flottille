package org.flottille.core

import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.flottille.core.ffi.FaceLife as Life
import org.flottille.core.ffi.FaceLook as Look
import org.flottille.core.ffi.faceExpression as faceExpressionIn

/**
 * A bot's face as its look names it (`docs/bots.md`, "Its look"): its [head] (empty for a look that is no
 * face), its [colour] (a name of the palette, or `#rrggbb`), whether it has a [mouth], its [eyes], what is
 * on its head ([top]), its [mark] and its [temper], each empty when the look does not say it.
 */
data class FaceLook(
    val head: String = "",
    val colour: String = "",
    val mouth: Boolean = false,
    val eyes: String = "",
    val top: String = "",
    val mark: String = "",
    val temper: String = "",
)

/** One thing a face fills, even-odd: its colour (`0xaarrggbb`), and its outlines, x and y of each point in turn. */
class FaceFill(val colour: Int, val outlines: List<FloatArray>)

/** A face as it is drawn at a time, in a square of [side] units: its [fills], back to front, seen as a whole at [dim]. */
class FaceDrawing(val side: Float, val dim: Float, val fills: List<FaceFill>)

/**
 * What a face is at a tick: whether something [moves], and whether that is a change, which ends ([changes]),
 * or slow, and drawn at every other tick ([atEase]); when its [next] event is due, if it has one; and the
 * [drawing] numbered [nth], null when it is the one the caller has.
 */
class FaceTick(
    val nth: Int,
    val moves: Boolean,
    val changes: Boolean,
    val atEase: Boolean,
    val next: Double?,
    val drawing: FaceDrawing?,
)

/**
 * What a face is over time, by the one model of the bots' faces (`crates/flottille-face`): the window's,
 * drawn here. Times are in seconds since it was first drawn, and `still` is for a phone that moves
 * nothing: a change is there at once. The block of bytes a tick gives is `crates/flottille-mobile/src/face.rs`'s.
 */
class FaceLife(id: String, expression: String, look: FaceLook) {
    private val life = Life(id, expression, crossing(look))

    /** What its bot does at [t], since [since], and its look. */
    fun tell(expression: String, since: Double, look: FaceLook, t: Double, still: Boolean) =
        life.tell(expression, since, crossing(look), t, still)

    /** Something of its bot's went well, or wrong when [error]: played once over what it does. */
    fun react(error: Boolean, t: Double, still: Boolean) = life.react(error, t, still)

    /** The face at [t], [side] dp a side, for a caller that has the drawing numbered [has] (0 for none). */
    fun tick(side: Float, t: Double, still: Boolean, has: Int): FaceTick {
        val block = ByteBuffer.wrap(life.tick(side, t, still, has.toUInt())).order(ByteOrder.LITTLE_ENDIAN)
        val nth = block.getInt()
        val flags = block.getInt()
        val next = block.getDouble().takeIf { it.isFinite() }
        val dim = block.getFloat()
        val drawing = if (flags and DRAWN == 0) null else drawing(block, dim)
        return FaceTick(nth, flags and MOVES != 0, flags and CHANGES != 0, flags and AT_EASE != 0, next, drawing)
    }

    private fun drawing(block: ByteBuffer, dim: Float): FaceDrawing {
        val side = block.getFloat()
        val fills = List(block.getInt()) {
            val colour = block.getInt()
            FaceFill(
                colour,
                List(block.getInt()) {
                    val points = FloatArray(block.getInt() * 2)
                    block.asFloatBuffer().get(points)
                    block.position(block.position() + points.size * Float.SIZE_BYTES)
                    points
                },
            )
        }
        return FaceDrawing(side, dim, fills)
    }

    companion object {
        private const val MOVES = 1
        private const val CHANGES = 2
        private const val AT_EASE = 4
        private const val DRAWN = 8

        internal fun crossing(look: FaceLook) = Look(look.head, look.colour, look.mouth, look.eyes, look.top, look.mark, look.temper)

        /** A look as the core says it. */
        internal fun look(look: Look) = FaceLook(look.head, look.colour, look.mouth, look.eyes, look.top, look.mark, look.temper)

        /** What a bot's face shows, by name: what its machine [said], or as in a turn while it rests and is [listening]. */
        fun expression(said: String, listening: Boolean = false): String = faceExpressionIn(said, listening)
    }
}
