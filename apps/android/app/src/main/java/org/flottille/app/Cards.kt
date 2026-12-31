package org.flottille.app

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.compose.runtime.toMutableStateList
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.Confirm
import org.flottille.app.ui.FButton
import org.flottille.app.ui.Field
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Height
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Message
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Said
import org.flottille.app.ui.Space
import org.flottille.app.ui.Tag
import org.flottille.app.ui.Type
import org.flottille.app.ui.Unfolding
import org.flottille.core.Argument
import org.flottille.core.Ask
import org.flottille.core.AskQuestion
import org.flottille.core.Loss
import org.flottille.core.Phone
import org.flottille.core.PhoneException
import org.flottille.core.Reply
import org.flottille.core.Request

/**
 * A request that waits for the user: the call as the daemon gave it (the same words the window
 * shows, never summarised here), every reason and who asked, and Allow and Deny, which a viewer
 * does not get; a proposal to write a connection has Deny only, as in the window. A base request
 * stands apart by its tag and the daemon's warning, said as the window says it.
 * [refusal] is what the machine said when it refused the answer (already answered, gone): the card
 * says it, then folds; its screen has it said ([Said]).
 */
@Composable
fun RequestCard(
    request: Request,
    readOnly: Boolean,
    answering: Boolean,
    refusal: String?,
    onAnswer: (allow: Boolean) -> Unit,
    whole: suspend () -> String,
    onRemove: () -> Unit,
    modifier: Modifier = Modifier,
    /** Why it cannot be answered now, its machine being off; none while it can. */
    off: String? = null,
    onMachines: () -> Unit = {},
    /** Opens who asks, when it is not whose page the card is on. */
    onAsker: (() -> Unit)? = null,
) {
    val palette = LocalPalette.current
    val ring by animateColorAsState(if (request.base) palette.wait else palette.waitLine, Motion.spec(Motion.PANEL), label = "request ring")
    Column(
        modifier
            .padding(vertical = Space.Xs)
            .fillMaxWidth()
            .background(palette.waitBg, RoundedCornerShape(Radius.Question))
            .border(BorderStroke(1.dp, ring), RoundedCornerShape(Radius.Question))
            .testTag("request:${request.number}")
            .padding(Space.Roomy),
        verticalArrangement = Arrangement.spacedBy(Space.Sm),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalAlignment = Alignment.CenterVertically) {
            Label(request.title.ifEmpty { "Request #${request.number}" }, style = Type.Heading, color = palette.waitInk, modifier = Modifier.weight(1f))
            if (request.base) Tag("Always asks")
        }
        // What Flottille states, then the agent's own reason under its name: two voices, never mixed.
        if (request.does.isNotEmpty()) Label(request.does, modifier = Modifier.testTag("request-does:${request.number}"))
        if (request.undone.isNotEmpty()) {
            Label(request.undone, style = Type.Label, color = palette.mute, modifier = Modifier.testTag("request-undone:${request.number}"))
        }
        if (request.said.isNotEmpty()) {
            Column(Modifier.testTag("request-said:${request.number}")) {
                Asker(request.saysWho, "request-asker:${request.number}", onAsker)
                Label(request.said, style = Type.Label, color = palette.mute)
            }
        }
        // The daemon's sentence first, then the call it is about, laid out.
        request.says.forEach { Label(it) }
        // The first lines of what a removal would lose; its confirmation has them all.
        if (request.loses) Losses(request.losses, Modifier.testTag("request-losses:${request.number}"))
        Call(request)
        if (request.missing.isNotEmpty()) Missing(request, whole = whole)
        // What the window says, as the core gives it: the judge, every reason and who forwarded
        // it, and who asked.
        if (request.judgement.isNotEmpty()) Label(request.judgement, style = Type.Label, color = palette.mute)
        if (request.why.isNotEmpty()) Label(request.why, style = Type.Small, color = palette.mute)
        if (request.source.isNotEmpty()) {
            // With no reason of its own, who asked is said here alone.
            Asker(request.source, "request-source:${request.number}", onAsker.takeIf { request.said.isEmpty() })
        }
        if (request.base && request.always.isNotEmpty()) {
            Label(request.always, style = Type.Label.copy(fontWeight = FontWeight.SemiBold), color = palette.waitInk)
        }
        Message(refusal, tag = "request-refusal:${request.number}")
        if (!readOnly && refusal == null) {
            if (request.proposesAConnection) {
                // What it would write is read in the window's dialog, never allowed from a card.
                Label("Open it on a computer to read what it would write: it is allowed there, not here.", style = Type.Label, color = palette.mute)
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.Sm, Alignment.End)) {
                // Where no Allow ever is: a removal that would lose something is confirmed.
                if (request.loses) {
                    FButton("Remove…", onRemove, kind = ButtonKind.Secondary, enabled = !answering && off == null, modifier = Modifier.testTag("remove:${request.number}"))
                }
                FButton("Deny", { onAnswer(false) }, kind = ButtonKind.Secondary, enabled = !answering && off == null, modifier = Modifier.testTag("deny:${request.number}"))
                if (!request.proposesAConnection && !request.loses) {
                    // The action, never "Allow" but for a machine of before, which names none.
                    FButton(request.button.ifEmpty { "Allow" }, { onAnswer(true) }, kind = ButtonKind.Primary, enabled = !answering && off == null, modifier = Modifier.testTag("allow:${request.number}"))
                }
            }
        }
        OffLine(off, "request-off:${request.number}", onMachines)
    }
}

