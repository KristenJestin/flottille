package org.flottille.app

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.input.key.key
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import java.time.Instant
import java.time.ZoneId
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.flottille.app.ui.ButtonKind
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
import org.flottille.app.ui.Type
import org.flottille.app.ui.Unfold
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.FileLink
import org.flottille.core.GivenLine
import org.flottille.core.Part
import org.flottille.core.Phone
import org.flottille.core.Request

/**
 * What the page is made of, in the order it is drawn: a message, a delivery, or the steps between
 * two. [id] names it: its entry's number, and which of the event's entries it is when one prompt
 * held several deliveries.
 */
private sealed interface Block {
    val id: String
    val key: String

    /** A bot's work ([Entry.work]): drawn only with its "Show its work" on, or from the message it led to. */
    val work: Boolean

    /** The message this work led to ([Entry.ledTo]). */
    val ledTo: Long

    /** Whether the event [seq] is one of its entries. */
    fun holds(seq: Long): Boolean = when (this) {
        is Message -> entry.seq == seq
        is Delivery -> entry.seq == seq
        is Steps -> steps.any { it.seq == seq }
    }

    data class Message(val entry: Entry, override val id: String) : Block {
        override val key get() = "m:$id"
        override val work get() = entry.work
        override val ledTo get() = entry.ledTo
    }

    /** Something Flottille sent the agent (a subscription's news, a child's report…): one line, its body folded. */
    data class Delivery(val entry: Entry, override val id: String) : Block {
        override val key get() = "d:$id"
        override val work get() = entry.work
        override val ledTo get() = entry.ledTo
    }

    data class Steps(val steps: List<Entry>) : Block {
        override val id get() = "${steps.first().seq}"
        override val key get() = "s:$id"
        override val work get() = steps.all { it.work }
        override val ledTo get() = steps.last().ledTo
    }
}

/** The conversation's entries as lines: the thoughts and the tool calls between two messages fold into one. */
private fun toLines(entries: List<Entry>): List<Block> {
    val out = mutableListOf<Block>()
    val steps = mutableListOf<Entry>()
    val seen = mutableMapOf<Long, Int>()
    fun flush() {
        if (steps.isNotEmpty()) out += Block.Steps(steps.toList())
        steps.clear()
    }
    for (entry in entries) {
        if (entry.kind == "thought" || entry.kind == "tool") {
            steps += entry
            continue
        }
        flush()
        val nth = seen.getOrDefault(entry.seq, 0)
        seen[entry.seq] = nth + 1
        val id = if (nth == 0) "${entry.seq}" else "${entry.seq}.$nth"
        out += if (entry.kind == "delivery") Block.Delivery(entry, id) else Block.Message(entry, id)
    }
    flush()
    return out
}

/** The messages of a bot's page: the user's, and those it told. */
private fun messagesOf(lines: List<Block>): List<Block.Message> =
    lines.filterIsInstance<Block.Message>().filter { !it.work && (it.entry.kind == "user" || it.entry.kind == "agent") }

/**
 * The time that stands over each message of the user's on a bot's page, by its line's key: [between]
 * says it from when the message before (the bot's or the user's) and it were said, null when they
 * are close.
 */
private fun timesOver(lines: List<Block>, between: (Long, Long) -> String?): Map<String, String> =
    messagesOf(lines)
        .zipWithNext { before, message ->
            if (message.entry.kind != "user") null else between(before.entry.at, message.entry.at)?.let { message.key to it }
        }
        .filterNotNull()
        .toMap()

/** The time of each message a bot told, which its line holds over it, by the line's key. */
private fun timesTold(lines: List<Block>, said: (Long) -> String): Map<String, String> =
    messagesOf(lines).filter { it.entry.kind == "agent" && it.entry.at > 0 }.associate { it.key to said(it.entry.at) }

/** A row of the conversation's list: a line of it, the time over a message of the user's, a request asked in it, or the record of one answered. */
private sealed interface Item {
    val key: String

    data class Line(val block: Block) : Item {
        override val key get() = "m-${block.key}"
    }

    data class Time(val said: String, val over: String) : Item {
        override val key get() = "t-$over"
    }

    data class Asked(val request: Request) : Item {
        override val key get() = "r-${request.number}"
    }

