package org.flottille.app.ui

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.flottille.app.R

/**
 * The kit's motion (`gpui-design-system`, `src/motion.rs`), copied: the same durations, in
 * milliseconds, and the same ease-out cubic. Everything that moves in the app uses these, never a
 * number of its own.
 */
object Motion {
    /** A block, row, card or item appears. */
    const val ENTER = 240

    /** A level folds, a panel slides, a state swaps, a highlight moves. */
    const val PANEL = 280

    /** A whole surface changes. */
    const val COVER = 420

    /** A hover or a resting colour changes. */
    const val HOVER = 140

    /** A button pressed. */
    const val PRESS = 90

    /** A modal and its scrim come or go. */
    const val MODAL = 180

    /** What waits breathes, there and back; and a light goes over what fills. */
    const val BREATHE = 2400
    const val SHEEN = 2600

    /** The gap between siblings that arrive together, and the most that wait for it. */
    const val STAGGER = 70
    const val MAX_STAGGER = 8

    /** How far an entrance rises while it fades in, in dp. */
    const val RISE = 6

    /** The size of a button while it is pressed. */
    const val PRESSED = 0.96f

    /** `ease_out_cubic` of the kit: 1 - (1 - t)^3. */
    val EaseOut = CubicBezierEasing(0.33f, 1f, 0.68f, 1f)

    fun <T> spec(duration: Int, delay: Int = 0) = tween<T>(durationMillis = duration, delayMillis = delay, easing = EaseOut)
}

/**
 * Flottille's palette, light and dark: the roles are the kit's (`src/theme.rs`), the values the
 * window's. The orange is a fill or a mark ([acc], [wait]); by day it is too pale for a word, which
 * takes [accInk] or [waitInk]. A word on [card2] or [sel] is in [mute] at least, never in [faint].
 */
data class Palette(
    /** The page, a dialog. */
    val bg: Color,
    /** Behind the pages: the first page, the bars. */
    val side: Color,
    /** A card, a field, a menu. */
    val card: Color,
    /** Over a card, the second button, the user's own bubble. */
    val card2: Color,
    val line: Color,
    /** An edge that must be seen on a card too: [text] at 16 % over [bg]. */
    val line2: Color,
    /** The pointer on a line of a page: a finger presses in [card2], which is seen on a card too. */
    val hover: Color,
    val sel: Color,
    val text: Color,
    val mute: Color,
    val faint: Color,
    val acc: Color,
    /** A thin mark of the accent, or a word of it. */
    val accInk: Color,
    val onAcc: Color,
    val field: Color,
    /** The ring of what has the focus or is chosen. */
    val focus: Color,
    val run: Color,
    val runBg: Color,
    /** Waits for the user, and nothing else. */
    val wait: Color,
    /** A word that says so. */
    val waitInk: Color,
    /** Behind a question or a request, and its edge. */
    val waitBg: Color,
    val waitLine: Color,
    /** Waits on someone else: a session blocked by a person (the kit's `away`). */
    val away: Color,
    /** Waits for a time to come, a usage limit's reset: it needs nobody (the kit's `pend`). */
    val pend: Color,
    val ok: Color,
    val okBg: Color,
    val fail: Color,
    val failBg: Color,
    val onFail: Color,
    val failLine: Color,
    val scrim: Color,
    /** The shadow of what floats. */
    val shade: Color,
) {
    companion object {
        val Dark = Palette(
            bg = Color(0xFF171616), side = Color(0xFF111010), card = Color(0xFF1F1E1E), card2 = Color(0xFF2A2928),
            line = Color(0xFF262525), line2 = Color(0xFF393838), hover = Color(0xFF1C1B1B), sel = Color(0xFF2D2B2A),
            text = Color(0xFFEEEDEC), mute = Color(0xFFACA9A7), faint = Color(0xFF8D8B88),
            acc = Color(0xFFFF7D4A), accInk = Color(0xFFFF7D4A), onAcc = Color(0xFF2A0F04),
            field = Color(0xFF1F1E1E), focus = Color(0xFFA25435),
            run = Color(0xFF7FA8FF), runBg = Color(0xFF20232B),
            wait = Color(0xFFFF7D4A), waitInk = Color(0xFFFF7D4A), waitBg = Color(0xFF26211F), waitLine = Color(0xFF533124),
            away = Color(0xFF4FD1C5), pend = Color(0xFFB69CFF),
            ok = Color(0xFF6FC48B), okBg = Color(0xFF1F2621), fail = Color(0xFFF0776C), failBg = Color(0xFF2B1F1E),
            onFail = Color(0xFF171616), failLine = Color(0xFF4F2F2C), scrim = Color(0x80000000), shade = Color(0x6B000000),
        )
        val Light = Palette(
            bg = Color(0xFFFEFDFD), side = Color(0xFFF3F3F1), card = Color(0xFFF7F6F4), card2 = Color(0xFFECEAE8),
            line = Color(0xFFE6E5E2), line2 = Color(0xFFDAD9D9), hover = Color(0xFFEFEEEC), sel = Color(0xFFE2E0DE),
            text = Color(0xFF1E1C1B), mute = Color(0xFF5A5755), faint = Color(0xFF6B6865),
            acc = Color(0xFFFF9557), accInk = Color(0xFF1E1C1B), onAcc = Color(0xFF2A0F04),
            field = Color(0xFFF7F6F4), focus = Color(0xFF1E1C1B),
            run = Color(0xFF2A56BF), runBg = Color(0xFFEFF1F9),
            wait = Color(0xFFFF9557), waitInk = Color(0xFF1E1C1B), waitBg = Color(0xFFF7F3EF), waitLine = Color(0xFFFEE2D2),
            away = Color(0xFF0A6B68), pend = Color(0xFF5B34C2),
            ok = Color(0xFF1C7440), okBg = Color(0xFFEEF3F0), fail = Color(0xFFB3322A), failBg = Color(0xFFF9EFEE),
            onFail = Color(0xFFFEFDFD), failLine = Color(0xFFEAC8C6), scrim = Color(0x80000000), shade = Color(0x29281E14),
        )
    }
}

