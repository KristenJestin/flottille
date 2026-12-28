package org.flottille.app

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.FButton
import org.flottille.app.ui.Field
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Said
import org.flottille.app.ui.Sheet
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.app.ui.Unfolding
import org.flottille.core.DocumentSend
import org.flottille.core.Phone
import org.flottille.core.SendAct
import org.flottille.core.SendRow
import org.flottille.core.SendStep

/** The window's words, in Share. */
internal const val SEND_ENTRY = "Send to a ticket or a pull request…"

private val EDGE = 20.dp

/**
 * A document on its way to a ticket or a pull request (`docs/documents.md`, "On the phone"), in one
 * sheet over whatever page is open: which project, which item, then the exact text to confirm. The core
 * holds all of it; what became of a comment is said here, once.
 */
@Composable
internal fun DocumentSendSheet(phone: Phone, onLink: (String) -> Unit, onToast: (String) -> Unit, onDone: (String) -> Unit) {
    val send by remember(phone) { phone.documentSendings() }.collectAsState(phone.documentSending)
    LaunchedEffect(send.said) {
        send.said?.let {
            if (it.failed) onToast(it.words) else onDone(it.words)
            phone.sendHeard()
        }
    }
    val open = send.step != SendStep.Closed
    // What it said stays while it goes down.
    var last by remember { mutableStateOf(send) }
    if (open) last = send
    // What is typed in each project is there again when the user comes back to it.
    var typed by rememberSaveable(last.opened) { mutableStateOf(mapOf<String, String>()) }
    Said(send.problem)
    Said(send.heading.takeIf { send.text != null }, atOnce = false)
    Sheet(open, last.heading, "send-sheet", phone::sendClose, onBack = phone::sendBack) {
        AnimatedContent(
            last,
            Modifier.weight(1f, fill = false),
            transitionSpec = {
                fadeIn(Motion.spec(Motion.ENTER)) togetherWith fadeOut(Motion.spec(Motion.HOVER)) using SizeTransform { _, _ -> Motion.spec(Motion.PANEL) }
            },
            contentKey = { it.step },
            label = "send step",
        ) { shown ->
            Column(Modifier.fillMaxWidth().animateContentSize(Motion.spec(Motion.PANEL))) {
                if (shown.step == SendStep.Text) {
                    Exact(phone, shown, onLink)
                } else {
                    Where(phone, shown, typed[shown.place].orEmpty()) { typed = typed + (shown.place to it) }
                }
            }
        }
    }
}

/** Finds the project, or the ticket or the pull request, by what is typed: the core finds and orders. */
@Composable
private fun ColumnScope.Where(phone: Phone, shown: DocumentSend, query: String, onQuery: (String) -> Unit) {
    val palette = LocalPalette.current
    val found = remember(phone, shown.turn, query) { phone.sendFound(query) }
    val lines = remember(found) { found.rows.groupBy { it.group }.flatMap { (group, rows) -> listOf<Pair<String, SendRow?>>(group to null) + rows.map { group to it } } }
    Said(found.nothing.ifEmpty { null }, atOnce = false)
    Field("A number or a few words", query, onQuery, "send-field", Modifier.padding(horizontal = EDGE, vertical = Space.Sm))
    Folding(shown.reading) {
        Label("Reading its tickets and pull requests…", Modifier.padding(horizontal = EDGE, vertical = Space.Sm).testTag("send-reading"), color = palette.mute)
    }
    Unfolding(shown.problem) {
        Column(Modifier.padding(horizontal = EDGE, vertical = Space.Sm), verticalArrangement = Arrangement.spacedBy(Space.Md)) {
            Label(it, Modifier.testTag("send-refused"), color = palette.fail)
            FButton("Try again", phone::sendAgain, Modifier.testTag("send-again"))
        }
    }
    Unfolding(found.nothing.ifEmpty { null }) {
        Label(it, Modifier.padding(horizontal = EDGE, vertical = Space.Sm).testTag("send-nothing"), color = palette.mute)
    }
    LazyColumn(Modifier.weight(1f, fill = false).fillMaxWidth().testTag("send-rows"), contentPadding = PaddingValues(bottom = Space.Sm)) {
        items(lines, key = { (group, row) -> row?.key ?: "group:$group" }, contentType = { (_, row) -> row == null }) { (group, row) ->
            val move = Modifier.animateItem(
                fadeInSpec = Motion.spec(Motion.ENTER),
                placementSpec = Motion.spec(Motion.PANEL),
                fadeOutSpec = Motion.spec(Motion.HOVER),
            )
            if (row == null) {
                Label(
                    group,
                    move.padding(start = EDGE, end = EDGE, top = Space.Md, bottom = Space.Xs).testTag("send-group:$group").semantics { heading() },
                    style = Type.Label.copy(fontWeight = FontWeight.Medium),
                    color = palette.mute,
                )
            } else {
                WhereRow(row, move) { phone.sendChoose(row.key) }
            }
        }
    }
}

