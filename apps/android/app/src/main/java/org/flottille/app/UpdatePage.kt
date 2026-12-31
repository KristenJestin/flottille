package org.flottille.app

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathMeasure
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import java.time.ZoneId
import kotlin.math.roundToInt
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.FButton
import org.flottille.app.ui.FadingWords
import org.flottille.app.ui.FillingLine
import org.flottille.app.ui.Group
import org.flottille.app.ui.GroupRow
import org.flottille.app.ui.Height
import org.flottille.app.ui.Label
import org.flottille.app.ui.Leads
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Page
import org.flottille.app.ui.PageHead
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.app.ui.Unfolding
import org.flottille.app.ui.breathing
import org.flottille.core.Machine
import org.flottille.core.MachineState

// How the app's update is drawn, and in which words: all of it is here, from the one value that says
// where it is (`UpdateState`). A row of the first page and one of Settings lead to its page.

/** The one action of a state: at most one at a time. */
private enum class Act(val label: String, val kind: ButtonKind) {
    Update("Update", ButtonKind.Primary),
    Allow("Allow", ButtonKind.Primary),
    Continue("Continue", ButtonKind.Primary),
    Again("Try again", ButtonKind.Primary),
    Stop("Stop", ButtonKind.Secondary),
    Check("Check", ButtonKind.Secondary),
}

/**
 * What a state says: its [title], a few [words] under it, and a [note] only when there is something to
 * explain. [failed] words are the failure's colour; [skips], the version can be skipped; [byHand],
 * GitHub's page is all that is left; it [waits], and can be given back.
 */
private data class Said(
    val title: String,
    val words: String,
    val act: Act?,
    val note: String? = null,
    val failed: Boolean = false,
    val skips: Boolean = false,
    val byHand: Boolean = false,
    val waits: Boolean = false,
)

private fun said(model: UpdateModel): Said {
    val here = whole(model.installed)
    val state = model.state
    fun out(state: UpdateState) = "${whole(state.release!!.version)} is out"
    return when (state) {
        // Nothing is said of the newest version when the app does not know it.
        UpdateState.Quiet ->
            Said(here, if (model.looked == 0L) "Not checked yet" else if (model.lookedAgo == "now") "Checked just now" else "Checked ${model.lookedAgo} ago", Act.Check)
        UpdateState.UpToDate, UpdateState.Updated ->
            Said(here, if (model.installed.channel == "beta" && !model.betas) "No release is newer than this beta yet" else "The newest version", Act.Check)
        is UpdateState.Skipped -> Said(here, "${whole(state.version)} skipped", Act.Check)
        UpdateState.Looking -> Said(here, "Looking…", Act.Check)
        UpdateState.Unreachable -> Said(here, "GitHub could not be reached", Act.Check, failed = true)
        // Nothing to do before then: Check comes back at that time.
        is UpdateState.Limited ->
            Said(here, "Look again after ${timeOfDay(state.until, ZoneId.systemDefault())}", null, "GitHub was asked too much from this network.")
        is UpdateState.NoApk -> Said(here, "${whole(state.version)} is out, not yet for phones", Act.Check, byHand = true)
        is UpdateState.Offered -> Said(out(state), if (state.downloaded) "Downloaded" else "${megabytes(state.release)} MB", Act.Update, skips = true)
        is UpdateState.Permission ->
            Said(out(state), "Android asks once", Act.Allow, "Allow Flottille to install apps: that is how it installs its own update.", skips = true)
        is UpdateState.Downloading -> {
            val all = megabytes(state.release)
            Said("Downloading ${whole(state.release.version)}", "${(model.progress * all).roundToInt()} of $all MB", Act.Stop)
        }
        is UpdateState.Waiting -> Said("${whole(state.release.version)} is ready", "Installs once ${words(state.until)}", null, waits = true)
        is UpdateState.Installing -> {
            val title = "Installing ${whole(state.release.version)}"
            if (state.asks) Said(title, "Android asks you to confirm", Act.Continue) else Said(title, "Flottille closes for a moment", null)
        }
        is UpdateState.Failed ->
            Said(out(state), if (state.why == Why.Cut) "The download stopped" else "Android did not install it", Act.Again, failed = true, skips = true)
        is UpdateState.Refused -> when (state.why) {
            Why.Gone -> Said(out(state), "No longer there", null, "This version was taken away from GitHub.", failed = true, byHand = true)
            Why.Elsewhere ->
                Said(out(state), "Not downloaded", null, "GitHub sent the download to an address this version does not know.", failed = true, byHand = true)
            Why.NotNewer -> Said(out(state), "Not installed", null, "The file is not newer than this app. It was deleted.", failed = true, byHand = true)
            else -> Said(out(state), "Not installed", null, "The file is not Flottille's. It was deleted.", failed = true, byHand = true)
        }
    }
}

