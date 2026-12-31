package org.flottille.app

import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import org.flottille.app.ui.Entrance
import org.flottille.app.ui.FillColour
import org.flottille.app.ui.Height
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.Ask

/** The names of the modes, and what each lets the agents do. */
private val Modes = listOf(
    Triple("ask", "Ask", "Every call that changes something asks you."),
    Triple("auto", "Auto", "A judge allows what is safe; the rest asks you."),
    Triple("full", "Full", "Your own terminal: its commands are confined in no way, with your keys and sign-ins."),
)

/** The mode, one control: its name, in the alarm colour in Full; a tap opens the choices. */
@Composable
internal fun ModeChip(mode: String, onOpen: () -> Unit, modifier: Modifier = Modifier) {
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
            .background(fill, CircleShape)
            .border(BorderStroke(1.dp, ring), CircleShape)
            .testTag("mode")
            .semantics { set(FillColour, fill) }
            .clickable(role = Role.Button, indication = null, interactionSource = source, onClick = onOpen)
            .heightIn(min = Height.Target)
            .padding(start = Space.Md, end = Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(Space.Tight),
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
internal fun ModeChoices(mode: String, onChoose: (String) -> Unit) {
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
                        .padding(horizontal = Space.Xl, vertical = Space.Md),
                    horizontalArrangement = Arrangement.spacedBy(Space.Md),
                    verticalAlignment = Alignment.Top,
                ) {
                    Box(Modifier.padding(top = Space.Hair).size(18.dp).border(BorderStroke(1.5.dp, ring), CircleShape), contentAlignment = Alignment.Center) {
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
            "Applies to this session, its helpers and its child sessions. Full asks you to confirm it.",
            style = Type.Small,
            color = palette.faint,
            modifier = Modifier.padding(horizontal = Space.Xl, vertical = Space.Sm),
        )
    }
}
