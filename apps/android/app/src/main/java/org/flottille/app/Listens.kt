package org.flottille.app

import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import java.time.ZoneId
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.Confirm
import org.flottille.app.ui.FButton
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Height
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Mono
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Space
import org.flottille.app.ui.Tag
import org.flottille.app.ui.Type
import org.flottille.core.Conversation
import org.flottille.core.Listen
import org.flottille.core.ListenHeard
import org.flottille.core.ListenSaid
import org.flottille.core.NoteWords
import org.flottille.core.Phone
import org.flottille.core.PhoneException

/** How often the times ago are said again while the rail is open. */
private const val SAY_AGAIN = 20_000L

/** How much bigger the ear of a row is as something is heard. */
private const val HIT = 0.18f

private val Written = Type.Small.copy(fontFamily = Mono)

/**
 * What a bot listens to, as its rail draws it (`docs/bots.md`, "What it listens to"): each
 * subscription, what it says at an instant, and what the user does to it, on the bot's machine.
 */
internal class Listening(
    val listens: List<Listen>,
    val deaf: String?,
    val bot: String,
    val now: () -> Long,
    val said: (Listen, Long) -> ListenSaid,
    /** Those a change is on its way for. */
    val acting: Set<Long>,
    /** Pause or Resume, and Remove, which asks first; none for a viewer, who changes nothing. */
    val onPause: ((Listen) -> Unit)?,
    val onRemove: ((Listen) -> Unit)?,
    /** The one whose removal is asked. */
    val removing: Listen?,
    val onRemoval: (Boolean) -> Unit,
)

@Composable
internal fun rememberListening(
    phone: Phone,
    key: SessionKey,
    page: Conversation?,
    bot: String,
    readOnly: Boolean,
    zone: ZoneId,
    now: () -> Long,
    onToast: (String) -> Unit,
    onDone: (String) -> Unit,
): Listening {
    val scope = rememberCoroutineScope()
    val twelve = !android.text.format.DateFormat.is24HourFormat(LocalContext.current)
    val acting = remember(key) { mutableStateListOf<Long>() }
    var removing by remember(key) { mutableStateOf<Listen?>(null) }
    val listens = page?.listens.orEmpty()

    fun act(listen: Listen, done: String?, refused: String, deed: suspend () -> Unit) {
        acting += listen.id
        scope.launch {
            try {
                deed()
                if (done != null) onDone(done)
            } catch (why: PhoneException) {
                onToast("$refused: ${why.why}")
            } finally {
                acting -= listen.id
            }
        }
    }
    return Listening(
        listens = listens,
        deaf = page?.deaf,
        bot = bot,
        now = now,
        said = { listen, at -> phone.listenSaid(listen, bot, at, zone, twelve) },
        acting = acting.toSet(),
        onPause = if (readOnly) null else { listen ->
            val paused = !listen.paused
            // Its row and its button say it: only a refusal is a toast.
            act(listen, null, if (paused) "Not paused" else "Not resumed") {
                phone.pauseListen(key.machine, listen.id, paused)
            }
        },
        onRemove = if (readOnly) null else ({ removing = it }),
        // Gone meanwhile (the bot removed it): there is nothing left to confirm.
        removing = removing?.takeIf { asked -> listens.any { it.id == asked.id } },
        onRemoval = { confirmed ->
            val listen = removing
            removing = null
            if (confirmed && listen != null) act(listen, "Removed", "Not removed") { phone.removeListen(key.machine, listen.id) }
        },
    )
}

/** The confirmation of a removal, over the whole page. */
@Composable
internal fun ListenRemoval(listening: Listening) {
    // Its words stay while it fades out.
    var title by remember { mutableStateOf("") }
    listening.removing?.let { title = it.title }
    Confirm(
        visible = listening.removing != null,
        title = "Stop listening?",
        body = "${listening.bot} is no longer woken by “$title”. It can listen to it again if you ask.",
        confirm = "Remove",
        onConfirm = { listening.onRemoval(true) },
        onCancel = { listening.onRemoval(false) },
    )
}

