package org.flottille.app

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withTimeoutOrNull

/** What the update waits for: a value, whose words are the card's (`UpdateCard.kt`). */
enum class Until {
    /** A message goes, with its files. */
    Sent,

    /** A session starts. */
    Started,

    /** An answer goes. */
    Answered,

    /** Something is written that would be cut, or lost. */
    Written,

    /** Pictures shared to the app wait for their session. */
    Placed,
}

/**
 * What an update must not cut, since Android ends the app to install it (`docs/remote.md`, "The app's
 * update"): what goes to a machine, and what is written and not kept. The update waits until nothing
 * is held, then closes the way: what would go meanwhile waits for the update that failed, or goes from
 * the next version, its words kept.
 */
class Uncut {
    /** One thing held, and what ends it. */
    private class Held(val until: Until)

    private data class Now(val held: List<Held> = emptyList(), val closed: Boolean = false)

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

    private fun release(held: Held) = now.update { said -> said.copy(held = said.held.filter { it !== held }) }

    /** Closes the way once nothing is held; [waits] is told what it waits for, each time it changes. */
    suspend fun close(waits: (until: Until) -> Unit) {
        now.first { seen ->
            // The last that began: a message sent, not the pictures it holds.
            seen.held.lastOrNull()?.let { waits(it.until) }
            seen.held.isEmpty() && now.compareAndSet(seen, seen.copy(closed = true))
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

/** While [held], the update waits: what is here is on the phone nowhere else. */
@Composable
fun Holding(until: Until, held: Boolean) {
    val uncut = LocalUncut.current
    DisposableEffect(uncut, held) {
        val hold = if (held) uncut.hold(until) else null
        onDispose { hold?.close() }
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
