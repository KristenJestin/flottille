package org.flottille.app

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.FButton
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Height
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPages
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Sheet
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.app.ui.Unfolding
import org.flottille.core.Bot
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.SessionRow

// What a bot's page has beside its talk: where it works, and what stands over its field while its machine is off.

/** Where a bot works, as its header says it. */
internal fun Bot.where(): String = scope.joinToString(", ").ifEmpty { "All projects" }

/** Whether nothing reaches [machine] now. */
internal fun unreached(machine: Machine?): Boolean = machine?.state != MachineState.Online

/** Over the field of a bot whose machine is off: why nothing is sent, and what one can do meanwhile. */
@Composable
internal fun OffCard(bot: Bot, machine: Machine?, shown: Boolean, read: Boolean) {
    val palette = LocalPalette.current
    val pages = LocalPages.current
    Unfolding(Unit.takeIf { shown && unreached(machine) }) {
        Column(
            Modifier
                .padding(horizontal = Space.Snug, vertical = Space.Xs)
                .fillMaxWidth()
                .background(palette.card, RoundedCornerShape(Radius.Card))
                .padding(start = Space.Lg, top = Space.Md, end = Space.Lg, bottom = Space.Xs)
                .testTag("bot-machine-off"),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.Md)) {
                Glyph(Icons.Machines, palette.mute, Modifier.padding(top = Space.Hair))
                Column {
                    val state = if (machine?.state == MachineState.NeedsUpdate) "needs an update" else "is off"
                    Label("${bot.machine} $state, and ${bot.name} lives there", style = Type.Body.copy(fontWeight = Type.Title.fontWeight))
                    Label(
                        (if (read) "You can read everything. " else "") + "You can write again when it is on.",
                        style = Type.Label,
                        color = palette.mute,
                    )
                }
            }
            FButton("See Machines", { pages.open(MachinesPage) }, Modifier.testTag("bot-see-machines"), kind = ButtonKind.Ghost)
        }
    }
}

/** Where [bot] works, from its name in the header; [onChange] leads to its settings, none for a viewer. */
@Composable
internal fun PlacesSheet(bot: Bot?, visible: Boolean, onClose: () -> Unit, onChange: (() -> Unit)?) {
    val palette = LocalPalette.current
    Sheet(visible = visible && bot != null, title = "Where ${bot?.name.orEmpty()} works", tag = "bot-places", onClose = onClose) {
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = Space.Xl)) {
            val scope = bot?.scope.orEmpty()
            if (scope.isEmpty()) Place { Glyph(Icons.Folder, palette.mute); Label("All projects") }
            scope.forEach { Place { ProjectMark(it, 20.dp); Label(it) } }
        }
        if (onChange != null) FButton("Change", onChange, Modifier.padding(horizontal = Space.Xl, vertical = Space.Sm).testTag("bot-places-change"))
    }
}

@Composable
private fun Place(content: @Composable () -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = Height.Line),
    horizontalArrangement = Arrangement.spacedBy(Space.Md),
    verticalAlignment = Alignment.CenterVertically,
) { content() }

/** The sessions [bot] leads that none of its open tasks has, the live ones first, each newest first. */
internal fun ownSessions(all: List<SessionRow>, bot: SessionKey, ofTasks: Set<SessionKey>): List<SessionRow> =
    all.filter { it.bot == bot.agent && it.botMachine == bot.machine && SessionKey(it.machine, it.agent) !in ofTasks }
        .sortedWith(compareBy<SessionRow> { it.ended() }.thenByDescending { it.created })