val LocalPalette = staticCompositionLocalOf { Palette.Dark }

/** The steps of spacing. */
object Space {
    val Hair = 2.dp
    val Xs = 4.dp
    val Tight = 6.dp
    val Sm = 8.dp
    val Snug = 10.dp
    val Md = 12.dp
    val Roomy = 14.dp
    val Lg = 16.dp
    val Xl = 20.dp
    val Xxl = 28.dp
}

/** The corners. */
object Radius {
    val Small = 6.dp
    val Line = 9.dp
    val Button = 13.dp
    val Choice = 14.dp
    val Card = 14.dp
    val Dialog = 18.dp
    val Question = 22.dp
    val Sheet = 26.dp

    /** The user's own words: the corner they come from is sharper. */
    val Bubble = RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp, bottomEnd = 5.dp, bottomStart = 16.dp)
}

/** How high what is tapped is; nothing is under [Target], however small it is drawn. */
object Height {
    val Target = 44.dp
    val Button = 46.dp
    val Line = 48.dp

    /** What is under the thumb on the first page. */
    val Thumb = 52.dp
}

/** The weight of a button's word, between a label's and a title's. */
private val Strong = FontWeight(550)

/** Figtree, one file for every weight. */
@OptIn(ExperimentalTextApi::class)
private val Figtree = FontFamily(
    listOf(FontWeight.Normal, FontWeight.Medium, Strong, FontWeight.SemiBold, FontWeight.Bold).map {
        Font(R.font.figtree, it, variationSettings = FontVariation.Settings(FontVariation.weight(it.weight)))
    },
)

/** DM Mono: code, keys, what a machine wrote. */
val Mono = FontFamily(Font(R.font.dm_mono_regular), Font(R.font.dm_mono_medium, FontWeight.Medium))

object Type {
    /** A line is as high as it says, the first and the last of a text too. */
    private fun text(size: Int, line: Int, weight: FontWeight = FontWeight.Normal, family: FontFamily = Figtree) = TextStyle(
        fontFamily = family,
        fontSize = size.sp,
        lineHeight = line.sp,
        fontWeight = weight,
        lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None),
    )

    /** The first heading of a message, the largest words of the app. */
    val Large = text(20, 26, FontWeight.SemiBold)

    /** The app's name over the first page, and a bot's on its line. */
    val Brand = text(22, 28, FontWeight.SemiBold)
    val Name = text(17, 23, FontWeight.SemiBold)
    val Title = text(18, 23, FontWeight.SemiBold)
    val Heading = text(14, 20, FontWeight.SemiBold)
    val Body = text(16, 23)
    val Button = text(16, 23, Strong)
    val Label = text(14, 20)
    val Small = text(12, 18, FontWeight.Medium)

    /** A chip within a line of [Body], no higher than it with its edges: it would be cut. */
    val Chip = text(14, 18)
    val Code = text(13, 21, family = Mono)
}

/** The palette that follows the system's light or dark. */
@Composable
fun FlottilleTheme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalPalette provides if (dark) Palette.Dark else Palette.Light, content = content)
}