/** Whose words they are, or who asked: with [onOpen], a tap opens it, and what is quoted, its name, is underlined. */
@Composable
private fun Asker(said: String, tag: String, onOpen: (() -> Unit)?) {
    val palette = LocalPalette.current
    if (onOpen == null) return Label(said, Modifier.testTag(tag), Type.Small, palette.faint)
    val source = remember { MutableInteractionSource() }
    val name = Regex("“([^”]+)”").find(said)?.groups?.get(1)?.range ?: said.indices
    Box(
        Modifier
            .background(pressedFill(source), RoundedCornerShape(Radius.Line))
            .testTag(tag)
            .clickable(source, indication = null, role = Role.Button, onClick = onOpen)
            .heightIn(min = Height.Target),
        contentAlignment = Alignment.CenterStart,
    ) {
        BasicText(
            buildAnnotatedString {
                append(said)
                addStyle(SpanStyle(color = palette.text, textDecoration = TextDecoration.Underline), name.first, name.last + 1)
            },
            style = Type.Label.copy(color = palette.mute),
        )
    }
}

/** The line of a card whose machine is off, which unfolds under its buttons and folds away once it is back. */
@Composable
private fun OffLine(off: String?, tag: String, onMachines: () -> Unit) {
    val palette = LocalPalette.current
    Said(off, atOnce = false)
    Unfolding(off) { why ->
        Row(Modifier.fillMaxWidth().testTag(tag), horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalAlignment = Alignment.CenterVertically) {
            Glyph(Icons.Machines, palette.mute, size = 18.dp)
            Label(why, Modifier.weight(1f), Type.Label, palette.mute)
            FButton("See Machines", onMachines, Modifier.testTag("$tag:machines"), kind = ButtonKind.Ghost, compact = true)
        }
    }
}

/** What a removal would lose and what it leaves there, by cause: small quiet headings, the first in red. */
@Composable
private fun Losses(losses: List<Loss>, modifier: Modifier = Modifier) {
    val palette = LocalPalette.current
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.Hair)) {
        losses.forEachIndexed { at, loss ->
            if (at == 0 || losses[at - 1].heading != loss.heading) {
                Label(loss.heading, style = Type.Small, color = if (at == 0 && loss.heading == "Lost for good") palette.fail else palette.faint)
            }
            if (loss.cause.isNotEmpty()) Label(loss.cause, style = Type.Small, color = palette.faint)
            loss.lines.forEach { Label(it, style = Type.Label) }
        }
    }
}

/**
 * The confirmation of a removal that would lose something, over the page: [asked] is its card as it
 * was when Remove… was tapped, [now] the same request as it is now (null once it waits no more, which
 * closes it). Reworded meanwhile, it stays, and answers nothing until its new words are shown; one
 * its machine cut is answered once the rest was opened.
 */