    data class Record(val request: Request, val allowed: Boolean) : Item {
        override val key get() = "a-${request.number}"
    }
}

/** How much more than its height a conversation reads by itself: what the first scroll goes through. */
private val MARGIN = 120.dp

/** How long a read of earlier messages takes before the page says so. */
private const val SAID_AFTER = 200L

/** Whether what the list shows does not fill its height and [margin] pixels more, seen from its end. */
private fun LazyListState.short(margin: Float): Boolean {
    val first = layoutInfo.visibleItemsInfo.firstOrNull() ?: return false
    return !canScrollForward && first.index == 0 && first.offset > -margin
}

/** Whether the rows above the list's top are no more than those in sight, as the window counts them. */
private fun LazyListState.nearTop(): Boolean {
    val shown = layoutInfo.visibleItemsInfo
    return shown.isNotEmpty() && shown.first().index <= shown.size
}

/** How long a message shown from a quote stays lit before its light fades: the window's. */
private const val LIT = 1_600L

/** The key of the list's first item, which says earlier messages remain. */
private const val EARLIER = "earlier"

@Composable
internal fun ConversationList(
    phone: Phone,
    key: SessionKey,
    page: Conversation,
    /** How many messages the user wrote here, each of which brings its end in sight. */
    wrote: Int,
    pictures: MessagePictures,
    /** A bot's "Show its work": its work ([Entry.work]) is drawn only when it is on. */
    showWork: Boolean,
    zone: ZoneId,
    now: Long,
    opening: Opening,
    requests: List<Request>,
    records: List<Pair<Request, Boolean>>,
    requestCard: @Composable (Request, Modifier) -> Unit,
    onCopied: () -> Unit,
    onQuote: ((Entry, String) -> Unit)?,
    onQuotedGone: () -> Unit,
    onOpenSession: (String, String) -> Unit,
    onOlder: suspend () -> Unit,
    /** Put it back of a dropped task's line: says whether the message reached its bot. */
    onPutBack: suspend (String) -> Boolean,
) {
    val palette = LocalPalette.current
    val scope = rememberCoroutineScope()
    // Every line, hidden ones too: what names a line and where a request sits never change with the switch.
    val every = toLines(page.entries)
    // The messages whose work the user asked to see, each stretch on its own fold (#2344).
    val opened = remember(key) { mutableStateListOf<Long>() }
    val offers = remember(page.entries) { page.entries.map { it.ledTo }.filter { it != 0L }.toSet() }
    fun drawn(line: Block) = showWork || !line.work || line.ledTo in opened
    val lines = every.filter(::drawn)
    // Each message a bot told has its time, on this phone's clock; one of the user's where time passed.
    val twelve = !android.text.format.DateFormat.is24HourFormat(LocalContext.current)
    val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
    val times = remember(page.entries, page.bot, today, zone, twelve) {
        if (page.bot) timesOver(every) { before, at -> phone.timeBetween(before, at, now, zone, twelve) } else emptyMap()
    }
    val stamps = remember(page.entries, page.bot, today, zone, twelve) {
        if (page.bot) timesTold(every) { at -> phone.timeSaid(at, now, zone, twelve) } else emptyMap()
    }
    // It opens on its end: the last line, or the last request after it.
    val state = rememberLazyListState(initialFirstVisibleItemIndex = lines.size + times.size + requests.size)
    // What was there when the page opened is simply there; what arrives after unfolds and fades in.
    val initial = remember(key) { (lines.map { "m-${it.key}" } + times.keys.map { "t-$it" } + requests.map { "r-${it.number}" }).toMutableSet() }
    val appeared = remember(key) { mutableStateListOf<String>() }
    // A line that left (a bot's work hidden) unfolds again when it comes back.
    val inSight = lines.map { "m-${it.key}" }.toSet()
    LaunchedEffect(inSight) {
        initial.retainAll { !it.startsWith("m-") || it in inSight }
        appeared.retainAll { !it.startsWith("m-") || it in inSight }
    }
    val unfolded = remember(key) { mutableStateListOf<String>() }
    // A request sits after the line that was the last when it came, its record once answered too.
    val anchors = remember(key) { mutableMapOf<Long, String?>() }
    val lastLine = every.lastOrNull()?.key
    for (request in requests) anchors.getOrPut(request.number) { lastLine }
    for ((request, _) in records) anchors.getOrPut(request.number) { lastLine }
    val rows = buildList<Item> {
        fun asked(after: String?) {
            requests.filter { anchors[it.number] == after }.forEach { add(Item.Asked(it)) }
            records.filter { anchors[it.first.number] == after }.forEach { (request, allowed) -> add(Item.Record(request, allowed)) }
        }
        asked(null)
        for (line in every) {
            times[line.key]?.let { add(Item.Time(it, line.key)) }
            if (drawn(line)) add(Item.Line(line))
            asked(line.key)
        }
    }

    // It follows its end until the user drags it away from it, and again once they are back at it.
    var following by remember(key) { mutableStateOf(true) }
    val dragged by state.interactionSource.collectIsDraggedAsState()
    LaunchedEffect(state) {
        snapshotFlow { state.canScrollForward to dragged }.collect { (more, drag) ->
            if (!more) following = true else if (drag) following = false
        }
    }
    // Followed, each change of the end keeps it in sight: a line that arrives, one that unfolds.
    LaunchedEffect(state) {
        snapshotFlow {
            val info = state.layoutInfo
            Triple(info.totalItemsCount, state.canScrollForward, info.visibleItemsInfo.lastOrNull()?.let { it.index to it.size })
        }.collect { (count, more, last) ->
            if (following && more && !dragged && count > 0) state.scrollToItem(count - 1, last?.second ?: 0)
        }
    }
    // A message sent is asking to see it, and what answers it (#2613): the page goes to its end from
    // wherever it was, and follows it until the user drags it away.
    LaunchedEffect(wrote) {
        if (wrote == 0) return@LaunchedEffect
        val end = { (state.layoutInfo.totalItemsCount - 1).coerceAtLeast(0) }
        state.animateScrollToItem(end())
        // A last line taller than the page: its end, not its start.
        if (state.canScrollForward) state.animateScrollToItem(end(), state.layoutInfo.visibleItemsInfo.lastOrNull()?.size ?: 0)
        following = true
    }
    // See its work, or Hide its work, on the message [told]: what led to it unfolds above it, or folds
    // away. Its end is not followed meanwhile: what the user reads is where the work starts.
    var seeing by remember(key) { mutableStateOf<Long?>(null) }
    val toggleWork: (Long) -> Unit = { told ->
        if (told in opened) {
            opened -= told
        } else {
            opened += told
            following = false
            seeing = told
        }
    }
    val current by rememberUpdatedState(rows)
    LaunchedEffect(seeing) {
        val told = seeing ?: return@LaunchedEffect
        // Once its work is laid out: the list keeps what is at its top in place, so work that starts
        // above it would unfold out of sight.
        withFrameNanos { }
        val at = current.indexOfFirst { it is Item.Line && it.block.ledTo == told } + 1
        if (at > 0 && state.layoutInfo.visibleItemsInfo.none { it.index == at }) state.animateScrollToItem(at)
        delay(Motion.ENTER.toLong())
        if (!state.canScrollForward) following = true
        seeing = null
    }
    // One page of earlier messages is asked at a time, and the page says so when it takes time.
    var asking by remember(key) { mutableStateOf(false) }
    // How many were answered: one answered within a frame is seen too.
    var answered by remember(key) { mutableStateOf(0) }
    var long by remember(key) { mutableStateOf(false) }
    val older: () -> Unit = {
        if (!asking) {
            asking = true
            scope.launch {
                try {
                    onOlder()
                } finally {
                    asking = false
                    answered += 1
                }
            }
        }
    }
    LaunchedEffect(asking) {
        long = false
        if (asking) {
            delay(SAID_AFTER)
            long = true
        }
    }
    // The quote whose chip was tapped (#2428): the list goes to the message it was written in and
    // lights it, the messages before read until it is in them. A drag of the user's ends the search.
    var sought by remember(key) { mutableStateOf<Part?>(null) }
    var lit by remember(key) { mutableStateOf<String?>(null) }
    val soughtFrom = remember(key) { arrayOf<Any?>(null) }
    val onPassage: (Part) -> Unit = { part ->
        soughtFrom[0] = null
        when (part.agent) {
            key.agent -> sought = part
            // Written in the conversation of one of its agents: shown there.
            in page.children.map { it.agent } -> onOpenSession(key.machine, part.agent)
            else -> onQuotedGone()
        }
    }
    LaunchedEffect(dragged) { if (dragged) sought = null }
    LaunchedEffect(sought, page.entries, page.more, asking) {
        val part = sought ?: return@LaunchedEffect
        val from = page.entries.firstOrNull()?.seq
        val found = current.firstOrNull { it is Item.Line && it.block.holds(part.seq) }?.key
        when {
            found != null -> {
                sought = null
                following = false
                lit = found
                // In the page's scope: this effect ends with the search. The light fades whether or
                // not the user stops the list on its way.
                scope.launch {
                    withFrameNanos { }
                    state.animateScrollToItem(current.indexOfFirst { it.key == found } + 1)
                    if (!state.canScrollForward) following = true
                }
                scope.launch {
                    delay(LIT)
                    if (lit == found) lit = null
                }
            }
            page.more && from != null && part.seq < from -> {
                // Asked once from each: what does not come is not asked again and again.
                if (!asking && soughtFrom[0] != from) {
                    soughtFrom[0] = from
                    older()
                }
            }
            else -> {
                sought = null
                onQuotedGone()
            }
        }
    }
    // While what it shows does not fill it (#2334), and as the user scrolls near its top (#2344), the
    // page asks for the messages before by itself, never twice from the same.
    val oldest = page.entries.firstOrNull()?.seq
    val askedFrom = remember(key) { arrayOf<Any?>(Unit) }
    var filling by remember(key) { mutableStateOf(true) }
    val margin = with(LocalDensity.current) { MARGIN.toPx() }
    LaunchedEffect(key, page.more, oldest, asking, answered) {
        if (!page.more || asking) return@LaunchedEffect
        // Once what came is laid out.
        withFrameNanos { }
        snapshotFlow { state.short(margin) || (!following && state.nearTop()) }.collect { wanted ->
            filling = wanted && askedFrom[0] != oldest
            if (filling) {
                askedFrom[0] = oldest
                older()
            }
        }
    }
    // Such a page shows its last message at the bottom, and it stays there while earlier ones come
    // above it: they fade in at their height, where the others unfold.
    val fromEnd = remember(key) { booleanArrayOf(false) }
    if (page.more) fromEnd[0] = true
    val filled = remember(key) { mutableSetOf<String>() }
    val before = remember(key) { arrayOf(oldest) }
    val grew = fromEnd[0] && before[0] != oldest
    if (grew) filled += rows.map { it.key }.filter { it !in initial && it !in appeared }
    SideEffect {
        before[0] = oldest
        if (!grew) return@SideEffect
        if (following) {
            state.requestScrollToItem(rows.size)
            return@SideEffect
        }
        // The list keeps the item at its top in place: at its very top that is what says earlier ones
        // remain, and the message under it, which the user reads, would go down.
        val shown = state.layoutInfo.visibleItemsInfo
        if (shown.firstOrNull()?.key != EARLIER) return@SideEffect
        val reading = shown.getOrNull(1) ?: return@SideEffect
        val at = rows.indexOfFirst { it.key == reading.key } + 1
        if (at > 0) state.requestScrollToItem(at, -reading.offset)
    }
    // What arrived while the user read above: said by an affordance that brings them down.
    val last = lines.lastOrNull()?.key
    var seen by remember(key) { mutableStateOf(last) }
    LaunchedEffect(following, last) { if (following) seen = last }
    val unseen = !following && last != seen

    Box(Modifier.fillMaxSize()) {
        LazyColumn(
            state = state,
            modifier = Modifier.fillMaxSize().testTag("conversation"),
            contentPadding = PaddingValues(start = Space.Lg, end = Space.Lg, top = Space.Sm, bottom = Space.Lg),
            verticalArrangement = Arrangement.spacedBy(Space.Sm, if (fromEnd[0]) Alignment.Bottom else Alignment.Top),
        ) {
            item(key = EARLIER) {
                AnimatedVisibility(
                    visible = page.more && asking && long,
                    enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
                    exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
                ) {
                    Label("Loading earlier…", color = palette.mute, modifier = Modifier.testTag("earlier-loading"))
                }
                AnimatedVisibility(
                    visible = page.more && !asking && !filling,
                    enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
                    exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
                ) {
                    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                        FButton("Earlier messages", older, kind = ButtonKind.Ghost, modifier = Modifier.testTag("earlier"))
                    }
                }
            }
            items(rows, key = { it.key }) { row ->
                // Decided once for the row: it never changes shape while it unfolds.
                val animated = remember { row.key !in initial && row.key !in appeared && row.key !in filled }
                LaunchedEffect(row.key) { if (animated) appeared += row.key }
                val move = Modifier.animateItem(
                    fadeInSpec = if (row.key in filled) Motion.spec(Motion.ENTER) else null,
                    placementSpec = Motion.spec(Motion.PANEL),
                    fadeOutSpec = Motion.spec(Motion.HOVER),
                )
                val light by animateFloatAsState(if (row.key == lit) 1f else 0f, Motion.spec(Motion.PANEL), label = "lit")
                val shine = palette.text
                val lights = Modifier.drawBehind { if (light > 0f) drawRoundRect(shine.copy(alpha = 0.14f * light), cornerRadius = CornerRadius(Radius.Line.toPx())) }
                val over = (row as? Item.Line)?.let { stamps[it.block.key] }
                // The tag is on what unfolds: the row's own size is what grows.
                Unfold(animated, move.then(if (over == null) lights else Modifier).then(if (row.key == lit) Modifier.semantics { selected = true } else Modifier).testTag(if (row is Item.Line) "line:${row.block.key}" else "line:${row.key}")) {
                    when (row) {
                        is Item.Line -> {
                            val line = row.block
                            val open = line.key in unfolded
                            val toggle: () -> Unit = { if (open) unfolded -= line.key else unfolded += line.key }
                            when (line) {
                                is Block.Message -> when (line.entry.kind) {
                                    "link" -> LinkCard(line.entry.seq, line.entry.text, line.entry.link, opening, line.entry.files.firstOrNull())
                                    "task" -> TaskCard(line.entry, page.tasks.firstOrNull { it.id == line.entry.task }, page.tasksRead, onOpenSession, { url -> opening.open("task:$url", null, url, true) }, opening.file)
                                    "dropped" -> DroppedLine(
                                        line.entry,
                                        page.tasks.firstOrNull { it.id == line.entry.task },
                                        { url -> opening.open("task:$url", null, url, true) },
                                        onPutBack,
                                    )
                                    "limit" -> line.entry.limit?.let { LimitLine(phone.limitSaid(it, now, zone, twelve), line.entry.seq) }
                                    "changed" -> LimitLine(line.entry.text, line.entry.seq)
                                    else -> {
                                        val told = line.entry.seq
                                        val offered = if (showWork || told !in offers) null else {
                                            MenuEntry(if (told in opened) HIDE_ITS_WORK else SEE_ITS_WORK) { toggleWork(told) }
                                        }
                                        val message: @Composable () -> Unit = {
                                            MessageView(pictures, line.entry, line.id, opening, onCopied, onQuote, onPassage, offered)
                                        }
                                        if (over == null) message() else Column {
                                            TimeTold(over, line.id)
                                            // Shown from a quote, the message is lit, not its time.
                                            Box(lights) { message() }
                                        }
                                    }
                                }
                                is Block.Delivery -> DeliveryView(line.entry, line.id, open, toggle)
                                is Block.Steps -> StepsView(line.steps, open, toggle)
                            }
                        }
                        is Item.Time -> TimeLine(row.said)
                        is Item.Asked -> requestCard(row.request, Modifier)
                        is Item.Record -> RequestRecord(row.request, row.allowed)
                    }
                }
            }
        }
        AnimatedVisibility(
            visible = unseen,
            modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = Space.Md),
            enter = fadeIn(Motion.spec(Motion.ENTER)) + slideInVertically(Motion.spec(Motion.ENTER)) { it / 2 },
            exit = fadeOut(Motion.spec(Motion.HOVER)) + slideOutVertically(Motion.spec(Motion.PANEL)) { it / 2 },
        ) {
            val source = remember { MutableInteractionSource() }
            val pressed by source.collectIsPressedAsState()
            val fill by animateColorAsState(if (pressed) palette.mute else palette.text, Motion.spec(Motion.HOVER), label = "new messages fill")
            Row(
                Modifier
                    .background(fill, CircleShape)
                    .testTag("new-messages")
                    .clickable(interactionSource = source, indication = null, role = Role.Button) {
                        seen = last
                        scope.launch { state.animateScrollToItem((state.layoutInfo.totalItemsCount - 1).coerceAtLeast(0)) }
                    }
                    .heightIn(min = Height.Target)
                    .padding(horizontal = Space.Lg, vertical = Space.Sm),
                horizontalArrangement = Arrangement.spacedBy(Space.Xs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Glyph(Icons.Up, palette.bg, Modifier.rotate(180f), size = 14.dp)
                Label("New messages", style = Type.Label.copy(fontWeight = FontWeight.Medium), color = palette.bg)
            }
        }
    }
}

