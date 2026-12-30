package org.flottille.app

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import java.io.File
import org.flottille.app.ui.Height
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Palette
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Type
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The look of the app, by its tokens: the kit's durations, the window's colours, the phone's own sizes (#2677). */
class TokensTest {
    @Test
    fun the_motion_tokens_are_the_kit_s_durations() {
        assertEquals(240, Motion.ENTER)
        assertEquals(280, Motion.PANEL)
        assertEquals(420, Motion.COVER)
        assertEquals(140, Motion.HOVER)
        assertEquals(90, Motion.PRESS)
        assertEquals(180, Motion.MODAL)
        assertEquals(70, Motion.STAGGER)
        assertEquals(8, Motion.MAX_STAGGER)
    }

    /** The colours the window has too, by the name the drawing gives them. */
    private fun shared(palette: Palette): Map<String, String> = mapOf(
        "ground" to palette.side,
        "sheet" to palette.bg,
        "raised" to palette.card,
        "raised2" to palette.card2,
        "line" to palette.line,
        "hov" to palette.hover,
        "sel" to palette.sel,
        "text" to palette.text,
        "mute" to palette.mute,
        "faint" to palette.faint,
        "acc" to palette.acc,
        "you" to palette.wait,
        "onacc" to palette.onAcc,
        "youbg" to palette.waitBg,
        "youline" to palette.waitLine,
        "run" to palette.run,
        "ok" to palette.ok,
        "fail" to palette.fail,
    ).mapValues { (_, colour) -> "#%06x".format(colour.toArgb() and 0xFFFFFF) }

    @Test
    fun the_colours_are_the_window_s_light_and_dark() {
        val dark = mapOf(
            "ground" to "#111010", "sheet" to "#171616", "raised" to "#1f1e1e", "raised2" to "#2a2928", "line" to "#262525", "hov" to "#1c1b1b",
            "sel" to "#2d2b2a", "text" to "#eeedec", "mute" to "#aca9a7", "faint" to "#8d8b88", "acc" to "#ff7d4a", "you" to "#ff7d4a",
            "onacc" to "#2a0f04", "youbg" to "#26211f", "youline" to "#533124", "run" to "#7fa8ff", "ok" to "#6fc48b", "fail" to "#f0776c",
        )
        val light = mapOf(
            "ground" to "#f3f3f1", "sheet" to "#fefdfd", "raised" to "#f7f6f4", "raised2" to "#eceae8", "line" to "#e6e5e2", "hov" to "#efeeec",
            "sel" to "#e2e0de", "text" to "#1e1c1b", "mute" to "#5a5755", "faint" to "#6b6865", "acc" to "#ff9557", "you" to "#ff9557",
            "onacc" to "#2a0f04", "youbg" to "#f7f3ef", "youline" to "#fee2d2", "run" to "#2a56bf", "ok" to "#1c7440", "fail" to "#b3322a",
        )
        assertEquals(dark, shared(Palette.Dark))
        assertEquals(light, shared(Palette.Light))
    }

    private fun contrast(a: Color, b: Color): Float {
        val (dim, lit) = listOf(a.luminance(), b.luminance()).sorted()
        return (lit + 0.05f) / (dim + 0.05f)
    }

    @Test
    fun every_ink_is_read_on_what_it_is_written_on() {
        for ((theme, palette) in listOf("dark" to Palette.Dark, "light" to Palette.Light)) with(palette) {
            val pages = mapOf("bg" to bg, "side" to side, "card" to card, "waitBg" to waitBg)
            val inks = mapOf("text" to text, "mute" to mute, "faint" to faint, "waitInk" to waitInk, "accInk" to accInk, "run" to run, "ok" to ok, "fail" to fail, "away" to away, "pend" to pend)
            for ((page, ground) in pages) for ((name, ink) in inks) {
                assertTrue("$theme: $name on $page, ${contrast(ink, ground)}", contrast(ink, ground) >= 4.5f)
            }
            // Over a card and on what is chosen, the third ink is too pale: a word there is in the second.
            for ((name, ink, ground) in listOf(
                Triple("mute on card2", mute, card2), Triple("mute on sel", mute, sel), Triple("text on sel", text, sel),
                Triple("onAcc on acc", onAcc, acc), Triple("onFail on fail", onFail, fail), Triple("fail on failBg", fail, failBg),
                Triple("ok on okBg", ok, okBg),
            )) assertTrue("$theme: $name, ${contrast(ink, ground)}", contrast(ink, ground) >= 4.5f)
            assertTrue("$theme: the ring is seen", contrast(focus, bg) >= 3f)
        }
        // By day the orange is a fill, never a word.
        assertEquals(Palette.Light.text, Palette.Light.waitInk)
        assertEquals(Palette.Light.text, Palette.Light.accInk)
        assertEquals(Palette.Light.text, Palette.Light.focus)
    }

    @Test
    fun the_texts_the_corners_and_the_heights_are_the_phone_s() {
        fun TextStyle.said() = "${fontSize.value.toInt()}/${lineHeight.value.toInt()} ${fontWeight?.weight}"
        assertEquals("16/23 400", Type.Body.said())
        assertEquals("14/20 400", Type.Label.said())
        assertEquals("18/23 600", Type.Title.said())
        assertEquals("16/23 550", Type.Button.said())
        assertEquals("12/18 500", Type.Small.said())
        assertEquals("13/21 400", Type.Code.said())
        assertEquals(listOf(13.dp, 14.dp, 22.dp), listOf(Radius.Button, Radius.Choice, Radius.Question))
        assertEquals(listOf(46.dp, 44.dp, 48.dp), listOf(Height.Button, Height.Target, Height.Line))
    }

    @Test
    fun no_screen_writes_a_colour_a_corner_or_a_text_size_by_hand() {
        val by = Regex("""Color\(0x[0-9A-Fa-f]{8}\)|RoundedCornerShape\(\d|(?<![\w.])\d+(\.\d+)?\.sp\b|FontFamily\.""")
        val written = File("src/main/java/org/flottille/app").walk().filter { it.extension == "kt" }
            // The tokens themselves, and the colours a machine is told apart by.
            .filter { it.name != "Tokens.kt" && it.name != "MachineMark.kt" }
            .flatMap { file -> file.readLines().mapIndexedNotNull { at, line -> "${file.name}:${at + 1}: ${line.trim()}".takeIf { by.containsMatchIn(line) } } }
            .toList()
        assertEquals(emptyList<String>(), written)
    }
}
