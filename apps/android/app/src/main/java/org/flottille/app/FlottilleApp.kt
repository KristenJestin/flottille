package org.flottille.app

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import java.time.ZoneId
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.flottille.app.face.LocalInSight
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.FButton
import org.flottille.app.ui.FlottilleTheme
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.LocalToastPlace
import org.flottille.app.ui.LocalVoice
import org.flottille.app.ui.Message
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Said
import org.flottille.app.ui.SaidRegion
import org.flottille.app.ui.Space
import org.flottille.app.ui.ToastOver
import org.flottille.app.ui.ToastPlace
import org.flottille.app.ui.Type
import org.flottille.app.ui.Voice
import org.flottille.core.MachineState
import org.flottille.core.Phone
import org.flottille.core.PhoneException
import org.flottille.core.Picture

/** The bottom bar's destinations (`docs/remote.md`, "The Android app"); the app opens on the first. */
private enum class Tab(val label: String, val tag: String) {
    NeedsYou("Needs you", "needs-you"),
    Sessions("Sessions", "sessions"),
    Machines("Machines", "machines"),
}

/** A result, said over the page: what [failed] in red, what went well as a quiet card. */
private data class Toast(val words: String, val failed: Boolean = true)

/**
 * The app (`docs/remote.md`, "The Android app"). A phone that joined no hub is asked to connect to
 * one; one that did opens on Needs you (what waits for the user on every machine), and has its
 * sessions (one list, every machine), its machines and Settings. The view is the core's, followed
 * while the app is on screen; the screens compute nothing of their own. Tapping a session or a
 * card opens its page (`SessionPage`); the notifications come with the issues after #826.
 */