/** The time over the message [id] a bot told: small, quiet, at the left, nearer to it than to what is above. */
@Composable
private fun TimeTold(said: String, id: String) {
    // Today's becomes yesterday's.
    Crossfade(said, Modifier.padding(top = Space.Lg, bottom = Space.Xs), Motion.spec(Motion.HOVER), "time told") {
        Label(it, Modifier.testTag("told-at:$id"), style = Type.Small.copy(fontFamily = Mono), color = LocalPalette.current.faint)
    }
}

/** What the conversation says of the session itself, between two hairlines: a wait at a usage limit, once for the wait and how it was over; that its account changed. */
@Composable
private fun LimitLine(said: String, seq: Long) {
    val palette = LocalPalette.current
    val rule: @Composable (Modifier) -> Unit = { Box(it.height(1.dp).background(palette.line)) }
    Row(
        Modifier.fillMaxWidth().padding(vertical = Space.Xs).animateContentSize(Motion.spec(Motion.PANEL)),
        horizontalArrangement = Arrangement.spacedBy(Space.Md),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        rule(Modifier.weight(1f))
        // Its end comes after its words.
        // As wide as they are, so that the hairlines share the rest; long ones wrap between them.
        Crossfade(targetState = said, modifier = Modifier.widthIn(max = 260.dp), animationSpec = Motion.spec(Motion.HOVER), label = "limit") {
            Label(it, Modifier.testTag("limit:$seq"), style = Type.Small.copy(textAlign = TextAlign.Center), color = palette.faint)
        }
        rule(Modifier.weight(1f))
    }
}