/** The rows of what a bot listens to, the oldest first, each folded at first. */
@Composable
internal fun ListenLines(listening: Listening) {
    val palette = LocalPalette.current
    // The times ago move on by themselves, and are said anew as something is heard.
    var now by remember(listening.listens) { mutableLongStateOf(listening.now()) }
    LaunchedEffect(listening.listens) {
        while (true) {
            delay(SAY_AGAIN)
            now = listening.now()
        }
    }
    Column(Modifier.fillMaxWidth().testTag("bot-listens"), verticalArrangement = Arrangement.spacedBy(Space.Hair)) {
        Unfolding(listening.listens, id = { "${it.id}" }) { ListenLine(it, listening, now) }
        Unfolding(listOfNotNull(listening.deaf), id = { "deaf" }) {
            Changing(it, Modifier.padding(horizontal = Space.Sm, vertical = Space.Xs).testTag("listens-deaf"), color = palette.faint)
        }
    }
}

/** A text that cross-fades into the next one. */
@Composable
private fun Changing(text: String, modifier: Modifier = Modifier, style: TextStyle = Type.Small, color: Color) {
    Crossfade(text, animationSpec = Motion.spec(Motion.HOVER), label = "listen text") { Label(it, modifier, style, color) }
}

/**
 * One subscription in the rail: its ear, which lights as something is heard, its title and its last
 * sign; a tap unfolds the rest under it, folded at first.
 */
@Composable
private fun ListenLine(listen: Listen, listening: Listening, now: Long) {
    val palette = LocalPalette.current
    val said = remember(listen, listening.bot, now) { listening.said(listen, now) }
    var unfolded by remember(listen.id) { mutableStateOf(false) }
    val source = remember { MutableInteractionSource() }
    val turn by animateFloatAsState(if (unfolded) 90f else 0f, Motion.spec(Motion.PANEL), label = "listen chevron")
    val ear by animateColorAsState(if (listen.paused) palette.faint else palette.mute, Motion.spec(Motion.PANEL), label = "listen ear")
    val ink by animateColorAsState(if (listen.paused) palette.faint else palette.text, Motion.spec(Motion.PANEL), label = "listen title ink")
    val hit = remember { Animatable(0f) }
    var newest by remember { mutableLongStateOf(said.newest) }
    LaunchedEffect(said.newest) {
        if (said.newest == newest) return@LaunchedEffect
        newest = said.newest
        hit.animateTo(1f, Motion.spec(Motion.HOVER))
        hit.animateTo(0f, Motion.spec(Motion.COVER))
    }
    Column(Modifier.fillMaxWidth().testTag("listen:${listen.id}")) {
        Row(
            Modifier
                .fillMaxWidth()
                .background(pressed(source), RoundedCornerShape(Radius.Line))
                .testTag("listen-line:${listen.id}")
                .semantics { stateDescription = if (unfolded) "Unfolded" else "Folded" }
                .clickable(interactionSource = source, indication = null, role = Role.Button) { unfolded = !unfolded }
                .heightIn(min = Height.Line)
                .padding(horizontal = Space.Sm, vertical = Space.Tight),
            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                Modifier.graphicsLayer {
                    scaleX = 1f + HIT * hit.value
                    scaleY = 1f + HIT * hit.value
                },
            ) { Glyph(Icons.Bell, lerp(ear, palette.run, hit.value), size = 15.dp) }
            Column(Modifier.weight(1f)) {
                Crossfade(listen.title, animationSpec = Motion.spec(Motion.HOVER), label = "listen title") {
                    BasicText(it, style = Type.Label.copy(color = ink), maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                Crossfade(said.tag to said.sign, animationSpec = Motion.spec(Motion.HOVER), label = "listen sign") { (tag, sign) ->
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                        // Paused says it all; Too many says when after it.
                        if (tag.isNotEmpty()) {
                            Tag(
                                tag,
                                Modifier.testTag("listen-tag:${listen.id}"),
                                vertical = 0.dp,
                                ink = if (sign.isEmpty()) palette.mute else palette.waitInk,
                                fill = if (sign.isEmpty()) palette.card2 else palette.waitBg,
                            )
                        }
                        if (sign.isNotEmpty()) Label(sign, Modifier.testTag("listen-sign:${listen.id}"), style = Type.Small, color = palette.faint)
                    }
                }
            }
            Box(Modifier.rotate(turn)) { Glyph(Icons.Chevron, palette.faint, size = 12.dp) }
        }
        Folding(unfolded) { ListenBody(listen, said, listening) }
    }
}

