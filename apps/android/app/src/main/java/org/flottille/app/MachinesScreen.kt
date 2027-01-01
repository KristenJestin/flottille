package org.flottille.app

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.time.ZoneId
import org.flottille.app.ui.Entrance
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Group
import org.flottille.app.ui.Height
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Page
import org.flottille.app.ui.PageHead
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Sheet
import org.flottille.app.ui.Space
import org.flottille.app.ui.Tag
import org.flottille.app.ui.Type
import org.flottille.app.ui.Unfolding
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.Member
import org.flottille.core.PhoneView

/** The user's machines and devices: who works on each, and how it is. */
data object MachinesPage : Page {
    @Composable
    override fun Content(back: () -> Unit) {
        val app = LocalApp.current
        MachinesScreen(app, back)
    }
}

/** A line of the page: a machine that runs the user's bots, or a device of the list that runs none. */
private class Listed(val name: String, val machine: Machine?, val member: Member?)

/** The machines first, as they were added, then the devices, this phone at the end. */
private fun listed(view: PhoneView): List<Listed> =
    view.machines.map { machine -> Listed(machine.name, machine, view.members.firstOrNull { it.name == machine.name }) } +
        view.members.filter { member -> view.machines.none { it.name == member.name } }.sortedBy { it.you }.map { Listed(it.name, null, it) }

@Composable
private fun MachinesScreen(app: App, onBack: () -> Unit) {
    val palette = LocalPalette.current
    val view = app.view
    // The pile the finger spread, one at a time over the whole page.
    var spread by rememberSaveable { mutableStateOf<String?>(null) }
    var about by rememberSaveable { mutableStateOf<String?>(null) }
    val all = listed(view)
    Box(Modifier.fillMaxSize().background(palette.bg)) {
        Column(Modifier.fillMaxSize().testTag("machines")) {
            PageHead(onBack, "machines-back") { Label("Machines", style = Type.Title) }
            Column(
                Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(start = Space.Lg, top = Space.Xs, end = Space.Lg, bottom = Space.Xxl),
                verticalArrangement = Arrangement.spacedBy(Space.Xl),
            ) {
                // Why nothing is known of them, while the hub is out of reach.
                Unfolding(Unit.takeIf { view.hub.isNotEmpty() }) { Group { HubRow(view, first = true) } }
                if (view.machines.isEmpty()) {
                    Entrance(0) {
                        Label(
                            "No machine yet. A machine of yours that runs agents shows here once it joins your hub.",
                            Modifier.padding(horizontal = Space.Lg).testTag("no-machine"),
                            color = palette.mute,
                        )
                    }
                }
                if (all.isNotEmpty()) {
                    Entrance(0) {
                        Group {
                            all.forEachIndexed { at, one ->
                                if (at > 0) Box(Modifier.padding(horizontal = Space.Lg).fillMaxWidth().height(1.dp).background(palette.line))
                                MachineRow(app, one, spread, onSpread = { spread = if (spread == it) null else it }, onAbout = { about = one.name })
                            }
                        }
                    }
                }
                Entrance(1) { Label("Add a device on your hub's host, with flottille-hub pair.", Modifier.padding(horizontal = Space.Lg), Type.Label, palette.mute) }
            }
        }
        // What it holds stays while it goes down.
        var shown by remember { mutableStateOf<String?>(null) }
        if (about != null) shown = about
        val one = all.firstOrNull { it.name == shown }
        Sheet(visible = about != null && one != null, title = shown.orEmpty(), tag = "machine-sheet", onClose = { about = null }) {
            if (one != null) About(one, app.zone)
        }
    }
}

/** What a machine is, and since when it is as it is: the sentences its row has no room for. */
@Composable
private fun About(one: Listed, zone: ZoneId) {
    val palette = LocalPalette.current
    val role = when {
        one.machine != null || one.member?.role == "runner" -> "It runs your bots and your sessions."
        one.member?.role == "viewer" -> "It only looks: it answers nothing and runs nothing."
        else -> "It drives your machines, and runs nothing."
    }
    Column(Modifier.padding(horizontal = Space.Xl), verticalArrangement = Arrangement.spacedBy(Space.Sm)) {
        Label(role, Modifier.testTag("machine-role"))
        if (one.machine != null) {
            Label(stateLine(one.machine, zone), Modifier.testTag("machine-since"), Type.Label, palette.mute)
            val why = if (one.machine.tooOld()) "Too old to talk with the others: update it on the machine itself." else one.machine.why
            if (one.machine.state != MachineState.Online && why.isNotEmpty()) {
                Label(why, Modifier.testTag("machine-why"), Type.Label, palette.mute)
            }
            if (one.machine.version.isNotEmpty()) Label("Still on version ${one.machine.version}", Modifier.testTag("machine-still"), Type.Label, palette.mute)
        }
        if (one.member?.addedBy?.isNotEmpty() == true) Label("Added by ${one.member.addedBy}", style = Type.Label, color = palette.faint)
    }
}

