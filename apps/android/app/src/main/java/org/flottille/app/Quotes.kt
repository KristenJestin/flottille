package org.flottille.app

import androidx.compose.animation.Crossfade
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.Part

/** What a tap on the chip of a quote sent does, as the window says it. */
private const val SHOW_QUOTED = "Show where it was written"

/** What the page says when the message a quote was written in is gone: the window's words. */
internal const val QUOTED_GONE = "That message is no longer in the conversation"

/** The widest a chip's first words are drawn, in the composer beside what is typed and in a message sent. */
private val WORDS_MOST = 96.dp
private val SENT_WORDS_MOST = 160.dp

/** What a quote's chip says, in the composer and in a message sent: its number and the passage's first words. */
@Composable
internal fun QuoteFace(number: Int, passage: String, most: Dp = WORDS_MOST) {
    val palette = LocalPalette.current
    // The number changes as one before it goes: it fades from one to the other.
    Crossfade(targetState = number, animationSpec = Motion.spec(Motion.HOVER), label = "quote number") {
        Label("Quote $it", style = Type.Chip, color = palette.text)
    }
    BasicText(
        firstWords(passage),
        Modifier.widthIn(max = most),
        style = Type.Chip.copy(color = palette.mute),
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

/**
 * A message of the user that quotes (#2428) or says where its pictures go (#2462), a bot's as a
 * session's, as the window draws it: its words as they were written, each quote and each picture its
 * chip where it was put. A tap on a quote's chip hands its part to [onPassage], which shows where the
 * passage was written; [picture] draws a picture's.
 */
@Composable
internal fun QuotedText(parts: List<Part>, onPassage: ((Part) -> Unit)? = null, picture: @Composable (Part) -> Unit = {}) = BoxWithConstraints {
    val palette = LocalPalette.current
    val density = LocalDensity.current
    val measurer = rememberTextMeasurer()
    val most = constraints.maxWidth
    val text = buildAnnotatedString {
        parts.forEach { if (it.number == 0) append(it.words) else appendInlineContent(it.chip, it.chip) }
    }
    // A placeholder's sp are scaled as they are, where `toSp` bends the large ones of a large text.
    val sp = density.density * density.fontScale
    fun roomOf(width: Int, height: Int) = Placeholder((minOf(width, most) / sp).sp, (height / sp).sp, PlaceholderVerticalAlign.TextCenter)
    val chips = parts.filter { it.number != 0 }.associate { part ->
        if (part.picture.isNotEmpty()) {
            val face = pictureChipRoom(part, measurer, density)
            return@associate part.chip to InlineTextContent(roomOf(face.width, face.height)) { DisableSelection { picture(part) } }
        }
        // The room of its face in the line, which the text leaves before the chip is drawn.
        val number = measurer.measure("Quote ${part.number}", Type.Chip, maxLines = 1).size
        val words = measurer.measure(firstWords(part.quote), Type.Chip, maxLines = 1).size
        val room = with(density) {
            // A pixel more for each: a room is cut to whole pixels.
            val width = number.width + minOf(words.width, SENT_WORDS_MOST.roundToPx()) + (Space.Sm * 2 + Space.Xs).roundToPx() + 2
            val height = maxOf(number.height, words.height) + 4.dp.roundToPx() + 1
            roomOf(width, height)
        }
        part.chip to InlineTextContent(room) { DisableSelection { SentQuote(part, onPassage) } }
    }
    // Its first and last lines keep their whole height: with large text, a chip there would be cut.
    val lines = LineHeightStyle(LineHeightStyle.Alignment.Proportional, LineHeightStyle.Trim.None)
    BasicText(text, style = Type.Body.copy(color = palette.text, lineHeightStyle = lines), inlineContent = chips)
}

/** What the chip of this part is, in the line and in what is copied of it: `Quote 1`, `Image 1`. */
private val Part.chip: String get() = if (picture.isEmpty()) "Quote $number" else "Image $number"

/** The chip of a quote in a message sent. */
@Composable
private fun SentQuote(part: Part, onPassage: ((Part) -> Unit)?) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val shape = RoundedCornerShape(Radius.Small)
    // Where it was written is not said by every message.
    val tap = if (onPassage == null || part.agent.isEmpty()) Modifier else Modifier.clickable(
        interactionSource = source,
        indication = null,
        onClickLabel = SHOW_QUOTED,
        role = Role.Button,
    ) { onPassage(part) }
    Row(
        Modifier
            .fillMaxSize()
            .clip(shape)
            .background(palette.card)
            .background(pressedFill(source))
            .border(1.dp, palette.line2, shape)
            .testTag("sent-quote:${part.number}")
            .then(tap)
            // A screen reader reads the passage whole.
            .semantics(mergeDescendants = true) { contentDescription = "Quote ${part.number}: ${part.quote}" }
            .padding(horizontal = Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(Space.Xs),
        verticalAlignment = Alignment.CenterVertically,
    ) { QuoteFace(part.number, part.quote, SENT_WORDS_MOST) }
}
