package org.flottille.app

import android.graphics.BitmapFactory
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.Instant
import java.time.ZoneId
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.flottille.app.face.LocalInSight
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.Confirm
import org.flottille.app.ui.Entrance
import org.flottille.app.ui.FButton
import org.flottille.app.ui.FillColour
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Field
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Sheet
import org.flottille.app.ui.Space
import org.flottille.app.ui.SwitchRow
import org.flottille.app.ui.Tag
import org.flottille.app.ui.Type
import org.flottille.app.ui.Unfold
import org.flottille.core.Ask
import org.flottille.core.Blocked
import org.flottille.core.Child
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.FileLink
import org.flottille.core.GivenLine
import org.flottille.core.MachineState
import org.flottille.core.MessageTakenBack
import org.flottille.core.MessageWaiting
import org.flottille.core.OpenedTunnel
import org.flottille.core.Part
import org.flottille.core.Phone
import org.flottille.core.PhoneException
import org.flottille.core.PhoneView
import org.flottille.core.Picture
import org.flottille.core.Quote
import org.flottille.core.Reply
import org.flottille.core.Request

/** A session of a machine: the one entry point of its page, for the list and for a notification. */
data class SessionKey(val machine: String, val agent: String) {
    companion object {
        val Saver = androidx.compose.runtime.saveable.listSaver<SessionKey?, String>(
            save = { if (it == null) emptyList() else listOf(it.machine, it.agent) },
            restore = { if (it.size == 2) SessionKey(it[0], it[1]) else null },
        )
    }
}

/** How long a card says why an answer was refused before it folds away. */
private const val REFUSED_MILLIS = 2_500L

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

/**
 * The session page (`docs/design.md` §10, for a phone): the conversation live, its steps folded,
 * its pictures shown, what Flottille delivered folded to one line; it follows its end unless the
 * user scrolled up. The composer with pictures from the gallery, the camera or the share sheet;
 * the ask card and the requests, answered in place; the mode (one control, its choices in a
 * panel), Stop, the tree read only and a root's menu (its pin) in panels of the top bar. The
 * page follows its session only while it is on screen. What the device may do is the machine's to
 * say; hiding what a `viewer` cannot do is this page's half.
 */
