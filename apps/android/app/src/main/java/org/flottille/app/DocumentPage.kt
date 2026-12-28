package org.flottille.app

import android.content.Context
import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.Crossfade
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import java.time.ZoneId
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.Confirm
import org.flottille.app.ui.FButton
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.GroupRow
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.Leads
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Palette
import org.flottille.app.ui.RowType
import org.flottille.app.ui.Said
import org.flottille.app.ui.Sheet
import org.flottille.app.ui.Space
import org.flottille.app.ui.Tag
import org.flottille.app.ui.Type
import org.flottille.app.ui.Unfolding
import org.flottille.app.ui.toastOver
import org.flottille.core.Document
import org.flottille.core.DocumentAgainst
import org.flottille.core.DocumentAside
import org.flottille.core.DocumentChoice
import org.flottille.core.DocumentCompared
import org.flottille.core.DocumentPassage
import org.flottille.core.DocumentRow
import org.flottille.core.DocumentSettled
import org.flottille.core.DocumentText
import org.flottille.core.DocumentVersion
import org.flottille.core.DocumentWords
import org.flottille.core.Phone
import org.flottille.core.PhoneException

/** What the page of a document shows of it. */
internal sealed interface Look {
    /** What it says now. */
    data object Text : Look

    /** The version [number] as it was. */
    data class Version(val number: Long) : Look

    /** What the version [number] changed of the one before it, or of the one [handed] before it. */
    data class Changes(val number: Long, val handed: Boolean = false) : Look
}

/** The document open over the page, and what it is open on. */
internal data class Reading(
    val document: String,
    val look: Look = Look.Text,
    /** A passage quoted from it, which its page goes to. */
    val sought: String? = null,
) {
    companion object {
        /** The page made again (the phone turned) opens it on its text. */
        val Kept = Saver<Reading?, String>(
            save = { it?.document.orEmpty() },
            restore = { id -> if (id.isEmpty()) null else Reading(id) },
        )
    }
}

/** A document open over the first page: that of a closed session, or whose session is not known. */
internal data class Alone(val machine: String, val agent: String, val reading: Reading) {
    companion object {
        val Saver = androidx.compose.runtime.saveable.listSaver<Alone?, String>(
            save = { if (it == null) emptyList() else listOf(it.machine, it.agent, it.reading.document) },
            restore = { if (it.size == 3) Alone(it[0], it[1], Reading(it[2])) else null },
        )
    }
}

/** What is said of a passage quoted that is no longer there as it was: the window's words. */
internal const val PASSAGE_CHANGED = "That passage changed since. The document says something else there now."

/** How long a passage shown from its quote stays lit: a message's. */
private const val LIT = 1_600L

/** What a tap on a table says. */
internal const val TABLE_IN_WINDOW = "A table is corrected in the window"

/** From the screen's edge to the words of a passage, and how far what an item holds goes in. */
private val EDGE = 20.dp
private val STEP = 18.dp

/** How many of the items a passage is under it goes in by. */
private const val DEEP = 6

/** The passage in its field: [words] are typed in the text [from], in place of what it says there. */
private data class Correcting(val passage: DocumentPassage, val from: String, val words: TextFieldValue) {
    val typed: Boolean get() = words.text != passage.written
}

/** What the header says of a correction on its way, and for how long once its machine has it. */
private const val SAVING = "Saving…"
private const val SAVED = "Saved"
private const val SAVED_FOR = 1_800L

/** How long the user stops typing for before the words are a draft on the disk. */
private const val PAUSE = 300L

/** Where a correction is kept and followed: leaving its page, or turning the phone, stops none. */
private val writes = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

/** How long after a last copy a machine said online is asked again. */
private const val ASK_AGAIN = 5_000L

/**
 * A document over the whole page (`docs/documents.md`, "On the phone"): read, against its versions, with
 * what both wrote to choose; a passage corrected in place, quoted or copied, the whole of it shared. It is
 * read again as its machine says it changed ([listed], its row in the rail), or answers again ([online]).
 *
 * A passage in its field is written in the text it was opened in: the page keeps that text until it is
 * `Done` or cancelled. What is typed is a draft at each pause, and as the page goes ([Drafts]); `Done`, it is the core's,
 * which keeps it until its machine has it.
 */
