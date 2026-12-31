package org.flottille.app

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.ui.draw.alpha
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.compose.runtime.toMutableStateList
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.Height
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.Part
import org.flottille.core.Phone
import org.flottille.core.PhoneException
import org.flottille.core.Quote
import org.flottille.core.Reply

/** The answers of a card, as the message being sent shows them. */
internal fun answersSaid(replies: List<Reply>): List<Part> =
    replies.joinToString("\n") { reply ->
        (reply.choices + reply.text).filter { it.isNotBlank() }.joinToString(", ")
    }.let { said -> if (said.isEmpty()) emptyList() else listOf(Part(said)) }

/** A message sent to a bot that its conversation does not show yet: [after], the last event shown as it was sent. */
internal data class Sending(val id: Int, val parts: List<Part>, val after: Long) {
    /** Whether [entry], of the conversation, says the same: cut at the same quotes, or the same words. */
    fun shownAs(entry: Entry): Boolean =
        if (parts.any { it.number != 0 }) parts == entry.parts else entry.parts.isEmpty() && parts.joinToString("") { it.words } == entry.text
}

/**
 * The messages sent to a bot and not read yet, above its composer: each drawn as the user's
 * message, saying only [said]: "Sending…" (a bot is never queued, #2118), or that the bot tidies
 * its memory and reads it right after (#2436), the one fading into the other. Each unfolds in, and folds away
 * once its conversation shows it.
 */
@Composable
internal fun SendingMessages(sending: List<Sending>, said: String) {
    val palette = LocalPalette.current
    LazyColumn(Modifier.fillMaxWidth().heightIn(max = 240.dp).padding(horizontal = Space.Lg)) {
        items(sending, key = { "sending:${it.id}" }) { message ->
            Row(
                Modifier
                    .fillMaxWidth()
                    .padding(bottom = Space.Sm)
                    .animateItem(
                        fadeInSpec = Motion.spec(Motion.ENTER),
                        placementSpec = Motion.spec(Motion.PANEL),
                        fadeOutSpec = Motion.spec(Motion.HOVER),
                    ),
                horizontalArrangement = Arrangement.End,
            ) {
                Box(Modifier.fillMaxWidth(0.85f), contentAlignment = Alignment.CenterEnd) {
                    Column(
                        Modifier
                            .background(palette.card2, Radius.Bubble)
                            .testTag("sending:${message.id}")
                            .padding(horizontal = Space.Roomy, vertical = Space.Snug),
                        horizontalAlignment = Alignment.End,
                        verticalArrangement = Arrangement.spacedBy(Space.Xs),
                    ) {
                        when {
                            message.parts.any { it.number != 0 } -> QuotedText(message.parts)
                            message.parts.isNotEmpty() -> Label(message.parts.single().words)
                        }
                        Crossfade(targetState = said, animationSpec = Motion.spec(Motion.HOVER), label = "sending said") {
                            Label(it, style = Type.Small, color = palette.mute)
                        }
                    }
                }
            }
        }
    }
}

/** Where a message is sent: leaving its page, or turning the phone, stops none on its way. */
private val sends = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

/** Does [work] to its end, as a message is sent, though the page that waits for it is left meanwhile. */
internal suspend fun toItsEnd(work: suspend () -> Unit) = sends.async { work() }.await()

/** What a message sent to a bot says until the bot read it, as the window's. */
internal const val SENDING = "Sending…"