@Composable
fun SessionPage(
    phone: Phone,
    view: PhoneView,
    key: SessionKey,
    zone: ZoneId,
    pictures: PictureSource,
    carried: List<Picture>,
    onCarried: () -> Unit,
    /** Says what failed, in red; [onDone] what went well, quietly. */
    onToast: (String) -> Unit,
    onDone: (String) -> Unit,
    onBack: () -> Unit,
    tunnels: TunnelHost = TunnelHost.None,
    now: () -> Long = { System.currentTimeMillis() },
    onOpenSession: (machine: String, agent: String) -> Unit = { _, _ -> },
    /**
     * Whether this page is the one shown, which follows its conversation. One leaving (another
     * page cross-fading in, or Back) is drawn from a still [view] and follows nothing.
     */
    follows: Boolean = true,
) {
    val palette = LocalPalette.current
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val uncut = LocalUncut.current
    // A bot's page is its conversation (`docs/bots.md`): its rail a sheet from its header, no mode or tree, and its own ⋯.
    val bot = view.bots.firstOrNull { it.machine == key.machine && it.bot == key.agent }
    val machine = view.machines.firstOrNull { it.name == key.machine }
    val online = machine?.state == MachineState.Online
    val page = view.conversation?.takeIf { it.machine == key.machine && it.agent == key.agent }
    // What the user sent the bot and its conversation does not show yet: it reads as being sent,
    // never as queued, and the bot's face listens meanwhile (#2118).
    val sending = remember(key) { mutableStateListOf<Sending>() }
    var sent by remember(key) { mutableStateOf(0) }
    // Each message of the user's the conversation shows is one of them, read: the others stay where
    // they are, in their order (#2439).
    val said = page?.entries.orEmpty().filter { it.kind == "user" }
    val read = remember(key) { mutableSetOf<Pair<Long, String>>() }
    LaunchedEffect(said.lastOrNull()?.seq, said.size, sending.size) {
        for (entry in said) {
            val shown = entry.seq to entry.text
            if (shown in read) continue
            val same = sending.indexOfFirst { it.shownAs(entry) && entry.seq > it.after }
            val at = if (same >= 0) same else sending.indexOfFirst { entry.seq > it.after }
            if (at >= 0) {
                read += shown
                sending.removeAt(at)
            }
        }
    }
    val readOnly = view.role == "viewer"
    // Why its machine cannot be written to now; what the user writes meanwhile waits for it.
    val off = when {
        online -> null
        view.hub.isEmpty() -> offlineSentence(key.machine, machine, zone)
        else -> "${key.machine} is not reachable"
    }
    val waits = view.messages.filter { it.machine == key.machine && it.agent == key.agent }
    // A message that waited for a bot, once it left, reads as one sent to it does.
    var waited by remember(key) { mutableStateOf(waits) }
    val back = remember(key) { mutableStateListOf<Long>() }
    val heard = remember(key) { longArrayOf(0) }
    LaunchedEffect(waits.map { it.id }) {
        for (left in waited) {
            if (bot == null || waits.any { it.id == left.id } || left.id in back || view.asides.any { it.id == left.id }) continue
            sending += Sending(sent++, left.parts.ifEmpty { listOf(Part(left.text)) }, heard[0])
        }
        waited = waits
    }
    LaunchedEffect(online, page?.entries?.lastOrNull()?.seq) { if (!online) heard[0] = page?.entries?.maxOfOrNull { it.seq } ?: heard[0] }
    // The day that begins while the page is open is read: what says when a usage limit resets says it again.
    val at = rememberNow(now, zone)
    val row = view.projects.firstNotNullOfOrNull { p -> p.sessions.firstOrNull { it.machine == key.machine && it.agent == key.agent } }
    // A root's menu, the user's: a child ends with its root, a viewer changes nothing.
    val menu = page != null && !readOnly && !page.child && row != null && bot == null
    // A bot's ⋯, the window's: what it opens changes the bot, which a viewer does not.
    val botMenu = bot != null && !readOnly

    // Followed while it is on screen, and again as the machine is linked; left, nothing is kept.
    LaunchedEffect(key, online, follows) {
        if (follows && (online || page == null)) {
            try {
                phone.follow(key.machine, key.agent)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (refused: PhoneException) {
                onToast(refused.why)
            }
        }
    }
    // Left (or no longer the one shown), nothing of it is followed: let go before the next page
    // follows, never after.
    DisposableEffect(key, follows) { onDispose { if (follows) phone.unfollow() } }

    val attached = remember(key) { mutableStateListOf<Attachment>().apply { addAll(carried.map(::Attachment)) } }
    // The passages quoted into the composer, in the order they were added; one removed folds away first.
    val quotes = remember(key) { mutableStateListOf<Quoting>() }
    var quoted by remember(key) { mutableStateOf(0L) }
    val taking = remember(key) { mutableStateListOf<Long>() }
    fun takeBack(message: Long, edit: Boolean) {
        taking += message
        // Left meanwhile, the page takes it as it opens again; the app gone, all its words are in the draft.
        sends.launch {
            try {
                back += message
                val taken = phone.takeMessageBack(message)
                if (edit) {
                    val drafts = Drafts(context)
                    val draft = Drafts.message(key)
                    val (words, quoted) = typedOf(taken)
                    val typed = drafts[draft]
                    fun over(words: String) = listOf(words, typed).filter { it.isNotBlank() }.joinToString("\n")
                    returned[key] = Returned(words, over(words), quoted, taken.pictures)
                    drafts[draft] = over(taken.whole)
                }
                taken.said?.let(onDone)
            } catch (refused: PhoneException) {
                back -= message
                onToast(refused.why)
            } finally {
                taking -= message
            }
        }
    }
    // The words of the composer are kept (`Drafts`); the pictures and the files are not, and a quote is
    // text there.
    Holding(Until.Written) { attached.isNotEmpty() || quotes.any { !it.removed } }
    val composing = page != null && !readOnly && !page.child && !page.ended
    LaunchedEffect(key) { if (carried.isNotEmpty()) onCarried() }

    // What the machine refused of an answer stays on its card until it folds.
    val refusedRequests = remember(key) { mutableStateMapOf<Long, Pair<Request, String>>() }
    val refusedAsks = remember(key) { mutableStateMapOf<Long, Pair<Ask, String>>() }
    val folded = remember(key) { mutableStateListOf<String>() }
    val answering = remember(key) { mutableStateListOf<String>() }

    val treeIds = page?.children?.map { it.agent }.orEmpty() + key.agent
    val requests = (view.requests.filter { it.machine == key.machine && it.agent in treeIds } +
        refusedRequests.values.map { it.first }.filter { r -> view.requests.none { it.number == r.number && it.machine == r.machine } })
        .filter { "request:${it.number}" !in folded }
        .sortedBy { it.number }
    val asks = (view.asks.filter { it.machine == key.machine && it.agent in treeIds } +
        refusedAsks.values.map { it.first }.filter { a -> view.asks.none { it.asked == a.asked && it.machine == a.machine } })
        .filter { "ask:${it.asked}" !in folded }
        .sortedBy { it.asked }
    val docked = rememberLazyListState()

    // Full lets the agents act without asking: on the phone one tap is not enough to give it, so
    // the one confirmation dialog asks first (Ask and Auto are one tap).
    var askingFull by remember(key) { mutableStateOf(false) }
    var choosingMode by remember(key) { mutableStateOf(false) }
    var treeOpen by remember(key) { mutableStateOf(false) }
    var menuOpen by remember(key) { mutableStateOf(false) }
    var botMenuOpen by remember(key) { mutableStateOf(false) }
    var railOpen by remember(key) { mutableStateOf(false) }
    fun setMode(mode: String) {
        scope.launch {
            try {
                phone.setMode(key.machine, key.agent, mode)
            } catch (refused: PhoneException) {
                onToast(refused.why)
            }
        }
    }

    // Said once it is done on its machine, whose event moves the switch and the row's pin.
    fun pin(pinned: Boolean) {
        scope.launch {
            try {
                phone.pin(key.machine, key.agent, pinned)
                onDone(if (pinned) PINNED else UNPINNED)
            } catch (refused: PhoneException) {
                onToast(refused.why)
            }
        }
    }

    // A run's page in the app, or handed to the user's browser: through a tunnel when the address is
    // the machine's own, as it is when it is a page of the web.
    var browsing by remember(key) { mutableStateOf<OpenedTunnel?>(null) }
    var shownBrowsing by remember { mutableStateOf(browsing) }
    if (browsing != null) shownBrowsing = browsing
    // The in-app browser's tunnel lives with its panel: it closes with it, however the panel goes
    // (Close, Back, or the page itself leaving). Another app of the phone can reach a tunnel's
    // listener, so none stays open for a page nobody looks at.
    DisposableEffect(browsing?.tunnel?.tunnel) {
        val tunnel = browsing?.tunnel?.tunnel
        onDispose {
            if (tunnel != null) {
                try {
                    phone.closeTunnel(tunnel)
                } catch (gone: PhoneException) {
                    // Ended already: the view says why.
                }
            }
        }
    }
    val messagePictures = rememberMessagePictures(phone, key, online, onToast)
    val busy = remember(key) { mutableStateListOf<String>() }
    val opening = Opening(
        readOnly = readOnly,
        busy = busy.toSet(),
        isLocal = phone::isLocal,
        open = { slot, run, url, inBrowser ->
            if (!phone.isLocal(url)) {
                tunnels.browse(url)
            } else {
                busy += slot
                scope.launch {
                    try {
                        val opened = phone.openAddress(key.machine, run, url, inBrowser)
                        if (inBrowser) tunnels.keepForBrowser(opened) else browsing = opened
                    } catch (cancelled: CancellationException) {
                        throw cancelled
                    } catch (refused: PhoneException) {
                        onToast("Not opened: ${refused.why}")
                    } finally {
                        busy -= slot
                    }
                }
            }
        },
        close = { tunnel ->
            try {
                phone.closeTunnel(tunnel)
            } catch (refused: PhoneException) {
                onToast(refused.why)
            }
        },
        // A path of a message: its machine sends a copy into the app's cache, which the phone's own
        // handler is given. A folder is not copied.
        file = file@{ link ->
            if (link.refused.isNotEmpty()) {
                onToast("Not opened: ${link.refused}")
                return@file
            }
            val of = link.machine.ifEmpty { key.machine }
            if (link.program) {
                onToast("Not opened: ${link.src} is a program of $of, which a tap never runs")
                return@file
            }
            if (link.folder) {
                onToast("Not opened: ${link.src} is a folder of $of, and only a file is copied here")
                return@file
            }
            val slot = "file:${link.shown}"
            if (slot in busy) return@file
            busy += slot
            scope.launch {
                try {
                    val copy = copyOf(context, link)
                    if (!copy.exists()) phone.file(key.machine, key.agent, link.shown, copy.path)
                    if (!openCopy(context, copy)) onToast("Not opened: no app of this phone opens ${link.name}")
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (refused: PhoneException) {
                    onToast("Not opened: ${refused.why}")
                } finally {
                    busy -= slot
                }
            }
        },
    )

    // What the user answered here: once the core drops the request, its card folds into one line.
    val answered = remember(key) { mutableStateMapOf<Long, Pair<Request, Boolean>>() }
    val records = answered.values.filter { (r, _) -> requests.none { it.number == r.number } }.sortedBy { it.first.number }
    // The removal whose confirmation is open, as its card was when it was tapped.
    var removing by remember(key) { mutableStateOf<Request?>(null) }
    fun answerRequest(request: Request, allow: Boolean) {
        answering += "request:${request.number}"
        scope.launch {
            try {
                uncut.going(Until.Answered) { phone.answerRequest(request, allow) }
                answered[request.number] = request to allow
            } catch (refused: PhoneException) {
                if (refused.gone) {
                    // Decided already or gone: said on its card, which then folds.
                    refusedRequests[request.number] = request to refused.why
                    delay(REFUSED_MILLIS)
                    folded += "request:${request.number}"
                    refusedRequests.remove(request.number)
                } else {
                    // A link that ended, a time out: the request still waits, so does its card, and
                    // the user can answer again.
                    onToast(refused.why)
                }
            } finally {
                answering -= "request:${request.number}"
            }
        }
    }
    val requestCard: @Composable (Request, Modifier) -> Unit = { request, modifier ->
        RequestCard(
            request = request,
            readOnly = readOnly,
            answering = "request:${request.number}" in answering,
            refusal = refusedRequests[request.number]?.second,
            whole = { phone.wholeRequest(request.machine, request.number, request.words) },
            onRemove = { removing = request },
            onAnswer = { allow -> answerRequest(request, allow) },
            modifier = modifier,
        )
    }

    // The document over the page, drawn from what it was open on while it leaves.
    var reading by rememberSaveable(key, stateSaver = Reading.Kept) { mutableStateOf<Reading?>(null) }
    var shownReading by remember(key) { mutableStateOf(reading) }
    if (reading != null) shownReading = reading
    val documentOpen = animateFloatAsState(if (reading != null) 1f else 0f, Motion.spec(Motion.PANEL), label = "document over the page")
    val underDocument = covered(reading != null)

    // What was typed in a document removed since goes nowhere: it is said, its page never opened.
    LaunchedEffect(key, page?.documents, page?.documentsRead) {
        if (follows && page?.documentsRead == true) {
            val drafts = Drafts(context)
            val there = page.documents.map { it.id }
            drafts.typed().filter { it.machine == key.machine && it.agent == key.agent && it.document !in there && it.document != reading?.document }.forEach { setAside(phone, drafts, it, REMOVED) }
        }
    }

    // A page of the bot's settings is over this one, whole.
    var underSettings by remember(key) { mutableStateOf(false) }

    Box(Modifier.fillMaxSize()) {
        // Under a document it goes back a little, and says nothing to a screen reader.
        Column(
            Modifier
                .fillMaxSize()
                .graphicsLayer {
                    translationX = -24.dp.toPx() * documentOpen.value
                    alpha = 1f - 0.6f * documentOpen.value
                }
                .then(if (underDocument) Modifier.clearAndSetSemantics {} else Modifier)
                .background(palette.bg)
                .testTag("page"),
        ) {
            val project = view.projects.firstOrNull { p -> p.sessions.any { it.machine == key.machine && it.agent == key.agent } }?.name
            // The tree's icon has its amber dot while an agent under the session waits for the user.
            val childIds = page?.children?.map { it.agent }.orEmpty().toSet()
            val waitingBelow = view.requests.any { it.machine == key.machine && it.agent in childIds } ||
                view.asks.any { it.machine == key.machine && it.agent in childIds }
            Header(
                phone = phone,
                bot = bot,
                // The machine a bot runs on, marked after its name as on its row (#2101).
                botMachine = bot?.let {
                    val on = machine?.let { known -> stateLine(known, zone).lowercase() } ?: "not known"
                    Triple(view.members.firstOrNull { member -> member.name == it.machine }, badgeOf(machine?.state), "${it.machine}, $on")
                },
                listening = sending.isNotEmpty(),
                inSight = !covered(browsing != null || underSettings || reading != null),
                page = page,
                // Named as the window's header names it (#1661): what it is about, never its key.
                title = bot?.name ?: row?.headerLine(view.leads(row)) ?: page?.title.orEmpty(),
                key = key,
                project = project,
                readOnly = readOnly,
                onBack = onBack,
                // A child's page, a viewer's and an ended session's change no mode; one opened while its machine
                // is off knows none.
                mode = if (page != null && bot == null && !readOnly && !page.child && !page.ended) page.mode.ifEmpty { null } else null,
                onMode = { choosingMode = true },
                waitingBelow = waitingBelow,
                onTree = if (page != null && bot == null) ({ treeOpen = true }) else null,
                // A bot's rail, the window's, is a sheet here (#2124).
                onRail = if (page != null && bot != null) ({ railOpen = true }) else null,
                railTasks = page?.tasks.orEmpty().count { it.open },
                railAgents = runningAgents(page?.children.orEmpty(), key.agent).size,
                onMenu = when {
                    menu -> ({ menuOpen = true })
                    botMenu -> ({ botMenuOpen = true })
                    else -> null
                },
            )
            // Whom it waits on, since when; it needs nothing of the user (`docs/design.md` §10).
            WaitLine(row?.blocked, zone, now())
            if (page != null) RunsSection(page.runs, view.tunnels.filter { it.machine == key.machine }, opening)
            Box(Modifier.weight(1f).fillMaxWidth()) {
                if (page == null) {
                    Label(
                        off ?: "Loading the conversation…",
                        color = palette.mute,
                        modifier = Modifier.padding(Space.Lg),
                    )
                } else {
                    // A passage of a message is quoted only where there is a composer to answer it in.
                    val onQuote: ((Entry, String) -> Unit)? = if (!composing) null else { entry, passage ->
                        if (passage.isNotBlank()) quotes += Quoting(quoted++, passage.trim(), key.agent, entry.seq)
                    }
                    ConversationList(phone, key, page, messagePictures, bot?.showWork == true, zone, at, opening, requests, records, requestCard, onCopied = { onDone(COPIED) }, onQuote = onQuote, onQuotedGone = { onToast(QUOTED_GONE) }, onOpenSession = onOpenSession, onDocument = { reading = it }, onOlder = {
                        try {
                            phone.older(key.machine, key.agent)
                        } catch (refused: PhoneException) {
                            onToast(refused.why)
                        }
                    })
                    // Opened while its machine is off, there is nothing of it to read here.
                    var why by remember(key) { mutableStateOf(off.orEmpty()) }
                    if (off != null) why = off
                    androidx.compose.animation.AnimatedVisibility(
                        visible = off != null && page.entries.isEmpty(),
                        enter = fadeIn(Motion.spec(Motion.ENTER)),
                        exit = fadeOut(Motion.spec(Motion.HOVER)),
                    ) {
                        Label("$why: its messages are read once it is back.", Modifier.padding(Space.Lg).testTag("page-off"), color = palette.mute)
                    }
                }
            }
            // The asks wait docked above the composer, never scrolled away with the conversation: each
            // unfolds in, and folds away once answered. A request is in the conversation, where it was asked.
            LazyColumn(Modifier.fillMaxWidth().heightIn(max = 360.dp).padding(horizontal = Space.Lg), state = docked) {
                items(asks, key = { "ask:${it.asked}" }) { ask ->
                    AskCard(
                        ask = ask,
                        readOnly = readOnly,
                        answering = "ask:${ask.asked}" in answering,
                        refusal = refusedAsks[ask.asked]?.second,
                        onAnswer = { replies ->
                            answering += "ask:${ask.asked}"
                            scope.launch {
                                try {
                                    uncut.going(Until.Answered) { phone.answerAsk(ask.machine, ask.agent, ask.asked, replies) }
                                    Drafts(context).answered(ask)
                                    // A bot's card answered is a message to it (#2439).
                                    if (bot != null && ask.agent == key.agent) {
                                        sending += Sending(sent++, answersSaid(replies), page?.entries?.maxOfOrNull { it.seq } ?: 0L)
                                    }
                                } catch (refused: PhoneException) {
                                    if (refused.gone) {
                                        // Answered already or gone: said on its card, which then folds.
                                        refusedAsks[ask.asked] = ask to refused.why
                                        delay(REFUSED_MILLIS)
                                        folded += "ask:${ask.asked}"
                                        refusedAsks.remove(ask.asked)
                                    } else {
                                        // A link that ended, a time out: the question still waits, so
                                        // does its card, and the user can answer again.
                                        onToast(refused.why)
                                    }
                                } finally {
                                    answering -= "ask:${ask.asked}"
                                }
                            }
                        },
                        modifier = Modifier.animateItem(
                            fadeInSpec = Motion.spec(Motion.ENTER),
                            placementSpec = Motion.spec(Motion.PANEL),
                            fadeOutSpec = Motion.spec(Motion.HOVER),
                        ),
                    )
                }
            }

            SendingMessages(
                phone,
                sending,
                waits,
                said = page?.waits ?: SENDING,
                off = off,
                taking = taking,
                onTakeBack = if (readOnly) null else ::takeBack,
            )
            LimitBar(phone, key, page?.limit, bot?.name.orEmpty(), readOnly, if (online) null else offlineSentence(key.machine, machine, zone), at, zone, onToast)
            when {
                page == null || readOnly || page.child -> Unit
                page.ended -> Row(
                    Modifier.fillMaxWidth().background(palette.side).padding(horizontal = Space.Lg, vertical = Space.Md),
                ) {
                    Label("This session has ended.", style = Type.Label, color = palette.mute)
                }
                else -> Composer(
                    phone = phone,
                    page = page,
                    key = key,
                    attached = attached,
                    quotes = quotes,
                    pictures = pictures,
                    offline = if (online) null else offlineSentence(key.machine, machine, zone),
                    onToast = onToast,
                    waiting = requests.size + asks.size,
                    toBot = bot != null,
                    placeholder = if (bot != null) "Write to ${bot.name}…" else "Write to the agent",
                    // The asks whose card is in sight as the message is sent, which it answers (#2219).
                    onReturned = { quoting ->
                        quoting.forEach { (quote, answer) -> quotes += Quoting(quoted++, quote.text, quote.agent, quote.seq).apply { this.answer = answer } }
                    },
                    inSight = {
                        val drawn = docked.layoutInfo.visibleItemsInfo.map { it.key }
                        asks.map { it.asked }.filter { "ask:$it" in drawn }
                    },
                    onSent = { parts -> sending += Sending(sent++, parts, page.entries.maxOfOrNull { it.seq } ?: 0L) },
                )
            }
        }
        Sheet(visible = treeOpen, title = "Agents of this session", aside = "Read only", tag = "tree", onClose = { treeOpen = false }) {
            val waiting = (view.requests.filter { it.machine == key.machine }.map { it.agent } +
                view.asks.filter { it.machine == key.machine }.map { it.agent }).toSet()
            TreeRows(page?.title.orEmpty().ifEmpty { "This session" }, key.agent, page?.working == true, page?.children.orEmpty(), waiting) {
                val documents = page?.documents.orEmpty()
                if (documents.isNotEmpty()) {
                    Column(Modifier.padding(horizontal = Space.Lg, vertical = Space.Sm)) {
                        Label("DOCUMENTS ${documents.size}", Modifier.padding(Space.Sm), style = Type.Small.copy(fontWeight = FontWeight.Medium), color = palette.mute)
                        DocumentLines(documents, now, none = null) {
                            treeOpen = false
                            reading = Reading(it)
                        }
                    }
                }
            }
        }
        val listening = rememberListening(phone, key, page, bot?.name.orEmpty(), readOnly, zone, now, onToast, onDone)
        Sheet(visible = railOpen && bot != null, title = "Tasks and agents", tag = "bot-rail-sheet", onClose = { railOpen = false }) {
            BotRail(
                page?.tasks.orEmpty(),
                page?.children.orEmpty(),
                key.agent,
                listening,
                onOpen = { machine, agent ->
                    railOpen = false
                    onOpenSession(machine, agent)
                },
                onLink = { url -> opening.open("rail:$url", null, url, true) },
                onFile = opening.file,
                documents = page?.documents.orEmpty(),
                documentsRead = page?.documentsRead == true,
                onDocument = {
                    railOpen = false
                    reading = Reading(it)
                },
            )
        }
        ListenRemoval(listening)
        Sheet(visible = menuOpen && menu, title = "Session actions", tag = "session-menu", onClose = { menuOpen = false }) {
            SwitchRow(PIN_ENTRY, on = row?.pinned == true, onChange = { pin(it) }, tag = "pin")
        }
        // Drawn with the bot as it was last listed: removed, it leaves the view before its removal
        // is answered, and what the menu does next (the toast, Back) must not go with it.
        var menuBot by remember(key) { mutableStateOf(bot) }
        if (bot != null) menuBot = bot
        val shownBot = menuBot
        if (shownBot != null && !readOnly) {
            BotMenus(
                phone = phone,
                view = view,
                bot = shownBot,
                open = botMenuOpen,
                onClose = { botMenuOpen = false },
                onToast = onToast,
                onDone = onDone,
                onPage = { underSettings = it },
                // Its page gives way, as the window's does.
                onRemoved = onBack,
            )
        }
        Sheet(visible = choosingMode, title = "Mode", tag = "modes", onClose = { choosingMode = false }) {
            ModeChoices(page?.mode.orEmpty()) { mode ->
                choosingMode = false
                // Full lets the agents act without asking: it is confirmed first, Ask and Auto are one tap.
                when {
                    mode == page?.mode -> Unit
                    mode == "full" -> askingFull = true
                    else -> setMode(mode)
                }
            }
        }
        RemovalConfirm(
            asked = removing,
            now = removing?.let { asked -> view.requests.find { it.machine == asked.machine && it.number == asked.number } },
            whole = { phone.wholeRequest(it.machine, it.number, it.words) },
            onAsk = { removing = it },
            onConfirm = { answerRequest(it, true) },
        )
        Confirm(
            visible = askingFull,
            title = "Switch to Full mode?",
            body = "In Full the agents of this session run commands and change files without asking you, until you switch back to Ask or Auto.",
            confirm = "Switch to Full",
            onConfirm = {
                askingFull = false
                setMode("full")
            },
            onCancel = { askingFull = false },
        )
        AnimatedVisibility(
            visible = reading != null,
            enter = slideInHorizontally(Motion.spec(Motion.PANEL)) { it },
            exit = slideOutHorizontally(Motion.spec(Motion.PANEL)) { it },
        ) {
            shownReading?.let { shown ->
                DocumentPage(
                    phone = phone,
                    machine = key.machine,
                    reading = shown,
                    listed = page?.documents?.firstOrNull { it.id == shown.document },
                    open = reading != null,
                    online = online,
                    readOnly = readOnly,
                    zone = zone,
                    now = now,
                    whom = bot?.name ?: "the agent",
                    agent = key.agent,
                    onLook = { look -> if (reading != null) reading = Reading(shown.document, look) },
                    onQuote = if (!composing) null else ({ passage ->
                        if (passage.isNotBlank()) quotes += Quoting(quoted++, passage, "", 0)
                    }),
                    onLink = { url -> opening.follow("document:$url", url) },
                    // The phone cut from its hub knows nothing of the machine.
                    unreachable = if (view.hub.isEmpty()) offlineSentence(key.machine, machine, zone) else "${key.machine} is not reachable",
                    onToast = onToast,
                    onDone = onDone,
                    onClose = { reading = null },
                )
            }
        }
        AnimatedVisibility(
            visible = browsing != null,
            enter = slideInVertically(Motion.spec(Motion.PANEL)) { it / 8 } + fadeIn(Motion.spec(Motion.PANEL)),
            exit = slideOutVertically(Motion.spec(Motion.PANEL)) { it / 8 } + fadeOut(Motion.spec(Motion.PANEL)),
        ) {
            shownBrowsing?.let { opened ->
                TunnelBrowser(
                    opened = opened,
                    ended = view.tunnelsEnded.lastOrNull { it.tunnel == opened.tunnel.tunnel }?.reason,
                    onOutside = tunnels::browse,
                    onClose = { browsing = null },
                )
            }
        }
    }
}

/**
 * What a session blocked by someone else waits on, under the top bar: who, what for, since when, and
 * that it comes back by itself. It unfolds and fades in, folds away and fades out; its words fade
 * as they change.
 */
@Composable
private fun WaitLine(blocked: Blocked?, zone: ZoneId, now: Long) {
    val palette = LocalPalette.current
    var shown by remember { mutableStateOf(blocked) }
    if (blocked != null) shown = blocked
    AnimatedVisibility(
        visible = blocked != null,
        modifier = Modifier.testTag("blocked-fold"),
        enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
        exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
    ) {
        val wait = shown ?: return@AnimatedVisibility
        Row(
            Modifier
                .fillMaxWidth()
                .testTag("blocked")
                .semantics(mergeDescendants = true) {}
                .padding(horizontal = Space.Lg, vertical = Space.Sm),
            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Person(palette.away, Modifier.size(16.dp))
            Crossfade(wait.waitLine(now, zone) to wait.comesBack(), Modifier.weight(1f), animationSpec = Motion.spec(Motion.HOVER), label = "wait words") { (line, back) ->
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    BasicText(line, Modifier.testTag("blocked-words"), style = Type.Label.copy(color = palette.away, fontWeight = FontWeight.Medium))
                    Label(back, style = Type.Small, color = palette.faint)
                }
            }
        }
    }
}

/** The switch of a session's menu that pins it (`agent.pin`), in the window's words. */
const val PIN_ENTRY = "Stays open: never closed for inactivity"

/** What a pinned row's pin says, and the toast once a session is pinned. */
const val PINNED = "Stays open: never closed for inactivity"

/** The toast once a session is unpinned. */
const val UNPINNED = "May close for inactivity again"

/** Why nothing can be sent to a machine that is not linked, and since when. */
internal fun offlineSentence(name: String, machine: org.flottille.core.Machine?, zone: ZoneId): String =
    when (machine?.state) {
        MachineState.NeedsUpdate -> "$name needs an update"
        MachineState.Offline -> "$name is offline since ${timeOfDay(machine.since, zone)}"
        else -> "$name is not reachable"
    }

/** The fill of a row or a line that is pressed: it fades over [Motion.HOVER], and back. */
@Composable
internal fun pressedFill(source: MutableInteractionSource): androidx.compose.ui.graphics.Color {
    val palette = LocalPalette.current
    val pressed by source.collectIsPressedAsState()
    val fill by animateColorAsState(if (pressed) palette.hover else palette.hover.copy(alpha = 0f), Motion.spec(Motion.HOVER), label = "pressed fill")
    return fill
}

/**
 * The top bar: Back, the session and where it runs, the mode's chip when the user may change it,
 * the tree's icon, its amber dot while an agent under the session waits for the user, and the
 * session's menu when it has one.
 */
@Composable
private fun Header(
    phone: Phone,
    bot: org.flottille.core.Bot?,
    botMachine: Triple<org.flottille.core.Member?, Badge, String>?,
    listening: Boolean,
    inSight: Boolean,
    page: Conversation?,
    title: String,
    key: SessionKey,
    project: String?,
    readOnly: Boolean,
    onBack: () -> Unit,
    mode: String?,
    onMode: () -> Unit,
    waitingBelow: Boolean,
    onTree: (() -> Unit)?,
    onMenu: (() -> Unit)?,
    onRail: (() -> Unit)? = null,
    railTasks: Int = 0,
    railAgents: Int = 0,
) {
    val palette = LocalPalette.current
    Row(
        Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(start = Space.Xs, end = Space.Xs).testTag("top-bar"),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(Icons.Back, "Back", onBack, modifier = Modifier.testTag("page-back"))
        // A frame of its face draws the face again and nothing else of the page.
        if (bot != null) {
            CompositionLocalProvider(LocalInSight provides (LocalInSight.current && inSight)) {
                BotAvatar(phone, bot, size = 30.dp, modifier = Modifier.padding(start = Space.Xs), listening = listening)
            }
        }
        Column(Modifier.weight(1f).padding(start = Space.Xs)) {
            // What it is about changes: the words fade to the new ones, as its row's do.
            Crossfade(title.ifEmpty { "Session" }, animationSpec = Motion.spec(Motion.HOVER), label = "header words") {
                BasicText(
                    it,
                    Modifier.testTag("page-title"),
                    style = Type.Body.copy(fontSize = 16.5.sp, fontWeight = FontWeight.SemiBold, color = palette.text),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            // A bot's state is its face's or its row's to say (#2112); its machine being off is its
            // machine mark's badge (#2101), whose description keeps the words.
            if (bot == null) {
                BasicText(
                    listOfNotNull(key.machine, project).joinToString(" · "),
                    style = Type.Small.copy(color = palette.faint),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (botMachine != null) {
            val (member, badge, said) = botMachine
            MachineMark(member, badge, Modifier.padding(horizontal = Space.Xs).testTag("bot-page-machine"), size = 22.dp, said = said)
        }
        if (readOnly) Tag("View only")
        AnimatedVisibility(
            visible = mode != null,
            enter = fadeIn(Motion.spec(Motion.ENTER)) + scaleIn(Motion.spec(Motion.ENTER), initialScale = 0.8f),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + scaleOut(Motion.spec(Motion.HOVER), targetScale = 0.8f),
        ) {
            var shown by remember { mutableStateOf(mode.orEmpty()) }
            if (mode != null) shown = mode
            ModeChip(shown, onMode, Modifier.padding(horizontal = 2.dp))
        }
        AnimatedVisibility(
            visible = onTree != null,
            enter = fadeIn(Motion.spec(Motion.ENTER)) + scaleIn(Motion.spec(Motion.ENTER), initialScale = 0.8f),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + scaleOut(Motion.spec(Motion.HOVER), targetScale = 0.8f),
        ) {
            Box {
                IconButton(Icons.Tree, "Agents", { onTree?.invoke() }, modifier = Modifier.testTag("open-tree"))
                val dot by animateFloatAsState(if (waitingBelow) 1f else 0f, Motion.spec(Motion.ENTER), label = "tree dot")
                Box(
                    Modifier
                        .align(Alignment.TopEnd)
                        .padding(top = 10.dp, end = 10.dp)
                        .size(7.dp)
                        .alpha(dot)
                        .background(palette.wait, CircleShape),
                )
            }
        }
        AnimatedVisibility(
            visible = onRail != null,
            enter = fadeIn(Motion.spec(Motion.ENTER)) + scaleIn(Motion.spec(Motion.ENTER), initialScale = 0.8f),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + scaleOut(Motion.spec(Motion.HOVER), targetScale = 0.8f),
        ) {
            // Its counts beside its icon, as the window's toggle says them while the rail is closed.
            val source = remember { MutableInteractionSource() }
            Row(
                Modifier
                    .heightIn(min = 40.dp)
                    .background(pressedFill(source), RoundedCornerShape(8.dp))
                    .testTag("open-rail")
                    .semantics(mergeDescendants = true) { contentDescription = "Show the rail: ${railCounts(railTasks, railAgents)}" }
                    .clickable(interactionSource = source, indication = null, role = Role.Button) { onRail?.invoke() }
                    .padding(horizontal = Space.Sm),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                // The prototype's: how many tasks, then the spinner and how many agents while some run.
                Glyph(Icons.Panel, palette.mute, size = 18.dp)
                Crossfade(railTasks, animationSpec = Motion.spec(Motion.HOVER), label = "rail tasks") {
                    Label("$it", Modifier.testTag("open-rail-tasks"), style = Type.Small, color = palette.mute)
                }
                AnimatedVisibility(
                    visible = railAgents > 0,
                    enter = fadeIn(Motion.spec(Motion.ENTER)) + expandHorizontally(Motion.spec(Motion.ENTER)),
                    exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkHorizontally(Motion.spec(Motion.PANEL)),
                ) {
                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                        Spinner()
                        Crossfade(railAgents, animationSpec = Motion.spec(Motion.HOVER), label = "rail agents") {
                            Label("$it", Modifier.testTag("open-rail-agents"), style = Type.Small, color = palette.mute)
                        }
                    }
                }
            }
        }
        AnimatedVisibility(
            visible = onMenu != null,
            enter = fadeIn(Motion.spec(Motion.ENTER)) + scaleIn(Motion.spec(Motion.ENTER), initialScale = 0.8f),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + scaleOut(Motion.spec(Motion.HOVER), targetScale = 0.8f),
        ) {
            if (bot != null) {
                IconButton(Icons.More, "Bot actions", { onMenu?.invoke() }, modifier = Modifier.testTag("open-bot-menu"))
            } else {
                IconButton(Icons.More, "Session actions", { onMenu?.invoke() }, modifier = Modifier.testTag("open-session-menu"))
            }
        }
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
private fun ConversationList(
    phone: Phone,
    key: SessionKey,
    page: Conversation,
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
    onDocument: (Reading) -> Unit,
    onOlder: suspend () -> Unit,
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
                val shine = palette.acc
                val lights = Modifier.drawBehind { if (light > 0f) drawRoundRect(shine.copy(alpha = 0.14f * light), cornerRadius = CornerRadius(8.dp.toPx())) }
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
                                    "dropped" -> DroppedLine(line.entry)
                                    "document" -> line.entry.document?.let { HandedCard(it, onDocument) }
                                    "limit" -> line.entry.limit?.let { LimitLine(phone.limitSaid(it, now, zone, twelve), line.entry.seq) }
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
                    .background(fill, RoundedCornerShape(18.dp))
                    .testTag("new-messages")
                    .clickable(interactionSource = source, indication = null, role = Role.Button) {
                        seen = last
                        scope.launch { state.animateScrollToItem((state.layoutInfo.totalItemsCount - 1).coerceAtLeast(0)) }
                    }
                    .padding(horizontal = Space.Md, vertical = Space.Sm),
                horizontalArrangement = Arrangement.spacedBy(Space.Xs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Glyph(Icons.Down, palette.bg, size = 14.dp)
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
        Label(it, Modifier.testTag("told-at:$id"), style = Type.Small.copy(fontFamily = FontFamily.Monospace), color = LocalPalette.current.faint)
    }
}

/** A wait at a usage limit, between two hairlines: once for the wait, and how it was over. */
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
        opening.follow("message:$id", url)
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
                    .background(palette.card2, RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp, bottomEnd = 4.dp, bottomStart = 16.dp))
                    .testTag("entry:$id")
                    .padding(horizontal = Space.Md, vertical = 9.dp),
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

/** A chevron that turns a quarter as what it opens unfolds, over [Motion.PANEL]. */
@Composable
private fun Chevron(open: Boolean, down: Boolean = false) {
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
                .padding(vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Glyph(if (steps.all { it.kind == "thought" }) Icons.Spark else Icons.File, ink, size = 13.dp)
            Label(if (steps.size == 1) "1 step" else "${steps.size} steps", style = Type.Label, color = ink, modifier = Modifier.weight(1f))
            Chevron(open)
        }
        AnimatedVisibility(
            visible = open,
            enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.PANEL)),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
        ) {
            Column(Modifier.padding(start = Space.Xl, top = 2.dp, bottom = 6.dp), verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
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
        "report" -> Icons.Report
        "woken by" -> Icons.Bell
        "message", "started by", "brief", "bots" -> Icons.Tree
        else -> Icons.Spark
    }
    val what = when (entry.delivery) {
        "report" -> "a child's report"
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
                .background(palette.card, RoundedCornerShape(12.dp))
                .border(BorderStroke(1.dp, palette.line), RoundedCornerShape(12.dp)),
        ) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .background(press, RoundedCornerShape(12.dp))
                    .testTag("delivery:$id")
                    .clickable(enabled = foldable, role = Role.Button, indication = null, interactionSource = source, onClick = onToggle)
                    .padding(horizontal = Space.Md, vertical = 9.dp),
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
                val body = Modifier.padding(start = 36.dp, end = Space.Md, bottom = 10.dp).testTag("delivery-body:$id")
                if (memory) {
                    GivenList(entry.given, body)
                } else {
                    Label(entry.text, style = Type.Label.copy(lineHeight = 19.sp), color = palette.mute, modifier = body)
                }
            }
        }
    }
}

/** The memory an agent was given, as the window lists it: each part's heading, its memories under it, their kind and date in grey. */
@Composable
private fun GivenList(lines: List<GivenLine>, modifier: Modifier = Modifier) {
    val palette = LocalPalette.current
    val style = Type.Label.copy(lineHeight = 19.sp)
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
            .border(BorderStroke(1.dp, palette.line), RoundedCornerShape(14.dp))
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

/** The mark of an agent of the tree: amber while it waits for the user, a hollow ring once ended, else running. */
@Composable
private fun TreeMark(waits: Boolean, ended: Boolean) {
    val palette = LocalPalette.current
    val colour by animateColorAsState(
        when {
            waits -> palette.wait
            ended -> palette.faint
            else -> palette.run
        },
        Motion.spec(Motion.PANEL),
        label = "tree mark",
    )
    Box(Modifier.size(18.dp), contentAlignment = Alignment.Center) {
        Box(
            Modifier
                .size(9.dp)
                .border(BorderStroke(1.5.dp, colour), CircleShape)
                .background(if (ended) colour.copy(alpha = 0f) else colour, CircleShape),
        )
    }
}

/** One agent of the tree, indented under its parent with the window's connector. */
@Composable
private fun TreeRow(title: String, line: String, depth: Int, waits: Boolean, ended: Boolean, tag: String) {
    val palette = LocalPalette.current
    val indent = 20 + depth * 24
    Row(
        Modifier
            .fillMaxWidth()
            .testTag(tag)
            .drawBehind {
                if (depth > 0) {
                    val x = (indent - 16).dp.toPx()
                    val stroke = 1.5.dp.toPx()
                    drawLine(palette.line2, androidx.compose.ui.geometry.Offset(x, 0f), androidx.compose.ui.geometry.Offset(x, size.height / 2), stroke)
                    drawLine(palette.line2, androidx.compose.ui.geometry.Offset(x, size.height / 2), androidx.compose.ui.geometry.Offset(x + 10.dp.toPx(), size.height / 2), stroke)
                }
            }
            .padding(start = indent.dp, end = 20.dp, top = Space.Sm, bottom = Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        TreeMark(waits, ended)
        Column(Modifier.weight(1f)) {
            BasicText(title, style = Type.Body.copy(fontWeight = FontWeight.Medium, color = palette.text), maxLines = 1, overflow = TextOverflow.Ellipsis)
            BasicText(
                if (waits) "waits for you · $line" else line,
                style = Type.Small.copy(color = if (waits) palette.wait else palette.faint),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/**
 * The session's tree in its panel, read only: the pilot, then its children and grandchildren with
 * what each does; the ended ones folded under one line until a tap.
 */
@Composable
private fun TreeRows(title: String, agent: String, working: Boolean, children: List<Child>, waiting: Set<String>, under: @Composable () -> Unit = {}) {
    val palette = LocalPalette.current
    val isEnded = { child: Child -> child.doing.startsWith("ended") || child.doing.startsWith("failed") }
    val (ended, live) = children.partition(isEnded)
    var showEnded by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState())) {
        Entrance(0) { TreeRow(title, if (working) "pilot · working" else "pilot", 0, agent in waiting, false, "tree-pilot") }
        live.forEachIndexed { index, child ->
            Entrance(index + 1) {
                TreeRow(child.title.ifEmpty { child.agent }, child.doing, child.depth.coerceIn(1, 2), child.agent in waiting, false, "child:${child.agent}")
            }
        }
        if (ended.isNotEmpty()) {
            val source = remember { MutableInteractionSource() }
            Entrance(live.size + 1) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .background(pressedFill(source))
                        .testTag("tree-ended")
                        .clickable(role = Role.Button, indication = null, interactionSource = source) { showEnded = !showEnded }
                        .padding(start = 44.dp, end = 20.dp, top = 10.dp, bottom = 10.dp),
                    horizontalArrangement = Arrangement.spacedBy(Space.Sm),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Chevron(showEnded)
                    Label("Ended", style = Type.Label, color = palette.mute)
                    Label("${ended.size}", style = Type.Small, color = palette.faint)
                }
            }
            AnimatedVisibility(
                visible = showEnded,
                enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.PANEL)),
                exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
            ) {
                Column {
                    ended.forEach { child ->
                        TreeRow(child.title.ifEmpty { child.agent }, child.doing, 1, false, true, "child:${child.agent}")
                    }
                }
            }
        }
        under()
    }
}

/** The answers of a card, as the message being sent shows them. */
private fun answersSaid(replies: List<Reply>): List<Part> =
    replies.joinToString("\n") { reply ->
        (reply.choices + reply.text).filter { it.isNotBlank() }.joinToString(", ")
    }.let { said -> if (said.isEmpty()) emptyList() else listOf(Part(said)) }

/** A message sent to a bot that its conversation does not show yet: [after], the last event shown as it was sent. */
private data class Sending(val id: Int, val parts: List<Part>, val after: Long) {
    /** Whether [entry], of the conversation, says the same: cut at the same quotes, or the same words. */
    fun shownAs(entry: Entry): Boolean =
        if (parts.any { it.number != 0 }) parts == entry.parts else entry.parts.isEmpty() && parts.joinToString("") { it.words } == entry.text
}

/**
 * The user's messages their machine does not have, [waits], then those sent to a bot and not read
 * yet, above the composer: each drawn as the user's message, saying only [said]: "Sending…" (a bot is
 * never queued, #2118), or that the bot tidies its memory and reads it right after (#2436), the one
 * fading into the other. One whose machine is off, or does not take it for now, says so ([off]) and is
 * taken back from there. Each unfolds in, and folds away once it is gone.
 */
@Composable
private fun SendingMessages(
    phone: Phone,
    sending: List<Sending>,
    waits: List<MessageWaiting>,
    said: String,
    off: String?,
    taking: List<Long>,
    /** Takes a message that waits back, into the composer when true; null for who cannot write. */
    onTakeBack: ((Long, Boolean) -> Unit)?,
) {
    // The one just sent is brought in sight.
    val state = rememberLazyListState()
    val count = waits.size + sending.size
    var held by remember { mutableStateOf(0) }
    LaunchedEffect(count) {
        val joined = count > held
        held = count
        if (joined) state.animateScrollToItem(count - 1)
    }
    LazyColumn(Modifier.fillMaxWidth().heightIn(max = 240.dp).padding(horizontal = Space.Lg), state = state) {
        items(waits, key = { "waiting:${it.id}" }) { message ->
            val held = off ?: message.why
            val parts = message.parts.ifEmpty { listOf(Part(message.text)).filter { it.words.isNotEmpty() } }
            SentBubble("waiting:${message.id}", parts, held?.let(phone::waitsSaid) ?: SENDING, Modifier.rowMotion(this), over = { WaitingFiles(phone, message) }) {
                // On its way, it is taken back no more.
                Folding(held != null && onTakeBack != null) {
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.Xs)) {
                        val idle = message.id !in taking
                        FButton("Edit", { onTakeBack?.invoke(message.id, true) }, Modifier.testTag("waiting-edit:${message.id}"), ButtonKind.Ghost, idle, compact = true)
                        FButton("Cancel", { onTakeBack?.invoke(message.id, false) }, Modifier.testTag("waiting-cancel:${message.id}"), ButtonKind.Ghost, idle, compact = true)
                    }
                }
            }
        }
        items(sending, key = { "sending:${it.id}" }) { message ->
            SentBubble("sending:${message.id}", message.parts, said, Modifier.rowMotion(this))
        }
    }
}

