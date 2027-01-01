package org.flottille.app

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.Entrance
import org.flottille.app.ui.FButton
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Height
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPages
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Message
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Said
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.app.ui.Unfolding
import org.flottille.core.MachineState

/** How long no machine answers before it is said: the phone links to them as it opens. */
private const val NO_ANSWER_MILLIS = 5_000L

/**
 * The first page (`docs/remote.md`, "The Android app"): one list, the bots then the user's sessions,
 * with Machines and Settings over it, Search and New session under the thumb. What waits for the user
 * is a dot on its line, whose page has it.
 */
@Composable
internal fun Home(app: App) {
    val palette = LocalPalette.current
    val pages = LocalPages.current
    val view = app.view
    val updates = app.updates
    val sharing = app.carried.isNotEmpty()
    val banner = if (sharing) "Pick a session for the picture" else null
    Said(banner, atOnce = false)
    Box(Modifier.fillMaxSize().background(palette.side).testTag("home")) {
        Column(Modifier.fillMaxSize()) {
            Row(
                Modifier.fillMaxWidth().padding(start = Space.Xl, end = Space.Sm, top = Space.Snug, bottom = Space.Tight),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Boat(palette.text)
                Label("Flottille", Modifier.weight(1f).padding(start = Space.Snug), Type.Brand)
                val older = view.machines.count { it.toUpdate }
                Box {
                    IconButton(Icons.Machines, if (older == 0) "Machines" else "Machines, $older to update", { pages.open(MachinesPage) }, Modifier.testTag("open-machines"))
                    OlderDot(older > 0, Modifier.align(Alignment.TopEnd))
                }
                IconButton(Icons.Gear, "Settings", { pages.open(SettingsPage) }, Modifier.testTag("open-settings"))
            }
            // A picture shared to the app waits for the session it goes to.
            Row(
                Modifier.fillMaxWidth().padding(horizontal = Space.Lg),
                horizontalArrangement = Arrangement.spacedBy(Space.Sm),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Message(banner, modifier = Modifier.weight(1f), tag = "share-banner", failed = false)
                AnimatedVisibility(sharing, enter = fadeIn(Motion.spec(Motion.ENTER)), exit = fadeOut(Motion.spec(Motion.HOVER))) {
                    FButton("Discard", app::placed, kind = ButtonKind.Ghost, modifier = Modifier.testTag("share-discard"))
                }
            }
            // The app's own next version.
            if (updates != null) UpdateLine(updates, { pages.open(UpdatesPage) }, Modifier.padding(horizontal = Space.Lg))
            Unanswered(app)
            Entrance(0, Modifier.weight(1f)) { HomeList(app) }
        }
        Thumb(onNew = { pages.open(NewSessionPage) }.takeIf { view.role != "viewer" })
    }
}

/** The dot of a machine that is to be updated, on the icon that leads to it. */
@Composable
private fun OlderDot(shown: Boolean, modifier: Modifier) {
    val palette = LocalPalette.current
    AnimatedVisibility(
        shown,
        modifier,
        enter = fadeIn(Motion.spec(Motion.ENTER)) + scaleIn(Motion.spec(Motion.ENTER), initialScale = 0.3f),
        exit = fadeOut(Motion.spec(Motion.HOVER)) + scaleOut(Motion.spec(Motion.HOVER), targetScale = 0.3f),
    ) {
        Box(Modifier.padding(top = Space.Sm, end = Space.Sm).size(8.dp).background(palette.wait, CircleShape).testTag("machines-older"))
    }
}

/** No machine at all, or none that answers: what it means, and the way out of it. */
@Composable
private fun Unanswered(app: App) {
    val palette = LocalPalette.current
    val pages = LocalPages.current
    val view = app.view
    val silent = view.machines.isNotEmpty() && view.machines.none { it.state == MachineState.Online }
    var said by remember { mutableStateOf(false) }
    LaunchedEffect(silent) {
        if (silent) delay(NO_ANSWER_MILLIS)
        said = silent
    }
    Unfolding(Unit.takeIf { said && silent }) {
        Column(
            Modifier
                .padding(horizontal = Space.Lg, vertical = Space.Xs)
                .fillMaxWidth()
                .background(palette.card, RoundedCornerShape(Radius.Card))
                .padding(start = Space.Lg, top = Space.Roomy, end = Space.Lg, bottom = Space.Sm)
                .testTag("no-machine-answers"),
        ) {
            Label("No machine answers", style = Type.Body.copy(fontWeight = Type.Title.fontWeight))
            Label("They are off, or this phone has no network. Nothing is lost: your bots are on them.", style = Type.Label, color = palette.mute)
            Row(Modifier.padding(top = Space.Sm), horizontalArrangement = Arrangement.spacedBy(Space.Sm)) {
                FButton("Try again", app.phone::networkChanged, Modifier.testTag("try-again"))
                FButton("See Machines", { pages.open(MachinesPage) }, Modifier.testTag("see-machines"), kind = ButtonKind.Ghost)
            }
        }
    }
}

