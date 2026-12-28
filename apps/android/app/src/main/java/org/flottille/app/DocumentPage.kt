package org.flottille.app

import android.content.Context
import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.animateFloatAsState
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.time.ZoneId
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.flottille.app.ui.ButtonKind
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
import org.flottille.app.ui.Sheet
import org.flottille.app.ui.Space
import org.flottille.app.ui.Tag
import org.flottille.app.ui.Type
import org.flottille.core.Document
import org.flottille.core.DocumentAgainst
import org.flottille.core.DocumentChoice
import org.flottille.core.DocumentCompared
import org.flottille.core.DocumentPassage
import org.flottille.core.DocumentRow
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
internal data class Reading(val document: String, val look: Look = Look.Text) {
    companion object {
        /** The page made again (the phone turned) opens it on its text. */
        val Kept = Saver<Reading?, String>(
            save = { it?.document.orEmpty() },
            restore = { id -> if (id.isEmpty()) null else Reading(id) },
        )
    }
}

/** What a tap on a passage says: it is not corrected here yet. */
internal const val CORRECTED_IN_WINDOW = "A document is corrected in the window"
internal const val TABLE_IN_WINDOW = "A table is corrected in the window"

/** From the screen's edge to the words of a passage, and how far what an item holds goes in. */
private val EDGE = 20.dp
private val STEP = 18.dp

/** How many of the items a passage is under it goes in by. */
private const val DEEP = 6

/** How long after a last copy a machine said online is asked again. */
private const val ASK_AGAIN = 5_000L

/**
 * A document over the whole page (`docs/documents.md`, "On the phone"): read, against its versions, with
 * what both wrote to choose; a passage quoted or copied, the whole of it shared. It is read again as
 * its machine says it changed ([listed], its row in the rail), or answers again ([online]).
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
    onLook: (Look) -> Unit,
    /** None where there is no composer to quote into. */
    onQuote: ((String) -> Unit)?,
    onLink: (String) -> Unit,
    onToast: (String) -> Unit,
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
    LaunchedEffect(document, listed, online, again) {
        val settled = chosen.toSet()
        try {
            read = phone.document(machine, document)
            refused = null
            choosing -= settled
            chosen -= settled
        } catch (why: PhoneException) {
            if (why.gone) {
                onToast("This document was removed")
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

    fun choose(choice: DocumentChoice, take: Boolean) {
        if (choice.id in choosing) return
        choosing += choice.id
        scope.launch {
            try {
                phone.choosePassage(machine, document, choice.id, take)
                onToast(if (take) choice.taken else choice.kept)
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
                onToast("Version $number is back, as version $made")
                onLook(Look.Text)
                again += 1
            } catch (why: PhoneException) {
                onToast("Not restored: ${why.why}")
            } finally {
                restoring = false
            }
        }
    }

    var held by remember(document) { mutableStateOf<DocumentPassage?>(null) }
    var choosingVersion by remember(document) { mutableStateOf(false) }
    var sharing by remember(document) { mutableStateOf(false) }
    val reader = rememberLazyListState()
    BackHandler(enabled = open, onBack = onClose)
    // It takes every tap: none falls to the conversation under it.
    Box(Modifier.fillMaxSize().background(palette.bg).pointerInput(Unit) { detectTapGestures { } }.testTag("document-page")) {
        Column(Modifier.fillMaxSize()) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = Space.Xs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(Icons.Back, "Back to $whom", onClose, Modifier.testTag("document-back"))
                Spacer(Modifier.weight(1f))
                read?.let { VersionButton(versionSaid(drawn, compared?.second, it)) { choosingVersion = true } }
                IconButton(Icons.Share, "Share", { sharing = true }, Modifier.testTag("document-share"), enabled = read != null)
            }
            Hair()
            Folding(read?.lastCopy == true) { CopyLine(phone, unreachable, read, zone, now) }
            val look = drawn
            Folding(look != null && look != Look.Text) {
                CompareBar(
                    compared = compared?.second,
                    // Its machine alone has its versions; the last one is there already.
                    restores = compared?.second?.let { it.from ?: it.to }?.takeIf { !readOnly && read?.lastCopy == false && it != read?.version },
                    enabled = !restoring,
                    onRestore = ::restore,
                    onClose = { onLook(Look.Text) },
                )
            }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                Crossfade(look, animationSpec = Motion.spec(Motion.PANEL), label = "document look") { shown ->
                    when (shown) {
                        null -> NotRead(refused) { again += 1 }
                        Look.Text -> read?.let { text ->
                            Passages(text.passages, reader) { passage, modifier, scroll ->
                                PassageView(
                                    passage,
                                    modifier,
                                    scroll,
                                    onTap = { onToast(if (passage.kind == "table") TABLE_IN_WINDOW else CORRECTED_IN_WINDOW) },
                                    onHold = { held = passage },
                                    onLink = onLink,
                                    onCopied = { onToast(COPIED) },
                                ) { choice ->
                                    ChoiceCard(choice, choice.id !in choosing, onLink, if (readOnly || text.lastCopy) null else ({ take -> choose(choice, take) }))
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
                                PassageView(passage, modifier, scroll, null, { held = passage }, onLink, { onToast(COPIED) }) {}
                            }
                        }
                    }
                }
            }
        }
        PassageSheet(held, whom, { held = null }, onToast, onQuote?.let { quote -> { words: String -> quote(words); onClose() } })
        VersionSheet(choosingVersion, phone, unreachable, read, zone, now, { choosingVersion = false }, onLook)
        ShareSheet(sharing, read, { sharing = false }, onToast)
    }
}