@Composable
fun RemovalConfirm(
    asked: Request?,
    now: Request?,
    whole: suspend (Request) -> String,
    onAsk: (Request?) -> Unit,
    onConfirm: (Request) -> Unit,
) {
    // What it showed stays in it while it fades out.
    var kept by remember { mutableStateOf(asked) }
    if (asked != null) kept = asked
    val request = kept ?: return
    val reworded = now != null && now.words != request.words
    var read by remember(request.number, request.words) { mutableStateOf(false) }
    val visible = asked != null && now != null
    val held = when {
        reworded -> "The request says something else now: read it before you answer."
        request.allLosses.isEmpty() -> "It says nothing it would lose: answer its card."
        request.cut && !read -> "Not all of it is here: open the rest first."
        else -> null
    }
    // What it opens with waits its turn; what changes under the user's finger does not.
    Said(held.takeIf { visible }, atOnce = reworded)
    Confirm(
        visible = visible,
        title = "${request.says.firstOrNull() ?: "Remove the workspace"}?",
        body = "",
        confirm = "Remove and discard",
        onConfirm = {
            onAsk(null)
            onConfirm(request)
        },
        onCancel = { onAsk(null) },
        enabled = !reworded && request.allLosses.isNotEmpty() && (!request.cut || read),
    ) {
        Column(Modifier.heightIn(max = 320.dp).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.Sm)) {
            // What else it runs or stops, under the title.
            if (request.says.size > 1) Label(request.says.drop(1).joinToString("\n"), style = Type.Label, modifier = Modifier.testTag("removal-says"))
            Losses(request.allLosses, Modifier.testTag("removal-losses"))
            if (request.cut) Missing(request, all = "Show all", onRead = { read = true }) { whole(request) }
        }
        Message(held, tag = "removal-held")
        AnimatedVisibility(
            visible = reworded,
            enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
        ) {
            FButton("Show what it says now", { onAsk(now) }, kind = ButtonKind.Ghost, modifier = Modifier.testTag("removal-again"))
        }
    }
}

/** Allow or Deny for [request]: a removal that would lose something is allowed with it, as its confirmation says. */
suspend fun Phone.answerRequest(request: Request, allow: Boolean) =
    if (allow && request.loses) {
        allowDiscarding(request.machine, request.number, request.words)
    } else {
        answer(request.machine, request.number, allow, request.words)
    }

/** The characters of a request read whole that are drawn at once: Show more draws as many again. */
private const val WHOLE_CHARS = 20_000

/** What is missing from a card and what gives it, one control (`Show 3 more`): the request whole unfolds. */
@Composable
private fun Missing(request: Request, all: String = request.missing, onRead: () -> Unit = {}, whole: suspend () -> String) {
    val scope = rememberCoroutineScope()
    var text by remember(request.number, request.words) { mutableStateOf("") }
    var shown by remember(request.number, request.words) { mutableIntStateOf(WHOLE_CHARS) }
    var reading by remember(request.number, request.words) { mutableStateOf(false) }
    var why by remember(request.number, request.words) { mutableStateOf<String?>(null) }
    Said(why)
    Column(Modifier.fillMaxWidth().animateContentSize(Motion.spec(Motion.PANEL)), verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
        if (text.isNotEmpty()) {
            Label(text.take(shown), modifier = Modifier.testTag("request-whole:${request.number}"))
        }
        Message(why, tag = "request-cut-why:${request.number}")
        if (text.isEmpty() || shown < text.length) {
            FButton(
                if (text.isEmpty()) all else "Show more",
                {
                    if (text.isNotEmpty()) {
                        shown += WHOLE_CHARS
                    } else {
                        reading = true
                        scope.launch {
                            try {
                                why = null
                                text = whole()
                                onRead()
                            } catch (refused: PhoneException) {
                                why = "It could not be read whole: ${refused.why}"
                            } finally {
                                reading = false
                            }
                        }
                    }
                },
                kind = ButtonKind.Ghost,
                enabled = !reading,
                modifier = Modifier.testTag("request-all:${request.number}"),
            )
        }
    }
}

/**
 * The call a request holds, laid out: the tool's name, then each argument under its own name as
 * text (line breaks kept, long text folded), never the call's JSON.
 */
