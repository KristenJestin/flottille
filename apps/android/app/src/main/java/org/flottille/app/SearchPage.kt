package org.flottille.app

import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Height
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPages
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Page
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.PhoneView

/** Search: a bot or a session, of any machine, by its name or by where it is. */
data object SearchPage : Page {
    override val rises get() = true

    @Composable
    override fun Content(back: () -> Unit) {
        val app = LocalApp.current
        val pages = LocalPages.current
        SearchScreen(app, back) {
            app.onOpenSession(it.machine, it.agent)
            pages.openInstead(it)
        }
    }
}

/** What Search finds: its [name], where it is or whose, and the bot whose face it has. */
private class Found(val key: SessionKey, val name: String, val of: String, val bot: org.flottille.core.Bot?, val isBot: Boolean)

/** What [query] finds: the bots, then the sessions, the user's and the bots', newest first. */
private fun found(view: PhoneView, query: String): Pair<List<Found>, List<Found>> {
    fun Found.fits() = "$name $of".contains(query.trim(), ignoreCase = true)
    val bots = view.bots.map { Found(SessionKey(it.machine, it.bot), it.name, it.scope.joinToString(", "), it, isBot = true) }
    val sessions = view.projects.flatMap { project -> project.sessions.map { project.name to it } }.sortedByDescending { it.second.created }
        .map { (project, row) ->
            val bot = view.bots.firstOrNull { it.bot == row.bot && it.machine == row.botMachine }
            val name = row.headerLine(view.leads(row)).ifEmpty { "Untitled session" }
            Found(SessionKey(row.machine, row.agent), name, listOfNotNull(bot?.name, project).joinToString(" · "), bot, isBot = false)
        }
    return bots.filter { it.fits() } to sessions.filter { it.fits() }
}

@Composable
private fun SearchScreen(app: App, onClose: () -> Unit, onOpen: (SessionKey) -> Unit) {
    val palette = LocalPalette.current
    var query by rememberSaveable { mutableStateOf("") }
    val field = remember { FocusRequester() }
    LaunchedEffect(Unit) { field.requestFocus() }
    val (bots, sessions) = found(app.view, query)
    Column(Modifier.fillMaxSize().testTag("search")) {
        Row(
            Modifier.fillMaxWidth().padding(start = Space.Lg, top = Space.Sm, end = Space.Sm, bottom = Space.Sm),
            horizontalArrangement = Arrangement.spacedBy(Space.Xs),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(
                Modifier.weight(1f).heightIn(min = Height.Line).background(palette.card, CircleShape).padding(horizontal = Space.Lg),
                horizontalArrangement = Arrangement.spacedBy(Space.Snug),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Glyph(Icons.Search, palette.mute)
                Box(Modifier.weight(1f)) {
                    if (query.isEmpty()) Label("A bot, a session…", color = palette.faint)
                    BasicTextField(
                        query,
                        { query = it },
                        Modifier.fillMaxWidth().focusRequester(field).testTag("search-field").semantics { contentDescription = "Search" },
                        singleLine = true,
                        textStyle = Type.Body.copy(color = palette.text),
                        cursorBrush = SolidColor(palette.accInk),
                    )
                }
            }
            IconButton(Icons.Close, "Close", onClose, Modifier.testTag("search-close"))
        }
        LazyColumn(
            Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(start = Space.Snug, end = Space.Snug, bottom = Space.Xl),
            verticalArrangement = Arrangement.spacedBy(Space.Hair),
        ) {
            for ((title, rows) in listOf("Bots" to bots, "Sessions" to sessions)) {
                if (rows.isEmpty()) continue
                item(key = title) { Label(title, Modifier.fade(this).padding(start = Space.Md, top = Space.Md, bottom = Space.Xs), Type.Heading, palette.mute) }
                items(rows, key = { "${it.key.machine}:${it.key.agent}" }) { FoundRow(app, it, Modifier.fade(this)) { onOpen(it.key) } }
            }
            if (bots.isEmpty() && sessions.isEmpty()) {
                item(key = "nothing") { Label("Nothing by that name.", Modifier.fade(this).padding(Space.Md).testTag("search-nothing"), color = palette.faint) }
            }
        }
    }
}

private fun Modifier.fade(scope: androidx.compose.foundation.lazy.LazyItemScope): Modifier = with(scope) {
    this@fade.animateItem(fadeInSpec = Motion.spec(Motion.ENTER), placementSpec = Motion.spec(Motion.PANEL), fadeOutSpec = Motion.spec(Motion.HOVER))
}

@Composable
private fun FoundRow(app: App, found: Found, modifier: Modifier, onOpen: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val fill by animateColorAsState(if (pressed) palette.card2 else palette.card2.copy(alpha = 0f), Motion.spec(Motion.HOVER), label = "found fill")
    Row(
        modifier
            .fillMaxWidth()
            .background(fill, RoundedCornerShape(Radius.Line))
            .testTag("found:${found.key.machine}:${found.key.agent}")
            .clickable(source, indication = null, role = Role.Button, onClick = onOpen)
            .heightIn(min = Height.Line)
            .padding(horizontal = Space.Md, vertical = Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(Space.Md),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.width(42.dp), contentAlignment = Alignment.Center) {
            found.bot?.let { StillAvatar(app.phone, it, if (found.isBot) 42.dp else Space.Xxl) }
        }
        BasicText(found.name, Modifier.weight(1f), style = Type.Body.copy(color = palette.text), maxLines = 1, overflow = TextOverflow.Ellipsis)
        BasicText(found.of, Modifier.weight(1f, fill = false), style = Type.Label.copy(color = palette.faint), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}
