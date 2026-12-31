package org.flottille.app

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.input.key.key
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.flottille.app.ui.Confirm
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalLayer
import org.flottille.app.ui.LocalPages
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.LocalToasts
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Page
import org.flottille.app.ui.Said
import org.flottille.app.ui.Sheet
import org.flottille.app.ui.Space
import org.flottille.app.ui.SwitchRow
import org.flottille.app.ui.Type
import org.flottille.core.Ask
import org.flottille.core.Conversation
import org.flottille.core.Entry
import org.flottille.core.MachineState
import org.flottille.core.OpenedTunnel
import org.flottille.core.Phone
import org.flottille.core.PhoneException
import org.flottille.core.PhoneView
import org.flottille.core.Picture
import org.flottille.core.Request
import org.flottille.core.Room

/** A session of a machine, and its page: the one entry point, for the list and for a notification. */
data class SessionKey(val machine: String, val agent: String) : Page {
    @Composable
    override fun Content(back: () -> Unit) {
        val app = LocalApp.current
        val pages = LocalPages.current
        val toasts = LocalToasts.current
        val shown = LocalLayer.current.onTop
        SessionPage(
            phone = app.phone,
            view = viewOf(this, app.view, shown),
            key = this,
            zone = app.zone,
            pictures = app.pictures,
            carried = app.carried,
            onCarried = app::placed,
            onToast = { toasts.say(it) },
            onDone = { toasts.say(it, failed = false) },
            onBack = back,
            tunnels = app.tunnels,
            now = app.now,
            onOpenSession = { machine, agent ->
                app.onOpenSession(machine, agent)
                pages.open(SessionKey(machine, agent))
            },
            follows = shown,
        )
    }
}

/** What a page last drew of its own conversation, and whether another was over it since. */
private class Last {
    var view: PhoneView? = null
    var covered = false
}

/**
 * What the page of [key] is drawn from. The core follows one conversation, the one of the page in sight
 * ([shown]): under another page, or as it leaves, this one stays as it was, and gone back to, it keeps its
 * conversation until the core read it again.
 */
@Composable
private fun viewOf(key: SessionKey, view: PhoneView, shown: Boolean): PhoneView {
    val last = remember { Last() }
    if (!shown) {
        last.covered = true
        return last.view ?: view
    }
    if (view.conversation?.let { it.machine == key.machine && it.agent == key.agent } == true) {
        last.view = view
        last.covered = false
        return view
    }
    val online = view.machines.any { it.name == key.machine && it.state == MachineState.Online }
    return if (last.covered && online) view.copy(conversation = last.view?.conversation) else view
}

