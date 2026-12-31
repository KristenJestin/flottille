package org.flottille.app

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.toRect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.Dp
import org.flottille.app.ui.LocalPalette
import org.flottille.core.FlottilleCore

/** The box a project's picture is made in, how round its corners are there, and its edge. */
private const val BOX = 24f
private const val ROUND = 5.8f
private const val EDGE = 0.8f

private fun colour(rgb: Int) = Color(rgb or (0xFF shl 24))

/** The picture of the project [name], made from its name: the window's. */
@Composable
internal fun ProjectMark(name: String, size: Dp, modifier: Modifier = Modifier) {
    val edge = LocalPalette.current.line2
    val picture = remember(name) { FlottilleCore.projectPicture(name) }
    val shape = remember(picture) { PathParser().parsePathString(picture.path).toPath() }
    Canvas(modifier.size(size)) {
        val unit = this.size.width / BOX
        val round = CornerRadius(ROUND * unit)
        val cut = Path().apply { addRoundRect(RoundRect(this@Canvas.size.toRect(), round)) }
        clipPath(cut) {
            drawRect(colour(picture.under))
            scale(unit, Offset.Zero) { drawPath(shape, colour(picture.over)) }
        }
        drawPath(cut, edge, style = Stroke(EDGE * unit))
    }
}