/** The time that stands before a message of the user's on a bot's page: small, quiet, centred, alone. */
@Composable
private fun TimeLine(said: String) {
    val palette = LocalPalette.current
    Box(Modifier.fillMaxWidth().padding(vertical = Space.Xs), contentAlignment = Alignment.Center) {
        // Today's becomes yesterday's.
        Crossfade(targetState = said, animationSpec = Motion.spec(Motion.HOVER), label = "time") {
            Label(it, style = Type.Small, color = palette.faint)
        }
    }
}

/**
 * A message, in Markdown: the user's in a bubble on the right, the agent's on the page. [offered] is
 * what a long press offers of its own beside the selection's menu, and a screen reader as an action.
 */
@Composable
private fun MessageView(
    pictures: MessagePictures,
    entry: Entry,
    id: String,
    opening: Opening,
    onCopied: () -> Unit,
    onQuote: ((Entry, String) -> Unit)?,
    onPassage: (Part) -> Unit,
    offered: MenuEntry?,
) {
    val palette = LocalPalette.current
    // A link of the message opens as a link card's Open: the machine's own through a tunnel, a page
    // of the web in the user's browser, any other scheme not at all.
    val onLink: (String) -> Unit = { url ->
        // A link to a path the machine did not say is no file of the session's: a tap says so.
        if (url.startsWith("/") || url.startsWith("~/") || url.startsWith("file:")) {
            opening.file(FileLink(url, 0, "", false, refused = "$url is no file this agent showed"))
        } else {
            opening.open("message:$id", null, url, false)
        }
    }
    val quote = onQuote?.let { add -> { passage: String -> add(entry, passage) } }
    if (entry.kind != "user") {
        val actions = if (offered == null) Modifier else Modifier.semantics {
            customActions = listOf(CustomAccessibilityAction(offered.title) { offered.action(); true })
        }
        Markdown(entry.text, Modifier.fillMaxWidth().testTag("entry:$id").then(actions), onCopied, onLink, entry.files, opening.file, quote, offered)
        return
    }
    Column(Modifier.fillMaxWidth()) {
        Bubble(pictures, entry, id, onCopied, onLink, quote, onPassage)
        MessageWaits(entry.waits, id)
    }
}