@Composable
fun FlottilleApp(
    phone: Phone,
    deviceName: String = "phone",
    zone: ZoneId = ZoneId.systemDefault(),
    now: () -> Long = { System.currentTimeMillis() },
    scanner: @Composable (onCode: (String) -> Unit) -> Unit = { CameraScanner(it) },
    onOpenSession: (machine: String, agent: String) -> Unit = { _, _ -> },
    pictures: PictureSource = PictureSource.None,
    shared: List<Picture> = emptyList(),
    sharedNote: String? = null,
    onSharedPlaced: () -> Unit = {},
    open: SessionKey? = null,
    onOpened: () -> Unit = {},
    tunnels: TunnelHost = TunnelHost.None,
    background: Background = Background.None,
    sounds: NotifySounds = NotifySounds.Silent,
    updates: UpdateModel? = null,
    viewer: PictureViewer = remember { PictureViewer() },
) {
    Themed(updates, viewer) {
        val palette = LocalPalette.current
        val lifecycle = LocalLifecycleOwner.current.lifecycle
        val context = LocalContext.current
        var view by remember { mutableStateOf(phone.view) }
        // Joining ends when the user says so (the result is shown first), and starts again when the
        // phone is no member: it was removed.
        var joining by rememberSaveable { mutableStateOf(!phone.view.joined) }
        var tab by rememberSaveable { mutableStateOf(Tab.NeedsYou) }
        var settings by rememberSaveable { mutableStateOf(false) }
        // The update's page, over the first page or Settings, whichever led to it.
        var updating by rememberSaveable { mutableStateOf(false) }
        var newSession by rememberSaveable { mutableStateOf(false) }
        var toast by remember { mutableStateOf<Toast?>(null) }
        // The session page on screen: one entry point, by machine and session id, for the list and
        // for a notification that opens it.
        var page by rememberSaveable(stateSaver = SessionKey.Saver) { mutableStateOf(open) }
        var shownPage by remember { mutableStateOf(page) }
        if (page != null) shownPage = page
        // The document of a closed session, over the first page; and the one the page on screen is to open.
        var alone by rememberSaveable(stateSaver = Alone.Saver) { mutableStateOf<Alone?>(null) }
        var shownAlone by remember { mutableStateOf(alone) }
        if (alone != null) shownAlone = alone
        var asked by remember { mutableStateOf<String?>(null) }
        // What each page last drew while it was shown: a page leaving is drawn from it, still.
        val stillViews = remember { mutableMapOf<SessionKey, org.flottille.core.PhoneView>() }
        // A notification's session comes over whatever was open.
        LaunchedEffect(open) {
            if (open != null) {
                page = open
                alone = null
                settings = false
                updating = false
                viewer.close()
                onOpened()
            }
        }
        // The app opens on the default bot's page (`docs/bots.md`), once its machine listed it,
        // unless the user went somewhere first; with no default bot it stays on Needs you.
        var settled by rememberSaveable { mutableStateOf(open != null) }
        LaunchedEffect(page, tab) { if (page != null || tab != Tab.NeedsYou) settled = true }
        LaunchedEffect(view.bots) {
            if (!settled) {
                view.bots.firstOrNull { it.default }?.let {
                    settled = true
                    page = SessionKey(it.machine, it.bot)
                }
            }
        }
        // Pictures shared to the app wait for the user to say where they go: never sent unasked.
        var carried by remember(shared) { mutableStateOf(shared) }
        val scope = rememberCoroutineScope()

        // Connected while the app is on screen; the screens draw what the core says.
        LaunchedEffect(phone, view.joined) {
            lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
                phone.views().collect { view = it }
            }
        }
        LaunchedEffect(view.joined) {
            if (!view.joined) {
                joining = true
                settings = false
                updating = false
                val drafts = Drafts(context)
                drafts.typed().forEach { setAside(phone, drafts, it, "This phone was removed from your hub before it was sent.") }
                drafts.clear()
            }
        }
        // What was typed in a document of a machine that is no longer the user's goes nowhere.
        val machines = view.machines.map { it.name }
        LaunchedEffect(view.joined, machines) {
            if (view.joined) {
                val drafts = Drafts(context)
                drafts.typed().filter { it.machine !in machines }.forEach { setAside(phone, drafts, it, "${it.machine} is no longer one of your machines.") }
            }
        }
        // Nor what was typed in a document removed since, whose session's page may never be open again.
        LaunchedEffect(view.documentsChanged, machines, page, alone) {
            val drafts = Drafts(context)
            drafts.typed()
                .filter { SessionKey(it.machine, it.agent) != page && it.document != alone?.reading?.document }
                .filter { phone.documentIsGone(it.machine, it.document) }
                .forEach { setAside(phone, drafts, it, REMOVED) }
        }
        // What of a share could not be taken is said once, as the other results are.
        LaunchedEffect(sharedNote) { if (sharedNote != null) toast = Toast(sharedNote) }
        // What the core says is on the join screen until the phone is joined, then a toast, each
        // sentence once: each says something the phone could not do.
        var heard by rememberSaveable { mutableStateOf(emptyList<String>()) }
        LaunchedEffect(view.said, joining) {
            val fresh = view.said - heard.toSet()
            if (!joining && fresh.isNotEmpty()) toast = Toast(fresh.joinToString("\n"))
            heard = view.said
        }
        LaunchedEffect(toast) {
            if (toast != null) {
                delay(TOAST_MILLIS)
                toast = null
            }
        }

        Box(Modifier.fillMaxSize().background(palette.bg).windowInsetsPadding(WindowInsets.safeDrawing)) {
            if (joining) {
                JoinScreen(
                    phone = phone,
                    said = view.said.lastOrNull(),
                    deviceName = deviceName,
                    scanner = scanner,
                    onContinue = {
                        view = phone.view
                        joining = false
                    },
                )
            } else {
                // Under a page that came in whole, nothing is in sight.
                val underPage = covered(page != null || alone != null)
                val underSettings = covered(settings || (updating && updates != null))
                CompositionLocalProvider(LocalInSight provides !(underPage || underSettings)) {
                    Main(
                        phone = phone,
                        view = view,
                        zone = zone,
                        now = now,
                        tab = tab,
                        onTab = { tab = it },
                        onSettings = { settings = true },
                        onNewSession = { newSession = true },
                        onOpenSession = { machine, agent ->
                            onOpenSession(machine, agent)
                            page = SessionKey(machine, agent)
                        },
                        sharing = carried.isNotEmpty(),
                        onDiscard = {
                            carried = emptyList()
                            onSharedPlaced()
                        },
                        onToast = { toast = Toast(it) },
                        updates = updates,
                        onUpdate = { updating = true },
                        onDocument = { machine, agent, document, over ->
                            if (over) {
                                onOpenSession(machine, agent)
                                asked = document
                                page = SessionKey(machine, agent)
                            } else {
                                alone = Alone(machine, agent, Reading(document))
                            }
                        },
                    )
                }
                AnimatedVisibility(
                    visible = alone != null,
                    enter = slideInHorizontally(Motion.spec(Motion.PANEL)) { it },
                    exit = slideOutHorizontally(Motion.spec(Motion.PANEL)) { it },
                ) {
                    shownAlone?.let { shown ->
                        val machine = view.machines.firstOrNull { it.name == shown.machine }
                        val document = shown.reading.document
                        val opening = Opening(
                            readOnly = view.role == "viewer",
                            busy = emptySet(),
                            isLocal = phone::isLocal,
                            open = { _, run, url, _ ->
                                if (!phone.isLocal(url)) {
                                    tunnels.browse(url)
                                } else {
                                    scope.launch {
                                        try {
                                            tunnels.keepForBrowser(phone.openAddress(shown.machine, run, url, true))
                                        } catch (refused: PhoneException) {
                                            toast = Toast("Not opened: ${refused.why}")
                                        }
                                    }
                                }
                            },
                            close = {},
                            file = { toast = Toast("Not opened: ${it.refused}") },
                        )
                        DocumentPage(
                            phone = phone,
                            machine = shown.machine,
                            reading = shown.reading,
                            listed = remember(document, view.documentsChanged) { phone.knownDocument(shown.machine, document)?.document },
                            open = alone != null,
                            online = machine?.state == MachineState.Online,
                            readOnly = view.role == "viewer",
                            zone = zone,
                            now = now,
                            unreachable = if (view.hub.isEmpty()) offlineSentence(shown.machine, machine, zone) else "${shown.machine} is not reachable",
                            whom = "Sessions",
                            agent = shown.agent,
                            onLook = { look -> alone = alone?.copy(reading = Reading(document, look)) },
                            onQuote = null,
                            onLink = { url -> opening.follow("document:$url", url) },
                            onToast = { toast = Toast(it) },
                            onDone = { toast = Toast(it, failed = false) },
                            onClose = { alone = null },
                        )
                    }
                }
                NewSessionSheet(
                    visible = newSession && view.role != "viewer",
                    phone = phone,
                    view = view,
                    zone = zone,
                    onClose = { newSession = false },
                    onStarted = { machine, agent ->
                        newSession = false
                        onOpenSession(machine, agent)
                        page = SessionKey(machine, agent)
                    },
                )
                AnimatedVisibility(
                    visible = page != null,
                    enter = slideInHorizontally(Motion.spec(Motion.PANEL)) { it / 4 } + fadeIn(Motion.spec(Motion.PANEL)),
                    exit = slideOutHorizontally(Motion.spec(Motion.PANEL)) { it / 4 } + fadeOut(Motion.spec(Motion.PANEL)),
                ) {
                    BackHandler { page = null }
                    // Another page in its place (a bot's, a session of its task) cross-fades in over
                    // the one leaving, which stays drawn as it was and follows nothing.
                    AnimatedContent(
                        targetState = shownPage,
                        // The page leaving stays whole under the one fading in, then goes: Main never
                        // shows through.
                        transitionSpec = {
                            fadeIn(Motion.spec(Motion.PANEL)) togetherWith fadeOut(Motion.spec(Motion.PRESS, delay = Motion.PANEL))
                        },
                        label = "page",
                    ) { key ->
                        if (key == null) return@AnimatedContent
                        val shown = key == page
                        if (shown) stillViews[key] = view
                        CompositionLocalProvider(LocalInSight provides !underSettings) {
                            SessionPage(
                                phone = phone,
                                view = if (shown) view else stillViews[key] ?: view,
                                key = key,
                                zone = zone,
                                pictures = pictures,
                                carried = carried,
                                onCarried = {
                                    carried = emptyList()
                                    onSharedPlaced()
                                },
                                onToast = { toast = Toast(it) },
                                onDone = { toast = Toast(it, failed = false) },
                                onBack = { page = null },
                                tunnels = tunnels,
                                now = now,
                                onOpenSession = { machine, agent ->
                                    onOpenSession(machine, agent)
                                    page = SessionKey(machine, agent)
                                },
                                follows = shown,
                                document = asked.takeIf { shown },
                                onDocumentOpened = { asked = null },
                            )
                        }
                    }
                }
                AnimatedVisibility(
                    visible = settings,
                    enter = slideInHorizontally(Motion.spec(Motion.PANEL)) { it / 4 } + fadeIn(Motion.spec(Motion.PANEL)),
                    exit = slideOutHorizontally(Motion.spec(Motion.PANEL)) { it / 4 } + fadeOut(Motion.spec(Motion.PANEL)),
                ) {
                    BackHandler { settings = false }
                    SettingsScreen(
                        view = view,
                        background = background,
                        sounds = sounds,
                        updates = updates,
                        onUpdate = { updating = true },
                        onBack = { settings = false },
                        onRemove = {
                            scope.launch {
                                try {
                                    phone.leave()
                                    view = phone.view
                                } catch (refused: PhoneException) {
                                    toast = Toast(refused.why)
                                }
                            }
                        },
                    )
                }
                AnimatedVisibility(
                    visible = updating && updates != null,
                    enter = slideInHorizontally(Motion.spec(Motion.PANEL)) { it / 4 } + fadeIn(Motion.spec(Motion.PANEL)),
                    exit = slideOutHorizontally(Motion.spec(Motion.PANEL)) { it / 4 } + fadeOut(Motion.spec(Motion.PANEL)),
                ) {
                    BackHandler { updating = false }
                    if (updates != null) UpdatePage(updates, view.machines, onBack = { updating = false })
                }
                DocumentSendSheet(phone, onLink = tunnels::browse, onToast = { toast = Toast(it) }, onDone = { toast = Toast(it, failed = false) })
            }
            AsideSheet(phone, view.asides, onToast = { toast = Toast(it) }, onDone = { toast = Toast(it, failed = false) })
            // A result, as a toast: it comes in and goes out, and goes by itself.
            ToastOver(toast?.words, failed = toast?.failed != false)
        }
        // Over the whole window, the system's bars included, where the page keeps clear of them.
        PictureLayer(viewer)
        // Over the picture too: a region that is covered is not listened to.
        SaidRegion()
    }
}

