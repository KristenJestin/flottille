package org.flottille.app

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.flottille.app.ui.Entrance
import org.flottille.app.ui.Height
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.Child

/** The mark of an agent of the tree: amber while it waits for the user, a hollow ring once ended, else running. */
@Composable
private fun TreeMark(waits: Boolean, ended: Boolean) {
    val palette = LocalPalette.current
    val colour by animateColorAsState(
        when {
            waits -> palette.wait
            ended -> palette.faint
            else -> palette.run
        },
        Motion.spec(Motion.PANEL),
        label = "tree mark",
    )
    Box(Modifier.size(18.dp), contentAlignment = Alignment.Center) {
        Box(
            Modifier
                .size(9.dp)
                .border(BorderStroke(1.5.dp, colour), CircleShape)
                .background(if (ended) colour.copy(alpha = 0f) else colour, CircleShape),
        )
    }
}

/** One agent of the tree, indented under its parent with the window's connector. */
@Composable
private fun TreeRow(title: String, line: String, depth: Int, waits: Boolean, ended: Boolean, tag: String) {
    val palette = LocalPalette.current
    val indent = 20 + depth * 24
    Row(
        Modifier
            .fillMaxWidth()
            .testTag(tag)
            .drawBehind {
                if (depth > 0) {
                    val x = (indent - 16).dp.toPx()
                    val stroke = 1.5.dp.toPx()
                    drawLine(palette.line2, androidx.compose.ui.geometry.Offset(x, 0f), androidx.compose.ui.geometry.Offset(x, size.height / 2), stroke)
                    drawLine(palette.line2, androidx.compose.ui.geometry.Offset(x, size.height / 2), androidx.compose.ui.geometry.Offset(x + 10.dp.toPx(), size.height / 2), stroke)
                }
            }
            .padding(start = indent.dp, end = Space.Xl, top = Space.Sm, bottom = Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(Space.Snug),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        TreeMark(waits, ended)
        Column(Modifier.weight(1f)) {
            BasicText(title, style = Type.Body.copy(fontWeight = FontWeight.Medium, color = palette.text), maxLines = 1, overflow = TextOverflow.Ellipsis)
            BasicText(
                if (waits) "waits for you · $line" else line,
                style = Type.Small.copy(color = if (waits) palette.waitInk else palette.faint),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/**
 * The session's tree in its panel, read only: the pilot, then its children and grandchildren with
 * what each does; the ended ones folded under one line until a tap.
 */
@Composable
internal fun TreeRows(title: String, agent: String, working: Boolean, children: List<Child>, waiting: Set<String>) {
    val palette = LocalPalette.current
    val isEnded = { child: Child -> child.doing.startsWith("ended") || child.doing.startsWith("failed") }
    val (ended, live) = children.partition(isEnded)
    var showEnded by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState())) {
        Entrance(0) { TreeRow(title, if (working) "this session · working" else "this session", 0, agent in waiting, false, "tree-pilot") }
        live.forEachIndexed { index, child ->
            Entrance(index + 1) {
                TreeRow(child.title.ifEmpty { child.agent }, child.doing, child.depth.coerceIn(1, 2), child.agent in waiting, false, "child:${child.agent}")
            }
        }
        if (ended.isNotEmpty()) {
            val source = remember { MutableInteractionSource() }
            Entrance(live.size + 1) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .background(pressedFill(source))
                        .testTag("tree-ended")
                        .clickable(role = Role.Button, indication = null, interactionSource = source) { showEnded = !showEnded }
                        .heightIn(min = Height.Target)
                        .padding(start = 44.dp, end = Space.Xl, top = Space.Snug, bottom = Space.Snug),
                    horizontalArrangement = Arrangement.spacedBy(Space.Sm),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Chevron(showEnded)
                    Label("Ended", style = Type.Label, color = palette.mute)
                    Label("${ended.size}", style = Type.Small, color = palette.faint)
                }
            }
            AnimatedVisibility(
                visible = showEnded,
                enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.PANEL)),
                exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
            ) {
                Column {
                    ended.forEach { child ->
                        TreeRow(child.title.ifEmpty { child.agent }, child.doing, 1, false, true, "child:${child.agent}")
                    }
                }
            }
        }
    }
}
