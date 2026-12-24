package org.flottille.app

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import java.time.ZoneId
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.Choice
import org.flottille.app.ui.FButton
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.Machine
import org.flottille.core.MachineState

/**
 * The next version, said on one quiet line of the first page: See opens Settings, where its card is
 * ([UpdateSection]), and the cross hides both until the version after.
 */
@Composable
fun UpdateLine(model: UpdateModel, onSee: () -> Unit, modifier: Modifier = Modifier) {
    val palette = LocalPalette.current
    Unfolding(model.state.takeIf { it.release != null }, modifier) { state ->
        Row(
            Modifier
                .padding(vertical = Space.Xs)
                .fillMaxWidth()
                .background(palette.card, RoundedCornerShape(12.dp))
                .border(1.dp, palette.line, RoundedCornerShape(12.dp))
                .padding(start = Space.Md)
                .testTag("update-line"),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Crossfade(title(state, model.installed), Modifier.weight(1f), Motion.spec(Motion.HOVER), label = "update line") {
                Label(it, style = Type.Label)
            }
            FButton("See", onSee, kind = ButtonKind.Ghost, modifier = Modifier.testTag("update-see"))
            IconButton(Icons.Close, HIDE, model::hide, modifier = Modifier.testTag("update-line-hide"))
        }
    }
}

/**
 * Settings' updates: this version, or the card of the next one (what goes with it, its one action,
 * what is new in it), and Check now. Each part unfolds and folds away with its gap.
 */
@Composable
fun UpdateSection(model: UpdateModel, machines: List<Machine>) {
    val palette = LocalPalette.current
    val context = LocalContext.current
    val browser = LocalUriHandler.current
    val state = model.state
    val release = state.release
    var open by rememberSaveable { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(Space.Sm)) {
        Label("Updates", style = Type.Heading, color = palette.mute)
        Column(
            Modifier
                .fillMaxWidth()
                .background(palette.card, RoundedCornerShape(12.dp))
                .border(1.dp, palette.line, RoundedCornerShape(12.dp))
                .padding(Space.Md)
                .testTag("update-card"),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Crossfade(title(state, model.installed), Modifier.weight(1f), Motion.spec(Motion.HOVER), label = "update title") {
                    Label(it, modifier = Modifier.testTag("update-title"))
                }
                AnimatedVisibility(release != null, enter = fadeIn(Motion.spec(Motion.ENTER)), exit = fadeOut(Motion.spec(Motion.HOVER))) {
                    IconButton(Icons.Close, HIDE, model::hide, modifier = Modifier.testTag("update-hide"), size = 36.dp)
                }
            }
            Unfolding(said(state, model)) { (words, failed) ->
                Crossfade(words, Modifier.padding(top = Space.Xs), Motion.spec(Motion.HOVER), label = "update words") {
                    Label(it, style = Type.Label, color = if (failed) palette.fail else palette.mute, modifier = Modifier.testTag("update-said"))
                }
            }
            Unfolding(state as? UpdateState.Downloading) { Progress(model.progress, megabytes(it.release)) }
            // What the phone knows of its machines, in the words of the Machines page.
            val behind = machines.filter { it.state == MachineState.NeedsUpdate }
            Unfolding(behind.takeIf { release != null && it.isNotEmpty() }) { together ->
                Column(Modifier.padding(top = Space.Md).testTag("update-together"), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Label("Your phone and these machines go together: update what is behind too.", style = Type.Label)
                    together.forEach { machine ->
                        Label("${machine.name}: ${stateLine(machine, ZoneId.systemDefault()).lowercase()}", style = Type.Label, color = palette.wait)
                        if (machine.why.isNotEmpty()) Label(machine.why, style = Type.Small, color = palette.mute)
                    }
                }
            }
            Unfolding(action(state)) { label ->
                FButton(
                    label,
                    {
                        when (model.state) {
                            is UpdateState.Permission -> allowInstalling(context)
                            is UpdateState.Installing -> model.proceed()
                            else -> model.update()
                        }
                    },
                    kind = ButtonKind.Primary,
                    modifier = Modifier.padding(top = Space.Md).testTag("update-action"),
                )
            }
            Unfolding(release?.notes?.takeIf { it.isNotEmpty() }) { notes ->
                Column(Modifier.padding(top = Space.Sm)) {
                    val count = remember(notes) { notes.lines().count { it.startsWith("- ") } }
                    FoldRow("What's new", count, open, "update-notes-fold") { open = !open }
                    Shown(open) { Markdown(notes, Modifier.padding(horizontal = Space.Sm, vertical = Space.Xs).testTag("update-notes")) }
                }
            }
        }
        // Which versions are followed: the choice is the phone's own.
        val busy = state is UpdateState.Looking || state.underWay
        Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm)) {
            Choice("Stable", chosen = !model.betas, onChoose = { model.follow(betas = false) }, Modifier.testTag("update-stable"), enabled = !busy)
            Choice("Beta", chosen = model.betas, onChoose = { model.follow(betas = true) }, Modifier.testTag("update-beta"), enabled = !busy)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm)) {
            FButton("Check now", model::check, enabled = !busy, modifier = Modifier.testTag("update-check"))
            // The way out whatever goes wrong: a phone with no browser has none.
            FButton("Open on GitHub", { runCatching { browser.openUri(model.page) } }, kind = ButtonKind.Ghost, modifier = Modifier.testTag("update-page"))
        }
    }
}