@Composable
private fun Call(request: Request) {
    val palette = LocalPalette.current
    Column(
        Modifier.fillMaxWidth().background(palette.card2, RoundedCornerShape(Radius.Line)).padding(Space.Sm),
        verticalArrangement = Arrangement.spacedBy(Space.Xs),
    ) {
        Label(request.tool, style = Type.Label.copy(fontWeight = FontWeight.SemiBold), modifier = Modifier.testTag("call-tool:${request.number}"))
        request.arguments.forEach { argument ->
            Label(argument.name, style = Type.Small, color = palette.mute, modifier = Modifier.testTag("call-arg-name:${request.number}:${argument.name}"))
            FoldedText(argument, request.number)
        }
    }
}

/** A long text is cut to its first lines until Show all; the cut and the whole fold into each other. */
private const val FOLDED_LINES = 6
private const val FOLDED_CHARS = 480

@Composable
private fun FoldedText(argument: Argument, number: Long) {
    var open by rememberSaveable(number, argument.name) { mutableStateOf(false) }
    val text = argument.value
    val long = text.lines().size > FOLDED_LINES || text.length > FOLDED_CHARS
    val shown = if (open || !long) text else text.lines().take(FOLDED_LINES).joinToString("\n").take(FOLDED_CHARS).trimEnd() + "…"
    Column(Modifier.fillMaxWidth().animateContentSize(Motion.spec(Motion.PANEL))) {
        Label(shown, modifier = Modifier.testTag("call-arg:$number:${argument.name}"))
        if (long) {
            FButton(
                if (open) "Show less" else "Show all",
                { open = !open },
                kind = ButtonKind.Ghost,
                modifier = Modifier.testTag("call-fold:$number:${argument.name}"),
            )
        }
    }
}

/** What the user picked or wrote for one question. */
private data class Pick(
    val choices: Set<String> = emptySet(),
    val other: Boolean = false,
    val words: String = "",
    val note: String = "",
    val noteOpen: Boolean = false,
)

/** What was picked and written, through a rotation and the end of the process. */
private val PicksSaver = listSaver<SnapshotStateList<Pick>, Any>(
    save = { picks -> picks.map { arrayListOf<Any>(ArrayList(it.choices), it.other, it.words, it.note, it.noteOpen) } },
    restore = { saved ->
        saved.map { it as List<*> }.map { (choices, other, words, note, open) ->
            Pick((choices as List<*>).map { it as String }.toSet(), other as Boolean, words as String, note as String, open as Boolean)
        }.toMutableStateList()
    },
)

private fun Pick.answered(question: AskQuestion): Boolean =
    if (question.options.isEmpty() || other) words.isNotBlank() else choices.isNotEmpty()

private fun Pick.reply(question: AskQuestion): Reply =
    Reply(
        choices = question.options.map { it.label }.filter { it in choices },
        text = if (question.options.isEmpty() || other) words.trim() else note.trim(),
    )

/**
 * The ask card (`docs/tools.md`, "Answering an ask"): one question at a time, its options as rows
 * (a round mark for one choice, a square one for several), "Something else…" last, one Answer for
 * the card once every question has a choice or words. A viewer reads it and answers nothing.
 */
