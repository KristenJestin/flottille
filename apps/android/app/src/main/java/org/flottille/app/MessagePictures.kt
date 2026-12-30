package org.flottille.app

import android.util.LruCache
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Icons
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.Entry
import org.flottille.core.Part
import org.flottille.core.Phone
import org.flottille.core.PhoneException

/** What a tap on a picture of a message does, on its chip as on its thumbnail. */
private const val OPEN_PICTURE = "Open the picture"

/** What the page says of a picture whose bytes are none this phone reads. */
internal const val UNREADABLE = "This picture could not be read"

/** What is kept of the pictures read, all together. */
private const val KEPT_BYTES = 24 * 1024 * 1024

/** What is kept of their thumbnails, decoded, all together. */
private const val KEPT_LOOKS = 16 * 1024 * 1024

/** How wide a thumbnail's picture is decoded, in pixels. */
private const val THUMBNAIL_WIDE = 400

/**
 * The pictures of the conversation [key], read from its machine. The last ones read are kept in
 * memory while its page is open: they show and open while the machine is off ([online]). So are their
 * thumbnails, for one that comes back into sight. A picture is decoded on [decoding], never on the
 * thread that draws, which a large one would hold.
 */
internal class MessagePictures(
    private val phone: Phone,
    private val key: SessionKey,
    val online: State<Boolean>,
    val viewer: PictureViewer,
    private val scope: CoroutineScope,
    /** The most pixels a picture is decoded to on its width: the screen's narrow side. */
    private val wide: Int,
    private val onToast: State<(String) -> Unit>,
    private val decoding: CoroutineDispatcher = Dispatchers.Default,
) {
    private val kept = object : LruCache<String, ByteArray>(KEPT_BYTES) {
        override fun sizeOf(name: String, bytes: ByteArray) = bytes.size
    }
    private val looks = object : LruCache<String, ImageBitmap>(KEPT_LOOKS) {
        override fun sizeOf(name: String, look: ImageBitmap) = look.width * look.height * 4
    }
    private var opening: Job? = null

    suspend fun bytes(name: String): ByteArray =
        kept[name] ?: phone.picture(key.machine, key.agent, name).also { kept.put(name, it) }

    /** The thumbnail of the picture [name] when it is kept. */
    fun look(name: String): ImageBitmap? = looks[name]

    /** The thumbnail of the picture [name], read and decoded unless it is kept; none when it is no picture. */
    suspend fun thumbnail(name: String): ImageBitmap? = look(name) ?: run {
        val bytes = bytes(name)
        withContext(decoding) { decode(bytes, THUMBNAIL_WIDE) }?.also { looks.put(name, it) }
    }

    /** Where the picture [number] of the message [id] is drawn: its thumbnail, or its chip in the words. */
    fun spot(id: String, number: Int, chip: Boolean) =
        "${key.machine}:${key.agent}:$id:$number${if (chip) ":chip" else ""}"

    /**
     * Opens the picture [number] of the message [entry], from its thumbnail when it is in sight, else
     * from its chip, which was tapped. One that cannot be read says why.
     */
    fun open(entry: Entry, id: String, number: Int) {
        if (opening?.isActive == true || viewer.shown != null) return
        opening = scope.launch {
            val name = entry.images[number - 1]
            try {
                val bytes = bytes(name)
                val image = withContext(decoding) { decode(bytes, wide) }
                if (image == null) {
                    onToast.value(UNREADABLE)
                } else {
                    val thumbnail = spot(id, number, chip = false)
                    val from = if (viewer.inSight(thumbnail)) thumbnail else spot(id, number, chip = true)
                    viewer.open(OpenPicture(image, number, entry.images.size, entry.nameOf(number), from))
                }
            } catch (refused: PhoneException) {
                onToast.value(refused.why)
            }
        }
    }
}

/** The name the user's picture [number] had, which its marker says; empty when none does. */
private fun Entry.nameOf(number: Int): String =
    parts.firstOrNull { it.picture.isNotEmpty() && it.number == number }?.name.orEmpty()

@Composable
internal fun rememberMessagePictures(phone: Phone, key: SessionKey, online: Boolean, onToast: (String) -> Unit): MessagePictures {
    val viewer = LocalPictureViewer.current
    val scope = rememberCoroutineScope()
    val linked = rememberUpdatedState(online)
    val toast = rememberUpdatedState(onToast)
    val screen = LocalContext.current.resources.displayMetrics
    val wide = minOf(screen.widthPixels, screen.heightPixels)
    return remember(phone, key, viewer) { MessagePictures(phone, key, linked, viewer, scope, wide, toast) }
}