@Composable
internal fun DocumentPage(
    phone: Phone,
    machine: String,
    reading: Reading,
    listed: Document?,
    /** It is open: one that leaves is drawn until it is out. */
    open: Boolean,
    online: Boolean,
    readOnly: Boolean,
    zone: ZoneId,
    now: () -> Long,
    /** What is known of its machine when it does not answer: `laptop is offline since 14:05`. */
    unreachable: String,
    /** Whom Back goes back to, and a passage is quoted to. */
    whom: String,
    /** Whose document it is. */
    agent: String,
    onLook: (Look) -> Unit,
    /** None where there is no composer to quote into. */
    onQuote: ((String) -> Unit)?,
    onLink: (String) -> Unit,
    onToast: (String) -> Unit,
    /** Says what went well, quietly; [onToast] what failed. */
    onDone: (String) -> Unit,
    onClose: () -> Unit,
) {
    val palette = LocalPalette.current
    val scope = rememberCoroutineScope()
    val document = reading.document
    var read by remember(document) { mutableStateOf<DocumentText?>(null) }
    var refused by remember(document) { mutableStateOf<String?>(null) }
    var again by remember(document) { mutableIntStateOf(0) }
    // What was chosen, or is being: it stays so until it is read again, which says what is left.
    val choosing = remember(document) { mutableStateListOf<Long>() }
    val chosen = remember(document) { mutableStateListOf<Long>() }
    val context = LocalContext.current
    val drafts = remember { Drafts(context) }
    var correcting by remember(document) { mutableStateOf<Correcting?>(null) }
    // What was read while a passage was in its field: shown once it is closed.
    var later by remember(document) { mutableStateOf<DocumentText?>(null) }
    // What was typed before the app went, or this page was left, is looked for once.
    var looked by remember(document) { mutableStateOf(false) }
    fun draft(field: Correcting) = Typed(machine, agent, document, read?.title.orEmpty(), field.from, field.passage.place, field.words.text)
    /** The words in the field, if they are not those it opened with, are a draft. */
    fun keep() = correcting?.let { field -> if (field.typed || drafts.typed(machine, document) != null) drafts.type(draft(field)) }
    fun shows(got: DocumentText) {
        val before = read
        if (correcting == null || before == null) {
            read = got
        } else {
            later = got
            read = before.copy(lastCopy = got.lastCopy, at = got.at)
        }
    }
    var removing by remember(document) { mutableStateOf(false) }
    LaunchedEffect(document, listed, online, again, readOnly) {
        val settled = chosen.toSet()
        try {
            val got = phone.document(machine, document)
            refused = null
            val typed = if (looked || readOnly) null else drafts.typed(machine, document)
            val there = typed?.let { if (it.from == got.text) got else phone.documentTypedIn(machine, document, it.from) }
            val passage = there?.passages?.firstOrNull { it.corrected && it.place == typed?.place }
            if (typed != null && there != null && passage != null && correcting == null) {
                read = there.copy(lastCopy = got.lastCopy, versions = got.versions)
                later = got
                correcting = Correcting(passage, typed.from, TextFieldValue(typed.words, TextRange(typed.words.length)))
            } else {
                // Its text has no such passage: its words are said before anything is typed elsewhere.
                if (typed != null && correcting == null) setAside(phone, drafts, typed, "This passage is no longer there.")
                shows(got)
            }
            // Once it is placed: the read may start again until then, and finds it again.
            if (!readOnly) looked = true
            choosing -= settled
            chosen -= settled
        } catch (why: PhoneException) {
            if (why.gone) {
                // The user removes it here: what follows is said there.
                if (removing) return@LaunchedEffect
                onToast("This document was removed")
                keep()
                drafts.typed(machine, document)?.let { setAside(phone, drafts, it, REMOVED) }
                correcting = null
                onClose()
            } else {
                refused = why.why
            }
        }
    }
    LaunchedEffect(read, online, again) {
        // Said online, and not linked yet when it was asked.
        if (online && read?.lastCopy == true) {
            delay(ASK_AGAIN)
            again += 1
        }
    }
    var compared by remember(document) { mutableStateOf<Pair<Look, DocumentCompared>?>(null) }
    LaunchedEffect(document, reading.look) {
        val look = reading.look
        try {
            compared = look to when (look) {
                Look.Text -> return@LaunchedEffect
                is Look.Version -> phone.documentVersion(machine, document, look.number, DocumentAgainst.Nothing)
                is Look.Changes ->
                    phone.documentVersion(machine, document, look.number, if (look.handed) DocumentAgainst.Handed else DocumentAgainst.Before)
            }
        } catch (why: PhoneException) {
            onToast("Not shown: ${why.why}")
            onLook(Look.Text)
        }
    }
    // What was shown stays until what is asked is read.
    val ready = when {
        reading.look == Look.Text -> Look.Text.takeIf { read != null }
        else -> reading.look.takeIf { it == compared?.first }
    }
    var drawn by remember(document) { mutableStateOf<Look?>(null) }
    if (ready != null) drawn = ready
    val focus = LocalFocusManager.current
    LaunchedEffect(Unit) { focus.clearFocus() }

    var saying by remember(document) { mutableStateOf<String?>(null) }
    LaunchedEffect(saying) {
        if (saying == SAVED) {
            delay(SAVED_FOR)
            saying = null
        }
    }
    Said(saying, atOnce = false)
    var keeping by remember(document) { mutableStateOf(false) }
    val answers by rememberUpdatedState(online)
    fun type(words: TextFieldValue) {
        val field = correcting ?: return
        if (!keeping) correcting = field.copy(words = words)
    }
    fun correct(field: Correcting) {
        correcting = field
        drafts.open(draft(field))
    }
    // Once the user pauses, and as the page or the app goes.
    LaunchedEffect(correcting?.words?.text) {
        delay(PAUSE)
        keep()
    }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(document, lifecycle) {
        val leaves = LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_PAUSE) keep() }
        lifecycle.addObserver(leaves)
        onDispose {
            lifecycle.removeObserver(leaves)
            keep()
        }
    }
    /** Closes the field, if one is open, then goes on: with what is typed in it kept, or as it was. */
    fun close(keep: Boolean, then: () -> Unit = {}) {
        val field = correcting
        if (keeping) return
        if (field == null || !keep || !field.typed) {
            if (field != null) drafts.untype(machine, document)
            focus.clearFocus()
            correcting = null
            later?.let { read = it }
            later = null
            return then()
        }
        keeping = true
        writes.launch {
            val made = try {
                phone.correctDocument(machine, document, read?.title.orEmpty(), field.from, field.passage.place, field.words.text)
            } catch (why: PhoneException) {
                // It is in its field still.
                onToast("Not saved: ${why.why}")
                return@launch
            } finally {
                keeping = false
            }
            drafts.untype(machine, document)
            focus.clearFocus()
            correcting = null
            read = made.text ?: later ?: read
            later = null
            then()
            if (made.write == 0L) return@launch
            saying = SAVING
            val settled = try {
                phone.correctionSettled(made.write)
            } catch (_: PhoneException) {
                DocumentSettled.Waits
            }
            saying = if (settled is DocumentSettled.Saved) SAVED else null
            if (settled is DocumentSettled.Saved) settled.notices.forEach(onDone)
            // A machine that is off is said over the text.
            if (settled is DocumentSettled.Waits && answers) onToast("Not saved yet: it is kept on this phone, and sent again")
            again += 1
        }
    }

    fun choose(choice: DocumentChoice, take: Boolean) {
        if (choice.id in choosing) return
        choosing += choice.id
        scope.launch {
            try {
                phone.choosePassage(machine, document, choice.id, take)
                onDone(if (take) choice.taken else choice.kept)
                chosen += choice.id
            } catch (why: PhoneException) {
                onToast("Not chosen: ${why.why}")
                choosing -= choice.id
            }
            again += 1
        }
    }
    var restoring by remember(document) { mutableStateOf(false) }
    fun restore(number: Long) {
        restoring = true
        scope.launch {
            try {
                val made = phone.restoreDocument(machine, document, number)
                onDone(
                    when (made) {
                        null -> "Version $number goes back once $machine has it"
                        0L -> "Version $number is back"
                        else -> "Version $number is back, as version $made"
                    },
                )
                onLook(Look.Text)
                again += 1
            } catch (why: PhoneException) {
                onToast("Not restored: ${why.why}")
            } finally {
                restoring = false
            }
        }
    }

    var acting by remember(document) { mutableStateOf(false) }
    var asking by remember(document) { mutableStateOf(false) }
    fun remove() {
        asking = false
        removing = true
        scope.launch {
            try {
                phone.removeDocument(machine, document)
                // A field opened meanwhile: its words have nowhere to go.
                keep()
                drafts.typed(machine, document)?.let { setAside(phone, drafts, it, REMOVED) }
                correcting = null
                onDone("Removed ${quotedTitle(read?.title.orEmpty())}")
                onClose()
            } catch (why: PhoneException) {
                onToast("Not removed: ${why.why}")
                removing = false
                // Its answer lost, it may be gone.
                again += 1
            }
        }
    }

    var held by remember(document) { mutableStateOf<DocumentPassage?>(null) }
    var choosingVersion by remember(document) { mutableStateOf(false) }
    var sharing by remember(document) { mutableStateOf(false) }
    val reader = rememberLazyListState()
    // The passage quoted that led here: once it is read, the text goes to it and lights it a moment.
    var lit by remember(document) { mutableStateOf(IntRange.EMPTY) }
    LaunchedEffect(document, reading.sought, read != null) {
        val sought = reading.sought ?: return@LaunchedEffect
        val text = read ?: return@LaunchedEffect
        val at = phone.quotedAt(text.text, sought)
        if (at == null) {
            onDone(PASSAGE_CHANGED)
        } else {
            // In the page's scope: this effect ends as it is no longer sought.
            scope.launch {
                lit = at
                withFrameNanos { }
                reader.animateScrollToItem(at.first)
            }
            scope.launch {
                delay(LIT)
                if (lit == at) lit = IntRange.EMPTY
            }
        }
        onLook(Look.Text)
    }
    // Back closes the field first, with what is typed in it.
    BackHandler(enabled = open) { if (correcting != null) close(keep = true) else onClose() }
    // It takes every tap: none falls to the conversation under it.
    Box(Modifier.fillMaxSize().background(palette.bg).pointerInput(Unit) { detectTapGestures { } }.testTag("document-page")) {
        Column(Modifier.fillMaxSize()) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = Space.Xs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(Icons.Back, "Back to $whom", { close(keep = true, onClose) }, Modifier.testTag("document-back"))
                Box(Modifier.weight(1f).padding(horizontal = Space.Xs), contentAlignment = Alignment.CenterEnd) {
                    Crossfade(saying, animationSpec = Motion.spec(Motion.PANEL), label = "document saved") { said ->
                        if (said != null) {
                            Label(said, Modifier.testTag("document-saved"), style = Type.Label, color = palette.mute)
                        }
                    }
                }
                read?.let { VersionButton(versionSaid(drawn, compared?.second, it)) { close(keep = true) { choosingVersion = true } } }
                IconButton(Icons.Share, "Share", { close(keep = true) { sharing = true } }, Modifier.testTag("document-share"), enabled = read != null)
                if (!readOnly) {
                    IconButton(Icons.More, "Document actions", { close(keep = true) { acting = true } }, Modifier.testTag("document-more"), enabled = read != null && !removing)
                }
            }
            Hair()
            Folding(read?.lastCopy == true) { CopyLine(phone, unreachable, read, zone, now, corrects = !readOnly) }
            val look = drawn
            Folding(look != null && look != Look.Text) {
                CompareBar(
                    compared = compared?.second,
                    // The last one is there already.
                    restores = compared?.second?.let { it.from ?: it.to }?.takeIf { !readOnly && it != read?.version },
                    enabled = !restoring,
                    onRestore = ::restore,
                    onClose = { onLook(Look.Text) },
                )
            }
            Box(Modifier.weight(1f).fillMaxWidth().toastOver(shown = open)) {
                Crossfade(look, animationSpec = Motion.spec(Motion.PANEL), label = "document look") { shown ->
                    when (shown) {
                        null -> NotRead(refused) { again += 1 }
                        Look.Text -> read?.let { text ->
                            Passages(text.passages, reader, lit) { passage, modifier, scroll ->
                                val field = correcting?.takeIf { passage.corrected && it.passage.place == passage.place }
                                InPlace(field, modifier, { words -> PassageField(passage, words, reader, ::type) }) {
                                    PassageView(
                                        passage,
                                        Modifier,
                                        scroll,
                                        onTap = when {
                                            readOnly -> null
                                            // As a tap beside a field: it closes it.
                                            correcting != null -> ({ close(keep = true) })
                                            passage.kind == "table" -> ({ onDone(TABLE_IN_WINDOW) })
                                            !passage.corrected -> null
                                            else -> ({ correct(Correcting(passage, text.text, TextFieldValue(passage.written, TextRange(passage.written.length)))) })
                                        },
                                        onHold = { if (correcting == null) held = passage },
                                        onLink = onLink,
                                        onCopied = { onDone(COPIED) },
                                    ) { choice ->
                                        ChoiceCard(choice, choice.id !in choosing, onLink, if (readOnly) null else ({ take -> close(keep = true) { choose(choice, take) } }))
                                    }
                                }
                            }
                        }
                        else -> {
                            // The one that leaves keeps what it said.
                            val against = remember { compared!!.second }
                            // It opens on what changed first.
                            val first = remember { against.passages.indexOfFirst { it.change.isNotEmpty() } }
                            val state = rememberLazyListState((first - 1).coerceAtLeast(0))
                            Passages(against.passages, state) { passage, modifier, scroll ->
                                PassageView(passage, modifier, scroll, null, { held = passage }, onLink, { onDone(COPIED) }) {}
                            }
                        }
                    }
                }
            }
            Folding(correcting != null) { CorrectBar(enabled = !keeping, { close(keep = false) }, { close(keep = true) }) }
        }
        // What is quoted ends with the line that names its document, and the version that is shown.
        val origin = (if (drawn == Look.Text) read?.origin else compared?.second?.origin).orEmpty()
        PassageSheet(held, whom, { held = null }, onDone, onQuote?.let { quote -> { words: String -> quote("$words\n\n$origin".trim()); onClose() } })
        VersionSheet(choosingVersion, phone, unreachable, read, zone, now, { choosingVersion = false }, onLook)
        ShareSheet(
            sharing,
            read,
            // A session's goes by its machine, where its project is; a bot's by that of the project.
            off = unreachable.takeIf { !online && read?.project?.isNotEmpty() == true },
            onSend = if (readOnly) null else ({ phone.sendDocument(machine, it) }),
            { sharing = false },
            onDone,
        )
        Sheet(acting, "Document actions", "document-actions", { acting = false }) {
            Column(Modifier.padding(horizontal = 5.dp)) {
                SheetRow("Remove document…", null, "document-remove", first = true) {
                    acting = false
                    asking = true
                }
            }
        }
        DocumentRemoval(asking, read, if (online) null else unreachable, { asking = false }, ::remove)
    }
}

