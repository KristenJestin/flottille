package org.flottille.app

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.flottille.app.face.Face
import org.flottille.app.face.StillFace
import org.flottille.app.ui.FButton
import org.flottille.app.ui.Group
import org.flottille.app.ui.GroupRow
import org.flottille.app.ui.Label
import org.flottille.app.ui.Leads
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.PageHead
import org.flottille.app.ui.RowType
import org.flottille.app.ui.Space
import org.flottille.app.ui.Switched
import org.flottille.app.ui.Type
import org.flottille.app.ui.Unfolding
import org.flottille.app.ui.Value
import org.flottille.core.FaceChoice
import org.flottille.core.FaceFamily
import org.flottille.core.FaceLook
import org.flottille.core.FaceOption
import org.flottille.core.FaceSurprise

/**
 * A bot's face being chosen (`docs/bots.md`, "Choosing a face"), from the one it [had]: nothing of it is
 * kept before Save. What was chosen by hand locks itself, and in a bot's settings the head and the colour,
 * by which it is known, are locked from the start ([locked]: the families, by key).
 */
internal class FaceDraft(had: FaceLook, locked: Set<String> = setOf("head", "colour")) {
    var look by mutableStateOf(had)
        private set

    /** The families "Surprise me" keeps, by key. */
    var locked by mutableStateOf(locked)
        private set

    /** The last surprise had nothing new to give. */
    var nothingLeft by mutableStateOf(false)
        private set
    private val surprise = FaceSurprise()

    fun choose(family: String, option: FaceOption) {
        look = option.gives
        locked = locked + family
        nothingLeft = false
    }

    fun turn(family: String) {
        locked = if (family in locked) locked - family else locked + family
        nothingLeft = false
    }

    fun mouth(on: Boolean) {
        look = look.copy(mouth = on)
    }

    /** Another face, unlike the [others]; [role] suggests a hat now and then. */
    fun surprise(others: List<FaceLook>, role: String) {
        val next = surprise.next(look, locked, others, role)
        nothingLeft = next == null
        if (next != null) look = next
    }
}

/** A look as what a rotation, or the end of the process, keeps of it; and back. */
internal fun FaceLook.kept(): ArrayList<Any> = arrayListOf(head, colour, mouth, eyes, top, mark, temper)

internal fun keptLook(kept: List<*>): FaceLook =
    FaceLook(kept[0] as String, kept[1] as String, kept[2] as Boolean, kept[3] as String, kept[4] as String, kept[5] as String, kept[6] as String)

/** The side of the face being chosen, of an option of a grid, and of its face. */
private val LARGE = 128.dp
private val TILE = 64.dp
private val TILE_FACE = 50.dp

/** The large face with "Surprise me" and what it keeps, then a row a family, and the mouth. Not [enabled], it is only read. */
@Composable
internal fun FaceForm(draft: FaceDraft, id: String, enabled: Boolean, onSurprise: () -> Unit, onOpen: (String) -> Unit) {
    val palette = LocalPalette.current
    Column(verticalArrangement = Arrangement.spacedBy(Space.Md)) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.Lg), verticalAlignment = Alignment.CenterVertically) {
            Face(id, draft.look, "awake", LARGE, Modifier.testTag("face-large"))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.Sm)) {
                FButton("Surprise me", onSurprise, Modifier.testTag("face-surprise"), enabled = enabled)
                Crossfade(FaceChoice.keeps(draft.locked), animationSpec = Motion.spec(Motion.HOVER), label = "face keeps") {
                    Label(it, Modifier.testTag("face-keeps"), Type.Small, palette.mute)
                }
                Unfolding(FaceChoice.nothingLeft.takeIf { draft.nothingLeft }) {
                    Label(it, Modifier.testTag("face-nothing-left"), Type.Small, palette.wait)
                }
            }
        }
        Group {
            FaceChoice.families(draft.look).forEachIndexed { at, family ->
                GroupRow(
                    Modifier.testTag("face-row:${family.key}"),
                    first = at == 0,
                    onClick = { onOpen(family.key) },
                    enabled = enabled,
                    end = {
                        Value(family.value, Modifier.widthIn(max = 124.dp).testTag("face-value:${family.key}"), TextAlign.End)
                        Padlock(family, family.key in draft.locked, enabled) { draft.turn(family.key) }
                        Leads()
                    },
                ) { Label(family.title, style = RowType.Main) }
            }
            GroupRow(
                Modifier.testTag("face-mouth"),
                onClick = { draft.mouth(!draft.look.mouth) },
                enabled = enabled,
                switched = draft.look.mouth,
                end = { Switched(draft.look.mouth) },
            ) { Label("Mouth", style = RowType.Main) }
        }
    }
}

/**
 * The page of the family [key], over the form it comes from: the face being chosen, which shows each
 * choice at once, and its options under it. No [key]: it slides away, still drawn from the last one.
 */
