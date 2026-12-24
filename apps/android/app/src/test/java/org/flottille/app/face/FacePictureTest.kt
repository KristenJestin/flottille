package org.flottille.app.face

import android.graphics.Color
import androidx.compose.ui.graphics.asAndroidBitmap
import org.flottille.core.FaceDrawing
import org.flottille.core.FaceLife
import org.flottille.core.FaceLook
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** What the phone paints of a face, pixel by pixel, beside the outlines its model gives (`flottille-face`). */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], application = android.app.Application::class)
class FacePictureTest {
    /** Whether the point is inside [outlines], even-odd. */
    private fun inside(outlines: List<FloatArray>, x: Float, y: Float): Boolean {
        var odd = false
        for (points in outlines) {
            var j = points.size - 2
            for (i in points.indices step 2) {
                val (ax, ay) = points[i] to points[i + 1]
                val (bx, by) = points[j] to points[j + 1]
                if (ay > y != by > y && x < (bx - ax) * (y - ay) / (by - ay) + ax) odd = !odd
                j = i
            }
        }
        return odd
    }

    /** The colour of the point, the fills laid one over the other then dimmed as a whole: alpha, then the colour times it. */
    private fun colourAt(drawing: FaceDrawing, x: Float, y: Float): List<Double> {
        var over = List(4) { 0.0 }
        for (fill in drawing.fills) {
            if (!inside(fill.outlines, x, y)) continue
            val alpha = Color.alpha(fill.colour) / 255.0
            val own = listOf(1.0, Color.red(fill.colour) / 255.0, Color.green(fill.colour) / 255.0, Color.blue(fill.colour) / 255.0)
            over = over.zip(own) { under, ink -> under * (1 - alpha) + ink * alpha }
        }
        return over.map { it * drawing.dim }
    }

    @Test
    fun the_phone_draws_what_the_model_gives() {
        val side = 96
        val looks = listOf(
            FaceLook("dome", "teal", mouth = true),
            FaceLook("cloud", "purple", true, "iris", "crown", "half", "lively"),
            FaceLook("tv", "#12ab34", true, "lashes", "cat", "moustache", "calm"),
        )
        for (look in looks) for (expression in listOf("awake", "busy", "asking", "asleep", "offline")) {
            val drawing = FaceLife("picture", expression, look).tick(128f, 0.0, still = true, has = 0).drawing!!
            val picture = facePicture(look, expression, side).asAndroidBitmap()
            val unit = drawing.side / side
            var compared = 0
            for (py in 1 until side step 2) for (px in 1 until side step 2) {
                // Where a pixel and what is just round it are all of one colour: no edge is judged.
                val near = listOf(0f to 0f, -1f to -1f, 1f to -1f, -1f to 1f, 1f to 1f)
                    .map { (dx, dy) -> colourAt(drawing, (px + 0.5f + dx) * unit, (py + 0.5f + dy) * unit) }
                if (near.distinct().size > 1) continue
                compared += 1
                val drawn = picture.getPixel(px, py)
                val alpha = Color.alpha(drawn) / 255.0
                val ours = listOf(alpha, Color.red(drawn) / 255.0 * alpha, Color.green(drawn) / 255.0 * alpha, Color.blue(drawn) / 255.0 * alpha)
                for ((a, b) in ours.zip(near[0])) assertEquals("$look, $expression at $px, $py", b, a, 0.02)
            }
            assertTrue("$compared pixels", compared > 1000)
        }
    }
}