@Composable
private fun Hair() = Box(Modifier.fillMaxWidth().height(1.dp).background(LocalPalette.current.line))

/** The window's confirmation, word for word. Its machine removes it: off, it says so, and the button does nothing. */
@Composable
private fun DocumentRemoval(visible: Boolean, read: DocumentText?, off: String?, onCancel: () -> Unit, onRemove: () -> Unit) {
    val refused = off?.let { "$it: it is removed there." }
    Said(refused.takeIf { visible }, atOnce = false)
    val goes = if ((read?.version ?: 0) > 1) "Its text and all its versions go" else "Its text goes"
    Confirm(
        visible = visible,
        title = "Remove ${quotedTitle(read?.title.orEmpty())}?",
        body = "$goes, for good. Its card in the conversation stays, and no longer opens.",
        confirm = "Remove document",
        onConfirm = onRemove,
        onCancel = onCancel,
        enabled = off == null,
    ) {
        Unfolding(refused) {
            Label(it, Modifier.testTag("document-remove-off"), color = LocalPalette.current.fail)
        }
    }
}

/** A title in a sentence, as the window quotes it: its first line, cut at 40 characters. */
private fun quotedTitle(title: String): String {
    val line = title.lineSequence().first().trim()
    val cut = line.take(40)
    return if (cut.length < line.length || title.trim().lines().size > 1) "${cut.trimEnd()}…" else cut
}