/** It speaks an older protocol: nothing can be asked of it. */
private fun Machine.tooOld() = state == MachineState.NeedsUpdate && toUpdate

/** How a machine is, the first that holds. */
private enum class How { Off, Update, Waits, Works, On }

@Composable
private fun MachineRow(app: App, one: Listed, spread: String?, onSpread: (String) -> Unit, onAbout: () -> Unit) {
    val palette = LocalPalette.current
    val view = app.view
    val bots = view.bots.filter { it.machine == one.name }
    val here = view.projects.map { project -> project.name to project.sessions.filter { it.machine == one.name && !it.ended() } }.filter { it.second.isNotEmpty() }
    val off = one.machine?.state == MachineState.Offline
    val pale by animateFloatAsState(if (off) 0.6f else 1f, Motion.spec(Motion.PANEL), label = "machine pale")
    Column(Modifier.fillMaxWidth().testTag("machine:${one.name}").padding(start = Space.Lg, top = Space.Sm, end = Space.Xs, bottom = Space.Sm)) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalAlignment = Alignment.CenterVertically) {
            Seat(one, off)
            Row(Modifier.weight(1f).alpha(pale), horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                BasicText(one.name, Modifier.weight(1f, fill = false), style = Type.Body.copy(color = palette.text), maxLines = 1, overflow = TextOverflow.Ellipsis)
                val runs = one.machine != null || one.member?.role == "runner"
                Glyph(if (runs) Icons.Bot else Icons.Message, palette.faint, Modifier.semantics { contentDescription = if (runs) "Runs your bots" else "Runs no bot" }, size = 16.dp)
                if (one.member?.you == true) Tag("This phone")
                // Its number, kept while it folds away.
                var number by remember { mutableStateOf("") }
                val version = one.machine?.version.orEmpty()
                if (version.isNotEmpty()) number = version
                AnimatedVisibility(
                    version.isNotEmpty(),
                    enter = fadeIn(Motion.spec(Motion.ENTER)) + expandHorizontally(Motion.spec(Motion.ENTER)),
                    exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkHorizontally(Motion.spec(Motion.PANEL)),
                ) { Tag(number, Modifier.testTag("machine-version:${one.name}")) }
            }
            if (one.machine != null) {
                val waits = view.requests.count { it.machine == one.name } + view.asks.count { it.machine == one.name }
                val works = bots.count { it.state == "working" } + here.sumOf { (_, rows) -> rows.count { it.state == "working" || it.state == "starting" } }
                Status(one.machine, waits, works)
            }
            IconButton(Icons.More, "About ${one.name}", onAbout, Modifier.testTag("machine-more:${one.name}"))
        }
        // Who works there, on a line of its own.
        AnimatedVisibility(
            bots.isNotEmpty() || here.isNotEmpty(),
            enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
        ) {
            Row(Modifier.padding(start = 40.dp).alpha(pale), horizontalArrangement = Arrangement.spacedBy(Space.Snug)) {
                val open = spread?.takeIf { it.endsWith(":${one.name}") }?.substringBefore(':')
                if (bots.isNotEmpty()) {
                    Pile("bots:${one.name}", "Bots", bots, { it.name }, Space.Xxl, open == "bots", Modifier.weight(1f, fill = false), { onSpread("bots:${one.name}") }) {
                        StillAvatar(app.phone, it, Space.Xxl)
                    }
                }
                if (here.isNotEmpty()) {
                    Pile("projects:${one.name}", "Projects", here.map { it.first }, { it }, 20.dp, open == "projects", Modifier.weight(1f, fill = false), { onSpread("projects:${one.name}") }) {
                        ProjectMark(it, 20.dp)
                    }
                }
            }
        }
    }
}