private fun Modifier.rowMotion(row: LazyItemScope): Modifier = with(row) {
    animateItem(
        fadeInSpec = Motion.spec(Motion.ENTER),
        placementSpec = Motion.spec(Motion.PANEL),
        fadeOutSpec = Motion.spec(Motion.HOVER),
    )
}

/** The pictures of a message that waits, each fading in once read, and the names of its files. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WaitingFiles(phone: Phone, message: MessageWaiting) {
    if (message.pictures == 0 && message.files.isEmpty()) return
    val palette = LocalPalette.current
    FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
        repeat(message.pictures) { at ->
            var look by remember(message.id) { mutableStateOf<ImageBitmap?>(null) }
            LaunchedEffect(message.id) {
                val bytes = try {
                    phone.waitingPicture(message.id, at)
                } catch (_: PhoneException) {
                    return@LaunchedEffect
                }
                look = withContext(Dispatchers.Default) { runCatching { decode(bytes, 256) }.getOrNull() }
            }
            Box(Modifier.size(56.dp).clip(RoundedCornerShape(8.dp)).background(palette.card).semantics { contentDescription = "Image ${at + 1}" }.testTag("waiting-picture:${message.id}:$at")) {
                Crossfade(look, animationSpec = Motion.spec(Motion.ENTER), label = "waiting picture") {
                    if (it != null) Image(it, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                }
            }
        }
        message.files.forEach { name ->
            Row(horizontalArrangement = Arrangement.spacedBy(Space.Xs), verticalAlignment = Alignment.CenterVertically) {
                Glyph(Icons.File, palette.mute, size = 14.dp)
                Label(name, style = Type.Small, color = palette.mute)
            }
        }
    }
}

/** A message of the user's not in the conversation yet: its [parts], and what is [said] of it, between [over] and [under]. */
@Composable
private fun SentBubble(tag: String, parts: List<Part>, said: String, modifier: Modifier, over: @Composable () -> Unit = {}, under: @Composable () -> Unit = {}) {
    val palette = LocalPalette.current
    Row(modifier.fillMaxWidth().padding(bottom = Space.Sm), horizontalArrangement = Arrangement.End) {
        Box(Modifier.fillMaxWidth(0.85f), contentAlignment = Alignment.CenterEnd) {
            Column(
                Modifier
                    .background(palette.card2, RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp, bottomEnd = 4.dp, bottomStart = 16.dp))
                    .testTag(tag)
                    .padding(horizontal = Space.Md, vertical = 9.dp),
                horizontalAlignment = Alignment.End,
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                over()
                when {
                    parts.any { it.number != 0 } -> QuotedText(parts)
                    parts.isNotEmpty() -> Label(parts.single().words)
                }
                Crossfade(targetState = said, animationSpec = Motion.spec(Motion.HOVER), label = "sending said") {
                    Label(it, style = Type.Small, color = palette.faint)
                }
                under()
            }
        }
    }
}

