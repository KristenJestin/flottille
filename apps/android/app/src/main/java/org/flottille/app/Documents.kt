package org.flottille.app

import androidx.compose.animation.Crossfade
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.Document
import org.flottille.core.DocumentCard

/**
 * The card of a version of a document in the conversation (`docs/documents.md`, "On the phone"): what
 * it is, a line of what it is about, and what the version changed. Once a newer one is handed it folds
 * to a line. A tap opens the document over the page, on what was tapped.
 */
@Composable
internal fun HandedCard(card: DocumentCard, onOpen: (Reading) -> Unit) {
    Column(Modifier.fillMaxWidth().testTag("document-card:${card.document}:${card.version}")) {
        Folding(card.newer) { FormerLine(card) { onOpen(Reading(card.document, Look.Version(card.version))) } }
        Folding(!card.newer) { WholeCard(card, onOpen) }
    }
}

/** What the card of a version that is no longer the last folds to. */
@Composable
private fun FormerLine(card: DocumentCard, onOpen: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val shape = RoundedCornerShape(12.dp)
    Row(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(palette.card)
            .background(pressedFill(source))
            .border(1.dp, palette.line, shape)
            .testTag("document-former:${card.document}:${card.version}")
            .clickable(source, indication = null, role = Role.Button, onClick = onOpen)
            .padding(horizontal = 14.dp, vertical = 11.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Glyph(Icons.Sheet, palette.mute, size = 16.dp)
        BasicText(card.title, Modifier.weight(1f), style = Type.Body.copy(color = palette.mute), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Label("version ${card.version}", style = Type.Label, color = palette.mute)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WholeCard(card: DocumentCard, onOpen: (Reading) -> Unit) {
    val palette = LocalPalette.current
    val shape = RoundedCornerShape(14.dp)
    val whole = remember { MutableInteractionSource() }
    val changes = remember { MutableInteractionSource() }
    Column(Modifier.fillMaxWidth().clip(shape).background(palette.card).border(1.dp, palette.line2, shape)) {
        Row(
            Modifier
                .fillMaxWidth()
                .background(pressedFill(whole))
                .testTag("document-open:${card.document}")
                .clickable(whole, indication = null, role = Role.Button) { onOpen(Reading(card.document)) }
                .padding(14.dp),
            horizontalArrangement = Arrangement.spacedBy(Space.Md),
        ) {
            Box(Modifier.size(36.dp).border(1.dp, palette.line2, RoundedCornerShape(10.dp)), contentAlignment = Alignment.Center) {
                Glyph(Icons.Sheet, palette.mute, size = 17.dp)
            }
            Column(Modifier.weight(1f)) {
                Label(card.title, style = Type.Body.copy(fontWeight = FontWeight.SemiBold))
                val said = "${card.kind} · version ${card.version}" + if (card.corrected) " · corrected by you" else ""
                Crossfade(said, animationSpec = Motion.spec(Motion.HOVER), label = "document said") {
                    Label(it, Modifier.testTag("document-said:${card.document}"), style = Type.Label, color = palette.mute)
                }
                if (card.line.isNotEmpty()) Label(card.line, Modifier.padding(top = 6.dp), style = Type.Label, color = palette.mute)
            }
        }
        if (card.version > 1) {
            Box(Modifier.fillMaxWidth().height(1.dp).background(palette.line))
            // Under it where a grown text leaves no room beside.
            FlowRow(
                Modifier
                    .fillMaxWidth()
                    .background(pressedFill(changes))
                    .testTag("document-changes:${card.document}")
                    .clickable(changes, indication = null, role = Role.Button) {
                        onOpen(Reading(card.document, Look.Changes(card.version, handed = true)))
                    }
                    .padding(horizontal = 14.dp, vertical = Space.Md),
                horizontalArrangement = Arrangement.spacedBy(Space.Md),
                verticalArrangement = Arrangement.spacedBy(Space.Xs),
            ) {
                Label(card.said, Modifier.weight(1f).widthIn(min = 140.dp), style = Type.Label, color = palette.mute)
                Label(SEE_WHAT_CHANGED, style = Type.Label.copy(textDecoration = TextDecoration.Underline))
            }
        }
    }
}

/** The window's words. */
internal const val SEE_WHAT_CHANGED = "See what changed"

/** How often the times ago are said again while a list of documents is in sight. */
private const val SAY_AGAIN = 20_000L

/**
 * The documents of a bot or of a session, the last changed first: a tap on one opens it. [none] is
 * what a bot's list says while it is empty.
 */
@Composable
internal fun DocumentLines(documents: List<Document>, now: () -> Long, none: String?, onOpen: (String) -> Unit) {
    val palette = LocalPalette.current
    var at by remember(documents) { mutableLongStateOf(now()) }
    LaunchedEffect(documents) {
        while (true) {
            delay(SAY_AGAIN)
            at = now()
        }
    }
    Column(Modifier.fillMaxWidth().testTag("documents"), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        if (none != null) {
            Folding(documents.isEmpty()) {
                Label(none, Modifier.padding(horizontal = Space.Sm, vertical = Space.Xs).testTag("documents-none"), style = Type.Small, color = palette.faint)
            }
        }
        Unfolding(documents, id = { it.id }, newestFirst = true) { DocumentLine(it, at, onOpen) }
    }
}

/** `Summary · version 2, 5 min ago`. */
internal fun documentLine(document: Document, now: Long): String {
    val since = ago(document.at, now)
    return "${document.kind} · version ${document.version}, " + if (since == "now") since else "$since ago"
}

@Composable
private fun DocumentLine(document: Document, now: Long, onOpen: (String) -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .background(pressed(source), RoundedCornerShape(8.dp))
            .testTag("rail-document:${document.id}")
            .clickable(source, indication = null, role = Role.Button) { onOpen(document.id) }
            .padding(horizontal = Space.Sm, vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Crossfade(document.title, animationSpec = Motion.spec(Motion.HOVER), label = "document title") {
                BasicText(it, style = Type.Label.copy(color = palette.text), maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            Crossfade(documentLine(document, now), animationSpec = Motion.spec(Motion.HOVER), label = "document line") {
                Label(it, Modifier.testTag("rail-document-line:${document.id}"), style = Type.Small, color = palette.mute)
            }
        }
        Glyph(Icons.Chevron, palette.faint, size = 12.dp)
    }
}
