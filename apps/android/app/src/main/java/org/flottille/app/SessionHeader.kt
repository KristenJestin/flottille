package org.flottille.app

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.input.key.key
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.time.ZoneId
import org.flottille.app.face.LocalInSight
import org.flottille.app.ui.Back
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Height
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Space
import org.flottille.app.ui.Tag
import org.flottille.app.ui.Type
import org.flottille.core.Blocked
import org.flottille.core.Conversation
import org.flottille.core.Phone

/**
 * What a session blocked by someone else waits on, under the top bar: who, what for, since when, and
 * that it comes back by itself. It unfolds and fades in, folds away and fades out; its words fade
 * as they change.
 */
@Composable
internal fun WaitLine(blocked: Blocked?, zone: ZoneId, now: Long) {
    val palette = LocalPalette.current
    var shown by remember { mutableStateOf(blocked) }
    if (blocked != null) shown = blocked
    AnimatedVisibility(
        visible = blocked != null,
        modifier = Modifier.testTag("blocked-fold"),
        enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
        exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
    ) {
        val wait = shown ?: return@AnimatedVisibility
        Row(
            Modifier
                .fillMaxWidth()
                .testTag("blocked")
                .semantics(mergeDescendants = true) {}
                .padding(horizontal = Space.Lg, vertical = Space.Sm),
            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Person(palette.away, Modifier.size(16.dp))
            Crossfade(wait.waitLine(now, zone) to wait.comesBack(), Modifier.weight(1f), animationSpec = Motion.spec(Motion.HOVER), label = "wait words") { (line, back) ->
                Column(verticalArrangement = Arrangement.spacedBy(Space.Hair)) {
                    BasicText(line, Modifier.testTag("blocked-words"), style = Type.Label.copy(color = palette.away, fontWeight = FontWeight.Medium))
                    Label(back, style = Type.Small, color = palette.faint)
                }
            }
        }
    }
}

/**
 * The top bar: Back, the session and where it runs, the mode's chip when the user may change it,
 * the tree's icon, its amber dot while an agent under the session waits for the user, and the
 * session's menu when it has one.
 */