@Composable
internal fun Composer(
    phone: Phone,
    page: Conversation,
    key: SessionKey,
    attached: MutableList<Attachment>,
    quotes: MutableList<Quoting>,
    pictures: PictureSource,
    offline: String?,
    onToast: (String) -> Unit,
    waiting: Int,
    toBot: Boolean = false,
    placeholder: String,
    inSight: () -> List<Long> = { emptyList() },
    onSent: (List<Part>) -> Unit = {},
) {
    val palette = LocalPalette.current
    val scope = rememberCoroutineScope()
    // Kept until it is sent: an update, as anything that ends the app, takes nothing the user wrote.
    val context = LocalContext.current
    val drafts = remember { Drafts(context) }
    val draft = Drafts.message(key)
    var text by remember(key) { mutableStateOf(drafts[draft]) }
    var sending by remember(key) { mutableStateOf(false) }
    val write = { words: String ->
        text = words
        if (!sending) drafts[draft] = words
    }
    val kept = quotes.filter { !it.removed }
    val uncut = LocalUncut.current
    Writing(text)
    // A bot's field waits for its machine: the card over it says so. A session's says why as one sends.
    val waits = toBot && offline != null
    val canSend = !waits && (text.isNotBlank() || attached.isNotEmpty() || kept.isNotEmpty()) && !sending

    fun attach(picked: Pictured) {
        picked.refused?.let(onToast)
        for (picture in picked.pictures) {
            val held = attached.map { it.picture }
            val why = if (picture.file) FileLimits.refusal(held, picture) else PictureLimits.refusal(held.filter { !it.file }, picture)
            if (why != null) onToast(why) else attached += Attachment(picture)
        }
    }

    fun send() {
        // A message to a machine that is off is refused, never kept: it would arrive hours later.
        if (offline != null) {
            onToast(offline)
            return
        }
        sending = true
        // What this message holds: a picture attached while it goes is the next one's.
        val going = attached.toList()
        val seen = inSight()
        sends.launch {
            try {
                uncut.going(if (going.isEmpty()) Until.Sent else Until.File) {
                    // Sent as far as the phone knows, the page left meanwhile too: a refusal alone puts it back.
                    drafts[draft] = ""
                    if (toBot) {
                        phone.sendBot(key.machine, key.agent, written(text, kept), going.map { it.picture }, kept.map { it.quote() })
                    } else {
                        phone.send(key.machine, key.agent, written(text, kept), going.map { it.picture }, kept.map { it.quote() }, seen)
                    }
                    onSent(parts(text, kept))
                }
                text = ""
                attached.removeAll(going)
                kept.forEach { it.remove() }
            } catch (refused: PhoneException) {
                // The page may have been left, and opened again with something else written since.
                if (drafts[draft].isEmpty()) drafts[draft] = text
                onToast(if (refused.unanswered) "${refused.why}. It may have been sent: look at the conversation first." else refused.why)
            } finally {
                sending = false
            }
        }
    }

    Column(
        Modifier
            .fillMaxWidth()
            .background(palette.side)
            .padding(start = Space.Snug, end = Space.Snug, top = Space.Sm, bottom = Space.Sm),
        verticalArrangement = Arrangement.spacedBy(Space.Tight),
    ) {
        ComposerStatus(page.working, waiting, page.tidying)
        // Measured after the field and Send, in what is left: they keep their place on a short screen.
        AttachmentStrip(attached, onRemove = { attached.remove(it) }, Modifier.weight(1f, fill = false))
        Row(
            Modifier.fillMaxWidth().testTag("composer-bar"),
            horizontalArrangement = Arrangement.spacedBy(Space.Hair),
            verticalAlignment = Alignment.Bottom,
        ) {
            IconButton(Icons.Folder, "Gallery", { pictures.gallery(::attach) }, enabled = !waits)
            IconButton(Icons.Eye, "Camera", { pictures.camera { it?.let { picture -> attach(Pictured(listOf(picture))) } } }, enabled = !waits)
            IconButton(Icons.Clip, "Attach files", { pictures.files(::attach) }, enabled = !waits)
            Box(Modifier.weight(1f).padding(horizontal = Space.Xs)) { MessageField(text, write, quotes, placeholder, enabled = !waits) }
            // Stop takes Send's place while a turn runs and Send has nothing to send.
            Crossfade(targetState = page.working && !canSend, animationSpec = Motion.spec(Motion.PANEL), label = "send or stop") { stop ->
                if (stop) {
                    IconButton(
                        Icons.Stop,
                        "Stop",
                        { scope.launch { try { phone.stop(key.machine, key.agent) } catch (refused: PhoneException) { onToast(refused.why) } } },
                        kind = ButtonKind.Secondary,
                        modifier = Modifier.testTag("stop"),
                    )
                } else {
                    IconButton(Icons.Up, "Send", ::send, kind = ButtonKind.Primary, enabled = canSend, modifier = Modifier.testTag("send"))
                }
            }
        }
    }
}

/**
 * What the session does, above the composer: it works, or a bot tidies its memory ([tidying]), and
 * what waits for the user; nothing at rest.
 */
@Composable
private fun ComposerStatus(working: Boolean, waiting: Int, tidying: String?) {
    val palette = LocalPalette.current
    val doing = if (working) "Working" else tidying
    val said = when {
        waiting == 0 -> doing
        else -> (if (doing != null) "$doing · " else "") + if (waiting == 1) "one question or request waits for you" else "$waiting wait for you"
    }
    var shown by remember { mutableStateOf(said.orEmpty()) }
    if (said != null) shown = said
    AnimatedVisibility(
        visible = said != null,
        enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
        exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
    ) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = Space.Tight).testTag("composer-status"),
            horizontalArrangement = Arrangement.spacedBy(Space.Tight),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (working) Spinner()
            Crossfade(targetState = shown, animationSpec = Motion.spec(Motion.HOVER), label = "composer status") {
                Label(it, style = Type.Small, color = palette.faint)
            }
        }
    }
}