/** Under a message of the user's refused at a usage limit, that it waits: it unfolds, and folds away once it goes. */
@Composable
private fun MessageWaits(said: String, id: String) {
    var shown by remember { mutableStateOf(said) }
    if (said.isNotEmpty()) shown = said
    AnimatedVisibility(
        visible = said.isNotEmpty(),
        enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
        exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
    ) {
        Box(Modifier.fillMaxWidth().padding(top = Space.Xs, end = Space.Xs), contentAlignment = Alignment.CenterEnd) {
            Label(shown, Modifier.testTag("message-waits:$id"), style = Type.Small, color = LocalPalette.current.faint)
        }
    }
}

/** The user's message in its bubble, the pictures sent with it above. */
@Composable
private fun Bubble(
    pictures: MessagePictures,
    entry: Entry,
    id: String,
    onCopied: () -> Unit,
    onLink: (String) -> Unit,
    quote: ((String) -> Unit)?,
    onPassage: (Part) -> Unit,
) {
    val palette = LocalPalette.current
    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(Space.Sm)) {
        // The pictures sent stand above the bubble of their message (#2462), which one sent alone has not.
        if (entry.images.isNotEmpty()) Thumbnails(pictures, entry, id)
        if (entry.text.isEmpty() && entry.images.isNotEmpty()) return@Column
        Box(Modifier.fillMaxWidth(0.85f), contentAlignment = Alignment.CenterEnd) {
            Column(
                Modifier
                    .background(palette.card2, Radius.Bubble)
                    .testTag("entry:$id")
                    .padding(horizontal = Space.Roomy, vertical = Space.Snug),
            ) {
                if (entry.parts.isNotEmpty()) {
                    Selectable(onCopied = onCopied, onQuote = quote) {
                        QuotedText(entry.parts, onPassage) { part -> PictureChip(pictures, entry, id, part) }
                    }
                } else if (entry.text.isNotEmpty()) {
                    Markdown(entry.text, onCopied = onCopied, onLink = onLink, onQuote = quote)
                }
            }
        }
    }
}

