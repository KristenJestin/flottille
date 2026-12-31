package org.flottille.app

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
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
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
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
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.FButton
import org.flottille.app.ui.FlottilleTheme
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPages
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.LocalToasts
import org.flottille.app.ui.LocalVoice
import org.flottille.app.ui.Message
import org.flottille.app.ui.Motion
import org.flottille.app.ui.PageStack
import org.flottille.app.ui.Pages
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Said
import org.flottille.app.ui.SaidRegion
import org.flottille.app.ui.Space
import org.flottille.app.ui.ToastStack
import org.flottille.app.ui.Toasts
import org.flottille.app.ui.Type
import org.flottille.app.ui.Voice
import org.flottille.core.Phone
import org.flottille.core.Picture

/** The bottom bar's destinations (`docs/remote.md`, "The Android app"); the app opens on the first. */
private enum class Tab(val label: String, val tag: String) {
    NeedsYou("Needs you", "needs-you"),
    Sessions("Sessions", "sessions"),
    Machines("Machines", "machines"),
}

/**
 * The app (`docs/remote.md`, "The Android app"). A phone that joined no hub is asked to connect to
 * one; one that did opens on Needs you (what waits for the user on every machine), and has its
 * sessions (one list, every machine), its machines and Settings. The view is the core's, followed
 * while the app is on screen; the screens compute nothing of their own. What opens over the first page is
 * a page of its own (`ui/Pages.kt`): a session's or a bot's ([SessionKey]), Settings, a new session.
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
        val scope = rememberCoroutineScope()
        val placed by rememberUpdatedState(onSharedPlaced)
        val app = remember(phone, updates) {
            App(phone, zone, now, pictures, tunnels, background, sounds, updates, scope, onOpenSession) { placed() }
        }
        app.shares(shared)
        val view = app.view
        // Joining ends when the user says so (the result is shown first), and starts again when the
        // phone is no member: it was removed.
        var joining by rememberSaveable { mutableStateOf(!phone.view.joined) }
        var tab by rememberSaveable { mutableStateOf(Tab.NeedsYou) }
        val toasts = LocalToasts.current
        val pages = rememberSaveable(saver = Pages.Saver) { if (open != null) Pages(open) else Pages() }
        // A notification's session comes straight over the first page, whatever was open.
        LaunchedEffect(open) {
            if (open != null) {
                pages.openFromHome(open)
                viewer.close()
                onOpened()
            }
        }
        // The app opens on the default bot's page (`docs/bots.md`), once its machine listed it,
        // unless the user went somewhere first; with no default bot it stays on Needs you.
        var settled by rememberSaveable { mutableStateOf(open != null) }
        LaunchedEffect(pages.top, tab) { if (pages.top != null || tab != Tab.NeedsYou) settled = true }
        LaunchedEffect(view.bots) {
            if (!settled) {
                view.bots.firstOrNull { it.default }?.let {
                    settled = true
                    pages.open(SessionKey(it.machine, it.bot))
                }
            }
        }

        // Connected while the app is on screen; the screens draw what the core says.
        LaunchedEffect(phone, view.joined) {
            lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
                phone.views().collect { app.view = it }
            }
        }
        LaunchedEffect(view.joined) {
            if (!view.joined) {
                joining = true
                pages.clear()
                Drafts(context).clear()
            }
        }
        // What of a share could not be taken is said once, as the other results are.
        LaunchedEffect(sharedNote) { if (sharedNote != null) toasts.say(sharedNote) }
        // What the core says is on the join screen until the phone is joined, then a toast, each
        // sentence once: each says something the phone could not do.
        var heard by rememberSaveable { mutableStateOf(emptyList<String>()) }
        LaunchedEffect(view.said, joining) {
            val fresh = view.said - heard.toSet()
            if (!joining && fresh.isNotEmpty()) toasts.say(fresh.joinToString("\n"))
            heard = view.said
        }

        CompositionLocalProvider(LocalApp provides app) {
            if (joining) {
                Box(Modifier.fillMaxSize().background(palette.bg).windowInsetsPadding(WindowInsets.safeDrawing)) {
                    JoinScreen(
                        phone = phone,
                        said = view.said.lastOrNull(),
                        deviceName = deviceName,
                        scanner = scanner,
                        onContinue = {
                            app.view = phone.view
                            joining = false
                        },
                    )
                }
            } else {
                PageStack(pages) { Main(app, tab, onTab = { tab = it }) }
            }
            // The results, as toasts, over every page and every sheet: each comes in and goes out, and goes by itself.
            Box(Modifier.windowInsetsPadding(WindowInsets.safeDrawing)) { ToastStack() }
        }
        // Over the whole window, the system's bars included, where the page keeps clear of them.
        PictureLayer(viewer)
        // Over the picture too: a region that is covered is not listened to.
        SaidRegion()
    }
}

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

/** The app's theme, what the screens hold the app's own update with, what a picture opens in, its toasts, and its voice. */
@Composable
private fun Themed(updates: UpdateModel?, viewer: PictureViewer, content: @Composable () -> Unit) {
    CompositionLocalProvider(
        LocalUncut provides (updates?.uncut ?: LocalUncut.current),
        LocalPictureViewer provides viewer,
        LocalToasts provides remember { Toasts() },
        LocalVoice provides remember { Voice() },
    ) { FlottilleTheme(content = content) }
}