/** How long a card says why an answer was refused before it folds away. */
private const val REFUSED_MILLIS = 2_500L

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
     * Whether this page is the one shown, which follows its conversation. One leaving, or under
     * another page, is drawn from a still [view] and follows nothing.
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
    // How many messages the user wrote here: each brings the end of the conversation in sight.
    var wrote by remember(key) { mutableStateOf(0) }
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
    // The day that begins while the page is open is read: what says when a usage limit resets says it again.
    val at = rememberNow(now, zone)
    val row = view.projects.firstNotNullOfOrNull { p -> p.sessions.firstOrNull { it.machine == key.machine && it.agent == key.agent } }
    // A root's menu, the user's: a child ends with its root, a viewer changes nothing.
    val menu = page != null && !readOnly && !page.child && row != null && bot == null
    // A bot's ⋯, the window's: what it opens changes the bot, which a viewer does not.
    val botMenu = bot != null && !readOnly

    // What asked and no machine lists has no conversation: its page is what it asks.
    val listed = '@' !in key.agent
    // Followed while it is on screen, and while the machine is linked; left, nothing is kept.
    LaunchedEffect(key, online, follows) {
        if (online && follows && listed) {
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
    val quotes = rememberSaveable(key, saver = QuotesSaver) { mutableStateListOf<Quoting>() }
    var quoted by rememberSaveable(key) { mutableStateOf(0L) }
    // The words of the composer are kept (`Drafts`); past the app's end, the pictures, the files and the quotes are not.
    Holding(Until.Written) { attached.isNotEmpty() || quotes.any { !it.removed } }
    val composing = page != null && !readOnly && !page.child && !page.ended
    LaunchedEffect(key) { if (carried.isNotEmpty()) onCarried() }

    // What the machine refused of an answer stays on its card until it folds.
    val refusedRequests = remember(key) { mutableStateMapOf<Long, Pair<Request, String>>() }
    val refusedAsks = remember(key) { mutableStateMapOf<Long, Pair<Ask, String>>() }
    refusedRequests.forEach { (number, why) -> androidx.compose.runtime.key("request", number) { Said(why.second) } }
    refusedAsks.forEach { (asked, why) -> androidx.compose.runtime.key("ask", asked) { Said(why.second) } }
    val folded = remember(key) { mutableStateListOf<String>() }
    val answering = remember(key) { mutableStateListOf<String>() }

    val treeIds = page?.children?.map { it.agent }.orEmpty() + key.agent
    fun here(machine: String, agent: String, pageMachine: String, page: String) =
        (pageMachine == key.machine && page == key.agent) || (machine == key.machine && agent in treeIds)
    val requests = (view.requests.filter { here(it.machine, it.agent, it.pageMachine, it.page) } +
        refusedRequests.values.map { it.first }.filter { r -> view.requests.none { it.number == r.number && it.machine == r.machine } })
        .filter { "request:${it.number}" !in folded }
        .sortedWith(compareBy({ it.at }, { it.number }))
    val asks = (view.asks.filter { here(it.machine, it.agent, it.pageMachine, it.page) } +
        refusedAsks.values.map { it.first }.filter { a -> view.asks.none { it.asked == a.asked && it.machine == a.machine } })
        .filter { "ask:${it.asked}" !in folded }
        .sortedWith(compareBy({ it.at }, { it.asked }))
    // What a bot's page asks stands over its field, and so does what a page asks that has no conversation to hold it.
    val overField = if (bot != null || page == null) requests else emptyList()
    val docked = rememberLazyListState()

    // Full lets the agents act without asking: on the phone one tap is not enough to give it, so
    // the one confirmation dialog asks first (Ask and Auto are one tap).
    var askingFull by rememberSaveable(key) { mutableStateOf(false) }
    var choosingMode by rememberSaveable(key) { mutableStateOf(false) }
    var treeOpen by rememberSaveable(key) { mutableStateOf(false) }
    var menuOpen by rememberSaveable(key) { mutableStateOf(false) }
    var placesOpen by rememberSaveable(key) { mutableStateOf(false) }
    var botMenuOpen by rememberSaveable(key) { mutableStateOf(false) }
    var railOpen by rememberSaveable(key) { mutableStateOf(false) }
    var whereOpen by rememberSaveable(key) { mutableStateOf(false) }
    var changing by remember(key) { mutableStateOf(0) }
    fun setMode(mode: String) {
        scope.launch {
            try {
                phone.setMode(key.machine, key.agent, mode)
            } catch (refused: PhoneException) {
                onToast(refused.why)
            }
        }
    }

    // At its usage limit its bar says it; else what comes of it is said.
    fun goOn(room: Room) {
        menuOpen = false
        placesOpen = false
        if (!online) return onToast(offlineSentence(key.machine, machine, zone))
        scope.launch {
            try {
                phone.goOn(key.machine, key.agent, room)?.let(onDone)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (refused: PhoneException) {
                onToast(refused.why)
            }
        }
    }

    // Its machine's event moves the switch, which says it alone: only a refusal is a toast.
    fun pin(pinned: Boolean) {
        scope.launch {
            try {
                phone.pin(key.machine, key.agent, pinned)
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
                toItsEnd { uncut.going(Until.Answered) { phone.answerRequest(request, allow) } }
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
    // Each machine something here waits on, and whether it is off: a card of one that is waits for it.
    val silent = (requests.map { it.machine } + asks.map { it.machine }).distinct()
        .filter { name -> unreached(view.machines.firstOrNull { it.name == name }) }
    val before = remember(key) { mutableStateListOf<String>() }
    LaunchedEffect(silent) {
        val back = before.filter { name -> name !in silent && !unreached(view.machines.firstOrNull { it.name == name }) }
        val waits = { name: String -> requests.any { it.machine == name } || asks.any { it.machine == name } }
        back.filter(waits).forEach { onDone("$it is back. ${bot?.name ?: "This session"} still waits for your answer.") }
        before.clear()
        before += silent
    }
    val pages = LocalPages.current
    val waitsFor = { name: String ->
        if (name !in silent) {
            null
        } else if (view.machines.firstOrNull { it.name == name }?.state == MachineState.NeedsUpdate) {
            "$name needs an update. You can answer once it has it."
        } else {
            "$name is off. You can answer when it is back."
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
            off = waitsFor(request.machine),
            onMachines = { pages.open(MachinesPage) },
            // Who asks, when it is not whose page it is: its name opens it.
            onAsker = if (request.agent == key.agent || request.session.isEmpty()) {
                null
            } else {
                ({ onOpenSession(request.sessionMachine, if ('@' in request.agent) request.session else request.agent) })
            },
        )
    }

    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize().background(palette.bg).testTag("page")) {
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
                inSight = !covered(browsing != null),
                page = page,
                // Named as the window's header names it (#1661): what it is about, never its key.
                title = bot?.name ?: row?.headerLine(view.leads(row)) ?: page?.title ?: if (listed) "" else "A session of ${key.machine}",
                waiting = (view.waitingPages() - key).size,
                onWhere = if (bot != null) ({ whereOpen = true }) else null,
                key = key,
                project = project,
                readOnly = readOnly,
                onBack = onBack,
                // A child's page, a viewer's and an ended session's change no mode.
                mode = if (page != null && bot == null && !readOnly && !page.child && !page.ended) page.mode else null,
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
                        when {
                            !listed -> "None of your machines lists this session: what it asks is here."
                            online -> "Loading the conversation…"
                            else -> "This machine is not reachable."
                        },
                        color = palette.mute,
                        modifier = Modifier.padding(Space.Lg),
                    )
                } else {
                    // A passage of a message is quoted only where there is a composer to answer it in.
                    val onQuote: ((Entry, String) -> Unit)? = if (!composing) null else { entry, passage ->
                        if (passage.isNotBlank()) quotes += Quoting(quoted++, passage.trim(), key.agent, entry.seq)
                    }
                    ConversationList(phone, key, page, wrote, messagePictures, bot?.showWork == true, zone, at, opening, requests - overField.toSet(), records, requestCard, onCopied = { onDone(COPIED) }, onQuote = onQuote, onQuotedGone = { onToast(QUOTED_GONE) }, onOpenSession = onOpenSession, onOlder = {
                        try {
                            phone.older(key.machine, key.agent)
                        } catch (refused: PhoneException) {
                            onToast(refused.why)
                        }
                    }, onPutBack = { said ->
                        try {
                            phone.sendBot(key.machine, key.agent, said, emptyList())
                            true
                        } catch (refused: PhoneException) {
                            onToast(refused.why)
                            false
                        }
                    })
                }
            }
            // The asks wait docked above the composer, never scrolled away with the conversation: each
            // unfolds in, and folds away once answered. A request is in the conversation, where it was asked.
            // A card whole on a phone, and room for the field on the smallest screen.
            val tallest = minOf(460, LocalConfiguration.current.screenHeightDp * 11 / 20).dp
            LazyColumn(Modifier.fillMaxWidth().heightIn(max = tallest).padding(horizontal = Space.Lg).testTag("over-field"), state = docked) {
                items((overField.map { it.at to it } + asks.map { it.at to it }).sortedBy { it.first }.map { it.second }, key = { if (it is Request) "request:${it.machine}:${it.number}" else "ask:${(it as Ask).asked}" }) { one ->
                    if (one is Request) {
                        requestCard(
                            one,
                            Modifier.animateItem(
                                fadeInSpec = Motion.spec(Motion.ENTER),
                                placementSpec = Motion.spec(Motion.PANEL),
                                fadeOutSpec = Motion.spec(Motion.HOVER),
                            ),
                        )
                        return@items
                    }
                    val ask = one as Ask
                    AskCard(
                        ask = ask,
                        readOnly = readOnly,
                        answering = "ask:${ask.asked}" in answering,
                        refusal = refusedAsks[ask.asked]?.second,
                        off = waitsFor(ask.machine),
                        onMachines = { pages.open(MachinesPage) },
                        asker = ask.asker.takeIf { ask.agent != key.agent && it.isNotEmpty() },
                        onAsker = { onOpenSession(ask.machine, ask.agent) },
                        onAnswer = { replies ->
                            answering += "ask:${ask.asked}"
                            scope.launch {
                                try {
                                    toItsEnd {
                                        uncut.going(Until.Answered) { phone.answerAsk(ask.machine, ask.agent, ask.asked, replies) }
                                        Drafts(context).answered(ask)
                                    }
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

            if (bot != null) SendingMessages(sending, page?.waits ?: SENDING)
            LimitBar(
                phone, key, page?.limit, bot?.name.orEmpty(), readOnly, if (online) null else offlineSentence(key.machine, machine, zone), at, zone, onToast,
                onMore = if (menu && page?.rooms.orEmpty().isNotEmpty()) ({ placesOpen = true }) else null,
            )
            // A bot whose machine is off has its field all the same: what was typed stays in sight.
            val written = page ?: bot?.takeIf { !online }?.let {
                Conversation(key.machine, key.agent, it.name, "", working = false, child = false, ended = false, more = false, entries = emptyList(), children = emptyList(), bot = true)
            }
            // Said once: by the card of what waits there, when there is one.
            if (bot != null) OffCard(bot, machine, shown = bot.machine !in silent, read = page != null)
            when {
                written == null || readOnly || written.child -> Unit
                written.ended -> Row(
                    Modifier.fillMaxWidth().background(palette.side).padding(horizontal = Space.Lg, vertical = Space.Md),
                ) {
                    Label("This session has ended.", style = Type.Label, color = palette.mute)
                }
                else -> Composer(
                    phone = phone,
                    page = written,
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
                    inSight = {
                        val drawn = docked.layoutInfo.visibleItemsInfo.map { it.key }
                        asks.map { it.asked }.filter { "ask:$it" in drawn }
                    },
                    onSent = { parts ->
                        wrote += 1
                        if (bot != null) sending += Sending(sent++, parts, written.entries.maxOfOrNull { it.seq } ?: 0L)
                    },
                )
            }
        }
        Sheet(visible = treeOpen, title = "Agents of this session", aside = "Read only", tag = "tree", onClose = { treeOpen = false }) {
            val waiting = (view.requests.filter { it.machine == key.machine }.map { it.agent } +
                view.asks.filter { it.machine == key.machine }.map { it.agent }).toSet()
            TreeRows(page?.title.orEmpty().ifEmpty { "This session" }, key.agent, page?.working == true, page?.children.orEmpty(), waiting)
        }
        val listening = rememberListening(phone, key, page, bot?.name.orEmpty(), readOnly, zone, now, onToast, onDone)
        Sheet(visible = railOpen && bot != null, title = "${bot?.name.orEmpty()}'s work", tag = "bot-rail-sheet", onClose = { railOpen = false }) {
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
                sessions = ownSessions(
                    view.projects.flatMap { it.sessions },
                    key,
                    page?.tasks.orEmpty().filter { it.open }.flatMap { it.sessions }.map { SessionKey(it.machine, it.agent) }.toSet(),
                ),
            )
        }
        ListenRemoval(listening)
        Sheet(visible = menuOpen && menu, title = "Session actions", tag = "session-menu", onClose = { menuOpen = false }) {
            SwitchRow(PIN_ENTRY, on = row?.pinned == true, onChange = { pin(it) }, tag = "pin")
            page?.runsOn?.let {
                Crossfade(it, animationSpec = Motion.spec(Motion.HOVER), label = "runs on") { said ->
                    Label("Runs on $said", Modifier.padding(horizontal = Space.Xl, vertical = Space.Sm).testTag("session-runs-on"), style = Type.Small, color = palette.mute)
                }
            }
            Rooms(page?.rooms.orEmpty(), tag = "session-room") { goOn(it) }
        }
        Sheet(visible = placesOpen && menu, title = "Usage limit reached", tag = "limit-menu", onClose = { placesOpen = false }) {
            Rooms(page?.rooms.orEmpty(), tag = "limit-room") { goOn(it) }
        }
        // Drawn with the bot as it was last listed: removed, it leaves the view before its removal
        // is answered, and what the menu does next (the toast, Back) must not go with it.
        var menuBot by remember(key) { mutableStateOf(bot) }
        if (bot != null) menuBot = bot
        val shownBot = menuBot
        PlacesSheet(shownBot, whereOpen, onClose = { whereOpen = false }, onChange = if (readOnly) null else ({
            whereOpen = false
            changing += 1
        }))
        if (shownBot != null && !readOnly) {
            BotMenus(
                phone = phone,
                view = view,
                bot = shownBot,
                open = botMenuOpen,
                changing = changing,
                onClose = { botMenuOpen = false },
                onToast = onToast,
                onDone = onDone,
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

/** The switch of a session's menu that pins it (`agent.pin`), in the window's words. */
const val PIN_ENTRY = "Stays open: never closed for inactivity"

/** What a pinned row's pin says. */
const val PINNED = "Stays open: never closed for inactivity"

/** The same, on its row. */
const val KEPT_OPEN = "Kept open"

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
    val fill by animateColorAsState(if (pressed) palette.card2 else palette.card2.copy(alpha = 0f), Motion.spec(Motion.HOVER), label = "pressed fill")
    return fill
}