/** `Version 2`, or `1 → 2` against another. */
private fun versionSaid(look: Look?, compared: DocumentCompared?, read: DocumentText): String =
    when {
        look == null || look == Look.Text || compared == null -> "Version ${read.version}"
        compared.from == null -> "Version ${compared.to}"
        else -> "${compared.from} → ${compared.to}"
    }

/** Which version is shown; a tap opens them all. */
@Composable
private fun VersionButton(said: String, onOpen: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    Row(
        Modifier
            .heightIn(min = 44.dp)
            .background(pressedFill(source), RoundedCornerShape(10.dp))
            .testTag("document-versions")
            .semantics(mergeDescendants = true) { contentDescription = "$said. Show the versions" }
            .clickable(source, indication = null, role = Role.Button, onClick = onOpen)
            .padding(horizontal = Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(Space.Xs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Crossfade(said, animationSpec = Motion.spec(Motion.HOVER), label = "document version") {
            Label(it, Modifier.testTag("document-version"), style = Type.Label, color = palette.mute)
        }
        Glyph(Icons.Chevron, palette.faint, Modifier.rotate(90f), size = 12.dp)
    }
}

/** Its machine does not answer: what is read is its last copy, and from when. */
@Composable
private fun CopyLine(phone: Phone, unreachable: String, read: DocumentText?, zone: ZoneId, now: () -> Long, corrects: Boolean) {
    val palette = LocalPalette.current
    val twelve = !android.text.format.DateFormat.is24HourFormat(LocalContext.current)
    // It says when until it is folded away.
    val at = remember { read?.at ?: 0 }
    var said by remember { mutableStateOf(unreachable) }
    if (read?.lastCopy == true) said = unreachable
    Column(Modifier.fillMaxWidth().background(palette.side)) {
        Label(
            "$said: this is its last copy, from ${phone.timeSaid(at, now(), zone, twelve)}." + if (corrects) " What you correct goes there once it is back." else "",
            Modifier.padding(horizontal = EDGE, vertical = 10.dp).testTag("document-copy"),
            style = Type.Label,
            color = palette.mute,
        )
        Hair()
    }
}

/** What is compared, and the way back: to that version, or to the text. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun CompareBar(compared: DocumentCompared?, restores: Long?, enabled: Boolean, onRestore: (Long) -> Unit, onClose: () -> Unit) {
    val palette = LocalPalette.current
    val said = compared?.let {
        if (it.from == null) "Version ${it.to}, read only" else "Version ${it.from} → ${it.to}: ${it.said}"
    }.orEmpty()
    Column(Modifier.fillMaxWidth().background(palette.side)) {
        // The buttons go under the words where a grown text leaves no room beside.
        FlowRow(
            Modifier.fillMaxWidth().padding(start = EDGE, top = 6.dp, end = Space.Md, bottom = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        ) {
            Crossfade(
                said,
                Modifier.align(Alignment.CenterVertically).weight(1f).widthIn(min = 140.dp),
                Motion.spec(Motion.HOVER),
                "document compared",
            ) { Label(it, Modifier.testTag("document-compared"), style = Type.Label, color = palette.mute) }
            Row(Modifier.align(Alignment.CenterVertically), horizontalArrangement = Arrangement.spacedBy(Space.Xs)) {
                if (restores != null) {
                    FButton("Restore", { onRestore(restores) }, Modifier.testTag("document-restore").semantics { contentDescription = "Restore version $restores" }, enabled = enabled)
                }
                FButton("Close", onClose, Modifier.testTag("document-compare-close"), kind = ButtonKind.Ghost)
            }
        }
        Hair()
    }
}

/** What is done of the passage in its field, over the keyboard. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun CorrectBar(enabled: Boolean, onCancel: () -> Unit, onDone: () -> Unit) {
    val palette = LocalPalette.current
    Column(Modifier.fillMaxWidth().background(palette.side).testTag("correct-bar")) {
        Hair()
        FlowRow(
            Modifier.fillMaxWidth().padding(start = EDGE, top = 6.dp, end = Space.Md, bottom = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
            verticalArrangement = Arrangement.spacedBy(Space.Xs),
        ) {
            Label("Correcting this passage", Modifier.align(Alignment.CenterVertically).weight(1f).widthIn(min = 140.dp), style = Type.Label, color = palette.mute)
            Row(Modifier.align(Alignment.CenterVertically), horizontalArrangement = Arrangement.spacedBy(Space.Xs)) {
                FButton("Cancel", onCancel, Modifier.testTag("correct-cancel"), kind = ButtonKind.Ghost, enabled = enabled)
                FButton("Done", onDone, Modifier.testTag("correct-done"), kind = ButtonKind.Primary, enabled = enabled)
            }
        }
    }
}

/** A passage, or its field in its place while it is corrected: one fades into the other, and the height goes with it. */
@Composable
private fun InPlace(correcting: Correcting?, modifier: Modifier, field: @Composable (TextFieldValue) -> Unit, passage: @Composable () -> Unit) {
    // The field that leaves says what it said.
    var last by remember { mutableStateOf(correcting?.words) }
    if (correcting != null) last = correcting.words
    AnimatedContent(
        correcting != null,
        modifier,
        transitionSpec = {
            fadeIn(Motion.spec(Motion.HOVER)) togetherWith fadeOut(Motion.spec(Motion.HOVER)) using SizeTransform { _, _ -> Motion.spec(Motion.PANEL) }
        },
        label = "passage corrected",
    ) { open -> if (open) field(last ?: TextFieldValue()) else passage() }
}

/** The field of a passage, where it stood and as it was drawn: the line that is typed stays in sight, over the keyboard. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun PassageField(passage: DocumentPassage, words: TextFieldValue, list: LazyListState, onWords: (TextFieldValue) -> Unit) {
    val palette = LocalPalette.current
    val title = passage.kind == "title"
    val focus = remember { FocusRequester() }
    val sight = remember { BringIntoViewRequester() }
    var drawn by remember { mutableStateOf<TextLayoutResult?>(null) }
    // The keyboard takes of the list's height as it opens.
    val high by remember(list) { derivedStateOf { list.layoutInfo.viewportSize.height } }
    LaunchedEffect(Unit) { focus.requestFocus() }
    LaunchedEffect(words, drawn, high) {
        drawn?.let { sight.bringIntoView(it.getCursorRect(minOf(words.selection.end, it.layoutInput.text.length))) }
    }
    Row(
        Modifier
            .fillMaxWidth()
            .background(palette.card)
            .border(1.dp, palette.line2)
            .padding(
                start = EDGE + if (title) 0.dp else inward(passage.level),
                top = if (title && passage.level > 1) 20.dp else 6.dp,
                end = EDGE,
                bottom = 6.dp,
            ),
    ) {
        // A task is typed with its box.
        if (!passage.written.contains(TASK)) Mark(passage.mark)
        BasicTextField(
            value = words,
            onValueChange = onWords,
            textStyle = (if (title) titleStyle(passage.level) else Body).copy(color = palette.text),
            cursorBrush = SolidColor(palette.acc),
            onTextLayout = { drawn = it },
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
            modifier = Modifier
                .weight(1f)
                .bringIntoViewRequester(sight)
                .focusRequester(focus)
                .testTag("passage-field")
                .semantics { contentDescription = "This passage" },
        )
    }
}

/** What a task is typed with. */
private val TASK = Regex("^\\S+\\s+\\[[ xX]]")

/** Why what was typed in a document has nowhere to go. */
internal const val REMOVED = "This document was removed."

/** The drafts being set aside now. */
private val setting = mutableSetOf<String>()

/** What was typed and not `Done` goes nowhere any more, for [why]: it is said, and no draft. */
internal suspend fun setAside(phone: Phone, drafts: Drafts, typed: Typed, why: String) {
    // One that said it before left none, or is saying it.
    if (drafts.typed(typed.machine, typed.document) == null || !setting.add(typed.key)) return
    try {
        phone.setWordsAside(typed.title, typed.words, why)
        drafts.untype(typed.machine, typed.document)
    } catch (_: PhoneException) {
        // It stays a draft, said at the next start.
    } finally {
        setting -= typed.key
    }
}

/** Words the user wrote in a document that no machine took, one after the other: theirs to copy, and to let go. */
@Composable
internal fun AsideSheet(phone: Phone, asides: List<DocumentAside>, onToast: (String) -> Unit, onDone: (String) -> Unit) {
    val clipboard = LocalClipboardManager.current
    val scope = rememberCoroutineScope()
    // Put off, one is said again at the next start.
    var later by rememberSaveable { mutableStateOf(emptyList<Long>()) }
    val aside = asides.firstOrNull { it.id !in later }
    // Its words stay while it goes down.
    var last by remember { mutableStateOf(aside) }
    if (aside != null) last = aside
    Sheet(aside != null, "Your words were not saved", "aside-sheet", { aside?.let { later = later + it.id } }) {
        val shown = last ?: return@Sheet
        Label(
            "What you wrote in “${shown.title}”. ${shown.why}",
            Modifier.padding(horizontal = EDGE, vertical = Space.Sm).testTag("aside-why"),
            color = LocalPalette.current.mute,
        )
        BasicText(
            shown.words,
            Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = EDGE, vertical = Space.Sm).testTag("aside-words"),
            style = Body.copy(color = LocalPalette.current.text),
        )
        Column(Modifier.padding(horizontal = 5.dp)) {
            SheetRow("Copy", null, "aside-copy", first = true) {
                clipboard.setText(AnnotatedString(shown.words))
                onDone(COPIED)
            }
            SheetRow("Let them go", "They are nowhere else", "aside-go") {
                scope.launch {
                    try {
                        phone.letAsideGo(shown.id)
                    } catch (why: PhoneException) {
                        onToast(why.why)
                    }
                }
            }
        }
    }
}

/** Nothing of it is read yet, or it could not be. */
@Composable
private fun NotRead(refused: String?, onAgain: () -> Unit) {
    Column(Modifier.fillMaxSize().padding(EDGE), verticalArrangement = Arrangement.spacedBy(Space.Md)) {
        Crossfade(refused, animationSpec = Motion.spec(Motion.HOVER), label = "document not read") { why ->
            Label(if (why == null) "Loading the document…" else "Not read: $why", Modifier.testTag("document-not-read"), color = LocalPalette.current.mute)
        }
        Folding(refused != null) { FButton("Try again", onAgain, Modifier.testTag("document-again")) }
    }
}

/** The passages, those in sight alone composed: one that comes fades in, one that goes fades out, the others slide. */
@Composable
private fun Passages(passages: List<DocumentPassage>, state: LazyListState, lit: IntRange = IntRange.EMPTY, row: @Composable (DocumentPassage, Modifier, ScrollState) -> Unit) {
    // A passage is the same row as long as it says the same, wherever it goes.
    val keys = remember(passages) {
        val seen = mutableMapOf<Int, Int>()
        passages.map { passage ->
            val said = passage.copy(mine = false, choices = emptyList(), place = 0).hashCode()
            "$said:${seen.merge(said, 1, Int::plus)}"
        }
    }
    val shine = LocalPalette.current.acc
    // The parts of a table move sideways together: which table each passage is, or follows.
    val tables = remember(passages) { passages.runningFold(0) { at, passage -> if (passage.goesOn) at else at + 1 }.drop(1) }
    val scrolls = remember { mutableMapOf<Int, ScrollState>() }
    LazyColumn(
        Modifier.fillMaxSize().testTag("document-text"),
        state,
        contentPadding = PaddingValues(top = 14.dp, bottom = 40.dp),
    ) {
        itemsIndexed(passages, key = { at, _ -> keys[at] }, contentType = { _, passage -> passage.kind }) { at, passage ->
            val light = animateFloatAsState(if (at in lit) 1f else 0f, Motion.spec(Motion.PANEL), label = "passage lit")
            row(
                passage,
                Modifier.animateItem(
                    fadeInSpec = Motion.spec(Motion.ENTER),
                    placementSpec = Motion.spec(Motion.PANEL),
                    fadeOutSpec = Motion.spec(Motion.HOVER),
                )
                    .drawBehind { if (light.value > 0f) drawRect(shine.copy(alpha = 0.14f * light.value)) }
                    .then(if (at in lit) Modifier.semantics { selected = true } else Modifier)
                    .testTag("passage-at:$at"),
                scrolls.getOrPut(tables[at]) { ScrollState(0) },
            )
        }
    }
}

/**
 * A passage: what stands before it, its Markdown or what changed in it, the line in the margin of what
 * the user corrected, and under it what both wrote. Held, it is quoted or copied.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun PassageView(
    passage: DocumentPassage,
    modifier: Modifier,
    /** What moves the parts of its table together. */
    scroll: ScrollState,
    onTap: (() -> Unit)?,
    onHold: () -> Unit,
    onLink: (String) -> Unit,
    onCopied: () -> Unit,
    choice: @Composable (DocumentChoice) -> Unit,
) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val line = animateFloatAsState(if (passage.mine) 1f else 0f, Motion.spec(Motion.PANEL), label = "corrected line")
    val title = passage.kind == "title"
    val change = passage.change
    // Nothing stands between two parts of a table.
    val over = if (passage.goesOn) 0.dp else 6.dp
    val under = if (passage.more) 0.dp else 6.dp
    val said = when {
        passage.mine -> "You corrected this"
        change == "removed" -> "Taken out"
        else -> change.replaceFirstChar(Char::uppercase)
    }
    Column(modifier.fillMaxWidth()) {
        Row(
            Modifier
                .fillMaxWidth()
                .background(if (change == "added") palette.ok.copy(alpha = 0.11f) else palette.bg.copy(alpha = 0f))
                .background(pressedFill(source))
                .drawBehind {
                    val high = (size.height - (over + under).toPx()) * line.value
                    drawRoundRect(palette.text, Offset(8.dp.toPx(), over.toPx()), Size(2.dp.toPx(), high), CornerRadius(1.dp.toPx()))
                }
                .testTag("passage")
                .semantics {
                    if (title) heading()
                    if (said.isNotEmpty()) stateDescription = said
                }
                .combinedClickable(
                    source,
                    indication = null,
                    onClickLabel = if (onTap != null && passage.corrected) "Correct" else null,
                    onLongClickLabel = "Quote or copy",
                    onLongClick = onHold,
                    onClick = onTap ?: {},
                )
                .padding(
                    start = EDGE + if (title) 0.dp else inward(passage.level),
                    top = if (title && passage.level > 1) 20.dp else over,
                    end = EDGE,
                    bottom = under,
                ),
        ) {
            Mark(passage.mark)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
                if (change == "moved") Tag("Moved")
                when {
                    // Added whole, its own ground says it: nothing of it is marked again.
                    passage.rows.isNotEmpty() -> Column {
                        passage.rows.forEachIndexed { at, row -> ComparedRow(row, head = at == 0 && !passage.goesOn, whole = change == "added") }
                    }
                    passage.words.isNotEmpty() -> {
                        val style = if (title) titleStyle(passage.level) else Body
                        BasicText(marked(passage.words, palette, whole = change == "added"), Modifier.semantics { contentDescription = spoken(passage.words) }, style = style.copy(color = palette.text))
                    }
                    passage.widest.isNotEmpty() ->
                        MarkdownTable(passage.markdown, TablePart(passage.goesOn, passage.more, passage.widest, scroll), onCopied, onLink)
                    else -> MarkdownPassage(passage.markdown, onCopied, onLink)
                }
            }
        }
        Unfolding(passage.choices, id = { "${it.id}" }) { choice(it) }
    }
}