@Composable
private fun Main(app: App, tab: Tab, onTab: (Tab) -> Unit) {
    val palette = LocalPalette.current
    val pages = LocalPages.current
    val toasts = LocalToasts.current
    val view = app.view
    val updates = app.updates
    val openSession = { machine: String, agent: String ->
        app.onOpenSession(machine, agent)
        pages.open(SessionKey(machine, agent))
    }
    val sharing = app.carried.isNotEmpty()
    val banner = if (sharing) "Pick a session for the picture" else null
    Said(banner, atOnce = false)
    Column(Modifier.fillMaxSize().background(palette.side)) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = Space.Lg, vertical = Space.Sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Label(tab.label, style = Type.Title, modifier = Modifier.weight(1f))
            IconButton(Icons.Gear, "Settings", { pages.open(SettingsPage) }, modifier = Modifier.testTag("open-settings"))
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
                FButton("Discard", app::placed, kind = ButtonKind.Ghost, modifier = Modifier.testTag("share-discard"))
            }
        }
        // The next version, on the first page only.
        if (updates != null) {
            AnimatedVisibility(
                tab == Tab.NeedsYou,
                enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
                exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
            ) { UpdateLine(updates, { pages.open(UpdatesPage) }, Modifier.padding(horizontal = Space.Lg)) }
        }
        Box(Modifier.weight(1f)) {
            AnimatedContent(
                targetState = tab,
                transitionSpec = { fadeIn(Motion.spec(Motion.ENTER)) togetherWith fadeOut(Motion.spec(Motion.HOVER)) },
                label = "tab",
            ) { shown ->
                when (shown) {
                    Tab.NeedsYou -> NeedsYouScreen(app.phone, view, openSession, { toasts.say(it) })
                    Tab.Sessions -> SessionsScreen(view, app.zone, app.now, openSession, { pages.open(NewSessionPage) }.takeIf { view.role != "viewer" }, app.phone)
                    Tab.Machines -> MachinesScreen(view, app.zone)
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
            .background(fill, RoundedCornerShape(Radius.Choice))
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

/** A destination's icon, in its ink, which moves with the selection. */
@Composable
private fun TabIcon(entry: Tab, ink: Color, modifier: Modifier) {
    val icon = when (entry) {
        Tab.NeedsYou -> Icons.Bell
        Tab.Sessions -> Icons.List
        Tab.Machines -> Icons.Machines
    }
    Glyph(icon, ink, modifier)
}