/** A small ring that turns while the agent works. */
@Composable
internal fun Spinner() {
    val palette = LocalPalette.current
    val turn by rememberInfiniteTransition(label = "spinner").animateFloat(
        0f,
        360f,
        infiniteRepeatable(tween(900, easing = LinearEasing)),
        label = "spinner turn",
    )
    Canvas(Modifier.size(10.dp).rotate(turn)) {
        drawArc(palette.run, 0f, 270f, false, style = Stroke(1.5.dp.toPx()))
    }
}

/**
 * The composer's field: round, its placeholder said until something is written; its ring fades in
 * with the focus. Each passage quoted is a chip in it, under the message's words (#2122), the
 * answer typed right after it.
 */
@Composable
private fun MessageField(text: String, onChange: (String) -> Unit, quotes: MutableList<Quoting>, placeholder: String, enabled: Boolean) {
    val palette = LocalPalette.current
    var focused by remember { mutableStateOf(false) }
    val words = remember { FocusRequester() }
    val ring by animateColorAsState(if (focused) palette.focus else palette.line2, Motion.spec(Motion.HOVER), label = "composer ring")
    val shown by animateFloatAsState(if (enabled) 1f else 0.6f, Motion.spec(Motion.HOVER), label = "composer enabled")
    Column(
        Modifier
            .fillMaxWidth()
            .testTag("composer-field")
            .alpha(shown)
            .background(palette.field, RoundedCornerShape(Radius.Dialog))
            .border(BorderStroke(1.dp, ring), RoundedCornerShape(Radius.Dialog))
            .onFocusChanged { focused = it.hasFocus }
            .heightIn(min = Height.Target)
            .padding(horizontal = Space.Roomy, vertical = Space.Snug),
        verticalArrangement = Arrangement.spacedBy(Space.Xs),
    ) {
        BasicTextField(
            value = text,
            onValueChange = onChange,
            enabled = enabled,
            maxLines = 6,
            textStyle = Type.Body.copy(color = palette.text),
            cursorBrush = SolidColor(palette.accInk),
            modifier = Modifier
                .fillMaxWidth()
                .testTag("composer")
                .semantics { contentDescription = "Message" }
                .focusRequester(words),
            decorationBox = { field ->
                Box {
                    if (text.isEmpty() && quotes.none { !it.removed }) {
                        BasicText(placeholder, style = Type.Body.copy(color = palette.faint), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    field()
                }
            },
        )
        // Numbered in their order, a chip that folds away taking no number.
        val kept = quotes.filter { !it.removed }
        quotes.toList().forEach { quoting ->
            androidx.compose.runtime.key(quoting.id) {
                // What is written before it: the answer after the chip before, else the words.
                val before = kept.indexOf(quoting).let { at -> if (at > 0) kept[at - 1].focus else words }
                // A chip folding away keeps the number it had.
                val number = if (quoting.removed) quoting.number else (kept.indexOf(quoting) + 1).also { quoting.number = it }
                QuoteChip(quoting, number, before, onGone = { quotes.remove(quoting) })
            }
        }
    }
}

/**
 * A passage of the conversation quoted into the composer ([id] names its chip), where it was
 * written ([agent], [seq]) and the user's [answer], typed right after its chip. [remove] folds its
 * chip away: from then on it is not sent, and the page forgets it once it is gone. One that was [there]
 * before a rotation does not unfold again, nor take the keyboard.
 */
class Quoting(val id: Long, val text: String, val agent: String, val seq: Long, there: Boolean = false) {
    var answer by mutableStateOf("")
    val shown = MutableTransitionState(there).apply { targetState = true }
    val removed: Boolean get() = !shown.targetState
    /** The number its chip said last: one folding away keeps it. */
    var number = 0
    /** Where the keyboard goes once it is quoted: right after its chip. */
    val focus = FocusRequester()

    fun remove() {
        shown.targetState = false
    }

    /** What the core sends beside the message: the passage, its words being in the text (#2122). */
    fun quote() = Quote(text, "", agent, seq)
}

/** The passages quoted and what was typed after each, through a rotation and the end of the process. */
internal val QuotesSaver = listSaver<SnapshotStateList<Quoting>, Any>(
    save = { quotes -> quotes.filter { !it.removed }.map { arrayListOf<Any>(it.id, it.text, it.agent, it.seq, it.answer) } },
    restore = { saved ->
        saved.map { it as List<*> }.map { (id, text, agent, seq, answer) ->
            Quoting(id as Long, text as String, agent as String, seq as Long, there = true).apply { this.answer = answer as String }
        }.toMutableStateList()
    },
)

/**
 * The message in the order it was written (#2122): the words, then each chip with what was typed
 * after it, a line each. It is drawn so while it is sent, as its conversation shows it then.
 */
fun parts(text: String, quotes: List<Quoting>): List<Part> {
    val parts = mutableListOf<Part>()
    val words = StringBuilder(typed(text.trim()))
    fun flush() {
        if (words.isNotEmpty()) parts += Part(words.toString())
        words.clear()
    }
    quotes.forEachIndexed { at, quoting ->
        if (words.isNotEmpty() || parts.isNotEmpty()) words.append("\n")
        flush()
        parts += Part("", at + 1, quoting.text, quoting.agent, quoting.seq)
        if (quoting.answer.isNotBlank()) words.append(" ").append(typed(quoting.answer.trim()))
    }
    flush()
    return parts
}

/** The same as it is sent: each chip its marker (`[Quote 1]`, as the window sends it). */
fun written(text: String, quotes: List<Quoting>): String =
    parts(text, quotes).joinToString("") { if (it.number == 0) it.words else "[Quote ${it.number}]" }

/** A quote's marker written by hand: a word joiner after its `[`, so that it stays words (as the window does). */
private val TypedMarker = Regex("""\[(Quote \d+])""")

fun typed(text: String): String = TypedMarker.replace(text, "[\u2060$1")

/** How many of the passage's words its chip says. */
private const val FIRST_WORDS = 3

/** The first words of a passage, between guillemets, as its chip says them: the window's. */
fun firstWords(passage: String): String {
    val words = passage.split(Regex("\\s+")).filter { it.isNotEmpty() }
    val cut = if (words.size > FIRST_WORDS) "…" else ""
    return "«" + words.take(FIRST_WORDS).joinToString(" ") + cut + "»"
}

/**
 * A quote in the composer's field: its chip (`Quote <number>`, the passage's first words, ×) and
 * what is typed right after it, its answer. It unfolds in, the keyboard on its answer, and folds
 * away on × or on Backspace right after it.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun QuoteChip(quoting: Quoting, number: Int, before: FocusRequester, onGone: () -> Unit) {
    val palette = LocalPalette.current
    if (quoting.shown.isIdle && !quoting.shown.currentState) LaunchedEffect(quoting) { onGone() }
    AnimatedVisibility(
        visibleState = quoting.shown,
        enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
        exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
    ) {
        LaunchedEffect(quoting) { if (!quoting.shown.currentState) quoting.focus.requestFocus() }
        // What is typed after the chip goes on its line when there is room, under it on a narrow
        // phone, as text wraps after a chip in the window.
        FlowRow(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(Space.Xs),
            verticalArrangement = Arrangement.spacedBy(Space.Xs),
        ) {
            Row(
                Modifier
                    .align(Alignment.CenterVertically)
                    .background(palette.card2, RoundedCornerShape(Radius.Small))
                    .border(BorderStroke(1.dp, palette.line), RoundedCornerShape(Radius.Small))
                    .testTag("quote:${quoting.id}")
                    .padding(start = Space.Sm),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.Xs),
            ) {
                QuoteFace(number, quoting.text)
                IconButton(Icons.Close, "Remove quote", { quoting.remove() }, modifier = Modifier.testTag("quote:${quoting.id}:remove"), size = 28.dp)
            }
            BasicTextField(
                value = quoting.answer,
                onValueChange = { quoting.answer = it },
                // Folding away, it takes no more typing: the focus went before it.
                readOnly = quoting.removed,
                maxLines = 4,
                textStyle = Type.Body.copy(color = palette.text),
                cursorBrush = SolidColor(palette.accInk),
                modifier = Modifier
                    .align(Alignment.CenterVertically)
                    .weight(1f)
                    .widthIn(min = 96.dp)
                    .testTag("quote:${quoting.id}:answer")
                    .semantics { contentDescription = "Answer to quote $number" }
                    .focusRequester(quoting.focus)
                    // Backspace right after the chip takes it away, as in the window.
                    .onPreviewKeyEvent {
                        if (it.type == KeyEventType.KeyDown && it.key == Key.Backspace && quoting.answer.isEmpty()) {
                            // The keyboard stays: the focus goes at once to what is written before.
                            before.requestFocus()
                            quoting.remove()
                            true
                        } else {
                            false
                        }
                    },
            )
        }
    }
}