@Composable
internal fun FacePage(draft: FaceDraft, id: String, key: String?, role: String, onBack: () -> Unit) {
    val palette = LocalPalette.current
    var shown by remember { mutableStateOf(key) }
    if (key != null) shown = key
    AnimatedVisibility(
        visible = key != null,
        enter = slideInHorizontally(Motion.spec(Motion.PANEL)) { it / 4 } + fadeIn(Motion.spec(Motion.PANEL)),
        exit = slideOutHorizontally(Motion.spec(Motion.PANEL)) { it / 4 } + fadeOut(Motion.spec(Motion.PANEL)),
    ) {
        val family = FaceChoice.families(draft.look).firstOrNull { it.key == shown } ?: return@AnimatedVisibility
        BackHandler { onBack() }
        // It takes every tap: none falls to the sheet under it, whose scrim closes the settings.
        Column(Modifier.fillMaxSize().background(palette.bg).pointerInput(Unit) { detectTapGestures { } }.testTag("face-page:${family.key}")) {
            PageHead(onBack, "face-back") {
                Row(horizontalArrangement = Arrangement.spacedBy(Space.Md), verticalAlignment = Alignment.CenterVertically) {
                    Label(family.title, style = Type.Title)
                    Value(family.value, Modifier.weight(1f).testTag("face-chosen"))
                    Padlock(family, family.key in draft.locked) { draft.turn(family.key) }
                }
            }
            Box(Modifier.fillMaxWidth().padding(vertical = Space.Sm), contentAlignment = Alignment.Center) {
                Face(id, draft.look, "awake", LARGE)
            }
            val options = remember(family.key, draft.look, role) { FaceChoice.options(family.key, draft.look, role) }
            LazyVerticalGrid(
                GridCells.Adaptive(TILE),
                Modifier.weight(1f).testTag("face-grid"),
                contentPadding = PaddingValues(start = Space.Lg, top = Space.Sm, end = Space.Lg, bottom = 32.dp),
                horizontalArrangement = Arrangement.spacedBy(Space.Xs),
                // Room for the word of a hat that is suggested, which hangs under it.
                verticalArrangement = Arrangement.spacedBy(Space.Md),
            ) {
                items(options, key = { it.name }) { option ->
                    Option(option, Modifier.testTag("face-option:${option.name}")) { draft.choose(family.key, option) }
                }
            }
        }
    }
}

/** The word under the hat its role suggests, which a screen reader hears with the hat's name. */
private const val SUGGESTED = "Suggested"
private val SUGGESTED_TYPE = Type.Small.copy(fontSize = 10.sp, fontWeight = FontWeight.SemiBold)

/** An option of a grid: the bot's own face with it on, ringed when it is the one chosen. */
@Composable
private fun Option(option: FaceOption, modifier: Modifier, onChoose: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val fill by animateColorAsState(
        if (option.chosen) palette.sel else if (pressed) palette.hover else palette.hover.copy(alpha = 0f),
        Motion.spec(if (option.chosen) Motion.PANEL else Motion.HOVER),
        label = "option fill",
    )
    val ring by animateColorAsState(if (option.chosen) palette.acc else palette.acc.copy(alpha = 0f), Motion.spec(Motion.PANEL), label = "option ring")
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        Box(
            modifier
                .size(TILE)
                .background(fill, RoundedCornerShape(10.dp))
                .border(2.dp, ring, RoundedCornerShape(10.dp))
                .selectable(option.chosen, source, indication = null, role = Role.RadioButton, onClick = onChoose)
                .semantics { contentDescription = if (option.suggested) "${option.label}, $SUGGESTED" else option.label },
            contentAlignment = Alignment.Center,
        ) {
            StillFace(option.drawn, TILE_FACE)
            if (option.suggested) {
                // It hangs under the option, wider than it when the text is large.
                Box(
                    Modifier
                        .align(Alignment.BottomCenter)
                        .wrapContentWidth(unbounded = true)
                        .offset(y = 10.dp)
                        .background(palette.acc, RoundedCornerShape(8.dp))
                        .padding(horizontal = Space.Xs, vertical = 1.dp),
                ) { Label(SUGGESTED, style = SUGGESTED_TYPE, color = palette.onAcc) }
            }
        }
    }
}

/** How far the shackle of an open padlock is lifted, in units of its drawing (16 a side). */
private const val LIFTED = 2.4f

/** The padlock of a family: shut, "Surprise me" keeps what it has. Its shackle lifts, its body and its ground fill, over [Motion.PANEL]. */
@Composable
private fun Padlock(family: FaceFamily, locked: Boolean, enabled: Boolean = true, onTurn: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val shut by animateFloatAsState(if (locked) 1f else 0f, Motion.spec(Motion.PANEL), label = "padlock")
    val fill by animateColorAsState(if (pressed) palette.sel else palette.sel.copy(alpha = 0f), Motion.spec(Motion.HOVER), label = "padlock fill")
    val said = if (locked) "locked: “Surprise me” keeps it" else "open: “Surprise me” may change it"
    Box(
        Modifier
            .size(40.dp)
            .background(fill, CircleShape)
            .testTag("face-lock:${family.key}")
            .toggleable(locked, source, indication = null, enabled = enabled, role = Role.Switch) { onTurn() }
            .semantics { contentDescription = "${family.title}, $said" },
        contentAlignment = Alignment.Center,
    ) {
        Canvas(Modifier.size(18.dp)) {
            val ink = lerp(palette.mute, palette.text, shut)
            scale(size.width / 16f, pivot = Offset.Zero) {
                val up = LIFTED * (1f - shut)
                val shackle = Path().apply {
                    moveTo(5f, 10f - up)
                    lineTo(5f, 5f - up)
                    arcTo(Rect(5f, 2f - up, 11f, 8f - up), 180f, 180f, false)
                    lineTo(11f, 7.2f - up)
                }
                drawPath(shackle, ink, style = Stroke(1.5f, cap = StrokeCap.Round))
                val corner = CornerRadius(2.5f)
                drawRoundRect(lerp(palette.card, ink, shut), Offset(2.25f, 6.5f), Size(11.5f, 8.3f), corner)
                drawRoundRect(ink, Offset(3f, 7.25f), Size(10f, 6.8f), CornerRadius(1.75f), style = Stroke(1.5f))
            }
        }
    }
}