@Composable
private fun WhereRow(row: SendRow, modifier: Modifier, onChoose: () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .background(pressedFill(source))
            .testTag("send:${row.key}")
            .clickable(source, indication = null, role = Role.Button, onClick = onChoose)
            .padding(horizontal = EDGE, vertical = 7.dp),
        horizontalArrangement = Arrangement.spacedBy(Space.Md),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val icon = when (row.kind) {
            "project" -> Icons.Folder
            "pull" -> Icons.Pull
            else -> Icons.Ticket
        }
        Glyph(icon, palette.mute, size = 17.dp)
        Column(Modifier.weight(1f)) {
            BasicText(foundTitle(row.title), style = Type.Body.copy(color = palette.text), maxLines = 2, overflow = TextOverflow.Ellipsis)
            Label(row.line, style = Type.Small, color = palette.mute)
        }
    }
}

/** The exact text that goes, whole, over the one button that sends it; or why it does not go, and what is left to do. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ColumnScope.Exact(phone: Phone, shown: DocumentSend, onLink: (String) -> Unit) {
    val palette = LocalPalette.current
    val context = LocalContext.current
    Label(shown.sentence, Modifier.padding(horizontal = EDGE, vertical = Space.Xs).testTag("send-sentence"), color = palette.mute)
    Folding(shown.reading) {
        Label("Reading the text that goes…", Modifier.padding(horizontal = EDGE, vertical = Space.Sm).testTag("send-reading"), color = palette.mute)
    }
    AnimatedVisibility(shown.text != null, Modifier.weight(1f, fill = false), enter = fadeIn(Motion.spec(Motion.ENTER)), exit = fadeOut(Motion.spec(Motion.HOVER))) {
        val lines = remember(shown.text) { shown.text.orEmpty().lines() }
        val shape = RoundedCornerShape(10.dp)
        LazyColumn(
            Modifier
                .padding(horizontal = EDGE, vertical = Space.Sm)
                .fillMaxWidth()
                .background(palette.field, shape)
                .border(1.dp, palette.line, shape)
                .testTag("send-text"),
            contentPadding = PaddingValues(horizontal = Space.Md, vertical = Space.Sm),
        ) {
            // An empty line keeps its height.
            items(lines) { BasicText(it.ifEmpty { " " }, style = Type.Small.copy(color = palette.text, fontFamily = FontFamily.Monospace)) }
        }
    }
    Unfolding(shown.problem) {
        Label(it, Modifier.padding(horizontal = EDGE, vertical = Space.Sm).testTag("send-problem"), color = palette.fail)
    }
    // One under the other where a grown text leaves no room for both: no word is cut.
    FlowRow(
        Modifier.fillMaxWidth().padding(start = EDGE, top = Space.Sm, end = EDGE),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm, Alignment.End),
        verticalArrangement = Arrangement.spacedBy(Space.Sm),
    ) {
        FButton(shown.cancel, phone::sendClose, Modifier.testTag("send-cancel"), kind = ButtonKind.Ghost)
        Unfolding(shown.act?.let { it to shown.actSaid }) { (act, said) ->
            FButton(
                said,
                {
                    when (act) {
                        SendAct.Send -> phone.sendPost()
                        SendAct.Again -> phone.sendAgain()
                        SendAct.Open -> shown.url?.let(onLink)
                        SendAct.Share -> {
                            phone.sendClose()
                            share(context, shown.title, shown.document)
                        }
                    }
                },
                Modifier.testTag("send-act"),
                kind = ButtonKind.Primary,
                enabled = shown.ready,
            )
        }
    }
}