private fun inward(level: Int): Dp = STEP * minOf(level, DEEP)

/** What stands before an item. */
@Composable
private fun Mark(mark: String) {
    if (mark.isNotEmpty()) {
        BasicText(mark, Modifier.widthIn(min = 20.dp).padding(end = Space.Xs), style = Body.copy(color = LocalPalette.current.mute))
    }
}

/** What changed, word by word: those taken out struck through, those put in on green, unless they are [whole] on it already. */
private fun marked(words: List<DocumentWords>, palette: Palette, whole: Boolean): AnnotatedString = buildAnnotatedString {
    words.forEach {
        when (if (whole) "" else it.change) {
            "removed" -> withStyle(SpanStyle(color = palette.faint, textDecoration = TextDecoration.LineThrough)) { append(it.words) }
            "added" -> withStyle(SpanStyle(background = palette.ok.copy(alpha = 0.2f))) { append(it.words) }
            else -> append(it.words)
        }
    }
}

/** The same for who does not see it. */
private fun spoken(words: List<DocumentWords>): String =
    words.joinToString("") {
        when (it.change) {
            "removed" -> ", taken out: ${it.words.trim()}, "
            "added" -> ", put in: ${it.words.trim()}, "
            else -> it.words
        }
    }

/** A row of a compared table, its columns of one width: what changed in a cell is seen without scrolling. */
@Composable
private fun ComparedRow(row: DocumentRow, head: Boolean, whole: Boolean) {
    val palette = LocalPalette.current
    val line = palette.line
    Row(
        Modifier
            .fillMaxWidth()
            .background(if (row.change == "added" && !whole) palette.ok.copy(alpha = 0.11f) else palette.bg.copy(alpha = 0f))
            .drawBehind { drawRect(line, Offset(0f, size.height - 1.dp.toPx()), Size(size.width, 1.dp.toPx())) }
            .padding(vertical = Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
    ) {
        row.cells.forEach { cell ->
            BasicText(
                marked(cell, palette, whole || row.change == "added"),
                Modifier.weight(1f).semantics { contentDescription = spoken(cell) },
                style = Body.copy(color = if (head) palette.mute else palette.text),
            )
        }
    }
}

/** The other words of a passage both wrote, and what the user does of them; [onChoose] is none where they do nothing. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ChoiceCard(choice: DocumentChoice, enabled: Boolean, onLink: (String) -> Unit, onChoose: ((Boolean) -> Unit)?) {
    val palette = LocalPalette.current
    val shape = RoundedCornerShape(12.dp)
    Column(
        Modifier
            .padding(start = EDGE, top = 6.dp, end = EDGE, bottom = Space.Md)
            .fillMaxWidth()
            .background(palette.card, shape)
            .border(1.dp, palette.line2, shape)
            .testTag("choice:${choice.id}")
            .padding(horizontal = 14.dp, vertical = Space.Md),
        verticalArrangement = Arrangement.spacedBy(Space.Sm),
    ) {
        Label(choice.said, style = Type.Label, color = palette.mute)
        choice.other.forEach { piece ->
            Row(Modifier.padding(start = inward(piece.level))) {
                Mark(piece.mark)
                MarkdownPassage(piece.markdown, {}, onLink)
            }
        }
        Folding(onChoose != null) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.Xs), verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
                FButton("Keep mine", { onChoose?.invoke(false) }, Modifier.testTag("choice-keep:${choice.id}"), enabled = enabled)
                FButton(choice.take, { onChoose?.invoke(true) }, Modifier.testTag("choice-take:${choice.id}"), ButtonKind.Ghost, enabled)
            }
        }
    }
}

/** A row of the sheets below: what it does or shows, a line under it, and whether it leads somewhere. */
@Composable
private fun SheetRow(says: String, under: String?, tag: String, first: Boolean = false, leads: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    GroupRow(Modifier.testTag(tag), first, onClick, enabled, end = { if (leads) Leads() }) {
        Label(says, style = RowType.Main)
        if (under != null) Label(under, style = RowType.Under, color = LocalPalette.current.mute)
    }
}

/** A passage's words, as they are quoted and copied: a table's are its Markdown. */
private fun wordsOf(passage: DocumentPassage): String =
    when {
        // Of one that changed, what it says now; of one taken out, what it said.
        passage.rows.isNotEmpty() -> {
            val gone = passage.rows.all { it.change == "removed" }
            passage.rows.filter { gone || it.change != "removed" }.joinToString("\n") { row ->
                row.cells.joinToString(" | ") { cell -> cell.filter { gone || it.change != "removed" }.joinToString("") { it.words } }
            }
        }
        passage.words.isNotEmpty() -> passage.words.filter { it.change != "removed" || passage.change == "removed" }.joinToString("") { it.words }
        passage.kind == "table" -> passage.markdown
        else -> wordsOf(passage.markdown)
    }.trim()

/** What is done with the passage held. */
@Composable
private fun PassageSheet(held: DocumentPassage?, whom: String, onClose: () -> Unit, onDone: (String) -> Unit, onQuote: ((String) -> Unit)?) {
    val palette = LocalPalette.current
    val clipboard = LocalClipboardManager.current
    // Its words stay while it goes down.
    var last by remember { mutableStateOf(held) }
    if (held != null) last = held
    val words = remember(last) { last?.let(::wordsOf).orEmpty() }
    Sheet(held != null, "This passage", "passage-sheet", onClose) {
        BasicText(
            words,
            Modifier.padding(horizontal = EDGE, vertical = Space.Sm).testTag("passage-words"),
            style = Type.Label.copy(color = palette.mute),
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
        )
        Column(Modifier.padding(horizontal = 5.dp)) {
            if (onQuote != null) {
                SheetRow("Quote to $whom", "It goes with your next message", "passage-quote") {
                    onClose()
                    onQuote(words)
                }
            }
            SheetRow("Copy", null, "passage-copy") {
                clipboard.setText(AnnotatedString(words))
                onDone(COPIED)
                onClose()
            }
        }
    }
}

/** The versions, the last first: a tap on one shows what it changed, and on the first, what it said. */
@Composable
private fun VersionSheet(
    visible: Boolean,
    phone: Phone,
    unreachable: String,
    read: DocumentText?,
    zone: ZoneId,
    now: () -> Long,
    onClose: () -> Unit,
    onLook: (Look) -> Unit,
) {
    val twelve = !android.text.format.DateFormat.is24HourFormat(LocalContext.current)
    Sheet(visible, "Versions", "version-sheet", onClose) {
        val text = read ?: return@Sheet
        if (text.lastCopy) {
            Label(
                "$unreachable, and the versions of this document are there alone.",
                Modifier.padding(horizontal = EDGE, vertical = Space.Sm).testTag("versions-away"),
                color = LocalPalette.current.mute,
            )
            return@Sheet
        }
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 5.dp)) {
            val first = text.versions.firstOrNull()?.number
            text.versions.asReversed().forEachIndexed { at, version ->
                val mine = at == 0 && version.byUser
                SheetRow(
                    if (mine) "Yours" else "Version ${version.number}",
                    versionLine(version, mine, text.author) { phone.timeSaid(it, now(), zone, twelve) },
                    "version:${version.number}",
                    first = at == 0,
                    leads = !mine,
                ) {
                    onClose()
                    onLook(
                        when {
                            mine -> Look.Text
                            version.number == first -> Look.Version(version.number)
                            else -> Look.Changes(version.number)
                        },
                    )
                }
            }
        }
    }
}