/** The pictures of the message [entry], above its bubble. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun Thumbnails(pictures: MessagePictures, entry: Entry, id: String) {
    FlowRow(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm, Alignment.End),
        verticalArrangement = Arrangement.spacedBy(Space.Sm),
    ) {
        entry.images.indices.forEach { at -> key(at) { Thumbnail(pictures, entry, id, at + 1) } }
    }
}

/**
 * A picture of a message: a placeholder that fades into the picture once it is in. One its machine
 * could not give, being off, is asked again when it is back. It is not drawn here while it is open.
 */
@Composable
private fun Thumbnail(pictures: MessagePictures, entry: Entry, id: String, number: Int) {
    val palette = LocalPalette.current
    val name = entry.images[number - 1]
    val online by pictures.online
    val look by produceState(pictures.look(name), pictures, name, online) {
        if (value != null) return@produceState
        value = try {
            pictures.thumbnail(name)
        } catch (refused: PhoneException) {
            null
        }
    }
    val alpha by animateFloatAsState(if (look != null) 1f else 0f, Motion.spec(Motion.ENTER), label = "picture")
    val source = remember { MutableInteractionSource() }
    val sinks by pressedSize(source)
    val spot = pictures.spot(id, number, chip = false)
    val shape = RoundedCornerShape(CORNER)
    val said = entry.nameOf(number)
    Box(
        Modifier
            .size(132.dp, 92.dp)
            .placed(pictures.viewer, spot)
            .graphicsLayer {
                scaleX = sinks
                scaleY = sinks
                this.alpha = if (pictures.viewer.shown?.from == spot) 0f else 1f
            }
            .clip(shape)
            .background(palette.field)
            .border(1.dp, palette.line2, shape)
            .testTag("picture:$name")
            .clickable(interactionSource = source, indication = null, onClickLabel = OPEN_PICTURE, role = Role.Button) { pictures.open(entry, id, number) }
            .semantics(mergeDescendants = true) { contentDescription = pictureSaid(number, said) },
        contentAlignment = Alignment.Center,
    ) {
        val shown = look
        if (shown != null) {
            Image(shown, null, Modifier.fillMaxSize().alpha(alpha), contentScale = ContentScale.Crop)
        } else {
            BasicText(
                said.ifEmpty { name },
                Modifier.padding(horizontal = Space.Sm),
                style = Type.Small.copy(color = palette.faint),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** What a screen reader says of a picture: its number, and its name when it has one. */
internal fun pictureSaid(number: Int, name: String): String = if (name.isEmpty()) "Image $number" else "Image $number: $name"

/** The size of what sinks as it is pressed. */
@Composable
private fun pressedSize(source: MutableInteractionSource): State<Float> {
    val pressed by source.collectIsPressedAsState()
    return animateFloatAsState(if (pressed) Motion.PRESSED else 1f, Motion.spec(Motion.PRESS), label = "pressed size")
}

private val ChipType = Type.Chip.copy(fontWeight = FontWeight.Medium)

/** The room the chip of [part] takes in the line. */
internal fun pictureChipRoom(part: Part, measurer: TextMeasurer, density: Density): IntSize = with(density) {
    val words = measurer.measure("Image ${part.number}", ChipType, maxLines = 1).size
    // A pixel more: a room is cut to whole pixels.
    IntSize(
        words.width + (6.dp + ChipType.fontSize.toDp() + 5.dp + 8.dp).roundToPx() + 2,
        maxOf(words.height, ChipType.fontSize.roundToPx()) + 4.dp.roundToPx() + 1,
    )
}

/** The chip of a picture, in the line where the user put it: its glyph and its number, which a tap opens. */
@Composable
internal fun PictureChip(pictures: MessagePictures, entry: Entry, id: String, part: Part) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val fill by animateColorAsState(if (pressed) palette.hover else palette.sel, Motion.spec(Motion.HOVER), label = "picture chip")
    val sinks by pressedSize(source)
    val shape = RoundedCornerShape(Radius.Small)
    Row(
        Modifier
            .fillMaxSize()
            .placed(pictures.viewer, pictures.spot(id, part.number, chip = true))
            .graphicsLayer {
                scaleX = sinks
                scaleY = sinks
            }
            .clip(shape)
            .background(fill)
            .border(1.dp, palette.line2, shape)
            .testTag("sent-picture:${part.number}")
            .clickable(interactionSource = source, indication = null, onClickLabel = OPEN_PICTURE, role = Role.Button) { pictures.open(entry, id, part.number) }
            .semantics(mergeDescendants = true) { contentDescription = pictureSaid(part.number, part.name) }
            .padding(start = 6.dp, end = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(5.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Glyph(Icons.Image, palette.text, size = with(LocalDensity.current) { ChipType.fontSize.toDp() })
        BasicText("Image ${part.number}", style = ChipType.copy(color = palette.text), maxLines = 1, softWrap = false)
    }
}