private const val TOAST_MILLIS = 5_000L

/** Whether what is under a page is covered by it: once it came in whole, and no longer as it starts to leave. */
@Composable
internal fun covered(open: Boolean): Boolean {
    var whole by remember { mutableStateOf(open) }
    LaunchedEffect(open) {
        if (open) delay(Motion.PANEL.toLong())
        whole = open
    }
    return open && whole
}

/** The app's theme, what the screens hold the app's own update with, what a picture opens in, where its toast stands, and its voice. */
@Composable
private fun Themed(updates: UpdateModel?, viewer: PictureViewer, content: @Composable () -> Unit) {
    CompositionLocalProvider(
        LocalUncut provides (updates?.uncut ?: LocalUncut.current),
        LocalPictureViewer provides viewer,
        LocalToastPlace provides remember { ToastPlace() },
        LocalVoice provides remember { Voice() },
    ) { FlottilleTheme(content = content) }
}

@Composable
private fun Main(
    phone: Phone,
    view: org.flottille.core.PhoneView,
    zone: ZoneId,
    now: () -> Long,
    tab: Tab,
    onTab: (Tab) -> Unit,
    onSettings: () -> Unit,
    onNewSession: () -> Unit,
    onOpenSession: (String, String) -> Unit,
    sharing: Boolean,
    onDiscard: () -> Unit,
    onToast: (String) -> Unit,
    updates: UpdateModel?,
    onUpdate: () -> Unit,
    onDocument: (machine: String, agent: String, document: String, page: Boolean) -> Unit,
) {
    val palette = LocalPalette.current
    val banner = if (sharing) "Pick a session for the picture" else null
    Said(banner, atOnce = false)
    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = Space.Lg, vertical = Space.Sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Label(tab.label, style = Type.Title, modifier = Modifier.weight(1f))
            IconButton(Icons.Gear, "Settings", onSettings, modifier = Modifier.testTag("open-settings"))
        }
        // A picture shared to the app waits for the session it goes to.
        Row(
            Modifier.fillMaxWidth().padding(horizontal = Space.Lg),
            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Message(
                banner,
                modifier = Modifier.weight(1f),
                tag = "share-banner",
                failed = false,
            )
            AnimatedVisibility(sharing, enter = fadeIn(Motion.spec(Motion.ENTER)), exit = fadeOut(Motion.spec(Motion.HOVER))) {
                FButton("Discard", onDiscard, kind = ButtonKind.Ghost, modifier = Modifier.testTag("share-discard"))
            }
        }
        // The next version, on the first page only.
        if (updates != null) {
            AnimatedVisibility(
                tab == Tab.NeedsYou,
                enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
                exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
            ) { UpdateLine(updates, onUpdate, Modifier.padding(horizontal = Space.Lg)) }
        }
        Box(Modifier.weight(1f)) {
            AnimatedContent(
                targetState = tab,
                transitionSpec = { fadeIn(Motion.spec(Motion.ENTER)) togetherWith fadeOut(Motion.spec(Motion.HOVER)) },
                label = "tab",
            ) { shown ->
                when (shown) {
                    Tab.NeedsYou -> NeedsYouScreen(phone, view, onOpenSession, onToast)
                    Tab.Sessions -> SessionsScreen(view, zone, now, onOpenSession, onNewSession.takeIf { view.role != "viewer" }, phone, onDocument)
                    Tab.Machines -> MachinesScreen(view, zone)
                }
            }
        }
        Row(
            Modifier.fillMaxWidth().background(palette.side).padding(Space.Xs),
            horizontalArrangement = Arrangement.SpaceEvenly,
        ) {
            Tab.entries.forEach { entry ->
                TabButton(entry, selected = entry == tab, modifier = Modifier.weight(1f)) {
                    onTab(entry)
                }
            }
        }
    }
}

