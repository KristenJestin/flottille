package org.flottille.app

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import java.time.ZoneId
import kotlinx.coroutines.delay
import org.flottille.app.ui.Field
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Said
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.Found
import org.flottille.core.FoundPiece
import org.flottille.core.KnownDocument
import org.flottille.core.Phone
import org.flottille.core.PhoneView

/** The window's heading of a project's list. */
internal const val CLOSED_DOCUMENTS = "Documents of closed sessions"

/** How often the times ago are said again. */
private const val SAID_AGAIN = 20_000L

/** Now, for what says how long ago: read again as [key] changes and while it is in sight. */
@Composable
private fun rememberAgo(now: () -> Long, key: Any?): Long {
    var at by remember(key) { mutableLongStateOf(now()) }
    LaunchedEffect(key) {
        while (true) {
            delay(SAID_AGAIN)
            at = now()
        }
    }
    return at
}

/** `5 min ago`, or `now`. */
private fun since(at: Long, now: Long): String = ago(at, now).let { if (it == "now") it else "$it ago" }

/** The field over the list of Sessions, and what empties it: Android's Back does too. */
@Composable
internal fun SearchField(query: String, onQuery: (String) -> Unit) {
    BackHandler(enabled = query.isNotEmpty()) { onQuery("") }
    Row(
        Modifier.fillMaxWidth().padding(start = Space.Lg, end = Space.Lg, bottom = Space.Sm),
        verticalAlignment = Alignment.Bottom,
    ) {
        Field("Go to a document, a session or a bot", query, onQuery, tag = "search", modifier = Modifier.weight(1f))
        AnimatedVisibility(
            query.isNotEmpty(),
            enter = fadeIn(Motion.spec(Motion.HOVER)) + expandHorizontally(Motion.spec(Motion.PANEL)),
            exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkHorizontally(Motion.spec(Motion.PANEL)),
        ) { IconButton(Icons.Close, "Clear the search", { onQuery("") }, Modifier.testTag("search-clear")) }
    }
}

/** A line of the results. */
private sealed interface ResultLine {
    val key: String

    data class Heading(val group: String) : ResultLine {
        override val key get() = "found-group:$group"
    }

    data class Result(val found: Found) : ResultLine {
        override val key get() = "found:${found.group}:${found.machine}:${found.document.ifEmpty { found.agent }}"
    }
}

private const val NOTHING = "Nothing matches what is typed."

/**
 * What [query] finds, as the window's Ctrl K lists it: the documents, the sessions, the bots, each
 * under its heading, what was typed marked in the titles. The core finds and orders; a result that
 * comes fades in, one that goes fades out, the others slide.
 */
@Composable
internal fun SearchResults(phone: Phone, view: PhoneView, query: String, now: () -> Long, onOpen: (Found) -> Unit) {
    val palette = LocalPalette.current
    val found = remember(phone, view, query) { phone.find(query) }
    val at = rememberAgo(now, found)
    val lines = remember(found) {
        found.groupBy { it.group }.flatMap { (group, its) -> listOf<ResultLine>(ResultLine.Heading(group)) + its.map { ResultLine.Result(it) } }
    }
    Said(NOTHING.takeIf { found.isEmpty() }, atOnce = false)
    Box(Modifier.fillMaxSize()) {
        Folding(found.isEmpty()) {
            Label(
                NOTHING,
                Modifier.padding(horizontal = Space.Lg, vertical = Space.Md).testTag("search-nothing"),
                color = palette.mute,
            )
        }
        LazyColumn(Modifier.fillMaxSize().testTag("search-results"), contentPadding = PaddingValues(bottom = Space.Md)) {
            items(lines, key = { it.key }, contentType = { it is ResultLine.Heading }) { line ->
                val move = Modifier.animateItem(
                    fadeInSpec = Motion.spec(Motion.ENTER),
                    placementSpec = Motion.spec(Motion.PANEL),
                    fadeOutSpec = Motion.spec(Motion.HOVER),
                )
                when (line) {
                    is ResultLine.Heading -> Label(
                        line.group,
                        move.padding(start = Space.Lg, end = Space.Lg, top = Space.Md, bottom = Space.Xs).testTag(line.key).semantics { heading() },
                        style = Type.Label.copy(fontWeight = FontWeight.Medium),
                        color = palette.mute,
                    )
                    is ResultLine.Result -> FoundRow(phone, view, line, at, move) { onOpen(line.found) }
                }
            }
        }
    }
}

/** A title found, what was typed of it marked. */
@Composable
internal fun foundTitle(pieces: List<FoundPiece>): AnnotatedString {
    val typed = SpanStyle(color = LocalPalette.current.acc, fontWeight = FontWeight.Medium)
    return buildAnnotatedString {
        pieces.forEach { piece -> if (piece.typed) withStyle(typed) { append(piece.words) } else append(piece.words) }
    }
}

@Composable
private fun FoundRow(phone: Phone, view: PhoneView, line: ResultLine.Result, now: Long, modifier: Modifier, onOpen: () -> Unit) {
    val palette = LocalPalette.current
    val found = line.found
    val source = remember { MutableInteractionSource() }
    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .background(pressedFill(source))
            .testTag(line.key)
            .clickable(source, indication = null, role = Role.Button, onClick = onOpen)
            .padding(horizontal = Space.Lg, vertical = 7.dp),
        horizontalArrangement = Arrangement.spacedBy(Space.Md),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(22.dp), contentAlignment = Alignment.Center) {
            val bot = view.bots.firstOrNull { it.machine == found.machine && it.bot == found.agent }
            when {
                found.document.isNotEmpty() -> Glyph(Icons.Sheet, palette.mute, size = 17.dp)
                bot != null -> BotAvatar(phone, bot)
                else -> Glyph(Icons.Tree, palette.mute, size = 17.dp)
            }
        }
        Column(Modifier.weight(1f)) {
            BasicText(foundTitle(found.title), style = Type.Body.copy(color = palette.text), maxLines = 2, overflow = TextOverflow.Ellipsis)
            val said = found.line + if (found.at > 0) " · ${since(found.at, now)}" else ""
            Crossfade(said, animationSpec = Motion.spec(Motion.HOVER), label = "found line") {
                Label(it, style = Type.Small, color = palette.mute)
            }
        }
    }
}

/** A document of a closed session, in its project: a tap opens it, its machine off or not. */
@Composable
internal fun ClosedDocumentRow(known: KnownDocument, view: PhoneView, zone: ZoneId, now: () -> Long, modifier: Modifier, onOpen: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val at = rememberAgo(now, known)
    val document = known.document
    val machine = view.machines.firstOrNull { it.name == known.machine }
    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .background(pressedFill(source))
            .testTag("closed-document:${known.machine}:${document.id}")
            .clickable(source, indication = null, role = Role.Button, onClick = onOpen)
            .padding(start = 57.dp, end = Space.Lg, top = 7.dp, bottom = 7.dp),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Crossfade(document.title, animationSpec = Motion.spec(Motion.HOVER), label = "document title") {
                BasicText(it, style = Type.Body.copy(color = palette.text), maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            Crossfade("${known.said} · ${since(document.at, at)}", animationSpec = Motion.spec(Motion.HOVER), label = "document line") {
                Label(it, Modifier.testTag("closed-document-line:${document.id}"), style = Type.Small, color = palette.mute)
            }
        }
        val on = machine?.let { stateLine(it, zone).lowercase() } ?: "not known"
        MachineMark(view.members.firstOrNull { it.name == known.machine }, badgeOf(machine?.state), size = 22.dp, said = "${known.machine}, $on")
    }
}
