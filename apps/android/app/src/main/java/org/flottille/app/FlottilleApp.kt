package org.flottille.app

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import java.time.ZoneId
import kotlinx.coroutines.delay
import org.flottille.app.ui.FlottilleTheme
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.LocalToasts
import org.flottille.app.ui.LocalVoice
import org.flottille.app.ui.LocalWaiting
import org.flottille.app.ui.Motion
import org.flottille.app.ui.PageStack
import org.flottille.app.ui.Pages
import org.flottille.app.ui.SaidRegion
import org.flottille.app.ui.ToastStack
import org.flottille.app.ui.Toasts
import org.flottille.app.ui.Voice
import org.flottille.core.Phone
import org.flottille.core.Picture

/**
 * The app (`docs/remote.md`, "The Android app"). A phone that joined no hub is asked to connect to
 * one; one that did opens on [Home], one list of the bots and the sessions of every machine. The view is the core's, followed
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
        val toasts = LocalToasts.current
        val pages = rememberSaveable(saver = Pages.Saver) { if (open != null) Pages(view.pageOf(open)) else Pages() }
        // A notification's session comes straight over the first page, whatever was open.
        LaunchedEffect(open) {
            if (open != null) {
                pages.openFromHome(app.view.pageOf(open))
                viewer.close()
                onOpened()
            }
        }
        // The app opens on the default bot's page (`docs/bots.md`), once its machine listed it,
        // unless the user went somewhere first; with no default bot it stays on the first page.
        var settled by rememberSaveable { mutableStateOf(open != null) }
        LaunchedEffect(pages.top) { if (pages.top != null) settled = true }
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

        CompositionLocalProvider(LocalApp provides app, LocalWaiting provides view.waitingPages().size) {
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
                PageStack(pages) { Home(app) }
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