private const val HIDE = "Hide until the next version"

/** What unfolds while [value] is there, and folds away still drawn from the last one. */
@Composable
private fun <T : Any> Unfolding(value: T?, modifier: Modifier = Modifier, content: @Composable (T) -> Unit) {
    var last by remember { mutableStateOf(value) }
    if (value != null) last = value
    AnimatedVisibility(
        value != null,
        modifier,
        enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
        exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
    ) { last?.let { content(it) } }
}

@Composable
private fun Progress(done: Float, whole: String) {
    val palette = LocalPalette.current
    val width by animateFloatAsState(done, Motion.spec(Motion.HOVER), label = "download")
    Column(Modifier.padding(top = Space.Sm), verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
        Box(Modifier.fillMaxWidth().height(4.dp).background(palette.line2, CircleShape)) {
            Box(Modifier.fillMaxWidth(width).fillMaxHeight().background(palette.acc, CircleShape))
        }
        Label("${(done * 100).toInt()}% of $whole", style = Type.Small, color = palette.mute, modifier = Modifier.testTag("update-progress"))
    }
}

private fun title(state: UpdateState, installed: AppVersion): String = when (state) {
    is UpdateState.Downloading -> "Downloading Flottille ${state.release.version}"
    is UpdateState.Waiting -> "Flottille ${state.release.version} is ready"
    is UpdateState.Installing -> "Installing Flottille ${state.release.version}"
    else -> state.release?.let { "Flottille ${it.version} is out" } ?: "Flottille $installed"
}

/** What there is to download, rounded up. */
private fun megabytes(release: Release): String = "${((release.apk?.size ?: 0) + 999_999) / 1_000_000} MB"

/** What the card says under its title, and whether something went wrong. */
private fun said(state: UpdateState, model: UpdateModel): Pair<String, Boolean>? = when (state) {
    UpdateState.Looking -> "Looking for the next version…" to false
    UpdateState.UpToDate ->
        (if (model.installed.channel == "beta" && !model.betas) "No release is newer than this beta yet." else "This is the newest version.") to false
    is UpdateState.NotFound -> state.why to true
    is UpdateState.Offered -> "${megabytes(state.release)} to download." to false
    is UpdateState.Permission -> "Android asks once whether Flottille may install apps: that is how it installs its own update." to false
    is UpdateState.Waiting -> "It installs by itself once ${words(state.until)}." to false
    is UpdateState.Installing -> (if (state.asks) "Android asks you to confirm." else "Flottille closes while it installs.") to false
    is UpdateState.Failed -> state.why to true
    is UpdateState.Refused -> state.why to true
    else -> null
}

private fun words(until: Until): String = when (until) {
    Until.Sent -> "your message is sent"
    Until.Started -> "your session has started"
    Until.Answered -> "your answer is given"
    Until.Written -> "you are done writing"
    Until.Placed -> "what you shared has its session"
}

private fun action(state: UpdateState): String? = when (state) {
    is UpdateState.Offered -> "Update"
    is UpdateState.Permission -> "Allow"
    is UpdateState.Failed -> "Try again"
    is UpdateState.Installing -> "Continue".takeIf { state.asks }
    else -> null
}

/** Android's page that lets the app install apps; back from it, the update goes on. */
private fun allowInstalling(context: Context) {
    val page = Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}"))
    try {
        context.startActivity(page)
    } catch (none: ActivityNotFoundException) {
        // A system without the app's own page has the list of the apps.
        context.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES))
    }
}