@Composable
internal fun Header(
    phone: Phone,
    bot: org.flottille.core.Bot?,
    botMachine: Triple<org.flottille.core.Member?, Badge, String>?,
    listening: Boolean,
    inSight: Boolean,
    page: Conversation?,
    title: String,
    key: SessionKey,
    project: String?,
    readOnly: Boolean,
    onBack: () -> Unit,
    mode: String?,
    onMode: () -> Unit,
    waitingBelow: Boolean,
    onTree: (() -> Unit)?,
    onMenu: (() -> Unit)?,
    onRail: (() -> Unit)? = null,
    railTasks: Int = 0,
    railAgents: Int = 0,
    /** How many other lines of the first page wait for the user. */
    waiting: Int = 0,
    /** Where a bot works, from its name; none for a session. */
    onWhere: (() -> Unit)? = null,
) {
    val palette = LocalPalette.current
    val named = remember { MutableInteractionSource() }
    Row(
        Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(start = Space.Xs, end = Space.Xs).testTag("top-bar"),
        horizontalArrangement = Arrangement.spacedBy(Space.Hair),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Back(onBack, "page-back", waiting)
        // A frame of its face draws the face again and nothing else of the page.
        if (bot != null) {
            CompositionLocalProvider(LocalInSight provides (LocalInSight.current && inSight)) {
                BotAvatar(phone, bot, size = 46.dp, modifier = Modifier.padding(start = Space.Xs), listening = listening)
            }
        }
        Column(
            Modifier
                .weight(1f)
                .padding(start = Space.Xs)
                .then(
                    if (onWhere == null) {
                        Modifier
                    } else {
                        Modifier
                            .background(pressedFill(named), RoundedCornerShape(Radius.Line))
                            .clickable(named, indication = null, onClickLabel = "Where it works", role = Role.Button, onClick = onWhere)
                            .heightIn(min = Height.Target)
                            .testTag("page-title")
                    },
                ),
            verticalArrangement = Arrangement.Center,
        ) {
            // What it is about changes: the words fade to the new ones, as its row's do.
            Crossfade(title.ifEmpty { "Session" }, animationSpec = Motion.spec(Motion.HOVER), label = "header words") {
                BasicText(
                    it,
                    if (onWhere == null) Modifier.testTag("page-title") else Modifier,
                    style = Type.Title.copy(color = palette.text),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            // A bot's state is its face's or its row's to say (#2112); its machine being off is its
            // machine mark's badge (#2101), whose description keeps the words.
            BasicText(
                bot?.where() ?: listOfNotNull(key.machine, project).joinToString(" · "),
                style = (if (bot == null) Type.Small else Type.Label).copy(color = palette.faint),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (botMachine != null) {
            val (member, badge, said) = botMachine
            MachineMark(member, badge, Modifier.padding(horizontal = Space.Xs).testTag("bot-page-machine"), size = 22.dp, said = said)
        }
        if (readOnly) Tag("View only")
        AnimatedVisibility(
            visible = mode != null,
            enter = fadeIn(Motion.spec(Motion.ENTER)) + scaleIn(Motion.spec(Motion.ENTER), initialScale = 0.8f),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + scaleOut(Motion.spec(Motion.HOVER), targetScale = 0.8f),
        ) {
            var shown by remember { mutableStateOf(mode.orEmpty()) }
            if (mode != null) shown = mode
            ModeChip(shown, onMode, Modifier.padding(horizontal = Space.Hair))
        }
        AnimatedVisibility(
            visible = onTree != null,
            enter = fadeIn(Motion.spec(Motion.ENTER)) + scaleIn(Motion.spec(Motion.ENTER), initialScale = 0.8f),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + scaleOut(Motion.spec(Motion.HOVER), targetScale = 0.8f),
        ) {
            Box {
                IconButton(Icons.Bot, "Agents", { onTree?.invoke() }, modifier = Modifier.testTag("open-tree"))
                val dot by animateFloatAsState(if (waitingBelow) 1f else 0f, Motion.spec(Motion.ENTER), label = "tree dot")
                Box(
                    Modifier
                        .align(Alignment.TopEnd)
                        .padding(top = Space.Snug, end = Space.Snug)
                        .size(7.dp)
                        .alpha(dot)
                        .background(palette.wait, CircleShape),
                )
            }
        }
        AnimatedVisibility(
            visible = onRail != null,
            enter = fadeIn(Motion.spec(Motion.ENTER)) + scaleIn(Motion.spec(Motion.ENTER), initialScale = 0.8f),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + scaleOut(Motion.spec(Motion.HOVER), targetScale = 0.8f),
        ) {
            // Its counts beside its icon, as the window's toggle says them while the rail is closed.
            val source = remember { MutableInteractionSource() }
            Row(
                Modifier
                    .heightIn(min = Height.Target)
                    .background(pressedFill(source), RoundedCornerShape(Radius.Line))
                    .testTag("open-rail")
                    .semantics(mergeDescendants = true) { contentDescription = "Show the rail: ${railCounts(railTasks, railAgents)}" }
                    .clickable(interactionSource = source, indication = null, role = Role.Button) { onRail?.invoke() }
                    .padding(horizontal = Space.Sm),
                horizontalArrangement = Arrangement.spacedBy(Space.Tight),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                // The prototype's: how many tasks, then the spinner and how many agents while some run.
                Glyph(Icons.List, palette.mute, size = 20.dp)
                Crossfade(railTasks, animationSpec = Motion.spec(Motion.HOVER), label = "rail tasks") {
                    Label("$it", Modifier.testTag("open-rail-tasks"), style = Type.Small, color = palette.mute)
                }
                AnimatedVisibility(
                    visible = railAgents > 0,
                    enter = fadeIn(Motion.spec(Motion.ENTER)) + expandHorizontally(Motion.spec(Motion.ENTER)),
                    exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkHorizontally(Motion.spec(Motion.PANEL)),
                ) {
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.Xs), verticalAlignment = Alignment.CenterVertically) {
                        Spinner()
                        Crossfade(railAgents, animationSpec = Motion.spec(Motion.HOVER), label = "rail agents") {
                            Label("$it", Modifier.testTag("open-rail-agents"), style = Type.Small, color = palette.mute)
                        }
                    }
                }
            }
        }
        AnimatedVisibility(
            visible = onMenu != null,
            enter = fadeIn(Motion.spec(Motion.ENTER)) + scaleIn(Motion.spec(Motion.ENTER), initialScale = 0.8f),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + scaleOut(Motion.spec(Motion.HOVER), targetScale = 0.8f),
        ) {
            if (bot != null) {
                IconButton(Icons.More, "Bot actions", { onMenu?.invoke() }, modifier = Modifier.testTag("open-bot-menu"))
            } else {
                IconButton(Icons.More, "Session actions", { onMenu?.invoke() }, modifier = Modifier.testTag("open-session-menu"))
            }
        }
    }
}
