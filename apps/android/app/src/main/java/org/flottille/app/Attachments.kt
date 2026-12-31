package org.flottille.app

import android.graphics.BitmapFactory
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.Picture

/**
 * How many times a picture of [wide] by [high] px is reduced to be drawn [width] px wide: by its
 * height too, so that a very tall one (a whole page's screenshot) does not fill the memory.
 */
internal fun reduction(wide: Int, high: Int, width: Int): Int {
    var sample = 1
    while (wide / (sample * 2) >= width || high / (sample * 2) >= width * 2) sample *= 2
    return sample
}

/** A picture's bytes as an image about [width] px wide, or none when they are no picture. */
internal fun decode(bytes: ByteArray, width: Int): androidx.compose.ui.graphics.ImageBitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    val sample = reduction(bounds.outWidth, bounds.outHeight, width)
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample })?.asImageBitmap()
}

private fun size(bytes: Int): String =
    when {
        bytes < 1024 -> "$bytes B"
        bytes < 1024 * 1024 -> "${bytes / 1024} KiB"
        else -> "%.1f MiB".format(bytes / 1024.0 / 1024.0)
    }

/** What a file's tile says of it: its type in capitals, `FILE` when its name says none. */
internal fun typeOf(name: String): String =
    name.substringAfterLast('.', "").takeIf { it.length in 1..5 && it.all(Char::isLetterOrDigit) }?.uppercase() ?: "FILE"

/** A picture or a file attached to the message being written: [id] is its own in the strip, [look] its thumbnail once read. */
class Attachment(val picture: Picture) {
    val id = ids.incrementAndGet()
    var look by mutableStateOf<ImageBitmap?>(null)

    private companion object {
        val ids = AtomicLong()
    }
}

/**
 * What is attached, one row of thumbnails above the field that scrolls sideways (#2120): it unfolds
 * with the first and folds away with the last; one that joins fades in and is scrolled to, one that
 * leaves fades out and the others slide.
 */
@Composable
internal fun AttachmentStrip(attached: List<Attachment>, onRemove: (Attachment) -> Unit, modifier: Modifier = Modifier) {
    // The strip folds away with what it last held.
    var shown by remember { mutableStateOf(emptyList<Attachment>()) }
    if (attached.isNotEmpty()) shown = attached.toList()
    AnimatedVisibility(
        visible = attached.isNotEmpty(),
        modifier = modifier,
        enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
        exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
    ) {
        val list = rememberLazyListState()
        var held by remember { mutableStateOf(0) }
        LaunchedEffect(shown.size) {
            val joined = shown.size > held
            held = shown.size
            if (joined) list.animateScrollToItem(shown.lastIndex)
        }
        LazyRow(
            Modifier.fillMaxWidth().clipToBounds().testTag("attachments"),
            state = list,
            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        ) {
            itemsIndexed(shown, key = { _, attachment -> attachment.id }) { index, attachment ->
                AttachmentTile(
                    attachment,
                    index,
                    onRemove = { onRemove(attachment) },
                    Modifier.animateItem(
                        fadeInSpec = Motion.spec(Motion.ENTER),
                        placementSpec = Motion.spec(Motion.PANEL),
                        fadeOutSpec = Motion.spec(Motion.HOVER),
                    ),
                )
            }
        }
    }
}

/**
 * What is attached, over its name and its size, with its ×: a picture's thumbnail, which fades in
 * once read, or a file's glyph and type (#2132).
 */
@Composable
private fun AttachmentTile(attachment: Attachment, index: Int, onRemove: () -> Unit, modifier: Modifier = Modifier) {
    val palette = LocalPalette.current
    val picture = attachment.picture
    LaunchedEffect(attachment) {
        if (attachment.look == null && !picture.file) {
            attachment.look = withContext(Dispatchers.Default) { runCatching { decode(picture.bytes, 256) }.getOrNull() }
        }
    }
    val look = attachment.look
    val alpha by animateFloatAsState(if (look != null) 1f else 0f, Motion.spec(Motion.ENTER), label = "attachment")
    Column(modifier.width(84.dp).testTag("attached:$index")) {
        Box(Modifier.fillMaxWidth().height(56.dp).clip(RoundedCornerShape(Radius.Line)).background(palette.card2)) {
            if (look != null) Image(look, null, Modifier.fillMaxSize().alpha(alpha), contentScale = ContentScale.Crop)
            if (picture.file) {
                Column(Modifier.align(Alignment.Center), horizontalAlignment = Alignment.CenterHorizontally) {
                    Glyph(Icons.File, palette.mute, size = 18.dp)
                    BasicText(typeOf(picture.name), style = Type.Small.copy(color = palette.text), maxLines = 1)
                }
            }
            IconButton(
                Icons.Close,
                "Remove",
                onRemove,
                modifier = Modifier.align(Alignment.TopEnd).testTag("remove:$index"),
                kind = ButtonKind.Secondary,
                size = 28.dp,
                at = Alignment.TopEnd,
            )
        }
        BasicText(
            picture.name.ifEmpty { if (picture.file) "file" else "picture" },
            Modifier.padding(top = Space.Hair),
            style = Type.Small.copy(color = palette.text),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        BasicText(size(picture.bytes.size), style = Type.Small.copy(color = palette.faint), maxLines = 1)
    }
}
