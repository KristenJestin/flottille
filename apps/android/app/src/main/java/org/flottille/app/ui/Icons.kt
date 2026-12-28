package org.flottille.app.ui

import androidx.compose.foundation.Image
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.foundation.layout.size
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/**
 * The app's icons: the strokes of the prototype the maintainer validated (24 units, a 1.8 line,
 * round ends), drawn in the ink they are given. No icon library: these few are the app's own.
 */
object Icons {
    private fun circle(cx: Float, cy: Float, r: Float) = "M${cx - r} ${cy}a$r $r 0 1 0 ${2 * r} 0a$r $r 0 1 0 ${-2 * r} 0"

    private fun icon(name: String, vararg paths: String): ImageVector =
        ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f).apply {
            for (d in paths) {
                addPath(
                    pathData = addPathNodes(d),
                    stroke = SolidColor(Color.Black),
                    strokeLineWidth = 1.8f,
                    strokeLineCap = StrokeCap.Round,
                    strokeLineJoin = StrokeJoin.Round,
                )
            }
        }.build()

    val Back = icon("back", "M15 5l-7 7 7 7")
    val Chevron = icon("chevron", "M9 6l6 6-6 6")
    val Close = icon("close", "M6 6l12 12M18 6L6 18")
    val Check = icon("check", "M5 12l4 4 10-10")
    val Send = icon("send", "M5 12h13M13 6l6 6-6 6")
    val Stop = icon("stop", "M8.5 7h7a1.5 1.5 0 0 1 1.5 1.5v7a1.5 1.5 0 0 1-1.5 1.5h-7a1.5 1.5 0 0 1-1.5-1.5v-7a1.5 1.5 0 0 1 1.5-1.5z")
    val Image = icon("image", "M5 5h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z", circle(9f, 10f, 1.8f), "M21 16l-5-5-9 8")
    val Camera = icon("camera", "M4 8h3l2-3h6l2 3h3v11H4z", circle(12f, 13f, 3.5f))
    val Attach = icon("attach", "M20 11l-8.5 8.5a5 5 0 0 1-7-7L13 4a3.3 3.3 0 0 1 4.7 4.7L9.2 17.2a1.7 1.7 0 0 1-2.4-2.4L14.5 7")
    val Tree = icon("tree", circle(6f, 5f, 2f), circle(18f, 12f, 2f), circle(18f, 19f, 2f), "M6 7v10a2 2 0 0 0 2 2h8M6 10a2 2 0 0 0 2 2h8")
    val Report = icon("report", "M5 4h14v16H5z", "M9 9h6M9 13h6M9 17h3")
    val Bell = icon("bell", "M6 16V11a6 6 0 0 1 12 0v5l2 2H4z", "M10 20a2 2 0 0 0 4 0")
    val Spark = icon("spark", "M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z")
    val File = icon("file", "M6 3h8l4 4v14H6z", "M14 3v4h4")
    val Gear = icon(
        "gear",
        circle(12f, 12f, 3f),
        circle(12f, 12f, 6.5f),
        "M12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3M5.3 5.3l2.1 2.1M16.6 16.6l2.1 2.1M5.3 18.7l2.1-2.1M16.6 7.4l2.1-2.1",
    )
    val Down = icon("down", "M12 5v14M6 13l6 6 6-6")
    val Book = icon(
        "book",
        "M4.5 4.5h6a2.25 2.25 0 0 1 2.25 2.25V19.5a2.25 2.25 0 0 0-2.25-2.25H4.5z",
        "M19.5 4.5h-5.25a2.25 2.25 0 0 0-2.25 2.25V19.5a2.25 2.25 0 0 1 2.25-2.25H19.5z",
    )
    val Clock = icon("clock", circle(12f, 12f, 9f), "M12 7.5v4.5l3 2.25")
    val Gauge = icon("gauge", "M12 14l4-4", "M3.34 19a10 10 0 1 1 17.32 0")
    val Eye = icon("eye", "M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12z", circle(12f, 12f, 3f))
    val Panel = icon("panel", "M4 5h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1z", "M15 5v14")
    val Ear = icon("ear", "M5 12a7 7 0 0 1 14 0", "M8.5 12a3.5 3.5 0 0 1 7 0", "M12 12v8")
    val Sheet = icon("sheet", "M7 3.5h7l4 4v13H7z", "M14 3.5v4h4", "M9.5 12h6M9.5 15.5h6")
    val Share = icon("share", "M12 15V4M8 7.5L12 4l4 3.5", "M6 11v8h12v-8")
    val Text = icon("text", "M5 7h14M5 12h14M5 17h9")
    val Trash = icon("trash", "M4.5 6.75h15M9.75 6.75V4.5h4.5v2.25M6.75 6.75l1.05 12.75h8.4l1.05-12.75")
    val Folder = icon("folder", "M3.5 6.5a1.5 1.5 0 0 1 1.5-1.5h4l2 2.5h8a1.5 1.5 0 0 1 1.5 1.5v8.5a1.5 1.5 0 0 1-1.5 1.5H5a1.5 1.5 0 0 1-1.5-1.5z")
    val Ticket = icon("ticket", "M3 9.5V7.5a1.5 1.5 0 0 1 1.5-1.5h15a1.5 1.5 0 0 1 1.5 1.5v2a2.5 2.5 0 0 0 0 5v2a1.5 1.5 0 0 1-1.5 1.5h-15a1.5 1.5 0 0 1-1.5-1.5v-2a2.5 2.5 0 0 0 0-5z", "M14 6v2M14 11v2M14 16v2")
    val Pull = icon("pull", circle(6f, 6f, 2.5f), circle(18f, 18f, 2.5f), "M6 8.5V21", "M12.5 6H16a2 2 0 0 1 2 2v7.5")
    val More = icon("more", circle(5f, 12f, 1f), circle(12f, 12f, 1f), circle(19f, 12f, 1f))
    val Pin = icon(
        "pin",
        "M12 17v5",
        "M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z",
    )
}

/** An icon in [tint], [size] wide; it says nothing to a screen reader: its control does. */
@Composable
fun Glyph(icon: ImageVector, tint: Color, modifier: Modifier = Modifier, size: Dp = 20.dp) {
    Image(rememberVectorPainter(icon), null, modifier.size(size), colorFilter = ColorFilter.tint(tint))
}