@Composable
private fun Hair() = Box(Modifier.fillMaxWidth().height(1.dp).background(LocalPalette.current.line))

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
private fun CopyLine(phone: Phone, unreachable: String, read: DocumentText?, zone: ZoneId, now: () -> Long) {
    val palette = LocalPalette.current
    val twelve = !android.text.format.DateFormat.is24HourFormat(LocalContext.current)
    // It says when until it is folded away.
    val at = remember { read?.at ?: 0 }
    var said by remember { mutableStateOf(unreachable) }
    if (read?.lastCopy == true) said = unreachable
    Column(Modifier.fillMaxWidth().background(palette.side)) {
        Label(
            "$said: this is its last copy, from ${phone.timeSaid(at, now(), zone, twelve)}.",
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
private fun Passages(passages: List<DocumentPassage>, state: LazyListState, row: @Composable (DocumentPassage, Modifier, ScrollState) -> Unit) {
    // A passage is the same row as long as it says the same, wherever it goes.
    val keys = remember(passages) {
        val seen = mutableMapOf<Int, Int>()
        passages.map { passage ->
            val said = passage.copy(mine = false, choices = emptyList()).hashCode()
            "$said:${seen.merge(said, 1, Int::plus)}"
        }
    }
    // The parts of a table move sideways together: which table each passage is, or follows.
    val tables = remember(passages) { passages.runningFold(0) { at, passage -> if (passage.goesOn) at else at + 1 }.drop(1) }
    val scrolls = remember { mutableMapOf<Int, ScrollState>() }
    LazyColumn(
        Modifier.fillMaxSize().testTag("document-text"),
        state,
        contentPadding = PaddingValues(top = 14.dp, bottom = 40.dp),
    ) {
        itemsIndexed(passages, key = { at, _ -> keys[at] }, contentType = { _, passage -> passage.kind }) { at, passage ->
            row(
                passage,
                Modifier.animateItem(
                    fadeInSpec = Motion.spec(Motion.ENTER),
                    placementSpec = Motion.spec(Motion.PANEL),
                    fadeOutSpec = Motion.spec(Motion.HOVER),
                ),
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
private fun SheetRow(says: String, under: String?, tag: String, first: Boolean = false, leads: Boolean = false, onClick: () -> Unit) {
    GroupRow(Modifier.testTag(tag), first, onClick, end = { if (leads) Leads() }) {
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
private fun PassageSheet(held: DocumentPassage?, whom: String, onClose: () -> Unit, onToast: (String) -> Unit, onQuote: ((String) -> Unit)?) {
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
                onToast(COPIED)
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

/** The whole text, copied or handed to the phone's own sheet. */
@Composable
private fun ShareSheet(visible: Boolean, read: DocumentText?, onClose: () -> Unit, onToast: (String) -> Unit) {
    val context = LocalContext.current
    val clipboard = LocalClipboardManager.current
    Sheet(visible, "Share", "share-sheet", onClose) {
        val text = read ?: return@Sheet
        Column(Modifier.padding(horizontal = 5.dp)) {
            SheetRow("Copy as Markdown", null, "share-copy", first = true) {
                clipboard.setText(AnnotatedString(text.text))
                onToast(COPIED)
                onClose()
            }
            SheetRow("Share…", "Its Markdown, by your phone", "share-system") {
                onClose()
                share(context, text)
            }
        }
    }
}

private fun share(context: Context, read: DocumentText) {
    val send = Intent(Intent.ACTION_SEND)
        .setType("text/plain")
        .putExtra(Intent.EXTRA_SUBJECT, read.title)
        .putExtra(Intent.EXTRA_TEXT, read.text)
    context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}