private fun words(until: Until): String = when (until) {
    Until.Sent -> "your message is sent"
    Until.Answered -> "your answer is sent"
    Until.File -> "your file is sent"
    Until.Written -> "you have finished writing"
    Until.Placed -> "your picture is placed"
}

/** A version that no line cuts: a word joiner, which nobody sees, after its hyphen. */
private fun whole(version: AppVersion) = version.toString().replace("-", "-⁠")

/** What there is to download, rounded up. */
private fun megabytes(release: Release): Int = (((release.apk?.size ?: 0) + 999_999) / 1_000_000).toInt()

/** The words under the title, which breathe while the app looks, and a check drawn after them once it was updated. */
@Composable
private fun Under(model: UpdateModel, said: Said, modifier: Modifier = Modifier, words: String = said.words) {
    val palette = LocalPalette.current
    val state = model.state
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(Space.Xs), verticalAlignment = Alignment.CenterVertically) {
        FadingWords(
            words,
            // A count that grows is one moment: it does not fade at each percent.
            if (state is UpdateState.Downloading) UpdateState.Downloading::class else words,
            Modifier.weight(1f, fill = false).alpha(breathing(state == UpdateState.Looking)),
            Type.Label,
            if (said.failed) palette.fail else palette.mute,
        )
        AnimatedVisibility(state == UpdateState.Updated, enter = fadeIn(Motion.spec(Motion.HOVER)), exit = fadeOut(Motion.spec(Motion.HOVER))) { DrawnCheck() }
    }
}

/** A check that draws itself once. */
@Composable
private fun DrawnCheck() {
    val ink = LocalPalette.current.ok
    val drawn = remember { Animatable(0f) }
    LaunchedEffect(Unit) { drawn.animateTo(1f, Motion.spec(Motion.COVER, delay = Motion.ENTER)) }
    Canvas(Modifier.size(15.dp).testTag("update-done")) {
        val unit = size.width / 24
        val whole = Path().apply {
            moveTo(5 * unit, 12 * unit)
            lineTo(9 * unit, 16 * unit)
            lineTo(19 * unit, 6 * unit)
        }
        val measure = PathMeasure().apply { setPath(whole, false) }
        val part = Path()
        measure.getSegment(0f, measure.length * drawn.value, part, true)
        drawPath(part, ink, style = Stroke(2.2f * unit, cap = StrokeCap.Round, join = StrokeJoin.Round))
    }
}

/** The line under a row, or over the page's button: how much came, or that it waits. */
@Composable
private fun Goes(model: UpdateModel, modifier: Modifier) {
    val state = model.state
    FillingLine(model.progress.takeIf { state is UpdateState.Downloading }, state is UpdateState.Waiting || state is UpdateState.Installing, modifier)
}

/** The row of Settings that leads to the update's page: a dot says that there is something there. */
@Composable
fun UpdateRow(model: UpdateModel, onOpen: () -> Unit) {
    val said = said(model)
    val dot by animateFloatAsState(if (model.state.release != null) 1f else 0f, Motion.spec(Motion.PANEL), label = "update dot")
    Box {
        GroupRow(
            Modifier.testTag("update-row"),
            first = true,
            onClick = onOpen,
            minHeight = 70.dp,
            end = {
                Box(Modifier.size(7.dp).alpha(dot).background(LocalPalette.current.acc, CircleShape))
                Leads()
            },
        ) {
            FadingWords(said.title, said.title)
            Under(model, said)
        }
        Goes(model, Modifier.align(Alignment.BottomCenter))
    }
}

/** The row of the first page, while there is a version to say something of. */
@Composable
fun UpdateLine(model: UpdateModel, onOpen: () -> Unit, modifier: Modifier = Modifier) {
    val now = said(model)
    Unfolding(now.takeIf { model.state.release != null }, modifier) { said ->
        Group(Modifier.padding(bottom = Space.Md)) {
            Box {
                GroupRow(Modifier.testTag("update-line"), first = true, onClick = onOpen, minHeight = 70.dp, end = { Leads() }) {
                    // Alone on this page, the version says whose it is.
                    val title = model.state.release?.version?.let { said.title.replace(whole(it), "Flottille ${whole(it)}") } ?: said.title
                    FadingWords(title, title)
                    Under(model, said, words = if (model.state is UpdateState.Offered) "See what's new" else said.words)
                }
                Goes(model, Modifier.align(Alignment.BottomCenter))
            }
        }
    }
}

/** The app's own update; a build that looks for none has no way here. */
data object UpdatesPage : Page {
    @Composable
    override fun Content(back: () -> Unit) {
        val app = LocalApp.current
        UpdatePage(app.updates ?: return, app.view.machines, back)
    }
}

/**
 * The update's own page: the version, its size, what is new in it, the [machines] that are behind; and
 * at the bottom the one button of where it is, with Skip this version under it, Not now while it waits,
 * or GitHub's page where nothing else is left.
 */