/** The picture of a machine, on a ground of its own colour. */
@Composable
private fun Seat(one: Listed, off: Boolean) {
    val palette = LocalPalette.current
    val ink by animateColorAsState(if (off) palette.faint else shadeOf(one.member?.colour.orEmpty()), Motion.spec(Motion.PANEL), label = "machine seat")
    Box(Modifier.size(32.dp).background(ink.copy(alpha = 0.2f), RoundedCornerShape(Radius.Line)), contentAlignment = Alignment.Center) {
        Glyph(Icons.machine(one.member?.icon.orEmpty()), ink, size = 18.dp)
    }
}

/** How a machine is, in a word or two: off, to update, waiting for the user, at work, on. */
@Composable
private fun Status(machine: Machine, waits: Int, works: Int) {
    val palette = LocalPalette.current
    val how = when {
        waits > 0 -> How.Waits
        machine.state == MachineState.Offline -> How.Off
        machine.state == MachineState.NeedsUpdate -> How.Update
        works > 0 -> How.Works
        else -> How.On
    }
    val said = when (how) {
        How.Off -> "Off"
        How.Update -> if (machine.tooOld()) "Not linked" else "Needs an update"
        How.Waits -> if (waits == 1) "1 waits for you" else "$waits wait for you"
        How.Works -> "$works at work"
        How.On -> "On"
    }
    Crossfade(how to said, animationSpec = Motion.spec(Motion.HOVER), label = "machine state") { (which, words) ->
        Row(Modifier.testTag("machine-state:${machine.name}").semantics(mergeDescendants = true) {}, horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalAlignment = Alignment.CenterVertically) {
            when (which) {
                How.Works -> Spinner()
                How.Off, How.Update -> Canvas(Modifier.size(8.dp)) { drawCircle(palette.faint, style = Stroke(1.5.dp.toPx())) }
                else -> Box(Modifier.size(8.dp).background(if (which == How.Waits) palette.wait else palette.ok, CircleShape))
            }
            Label(words, style = Type.Label, color = if (which == How.Waits) palette.waitInk else palette.mute)
        }
    }
}

/** How many of a pile are seen at rest. */
private const val SEEN = 3

/**
 * A pile of pictures: three at rest, one over the other, then how many more; [open], each stands apart
 * and all are there. What it holds is said to a screen reader either way.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun <T> Pile(tag: String, what: String, all: List<T>, name: (T) -> String, side: Dp, open: Boolean, modifier: Modifier, onTap: () -> Unit, picture: @Composable (T) -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val step by animateDpAsState(if (open) side + Space.Tight else side - Space.Tight, Motion.spec(Motion.PANEL), label = "pile step")
    FlowRow(
        modifier
            .background(pressed(source), RoundedCornerShape(Radius.Line))
            .testTag("pile:$tag")
            .semantics(mergeDescendants = true) {
                contentDescription = "$what: ${all.joinToString(", ", transform = name)}"
                stateDescription = if (open) "Spread" else "Piled"
            }
            .clickable(source, indication = null, role = Role.Button, onClick = onTap)
            .heightIn(min = Height.Target)
            .widthIn(min = Height.Target)
            .padding(horizontal = Space.Tight, vertical = Space.Sm),
        verticalArrangement = Arrangement.spacedBy(Space.Sm),
    ) {
        all.forEachIndexed { at, one ->
            AnimatedVisibility(
                open || at < SEEN,
                enter = fadeIn(Motion.spec(Motion.PANEL)) + expandHorizontally(Motion.spec(Motion.PANEL)),
                exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkHorizontally(Motion.spec(Motion.PANEL)),
            ) {
                Box(Modifier.width(step).height(Space.Xxl).testTag("in-pile:$tag:$at"), contentAlignment = Alignment.CenterStart) {
                    Box(Modifier.requiredSize(side)) { picture(one) }
                }
            }
        }
        AnimatedVisibility(
            !open && all.size > SEEN,
            enter = fadeIn(Motion.spec(Motion.PANEL)) + expandHorizontally(Motion.spec(Motion.PANEL)),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkHorizontally(Motion.spec(Motion.PANEL)),
        ) { Box(Modifier.height(Space.Xxl), contentAlignment = Alignment.Center) { Label("+${all.size - SEEN}", Modifier.padding(start = Space.Snug).testTag("pile-more:$tag"), Type.Label, palette.faint) } }
    }
}