/** `Ada, 14:02 · numbers added`; of the user's own last one, that it is what the document says now. */
private fun versionLine(version: DocumentVersion, mine: Boolean, author: String, time: (Long) -> String): String {
    val restored = version.said.startsWith("Restored")
    return when {
        mine -> "Now · " + if (restored) version.said else "what you corrected"
        version.number == 1L -> "$author, ${time(version.at)} · as it was handed"
        else -> "${if (version.byUser) "You" else author}, ${time(version.at)} · ${version.said}"
    }
}

/** The whole text, copied, handed to the phone's own sheet, or sent to a ticket: not while the machine that sends it is [off]. */
@Composable
private fun ShareSheet(
    visible: Boolean,
    read: DocumentText?,
    off: String?,
    onSend: ((DocumentText) -> Unit)?,
    onClose: () -> Unit,
    onDone: (String) -> Unit,
) {
    val context = LocalContext.current
    val clipboard = LocalClipboardManager.current
    Sheet(visible, "Share", "share-sheet", onClose) {
        val text = read ?: return@Sheet
        Column(Modifier.padding(horizontal = 5.dp)) {
            SheetRow("Copy as Markdown", null, "share-copy", first = true) {
                clipboard.setText(AnnotatedString(text.text))
                onDone(COPIED)
                onClose()
            }
            SheetRow("Share…", "Its Markdown, by your phone", "share-system") {
                onClose()
                share(context, text.title, text.text)
            }
            if (onSend != null) {
                SheetRow(SEND_ENTRY, off?.let { "$it: it is sent from there" }, "share-send", enabled = off == null) {
                    onClose()
                    onSend(text)
                }
            }
        }
    }
}

internal fun share(context: Context, title: String, text: String) {
    val send = Intent(Intent.ACTION_SEND)
        .setType("text/plain")
        .putExtra(Intent.EXTRA_SUBJECT, title)
        .putExtra(Intent.EXTRA_TEXT, text)
    context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}