@Composable
fun AskCard(
    ask: Ask,
    readOnly: Boolean,
    answering: Boolean,
    refusal: String?,
    onAnswer: (List<Reply>) -> Unit,
    modifier: Modifier = Modifier,
    off: String? = null,
    onMachines: () -> Unit = {},
    /** The title of the session that asks, when it is not whose page the card is on; [onAsker] opens it. */
    asker: String? = null,
    onAsker: () -> Unit = {},
) {
    val palette = LocalPalette.current
    // What was written of an answer is kept while it waits (`Drafts`).
    val context = LocalContext.current
    val drafts = remember { Drafts(context) }
    val picks = rememberSaveable(ask.asked, saver = PicksSaver) {
        mutableStateListOf<Pick>().apply {
            ask.questions.indices.forEach { at -> drafts[Drafts.answer(ask, at)].let { add(Pick(other = it.isNotEmpty(), words = it)) } }
        }
    }
    Writing(picks.joinToString("\n") { it.words })
    // A note is not kept past the app's end.
    Holding(Until.Written) { picks.any { it.note.isNotEmpty() } }
    // The words of an answer that is an option's instead are not kept.
    fun put(at: Int, pick: Pick) {
        picks[at] = pick
        drafts[Drafts.answer(ask, at)] = if (pick.other || ask.questions[at].options.isEmpty()) pick.words else ""
    }
    var index by rememberSaveable(ask.asked) { mutableIntStateOf(0) }
    val answered = ask.questions.indices.count { picks.getOrNull(it)?.answered(ask.questions[it]) == true }
    val complete = answered == ask.questions.size
    // The next question still unanswered after [from], else the one shown stays.
    fun next(from: Int): Int =
        (from + 1 until ask.questions.size).firstOrNull { !picks[it].answered(ask.questions[it]) } ?: from

    Column(
        modifier
            .padding(vertical = Space.Xs)
            .fillMaxWidth()
            .background(palette.waitBg, RoundedCornerShape(Radius.Question))
            .border(BorderStroke(1.dp, palette.waitLine), RoundedCornerShape(Radius.Question))
            .testTag("ask:${ask.asked}")
            .padding(Space.Roomy),
        verticalArrangement = Arrangement.spacedBy(Space.Sm),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalAlignment = Alignment.CenterVertically) {
            if (asker == null) {
                Label("Asks you", style = Type.Heading, color = palette.waitInk, modifier = Modifier.weight(1f))
            } else {
                Box(Modifier.weight(1f)) { Asker("The session “$asker” asks you", "ask-asker:${ask.asked}", onAsker) }
            }
            Tag("$answered of ${ask.questions.size} answered")
        }
        if (ask.questions.size > 1) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                FButton("Previous", { index -= 1 }, kind = ButtonKind.Ghost, enabled = index > 0, modifier = Modifier.testTag("ask-previous"))
                Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
                    Label("${index + 1} of ${ask.questions.size}", style = Type.Label, color = palette.mute)
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.Xs)) {
                        ask.questions.indices.forEach { Dot(filled = picks[it].answered(ask.questions[it]), shown = it == index) }
                    }
                }
                FButton("Next", { index += 1 }, kind = ButtonKind.Ghost, enabled = index < ask.questions.size - 1, modifier = Modifier.testTag("ask-next"))
            }
        }
        // The question slides in from the side of the move.
        AnimatedContent(
            targetState = index,
            transitionSpec = {
                val forward = targetState > initialState
                (fadeIn(Motion.spec(Motion.PANEL)) + slideInHorizontally(Motion.spec(Motion.PANEL)) { if (forward) it / 4 else -it / 4 }) togetherWith
                    (fadeOut(Motion.spec(Motion.HOVER)) + slideOutHorizontally(Motion.spec(Motion.PANEL)) { if (forward) -it / 4 else it / 4 })
            },
            label = "ask question",
        ) { shown ->
            val question = ask.questions[shown]
            val pick = picks[shown]
            Column(verticalArrangement = Arrangement.spacedBy(Space.Sm)) {
                Label(question.question)
                if (question.multiple) Label("several", style = Type.Small, color = palette.mute)
                question.options.forEach { option ->
                    OptionRow(
                        label = option.label,
                        description = option.description,
                        chosen = option.label in pick.choices,
                        several = question.multiple,
                        tag = if (readOnly) null else "option:$shown:${option.label}",
                        onClick = {
                            val chosen = if (question.multiple) {
                                if (option.label in pick.choices) pick.choices - option.label else pick.choices + option.label
                            } else {
                                setOf(option.label)
                            }
                            put(shown, pick.copy(choices = chosen, other = pick.other && question.multiple))
                            if (!question.multiple) index = next(shown)
                        },
                    )
                }
                if (question.options.isNotEmpty() && !readOnly) {
                    OptionRow(
                        label = "Something else…",
                        description = "",
                        chosen = pick.other,
                        several = question.multiple,
                        tag = "other:$shown",
                        onClick = {
                            put(shown, pick.copy(other = !pick.other, choices = if (question.multiple) pick.choices else emptySet()))
                        },
                    )
                }
                // The field unfolds in the row when "Something else…" is picked, and folds away
                // when it is let go: the words are kept.
                AnimatedVisibility(
                    visible = !readOnly && (question.options.isEmpty() || pick.other),
                    enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
                    exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
                ) {
                    Field(
                        "Your answer",
                        pick.words,
                        { put(shown, pick.copy(words = it)) },
                        tag = "ask-words",
                        singleLine = false,
                        maxLines = 8,
                    )
                }
                AnimatedVisibility(
                    visible = !readOnly && question.options.isNotEmpty() && !pick.other && pick.choices.isNotEmpty(),
                    enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
                    exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
                ) {
                    if (pick.noteOpen) {
                        Field("Note with your choice", pick.note, { picks[shown] = pick.copy(note = it) }, tag = "ask-note", singleLine = false, maxLines = 8)
                    } else {
                        FButton("+ Add a note", { picks[shown] = pick.copy(noteOpen = true) }, kind = ButtonKind.Ghost, modifier = Modifier.testTag("ask-note-add"))
                    }
                }
            }
        }
        Message(refusal, tag = "ask-refusal:${ask.asked}")
        if (!readOnly && refusal == null) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                FButton(
                    "Answer",
                    { onAnswer(ask.questions.indices.map { picks[it].reply(ask.questions[it]) }) },
                    kind = ButtonKind.Primary,
                    enabled = complete && !answering && off == null,
                    modifier = Modifier.testTag("ask-answer"),
                )
            }
        }
        OffLine(off, "ask-off:${ask.asked}", onMachines)
    }
}