/** Where a message is sent: leaving its page, or turning the phone, stops none on its way. */
private val sends = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

/** What a message sent to a bot says until the bot read it, as the window's. */
internal const val SENDING = "Sending…"

@Composable
private fun Composer(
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
    /** Takes the quotes of a message taken back to be changed. */
    onReturned: (List<Pair<Quote, String>>) -> Unit = {},
) {
    val palette = LocalPalette.current
    val scope = rememberCoroutineScope()
    // Kept until it is sent: an update, as anything that ends the app, takes nothing the user wrote.
    val context = LocalContext.current
    val drafts = remember { Drafts(context) }
    val draft = Drafts.message(key)
    var text by remember(key) { mutableStateOf(drafts[draft]) }
    var sending by remember(key) { mutableStateOf(false) }
    val kept = quotes.filter { !it.removed }
    val write = { words: String ->
        text = words
        if (!sending) drafts[draft] = plain(words, kept)
    }
    // What is typed after a quote is kept as the words are.
    val quoted = remember(key) { booleanArrayOf(false) }
    LaunchedEffect(kept.map { it.text to it.answer }) {
        if ((kept.isNotEmpty() || quoted[0]) && !sending) drafts[draft] = plain(text, kept)
        quoted[0] = kept.isNotEmpty()
    }
    val back = returned[key]
    val reopened = remember(key) { booleanArrayOf(back != null) }
    LaunchedEffect(back) {
        if (back == null) return@LaunchedEffect
        // An open one has the words of its field, its chips beside: not the draft, where they are text.
        text = if (reopened[0]) back.over else listOf(back.words, text).filter { it.isNotBlank() }.joinToString("\n")
        onReturned(back.quotes)
        attached += back.pictures.map(::Attachment)
        reopened[0] = false
        returned -= key
    }
    val uncut = LocalUncut.current
    Writing(text)
    val canSend = (text.isNotBlank() || attached.isNotEmpty() || kept.isNotEmpty()) && !sending

    fun attach(picked: Pictured) {
        picked.refused?.let(onToast)
        for (picture in picked.pictures) {
            val held = attached.map { it.picture }
            val why = if (picture.file) FileLimits.refusal(held, picture) else PictureLimits.refusal(held.filter { !it.file }, picture)
            if (why != null) onToast(why) else attached += Attachment(picture)
        }
    }

    fun send() {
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
                        val there = phone.sendBot(key.machine, key.agent, written(text, kept), going.map { it.picture }, kept.map { it.quote() })
                        if (there) onSent(parts(text, kept))
                    } else {
                        phone.send(key.machine, key.agent, written(text, kept), going.map { it.picture }, kept.map { it.quote() }, seen)
                    }
                }
                text = ""
                attached.removeAll(going)
                kept.forEach { it.remove() }
            } catch (refused: PhoneException) {
                // The page may have been left, and opened again with something else written since.
                if (drafts[draft].isEmpty()) drafts[draft] = plain(text, kept)
                // One whose pictures are too large to wait with it: the window's words.
                val unsent = if (going.isNotEmpty()) offline else null
                onToast(unsent ?: if (refused.unanswered) "${refused.why}. It may have been sent: look at the conversation first." else refused.why)
            } finally {
                sending = false
            }
        }
    }

    Column(
        Modifier
            .fillMaxWidth()
            .background(palette.side)
            .padding(start = 10.dp, end = 10.dp, top = Space.Sm, bottom = Space.Sm),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        ComposerStatus(page.working, waiting, page.tidying)
        // Measured after the field and Send, in what is left: they keep their place on a short screen.
        AttachmentStrip(attached, onRemove = { attached.remove(it) }, Modifier.weight(1f, fill = false))
        Row(
            Modifier.fillMaxWidth().testTag("composer-bar"),
            horizontalArrangement = Arrangement.spacedBy(2.dp),
            verticalAlignment = Alignment.Bottom,
        ) {
            IconButton(Icons.Image, "Gallery", { pictures.gallery(::attach) }, size = 40.dp)
            IconButton(Icons.Camera, "Camera", { pictures.camera { it?.let { picture -> attach(Pictured(listOf(picture))) } } }, size = 40.dp)
            IconButton(Icons.Attach, "Attach files", { pictures.files(::attach) }, size = 40.dp)
            Box(Modifier.weight(1f).padding(horizontal = Space.Xs)) { MessageField(text, write, quotes, placeholder) }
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
                    IconButton(Icons.Send, "Send", ::send, kind = ButtonKind.Primary, enabled = canSend, modifier = Modifier.testTag("send"))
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
            Modifier.fillMaxWidth().padding(horizontal = 6.dp).testTag("composer-status"),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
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
private fun MessageField(text: String, onChange: (String) -> Unit, quotes: MutableList<Quoting>, placeholder: String) {
    val palette = LocalPalette.current
    var focused by remember { mutableStateOf(false) }
    val words = remember { FocusRequester() }
    val ring by animateColorAsState(if (focused) palette.faint else palette.line2, Motion.spec(Motion.HOVER), label = "composer ring")
    Column(
        Modifier
            .fillMaxWidth()
            .testTag("composer-field")
            .background(palette.field, RoundedCornerShape(20.dp))
            .border(BorderStroke(1.dp, ring), RoundedCornerShape(20.dp))
            .onFocusChanged { focused = it.hasFocus }
            .padding(horizontal = 14.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(Space.Xs),
    ) {
        BasicTextField(
            value = text,
            onValueChange = onChange,
            maxLines = 6,
            textStyle = Type.Body.copy(color = palette.text),
            cursorBrush = SolidColor(palette.acc),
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
private fun AttachmentStrip(attached: List<Attachment>, onRemove: (Attachment) -> Unit, modifier: Modifier = Modifier) {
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
        Box(Modifier.fillMaxWidth().height(56.dp).clip(RoundedCornerShape(10.dp)).background(palette.card2)) {
            if (look != null) Image(look, null, Modifier.fillMaxSize().alpha(alpha), contentScale = ContentScale.Crop)
            if (picture.file) {
                Column(Modifier.align(Alignment.Center), horizontalAlignment = Alignment.CenterHorizontally) {
                    Glyph(Icons.File, palette.faint, size = 18.dp)
                    BasicText(typeOf(picture.name), style = Type.Small.copy(color = palette.text), maxLines = 1)
                }
            }
            IconButton(
                Icons.Close,
                "Remove",
                onRemove,
                modifier = Modifier.align(Alignment.TopEnd).padding(2.dp).testTag("remove:$index"),
                kind = ButtonKind.Secondary,
                size = 28.dp,
            )
        }
        BasicText(
            picture.name.ifEmpty { if (picture.file) "file" else "picture" },
            Modifier.padding(top = 2.dp),
            style = Type.Small.copy(color = palette.text),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        BasicText(size(picture.bytes.size), style = Type.Small.copy(color = palette.faint), maxLines = 1)
    }
}

/** The names of the modes, and what each lets the agents do. */
private val Modes = listOf(
    Triple("ask", "Ask", "Every call that changes something asks you."),
    Triple("auto", "Auto", "A judge allows what is safe; the rest asks you."),
    Triple("full", "Full", "Your own terminal: its commands are confined in no way, with your keys and sign-ins."),
)

/** The mode, one control: its name, in the alarm colour in Full; a tap opens the choices. */
@Composable
private fun ModeChip(mode: String, onOpen: () -> Unit, modifier: Modifier = Modifier) {
    val palette = LocalPalette.current
    val alarm = mode == "full"
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val fill by animateColorAsState(
        when {
            alarm -> palette.failBg
            pressed -> palette.sel
            else -> palette.bg.copy(alpha = 0f)
        },
        Motion.spec(Motion.PANEL),
        label = "mode fill",
    )
    val ink by animateColorAsState(if (alarm) palette.fail else palette.text, Motion.spec(Motion.PANEL), label = "mode ink")
    val ring by animateColorAsState(if (alarm) palette.failLine else palette.line2, Motion.spec(Motion.PANEL), label = "mode ring")
    val name = Modes.firstOrNull { it.first == mode }?.second ?: "Mode"
    Row(
        modifier
            .background(fill, RoundedCornerShape(16.dp))
            .border(BorderStroke(1.dp, ring), RoundedCornerShape(16.dp))
            .testTag("mode")
            .semantics { set(FillColour, fill) }
            .clickable(role = Role.Button, indication = null, interactionSource = source, onClick = onOpen)
            .padding(start = Space.Md, end = Space.Sm, top = 6.dp, bottom = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Label("Mode", style = Type.Small, color = palette.faint)
        // The name of the mode cross-fades when it changes.
        Crossfade(targetState = name, animationSpec = Motion.spec(Motion.HOVER), label = "mode name") { shown ->
            Label(shown, style = Type.Label.copy(fontWeight = FontWeight.Medium), color = ink)
        }
        Chevron(open = false, down = true)
    }
}

/** The three modes in their panel, the chosen one's radio filled over [Motion.PANEL]; Full in its warning colour. */
@Composable
private fun ModeChoices(mode: String, onChoose: (String) -> Unit) {
    val palette = LocalPalette.current
    Column(Modifier.fillMaxWidth()) {
        Modes.forEachIndexed { index, (value, name, says) ->
            val chosen = mode == value
            val alarm = value == "full"
            val source = remember { MutableInteractionSource() }
            val ring by animateColorAsState(
                when {
                    chosen && alarm -> palette.fail
                    chosen -> palette.text
                    else -> palette.faint
                },
                Motion.spec(Motion.HOVER),
                label = "mode radio ring",
            )
            val dot by animateFloatAsState(if (chosen) 1f else 0f, Motion.spec(Motion.PANEL), label = "mode radio")
            Entrance(index) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .background(pressedFill(source))
                        .testTag("mode:$value")
                        .semantics { selected = chosen }
                        .clickable(role = Role.RadioButton, indication = null, interactionSource = source) { onChoose(value) }
                        .padding(horizontal = 20.dp, vertical = Space.Md),
                    horizontalArrangement = Arrangement.spacedBy(Space.Md),
                    verticalAlignment = Alignment.Top,
                ) {
                    Box(Modifier.padding(top = 2.dp).size(18.dp).border(BorderStroke(1.5.dp, ring), CircleShape), contentAlignment = Alignment.Center) {
                        Box(
                            Modifier
                                .size(9.dp)
                                .graphicsLayer {
                                    scaleX = dot
                                    scaleY = dot
                                }
                                .background(if (alarm) palette.fail else palette.text, CircleShape),
                        )
                    }
                    Column(Modifier.weight(1f)) {
                        Label(name, style = Type.Body.copy(fontWeight = FontWeight.SemiBold), color = if (alarm) palette.fail else palette.text)
                        Label(says, style = Type.Small, color = palette.faint)
                    }
                }
            }
        }
        Label(
            "Applies to this session and the agents it leads. Full asks you to confirm it.",
            style = Type.Small,
            color = palette.faint,
            modifier = Modifier.padding(horizontal = 20.dp, vertical = Space.Sm),
        )
    }
}

/**
 * A passage of the conversation quoted into the composer ([id] names its chip), where it was
 * written ([agent], [seq]; no agent for a passage of a document) and the user's [answer], typed right after its chip. [remove] folds its
 * chip away: from then on it is not sent, and the page forgets it once it is gone.
 */
class Quoting(val id: Long, val text: String, val agent: String, val seq: Long) {
    var answer by mutableStateOf("")
    val shown = MutableTransitionState(false).apply { targetState = true }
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

/**
 * A message taken back, for the composer of its page: its [words], and [over] the draft there was, for a
 * page opened again, which has nothing else.
 */
private class Returned(val words: String, val over: String, val quotes: List<Pair<Quote, String>>, val pictures: List<Picture>)

private val returned = mutableStateMapOf<SessionKey, Returned>()

/** All that is written, as text: a passage quoted as the agent reads it, then what was typed after its chip. */
fun plain(text: String, quotes: List<Quoting>): String =
    if (quotes.isEmpty()) {
        text
    } else {
        (listOf(text) + quotes.flatMap { quoting -> listOf(quoting.text.lines().joinToString("\n") { "> $it".trimEnd() }, quoting.answer) })
            .filter { it.isNotBlank() }
            .joinToString("\n\n") { it.trim('\n') }
    }

/** A message as it was sent, back as it was typed: its words, then each quote with what was typed after its chip. */
fun typedOf(taken: MessageTakenBack): Pair<String, List<Pair<Quote, String>>> {
    val chips = taken.quotes.indices.map { "[Quote ${it + 1}]" }
    val places = chips.map { taken.text.indexOf(it) }
    fun words(from: Int, to: Int?) = taken.text.substring(from, to ?: taken.text.length).replace("[\u2060Quote ", "[Quote ").trim()
    val quotes = taken.quotes.mapIndexed { at, quote -> quote to words(places[at] + chips[at].length, places.getOrNull(at + 1)) }
    return words(0, places.firstOrNull()) to quotes
}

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
        LaunchedEffect(quoting) { quoting.focus.requestFocus() }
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
                    .background(palette.card2, RoundedCornerShape(6.dp))
                    .border(BorderStroke(1.dp, palette.line), RoundedCornerShape(6.dp))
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
                cursorBrush = SolidColor(palette.acc),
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