@Composable
private fun TabButton(entry: Tab, selected: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val palette = LocalPalette.current
    val fill by animateColorAsState(if (selected) palette.sel else palette.side, Motion.spec(Motion.PANEL), label = "tab fill")
    val ink by animateColorAsState(if (selected) palette.text else palette.mute, Motion.spec(Motion.PANEL), label = "tab ink")
    Box(
        modifier
            .padding(Space.Xs)
            .background(fill, RoundedCornerShape(10.dp))
            .testTag("tab:${entry.tag}")
            .semantics { this.selected = selected }
            .clickable(role = Role.Tab, indication = null, interactionSource = remember { MutableInteractionSource() }, onClick = onClick)
            .padding(vertical = Space.Sm),
        contentAlignment = Alignment.Center,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
            TabIcon(entry, ink, Modifier.size(20.dp).testTag("tab-icon:${entry.tag}"))
            Label(entry.label, style = Type.Label, color = ink)
        }
    }
}

/**
 * A destination's icon, drawn in its ink (which moves with the selection): a bell for Needs you,
 * lines of a list for Sessions, a screen on its stand for Machines.
 */
@Composable
private fun TabIcon(entry: Tab, ink: Color, modifier: Modifier) {
    Canvas(modifier) {
        val w = size.width
        val h = size.height
        val stroke = Stroke(width = w * 0.09f, cap = StrokeCap.Round, join = StrokeJoin.Round)
        when (entry) {
            Tab.NeedsYou -> {
                val bell = Path().apply {
                    moveTo(w * 0.18f, h * 0.74f)
                    lineTo(w * 0.82f, h * 0.74f)
                    cubicTo(w * 0.72f, h * 0.62f, w * 0.74f, h * 0.5f, w * 0.74f, h * 0.42f)
                    cubicTo(w * 0.74f, h * 0.24f, w * 0.62f, h * 0.14f, w * 0.5f, h * 0.14f)
                    cubicTo(w * 0.38f, h * 0.14f, w * 0.26f, h * 0.24f, w * 0.26f, h * 0.42f)
                    cubicTo(w * 0.26f, h * 0.5f, w * 0.28f, h * 0.62f, w * 0.18f, h * 0.74f)
                    close()
                }
                drawPath(bell, ink, style = stroke)
                drawLine(ink, Offset(w * 0.42f, h * 0.88f), Offset(w * 0.58f, h * 0.88f), stroke.width, StrokeCap.Round)
            }
            Tab.Sessions -> listOf(0.25f, 0.5f, 0.75f).forEach { y ->
                drawCircle(ink, w * 0.06f, Offset(w * 0.16f, h * y))
                drawLine(ink, Offset(w * 0.34f, h * y), Offset(w * 0.86f, h * y), stroke.width, StrokeCap.Round)
            }
            Tab.Machines -> {
                drawRoundRect(ink, Offset(w * 0.12f, h * 0.16f), Size(w * 0.76f, h * 0.52f), CornerRadius(w * 0.08f), style = stroke)
                drawLine(ink, Offset(w * 0.5f, h * 0.68f), Offset(w * 0.5f, h * 0.84f), stroke.width, StrokeCap.Round)
                drawLine(ink, Offset(w * 0.32f, h * 0.86f), Offset(w * 0.68f, h * 0.86f), stroke.width, StrokeCap.Round)
            }
        }
    }
}