/** A dot per question: filled once it has a choice or words, the one shown longer. */
@Composable
private fun Dot(filled: Boolean, shown: Boolean) {
    val palette = LocalPalette.current
    val fill by animateColorAsState(if (filled) palette.acc else palette.line2, Motion.spec(Motion.PANEL), label = "dot fill")
    val width by animateFloatAsState(if (shown) 14f else 6f, Motion.spec(Motion.PANEL), label = "dot width")
    Box(Modifier.size(width.dp, 6.dp).background(fill, CircleShape))
}

/** An option: its fill and ring move over [Motion.PANEL] as it is chosen; a mark round or square. */
@Composable
private fun OptionRow(label: String, description: String, chosen: Boolean, several: Boolean, tag: String?, onClick: () -> Unit) {
    val palette = LocalPalette.current
    val fill by animateColorAsState(palette.wait.copy(alpha = if (chosen) 0.15f else 0f), Motion.spec(Motion.PANEL), label = "option fill")
    val ring by animateColorAsState(if (chosen) palette.focus else palette.line2, Motion.spec(Motion.PANEL), label = "option ring")
    val mark by animateColorAsState(if (chosen) palette.acc else palette.bg.copy(alpha = 0f), Motion.spec(Motion.PANEL), label = "option mark")
    val shape = if (several) RoundedCornerShape(Space.Xs) else CircleShape
    val row = Modifier
        .fillMaxWidth()
        .background(fill, RoundedCornerShape(Radius.Choice))
        .border(BorderStroke(1.dp, ring), RoundedCornerShape(Radius.Choice))
        .then(if (tag != null) Modifier.testTag(tag) else Modifier)
        .semantics { selected = chosen }
        .then(
            if (tag != null) {
                Modifier.clickable(role = Role.RadioButton, indication = null, interactionSource = remember { MutableInteractionSource() }, onClick = onClick)
            } else {
                Modifier
            },
        )
        .heightIn(min = Height.Line)
        .padding(Space.Md)
    Row(row, horizontalArrangement = Arrangement.spacedBy(Space.Md), verticalAlignment = Alignment.Top) {
        Box(Modifier.padding(top = Space.Xs).size(14.dp).border(BorderStroke(1.5.dp, ring), shape).padding(3.dp).background(mark, shape))
        Column(Modifier.weight(1f).alpha(if (tag == null) 0.8f else 1f), verticalArrangement = Arrangement.spacedBy(Space.Hair)) {
            Label(label, color = if (chosen) palette.text else palette.mute)
            if (description.isNotEmpty()) Label(description, style = Type.Small, color = palette.mute)
        }
    }
}