/** A chevron that turns a quarter as what it opens unfolds, over [Motion.PANEL]. */
@Composable
internal fun Chevron(open: Boolean, down: Boolean = false) {
    val palette = LocalPalette.current
    val turn by animateFloatAsState((if (open) 90f else 0f) + (if (down) 90f else 0f), Motion.spec(Motion.PANEL), label = "chevron")
    Glyph(Icons.Chevron, palette.faint, Modifier.rotate(turn), size = 13.dp)
}

/** The thoughts and tool calls between two messages: one line, until a tap unfolds them. */
@Composable
private fun StepsView(steps: List<Entry>, open: Boolean, onToggle: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val ink by animateColorAsState(if (source.collectIsPressedAsState().value) palette.text else palette.mute, Motion.spec(Motion.HOVER), label = "steps ink")
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier
                .fillMaxWidth()
                .clickable(role = Role.Button, indication = null, interactionSource = source, onClick = onToggle)
                .heightIn(min = Height.Target),
            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Glyph(if (steps.all { it.kind == "thought" }) Icons.Sparkles else Icons.File, ink, size = 13.dp)
            Label(if (steps.size == 1) "1 step" else "${steps.size} steps", style = Type.Label, color = ink, modifier = Modifier.weight(1f))
            Chevron(open)
        }
        AnimatedVisibility(
            visible = open,
            enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.PANEL)),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
        ) {
            Column(Modifier.padding(start = Space.Xl, top = Space.Hair, bottom = Space.Tight), verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
                steps.forEach { step ->
                    Label(step.text, style = Type.Small, color = palette.faint, modifier = Modifier.testTag("entry:${step.seq}"))
                }
            }
        }
    }
}

