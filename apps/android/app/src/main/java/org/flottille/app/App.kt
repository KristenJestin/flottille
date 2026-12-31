package org.flottille.app

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import java.time.ZoneId
import kotlinx.coroutines.CoroutineScope
import org.flottille.core.Phone
import org.flottille.core.Picture

/**
 * What every page finds at hand ([LocalApp]), so that one is opened with what it shows alone: the core and
 * what the phone gives. [scope] is the app's, for what goes on once its page is left.
 */
@Stable
class App(
    val phone: Phone,
    val zone: ZoneId,
    val now: () -> Long,
    val pictures: PictureSource,
    val tunnels: TunnelHost,
    val background: Background,
    val sounds: NotifySounds,
    val updates: UpdateModel?,
    val scope: CoroutineScope,
    /** Told of each session whose page is opened. */
    val onOpenSession: (machine: String, agent: String) -> Unit,
    private val onSharedPlaced: () -> Unit,
) {
    /** What the core says now. */
    var view by mutableStateOf(phone.view)

    /** The pictures shared to the app, which wait for the user to say where they go: never sent unasked. */
    var carried by mutableStateOf(emptyList<Picture>())
        private set
    private var shared: List<Picture>? = null

    fun shares(pictures: List<Picture>) {
        if (pictures === shared) return
        shared = pictures
        carried = pictures
    }

    /** They are in a session's composer, or given up. */
    fun placed() {
        carried = emptyList()
        onSharedPlaced()
    }
}

val LocalApp = staticCompositionLocalOf<App> { error("a page is drawn within the app") }