@Composable
fun UpdatePage(model: UpdateModel, machines: List<Machine>, onBack: () -> Unit) {
    val palette = LocalPalette.current
    val context = LocalContext.current
    val browser = LocalUriHandler.current
    val said = said(model)
    val release = model.state.release
    Column(Modifier.fillMaxSize().background(palette.bg).testTag("update-page")) {
        PageHead(onBack, "update-back") { FadingWords(said.title, said.title, Modifier.semantics(mergeDescendants = true) {}.testTag("update-title"), Type.Title) }
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(start = Space.Xl, end = Space.Xl, bottom = 32.dp)) {
            Under(
                model,
                said,
                Modifier
                    // Said as it changes, but not at each percent.
                    .semantics(mergeDescendants = true) { if (model.state !is UpdateState.Downloading) liveRegion = LiveRegionMode.Polite }
                    .testTag("update-said"),
            )
            Unfolding(release) { shown ->
                Column(Modifier.padding(top = Space.Lg)) {
                    if (shown.notes.isNotEmpty()) Notes(shown.notes, Modifier.testTag("update-notes"))
                    val behind = machines.filter { it.state == MachineState.NeedsUpdate }
                    Unfolding(behind.takeIf { it.isNotEmpty() }) { Together(it) }
                }
            }
        }
        Box {
            Column(Modifier.fillMaxWidth().padding(start = Space.Xl, top = Space.Roomy, end = Space.Xl, bottom = Space.Lg)) {
                Unfolding(said.note) { note -> Label(note, Modifier.padding(bottom = Space.Md).testTag("update-note"), Type.Label, palette.mute) }
                Unfolding(said.act) { act ->
                    FButton(
                        act.label,
                        {
                            when (act) {
                                Act.Check -> model.check()
                                Act.Allow -> allowInstalling(context)
                                Act.Continue -> model.proceed()
                                Act.Stop -> model.stop()
                                Act.Update, Act.Again -> model.update()
                            }
                        },
                        Wide.testTag("update-action"),
                        act.kind,
                        enabled = model.state != UpdateState.Looking && said.act != null,
                    )
                }
                Unfolding(Unit.takeIf { said.skips }) {
                    FButton("Skip this version", model::skip, Modifier.padding(top = Space.Xs).then(Wide).testTag("update-skip"), ButtonKind.Ghost)
                }
                Unfolding(Unit.takeIf { said.waits }) {
                    FButton("Not now", model::later, Wide.testTag("update-later"), ButtonKind.Ghost)
                }
                Unfolding(Unit.takeIf { said.byHand }) {
                    FButton(
                        "Open on GitHub",
                        // A phone with no browser has none.
                        { runCatching { browser.openUri(model.page) } },
                        Modifier.padding(top = if (said.act == null) 0.dp else Space.Sm).then(Wide).testTag("update-github"),
                    )
                }
            }
            Goes(model, Modifier.align(Alignment.TopCenter))
        }
    }
}

private val Wide = Modifier.fillMaxWidth().heightIn(min = Height.Button)

/** What is new, by area (`whatsNew`): a quiet head for each, and its notes. */
@Composable
private fun Notes(notes: String, modifier: Modifier) {
    val palette = LocalPalette.current
    val lines = remember(notes) { notes.lines().filter { it.isNotBlank() } }
    Column(modifier) {
        lines.forEachIndexed { at, line ->
            when {
                line.startsWith("### ") ->
                    Label(line.removePrefix("### "), Modifier.padding(top = if (at == 0) Space.Tight else Space.Lg, bottom = Space.Tight), Type.Heading, palette.mute)
                else -> Row(Modifier.padding(vertical = Space.Tight)) {
                    // In the middle of the first line, whatever the size of the text.
                    val middle = with(LocalDensity.current) { (Type.Body.lineHeight / 2).toDp() - Space.Hair }
                    Box(Modifier.padding(start = Space.Hair, top = middle, end = Space.Snug).size(4.dp).background(palette.faint, CircleShape))
                    Markdown(line.removePrefix("- ").trim())
                }
            }
        }
    }
}

/** The version a machine that is behind runs, in the core's own sentence (`flottille-link`, `Hello`). */
private val RUNS = Regex("""runs Flottille (\S+)""")

@Composable
private fun Together(machines: List<Machine>) {
    val palette = LocalPalette.current
    Column(Modifier.padding(top = Space.Lg).testTag("update-together")) {
        Label("Goes with it", Modifier.padding(bottom = Space.Tight), Type.Heading, palette.mute)
        machines.forEach { machine ->
            Column(Modifier.padding(vertical = Space.Snug).semantics(mergeDescendants = true) {}) {
                Label(machine.name, style = Type.Body)
                val runs = RUNS.find(machine.why)?.let { "Runs ${it.groupValues[1]}: update it too" } ?: "Update it too"
                Label("$runs, or your phone no longer reaches it.", style = Type.Label, color = palette.mute)
            }
        }
    }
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
