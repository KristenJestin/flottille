package org.flottille.app

import android.os.SystemClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withTimeoutOrNull

/** What the update waits for: a value, whose words are the page's (`UpdatePage.kt`). */
enum class Until {
    /** A message goes, a new session's first one too. */
    Sent,

    /** An answer goes. */
    Answered,

    /** A message goes with its files. */
    File,

    /** Something is written, or a picture taken, that would be cut, or lost. */
    Written,

    /** What another app shared waits for the session it goes to. */
    Placed,
}

/**
 * What an update must not cut, since Android ends the app to install it (`docs/remote.md`, "The app's
 * update"): what goes to a machine, and what is written and not kept. The update waits until nothing
 * is held, then closes the way: what would go meanwhile waits for the update that failed, or goes from
 * the next version, its words kept.
 *
 * It is closed only [settleMs] after the last thing was let go: a screen made again (a rotation, another
 * theme, a split screen) lets go of what it holds, and holds it again at once.
 */
class Uncut(private val settleMs: Long = 1_000, private val clock: () -> Long = SystemClock::elapsedRealtime) {
    /** One thing held, and what ends it. */
    private class Held(val until: Until)

    private data class Now(val held: List<Held> = emptyList(), val closed: Boolean = false, val freed: Long? = null)

    private val now = MutableStateFlow(Now())

    /** Holds the update until what is returned is closed. */
    fun hold(until: Until): AutoCloseable {
        val held = Held(until)
        now.update { it.copy(held = it.held + held) }
        return AutoCloseable { release(held) }
    }

    /** Runs [block], which sends something: the update waits for its end, and it waits for one that installs. */
    suspend fun <T> going(until: Until, block: suspend () -> T): T {
        val held = Held(until)
        try {
            // Android that never answers does not keep what the user sends.
            withTimeoutOrNull(CLOSED_MS) {
                now.first { !it.closed && now.compareAndSet(it, it.copy(held = it.held + held)) }
            } ?: now.update { it.copy(held = it.held + held) }
            return block()
        } finally {
            release(held)
        }
    }

    private fun release(held: Held) = now.update { said -> said.copy(held = said.held.filter { it !== held }, freed = clock()) }

    private var picking: AutoCloseable? = null

    /**
     * The camera, the gallery or the files opened: held until [picked]. It is the process's, not the
     * activity's, which Android may end and make again behind the camera.
     */
    fun picks() {
        val last = picking
        picking = hold(Until.Written)
        last?.close()
    }

    /** What was picked is in, or was given up. */
    fun picked() {
        picking?.close()
        picking = null
    }

    /** Closes the way once nothing is held; [waits] is told what it waits for, each time it changes. */
    suspend fun close(waits: (until: Until) -> Unit) {
        while (true) {
            val free = now.first { seen ->
                // The last that began: a message sent, not the pictures it holds.
                seen.held.lastOrNull()?.let { waits(it.until) }
                seen.held.isEmpty()
            }
            if (free.freed != null) delay((free.freed + settleMs - clock()).coerceIn(0, settleMs))
            // Held again, or held and let go, since: not yet.
            if (now.compareAndSet(free, free.copy(closed = true))) return
        }
    }

    fun reopen() = now.update { it.copy(closed = false) }

    companion object {
        /** The most that what the user sends waits for an installation. */
        const val CLOSED_MS = 30_000L
    }
}

/** What the app's update must not cut; nothing waits for it in a build that never updates itself. */
val LocalUncut = staticCompositionLocalOf { Uncut() }

/** How long after the last word written or dictated the user is taken to be done. */
const val WRITING_MS = 5_000L

/**
 * While [held], the update waits: what is here is on the phone nowhere else. It reads the state itself,
 * not what is drawn of it: nothing is drawn while the app is in the background, where what was sent
 * lets go all the same.
 */
@Composable
fun Holding(until: Until, held: () -> Boolean) {
    val uncut = LocalUncut.current
    val holds by rememberUpdatedState(held)
    LaunchedEffect(uncut, until) {
        var hold: AutoCloseable? = null
        try {
            snapshotFlow { holds() }.collect { on ->
                hold?.close()
                hold = if (on) uncut.hold(until) else null
            }
        } finally {
            hold?.close()
        }
    }
}

/** While [words] change, typed or dictated, the update waits: they are kept, the user's sentence is not. */
@Composable
fun Writing(words: String) {
    val uncut = LocalUncut.current
    val last = remember { arrayOf(words) }
    LaunchedEffect(words) {
        if (words == last[0]) return@LaunchedEffect
        last[0] = words
        if (words.isNotEmpty()) uncut.hold(Until.Written).use { delay(WRITING_MS) }
    }
}
