package org.flottille.app.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** A result, said over the page: what [failed] in red, what went well as a quiet card. */
internal class Toast(val words: String, val failed: Boolean) {
    /** It unfolds as it comes and folds away as it leaves. */
    val shown = MutableTransitionState(false).apply { targetState = true }
    val leaving get() = !shown.targetState

    fun leave() {
        shown.targetState = false
    }
}

/** The app's toasts, the newest first, [MOST] at a time. */
class Toasts {
    internal val all = mutableStateListOf<Toast>()

    /** How high they are together now, as they unfold and fold away. */
    internal var height by mutableIntStateOf(0)

    /** Says [words] over the others; the same words already there make way for them, and so does the oldest. */
    fun say(words: String, failed: Boolean = true) {
        all.filter { it.words == words }.forEach { it.leave() }
        all.add(0, Toast(words, failed))
        all.filter { !it.leaving }.drop(MOST).forEach { it.leave() }
    }

    private companion object {
        const val MOST = 3
    }
}

/** The app's [Toasts]. */
val LocalToasts = staticCompositionLocalOf { Toasts() }

/** How long a toast stays, unless its cross takes it away. */
private const val TOAST_MILLIS = 5_000L

/**
 * The toasts at the top of the screen, one under the other, over whatever is there: each as wide as its
 * words, in the middle, so that a short one leaves the buttons at both ends of the page's head.
 */
@Composable
internal fun ToastStack(modifier: Modifier = Modifier) {
    val toasts = LocalToasts.current
    val palette = LocalPalette.current
    val shape = RoundedCornerShape(Radius.Card)
    Column(modifier.fillMaxWidth().testTag("toasts").padding(horizontal = Space.Md).onSizeChanged { toasts.height = it.height }, horizontalAlignment = Alignment.CenterHorizontally) {
        toasts.all.toList().forEach { toast ->
            key(toast) {
                LaunchedEffect(toast) {
                    delay(TOAST_MILLIS)
                    toast.leave()
                }
                if (toast.leaving && toast.shown.isIdle) LaunchedEffect(toast) { toasts.all.remove(toast) }
                AnimatedVisibility(
                    toast.shown,
                    // Not cut to what is unfolded: its shadow is around it.
                    enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER), clip = false),
                    exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL), clip = false),
                ) {
                    Box(Modifier.padding(top = Space.Sm)) {
                        MessageCard(
                            toast.words,
                            fill = if (toast.failed) palette.failBg else palette.card,
                            line = if (toast.failed) palette.failLine else palette.line,
                            ink = if (toast.failed) palette.fail else palette.text,
                            tag = "toast",
                            modifier = Modifier.shadow(14.dp, shape, ambientColor = palette.shade, spotColor = palette.shade),
                            onClose = toast::leave,
                        )
                    }
                }
                Said(toast.words.takeUnless { toast.leaving }, atOnce = toast.failed)
            }
        }
    }
}

/**
 * A panel at the bottom of the screen, [tallest] at most: one that would go under the toasts is
 * shorter while they are there, so its title and Close stay in sight.
 */
@Composable
internal fun Modifier.underToasts(tallest: Dp): Modifier {
    val toasts = LocalToasts.current
    return layout { measurable, constraints ->
        val most = minOf(tallest.roundToPx(), constraints.maxHeight - toasts.height).coerceAtLeast(0)
        val panel = measurable.measure(constraints.copy(minHeight = 0, maxHeight = most))
        layout(panel.width, panel.height) { panel.place(0, 0) }
    }
}