/**
 * Something Flottille sent the agent, drawn as the window draws it: what it is and its one line,
 * its body folded under it until a tap opens it. Never the user's bubble, never its markers.
 */
@Composable
private fun DeliveryView(entry: Entry, id: String, open: Boolean, onToggle: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val press = pressedFill(source)
    val foldable = entry.text.isNotBlank()
    val icon = when (entry.delivery) {
        "report" -> Icons.File
        "woken by" -> Icons.Bell
        "message", "started by", "brief", "bots" -> Icons.Message
        else -> Icons.Sparkles
    }
    val what = when (entry.delivery) {
        "report" -> "a helper's report"
        "woken by" -> "a subscription's news"
        "message" -> "a message from another session"
        "started by" -> "a session started for you"
        "brief" -> "its brief"
        "bots" -> "messages between bots"
        else -> entry.delivery
    }
    Column(Modifier.fillMaxWidth()) {
        // The line of the memory given says itself what it is.
        val memory = entry.given.isNotEmpty()
        if (!memory) Label("Delivery · $what", style = Type.Small, color = palette.faint, modifier = Modifier.padding(start = Space.Xs, bottom = Space.Xs))
        Column(
            Modifier
                .fillMaxWidth()
                .background(palette.card, RoundedCornerShape(Radius.Card))
                .border(BorderStroke(1.dp, palette.line), RoundedCornerShape(Radius.Card)),
        ) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .background(press, RoundedCornerShape(Radius.Card))
                    .testTag("delivery:$id")
                    .clickable(enabled = foldable, role = Role.Button, indication = null, interactionSource = source, onClick = onToggle)
                    .heightIn(min = Height.Target)
                    .padding(horizontal = Space.Md, vertical = Space.Snug),
                horizontalArrangement = Arrangement.spacedBy(Space.Sm),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Glyph(icon, palette.faint, size = 13.dp)
                if (!memory) Label(entry.delivery, style = Type.Label.copy(fontWeight = FontWeight.SemiBold), color = palette.mute)
                BasicText(
                    entry.summary.ifEmpty { entry.text.lineSequence().firstOrNull { it.isNotBlank() }.orEmpty() },
                    style = Type.Label.copy(color = palette.mute),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                if (foldable) Chevron(open)
            }
            AnimatedVisibility(
                visible = open,
                enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.PANEL)),
                exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
            ) {
                val body = Modifier.padding(start = 36.dp, end = Space.Md, bottom = Space.Snug).testTag("delivery-body:$id")
                if (memory) {
                    GivenList(entry.given, body)
                } else {
                    Label(entry.text, style = Type.Label, color = palette.mute, modifier = body)
                }
            }
        }
    }
}

