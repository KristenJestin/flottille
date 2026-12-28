package org.flottille.app.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** Words for a screen reader, [atOnce] over what is being said, or after it. */
internal class Words(val text: String, val atOnce: Boolean)

/** What the app has a screen reader say now: the last words that came, whichever screen they are of. */
class Voice {
    internal var now by mutableStateOf<Words?>(null)
}

/** The app's [Voice]. */
val LocalVoice = staticCompositionLocalOf { Voice() }

/**
 * Has a screen reader say [words] as they come (#2594, #2601): a refusal [atOnce], the rest after what
 * is being said. It draws nothing and is no element of the screen. It stands where the words are kept,
 * not in a row of a list, which would say them again as it is scrolled back in sight.
 */
@Composable
fun Said(words: String?, atOnce: Boolean = true) {
    val voice = LocalVoice.current
    DisposableEffect(voice, words) {
        val mine = words?.let { Words(it, atOnce) }
        if (mine != null) voice.now = mine
        onDispose { if (voice.now === mine) voice.now = null }
    }
}

/**
 * The one region of the app that a screen reader listens to, over every screen. It is always there, as
 * only a change of a region already there is announced; and apart from what it speaks of, as a message
 * that unfolds, folds away or moves would be announced again each time.
 */
@Composable
internal fun SaidRegion() {
    val voice = LocalVoice.current
    val now = voice.now
    // Said, they are read where they are drawn, not here a second time.
    LaunchedEffect(now) {
        if (now != null) {
            delay(SAID_MILLIS)
            voice.now = null
        }
    }
    Box(
        // Nothing is drawn, but a region with no size is no region.
        Modifier.size(1.dp).semantics {
            liveRegion = if (now?.atOnce == true) LiveRegionMode.Assertive else LiveRegionMode.Polite
            if (now != null) contentDescription = now.text
        },
    )
}

/** How long the region holds what it says: as long as a toast stays. */
private const val SAID_MILLIS = 5_000L