/** A row inserted, removed or moved unfolds, folds away or slides, never jumps. */
private fun LazyItemScope.moves(): Modifier =
    Modifier.animateItem(fadeInSpec = Motion.spec(Motion.ENTER), placementSpec = Motion.spec(Motion.PANEL), fadeOutSpec = Motion.spec(Motion.HOVER))

@Composable
private fun HomeList(app: App) {
    val palette = LocalPalette.current
    val pages = LocalPages.current
    val context = LocalContext.current
    val view = app.view
    val folds = remember(context) { Folds(context) }
    val lines = homeLines(view, folds, app.zone)
    val at = rememberNow(app.now, app.zone)
    val limits = rememberLimits(app.phone, view, at, app.zone)
    val limited = limits.rows.associateBy { it.id }
    val waiting = view.waitingPages()
    val open = { machine: String, agent: String ->
        app.onOpenSession(machine, agent)
        pages.open(SessionKey(machine, agent))
    }
    LazyColumn(
        Modifier.fillMaxSize().testTag("home-list"),
        contentPadding = PaddingValues(top = Space.Tight, bottom = Height.Thumb + Space.Xxl + Space.Xl),
        verticalArrangement = Arrangement.spacedBy(Space.Hair),
    ) {
        // A usage limit several wait on is said once, over them all.
        items(limits.lines, key = { "limit:${it.key}" }) { LimitLineCard(it, moves()) }
        items(view.bots, key = { "bot:${it.machine}:${it.bot}" }) { bot ->
            BotRow(app, bot, at, limited[limitId(bot.machine, bot.bot)], waits = SessionKey(bot.machine, bot.bot) in waiting, moves()) { open(bot.machine, bot.bot) }
        }
        if (view.bots.isEmpty()) {
            item(key = "none") {
                Column(moves().padding(horizontal = Space.Xl, vertical = Space.Md).testTag("no-bot")) {
                    if (view.machines.isEmpty()) {
                        Label("No machine yet", style = Type.Name)
                        Label("A machine of yours that runs agents shows here once it joins your hub.", color = palette.mute)
                    } else {
                        Label("No bot yet", style = Type.Name)
                        Label("The bots of your machines show here as they are made.", color = palette.mute)
                    }
                }
            }
        }
        items(lines, key = { it.key }) { line -> HomeLine(app, line, folds, at, limited, waiting, open, moves()) }
    }
}

/** The boat, the sign of Flottille, in one [ink]. */
@Composable
private fun Boat(ink: Color) = Image(
    painterResource(R.drawable.ic_notification),
    null,
    Modifier.size(Space.Xxl),
    colorFilter = ColorFilter.tint(ink),
)

/** Search, and New session unless the phone starts nothing, over the end of the list, which fades under them. */
@Composable
private fun BoxScope.Thumb(onNew: (() -> Unit)?) {
    val palette = LocalPalette.current
    val pages = LocalPages.current
    Row(
        Modifier
            .align(Alignment.BottomCenter)
            .fillMaxWidth()
            .background(Brush.verticalGradient(0f to palette.side.copy(alpha = 0f), 0.38f to palette.side))
            .padding(start = Space.Lg, top = Space.Xxl, end = Space.Lg, bottom = Space.Snug),
        horizontalArrangement = Arrangement.spacedBy(Space.Snug),
    ) {
        ThumbButton(Icons.Search, "Search", Modifier.weight(1f).testTag("open-search"), said = true) { pages.open(SearchPage) }
        if (onNew != null) ThumbButton(Icons.Plus, "New session", Modifier.size(Height.Thumb).testTag("new-session"), said = false, onNew)
    }
}

/** A round button under the thumb: its word beside its icon when it is [said], else for a screen reader alone. */
@Composable
private fun ThumbButton(icon: ImageVector, label: String, modifier: Modifier, said: Boolean, onClick: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val fill by animateColorAsState(if (pressed) palette.card2 else palette.card, Motion.spec(Motion.HOVER), label = "thumb fill")
    val size by animateFloatAsState(if (pressed) Motion.PRESSED else 1f, Motion.spec(Motion.PRESS), label = "thumb size")
    Row(
        modifier
            .height(Height.Thumb)
            .graphicsLayer {
                scaleX = size
                scaleY = size
            }
            .background(fill, CircleShape)
            .border(1.dp, palette.line, CircleShape)
            .semantics { if (!said) contentDescription = label }
            .clickable(source, indication = null, role = Role.Button, onClick = onClick)
            .padding(horizontal = if (said) Space.Lg else Space.Hair),
        horizontalArrangement = if (said) Arrangement.spacedBy(Space.Snug) else Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Glyph(icon, if (said) palette.mute else palette.text)
        if (said) Label(label, color = palette.mute)
    }
}