/** The memory an agent was given, as the window lists it: each part's heading, its memories under it, their kind and date in grey. */
@Composable
private fun GivenList(lines: List<GivenLine>, modifier: Modifier = Modifier) {
    val palette = LocalPalette.current
    val style = Type.Label
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
        lines.forEach { line ->
            when (line.kind) {
                "part" -> Label(line.text, style = style.copy(fontWeight = FontWeight.SemiBold), color = palette.mute, modifier = Modifier.padding(top = Space.Xs))
                "more" -> Label(line.text, style = style, color = palette.faint, modifier = Modifier.padding(start = Space.Lg))
                else -> Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm)) {
                    Label("•", style = style, color = palette.faint)
                    val said = buildAnnotatedString {
                        append(line.text)
                        if (line.about.isNotEmpty()) withStyle(SpanStyle(color = palette.faint)) { append("  ${line.about}") }
                    }
                    BasicText(said, style = style.copy(color = palette.text))
                }
            }
        }
    }
}

/** A request the user answered here, folded to one line: what was asked, and what they said. */
@Composable
private fun RequestRecord(request: Request, allowed: Boolean) {
    val palette = LocalPalette.current
    val ink = if (allowed) palette.ok else palette.fail
    Row(
        Modifier
            .fillMaxWidth()
            .border(BorderStroke(1.dp, palette.line), RoundedCornerShape(Radius.Card))
            .testTag("request-record:${request.number}")
            .padding(horizontal = Space.Md, vertical = Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Glyph(if (allowed) Icons.Check else Icons.Close, ink, size = 13.dp)
        BasicText(
            "Request #${request.number} · ${request.call}",
            style = Type.Label.copy(color = palette.mute),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        Label(if (allowed) "Allowed" else "Denied", style = Type.Label.copy(fontWeight = FontWeight.Medium), color = ink)
    }
}