/** What a row unfolds to: what it listens to, the bot's note, its last events, and what is done to it. */
@Composable
private fun ListenBody(listen: Listen, said: ListenSaid, listening: Listening) {
    val palette = LocalPalette.current
    val id = listen.id
    Column(Modifier.fillMaxWidth().padding(start = 31.dp, end = Space.Sm, bottom = Space.Sm).testTag("listen-body:$id")) {
        Heading("Listens to")
        Changing(said.what, Modifier.testTag("listen-what:$id"), Written, palette.text)
        Unfolding(listOf(said.onlyWhen).filter { it.isNotEmpty() }, id = { "when" }) {
            Changing(it, Modifier.testTag("listen-when:$id"), Written, palette.text)
        }
        Unfolding(listOf(said.note).filter { it.isNotEmpty() }, id = { "note" }) {
            Column {
                Heading("Its note")
                NoteLine(it, Modifier.testTag("listen-note:$id"))
            }
        }
        Heading("Last heard")
        Folding(said.heard.isEmpty()) { Label("Nothing yet", style = Type.Small, color = palette.mute) }
        Unfolding(said.heard, id = { it.key }, newestFirst = true) { HeardLine(it, Modifier.testTag("listen-heard:$id")) }
        Unfolding(listOfNotNull(said.flood), id = { "flood" }) {
            Changing(it, Modifier.padding(top = Space.Sm).testTag("listen-flood:$id"), color = palette.mute)
        }
        Unfolding(listOfNotNull(said.lost), id = { "lost" }) {
            Changing(it, Modifier.padding(top = Space.Sm).testTag("listen-lost:$id"), color = palette.mute)
        }
        if (listening.onPause != null && listening.onRemove != null) {
            Row(Modifier.padding(top = Space.Sm), horizontalArrangement = Arrangement.spacedBy(Space.Sm)) {
                val free = id !in listening.acting
                val pause = if (listen.paused) "Resume" else "Pause"
                FButton(
                    pause,
                    { listening.onPause.invoke(listen) },
                    Modifier.testTag("listen-pause:$id").semantics {
                        contentDescription = "$pause ${listen.title}"
                        // What changed, said as it changes: no toast says it.
                        stateDescription = if (listen.paused) "Paused" else "Listening"
                    },
                    enabled = free,
                )
                FButton(
                    "Remove",
                    { listening.onRemove.invoke(listen) },
                    Modifier.testTag("listen-remove:$id").semantics { contentDescription = "Remove ${listen.title}" },
                    kind = ButtonKind.Ghost,
                    enabled = free,
                )
            }
        }
    }
}

@Composable
private fun Heading(text: String) = Label(text, Modifier.padding(top = Space.Sm), Type.Small, LocalPalette.current.faint)

/** The bot's note, its code in the code's face. */
@Composable
private fun NoteLine(note: List<NoteWords>, modifier: Modifier) {
    val palette = LocalPalette.current
    Crossfade(note, animationSpec = Motion.spec(Motion.HOVER), label = "listen note") { words ->
        val text = buildAnnotatedString {
            words.forEach {
                if (it.code) withStyle(SpanStyle(color = palette.text, fontFamily = Mono)) { append(it.words) } else append(it.words)
            }
        }
        BasicText(text, modifier, style = Type.Small.copy(color = palette.mute))
    }
}

/** An event it heard and when, which goes under it where a grown text leaves no room beside. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun HeardLine(heard: ListenHeard, modifier: Modifier) {
    val palette = LocalPalette.current
    val ink by animateColorAsState(if (heard.held) palette.faint else palette.mute, Motion.spec(Motion.PANEL), label = "heard ink")
    FlowRow(
        modifier.fillMaxWidth().semantics(mergeDescendants = true) {}.padding(vertical = Space.Hair),
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Changing(heard.said, Modifier.padding(end = Space.Sm), Written, ink)
        Changing(heard.at, style = Written, color = palette.faint)
    }
}
