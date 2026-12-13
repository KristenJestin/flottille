package org.flottille.app

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import java.time.ZoneId
import kotlinx.coroutines.launch
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.Choice
import org.flottille.app.ui.Confirm
import org.flottille.app.ui.Entrance
import org.flottille.app.ui.FButton
import org.flottille.app.ui.Field
import org.flottille.app.ui.IconButton
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Message
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Sheet
import org.flottille.app.ui.Space
import org.flottille.app.ui.Type
import org.flottille.core.ListedProject
import org.flottille.core.MachineState
import org.flottille.core.NewSession
import org.flottille.core.Phone
import org.flottille.core.PhoneException
import org.flottille.core.PhoneView
import org.flottille.core.StartChoices

/** The modes a session starts in, as the session page names them. */
private val StartModes = listOf("ask" to "Ask", "auto" to "Auto", "full" to "Full")

/**
 * **New session** (#1768): a project of any machine first (searchable, each with its machine's
 * mark, the most recent first), then what the window's composer asks, with its defaults: the
 * agent, the mode, where (the project's folder or a workspace) and the first message. The session
 * starts through the window's own method on the project's machine ([Phone.start]); [onStarted]
 * opens it. What the machine refuses, and a machine that is off, is said in the sheet.
 */
@Composable
fun NewSessionSheet(
    visible: Boolean,
    phone: Phone,
    view: PhoneView,
    zone: ZoneId,
    onClose: () -> Unit,
    onStarted: (machine: String, agent: String) -> Unit,
) {
    var project by remember { mutableStateOf<ListedProject?>(null) }
    var query by remember { mutableStateOf("") }
    var askingFull by remember { mutableStateOf(false) }
    val form = remember { FormState() }
    // Each opening starts from the list, with nothing of the last one.
    LaunchedEffect(visible) {
        if (visible) {
            project = null
            query = ""
            form.reset()
        }
    }
    if (visible) {
        BackHandler {
            if (project != null) project = null else onClose()
        }
    }
    Sheet(visible = visible, title = "New session", tag = "new-session-sheet", onClose = onClose) {
        // From the list to the form and back, the one sliding over the other.
        AnimatedContent(
            targetState = project,
            transitionSpec = {
                val forward = targetState != null
                (slideInHorizontally(Motion.spec(Motion.PANEL)) { if (forward) it / 4 else -it / 4 } + fadeIn(Motion.spec(Motion.PANEL))) togetherWith
                    (slideOutHorizontally(Motion.spec(Motion.PANEL)) { if (forward) -it / 4 else it / 4 } + fadeOut(Motion.spec(Motion.HOVER)))
            },
            label = "new session step",
        ) { chosen ->
            if (chosen == null) {
                Projects(view, zone, query, { query = it }) {
                    form.reset()
                    project = it
                }
            } else {
                Form(phone, view, zone, chosen, form, onBack = { project = null }, onFull = { askingFull = true }, onStarted = onStarted)
            }
        }
    }
    Confirm(
        visible = askingFull,
        title = "Start in Full mode?",
        body = "In Full the agents of this session run commands and change files without asking you, until you switch back to Ask or Auto.",
        confirm = "Use Full",
        onConfirm = {
            askingFull = false
            form.mode = "full"
        },
        onCancel = { askingFull = false },
    )
}

/** What the form holds: kept while the sheet is open, so that a refusal leaves the message there. */
private class FormState {
    var choices by mutableStateOf<StartChoices?>(null)
    var agent by mutableStateOf("")
    var mode by mutableStateOf("")
    var workspace by mutableStateOf<String?>(null)
    var message by mutableStateOf("")
    var refused by mutableStateOf<String?>(null)
    var sending by mutableStateOf(false)

    fun reset() {
        choices = null
        agent = ""
        mode = ""
        workspace = null
        message = ""
        refused = null
        sending = false
    }
}

/** Every project of every machine, the most recent first, and the field that searches them by name or machine. */
@Composable
private fun Projects(view: PhoneView, zone: ZoneId, query: String, onQuery: (String) -> Unit, onPick: (ListedProject) -> Unit) {
    val palette = LocalPalette.current
    val machines = view.machines.associateBy { it.name }
    val members = view.members.associateBy { it.name }
    val words = query.trim()
    val shown = view.listed.filter {
        words.isEmpty() || it.name.contains(words, ignoreCase = true) || it.machine.contains(words, ignoreCase = true)
    }
    Column(Modifier.fillMaxWidth().padding(horizontal = Space.Lg), verticalArrangement = Arrangement.spacedBy(Space.Sm)) {
        Field("Project", query, onQuery, tag = "new-session-search")
        Message(
            when {
                shown.isNotEmpty() -> null
                view.listed.isEmpty() -> "Your machines list no project yet."
                else -> "No project matches “$words”."
            },
            tag = "new-session-none",
            failed = false,
        )
        LazyColumn(Modifier.fillMaxWidth().heightIn(max = 420.dp)) {
            items(shown, key = { "${it.machine}:${it.name}" }) { listed ->
                val known = machines[listed.machine]
                val source = remember { MutableInteractionSource() }
                Row(
                    Modifier
                        // A project the search keeps, drops or moves unfolds, folds away or slides.
                        .animateItem(
                            fadeInSpec = Motion.spec(Motion.ENTER),
                            placementSpec = Motion.spec(Motion.PANEL),
                            fadeOutSpec = Motion.spec(Motion.HOVER),
                        )
                        .fillMaxWidth()
                        .background(pressFill(source), RoundedCornerShape(10.dp))
                        .testTag("listed:${listed.machine}:${listed.name}")
                        .clickable(interactionSource = source, indication = null, role = Role.Button) { onPick(listed) }
                        .padding(horizontal = Space.Sm, vertical = Space.Md),
                    horizontalArrangement = Arrangement.spacedBy(Space.Md),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    val on = known?.let { stateLine(it, zone).lowercase() } ?: "not known"
                    MachineMark(members[listed.machine], badgeOf(known?.state), said = "${listed.machine}, $on")
                    Column(Modifier.weight(1f)) {
                        Label(listed.name, style = Type.Body.copy(fontWeight = FontWeight.Medium))
                        Label(listed.machine, style = Type.Small, color = palette.faint)
                    }
                }
            }
        }
    }
}

/** A press fades the fill in over [Motion.HOVER], as every interactive element of the window. */
@Composable
private fun pressFill(source: MutableInteractionSource): androidx.compose.ui.graphics.Color {
    val palette = LocalPalette.current
    val pressed by source.collectIsPressedAsState()
    val fill by animateColorAsState(
        if (pressed) palette.sel else palette.sel.copy(alpha = 0f),
        Motion.spec(Motion.HOVER),
        label = "project fill",
    )
    return fill
}

/** The window's composer for [project]: the agent, the mode, where, the first message, and Start. */
@Composable
private fun Form(
    phone: Phone,
    view: PhoneView,
    zone: ZoneId,
    project: ListedProject,
    form: FormState,
    onBack: () -> Unit,
    onFull: () -> Unit,
    onStarted: (String, String) -> Unit,
) {
    val palette = LocalPalette.current
    val scope = rememberCoroutineScope()
    val known = view.machines.firstOrNull { it.name == project.machine }
    val online = known?.state == MachineState.Online
    // Asked of the machine once it is linked: nothing is asked of one that is off.
    LaunchedEffect(project, online) {
        if (!online || form.choices != null) return@LaunchedEffect
        try {
            val choices = phone.startChoices(project.machine, project.name)
            form.choices = choices
            form.agent = choices.agent
            form.mode = choices.mode
        } catch (refused: PhoneException) {
            form.refused = refused.why
        }
    }
    val choices = form.choices
    val agent = choices?.agents?.firstOrNull { it.name == form.agent }
    val placeReady = form.workspace == null || choices?.places?.any { it.workspace == form.workspace && it.ready } == true
    // A state said once: the machine off first, then why no agent can start, then a refusal.
    val said = when {
        !online -> "${offlineSentence(project.machine, known, zone)}: pick another machine, or wait for it."
        choices != null && choices.agents.isEmpty() -> choices.whyNone.joinToString("\n").ifEmpty { "No agent can start a session on ${project.machine}" }
        else -> form.refused
    }
    val canStart = online && agent != null && placeReady && form.message.isNotBlank() && !form.sending
    Column(
        Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.Lg),
        verticalArrangement = Arrangement.spacedBy(Space.Md),
    ) {
        Entrance(0) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.Sm)) {
                IconButton(Icons.Back, "Projects", onBack, modifier = Modifier.testTag("new-session-projects"))
                val on = known?.let { stateLine(it, zone).lowercase() } ?: "not known"
                MachineMark(view.members.firstOrNull { it.name == project.machine }, badgeOf(known?.state), said = "${project.machine}, $on")
                Column(Modifier.weight(1f).testTag("new-session-project")) {
                    Label(project.name, style = Type.Body.copy(fontWeight = FontWeight.SemiBold))
                    Label(project.machine, style = Type.Small, color = palette.faint)
                }
            }
        }
        Message(said, tag = "new-session-error")
        if (choices != null && choices.agents.isNotEmpty()) {
            Entrance(1) {
                Section("Agent") {
                    choices.agents.forEach {
                        Choice(it.title, form.agent == it.name, { form.agent = it.name }, Modifier.testTag("agent:${it.name}"))
                    }
                }
            }
            Message(agent?.warnings?.takeIf { it.isNotEmpty() }?.joinToString(" · "), tag = "new-session-warning", failed = false)
            Entrance(2) {
                Section("Mode") {
                    StartModes.forEach { (value, name) ->
                        Choice(name, form.mode == value, {
                            // Full lets the agents act without asking: it is confirmed first.
                            if (value == "full" && form.mode != "full") onFull() else form.mode = value
                        }, Modifier.testTag("start-mode:$value"))
                    }
                }
            }
            Entrance(3) {
                Section("Where") {
                    Choice("main", form.workspace == null, { form.workspace = null }, Modifier.testTag("place:main"))
                    choices.places.forEach { place ->
                        Choice(
                            if (place.ready) place.workspace else "${place.workspace} · not ready",
                            form.workspace == place.workspace,
                            { form.workspace = place.workspace },
                            Modifier.testTag("place:${place.workspace}"),
                            enabled = place.ready,
                        )
                    }
                }
            }
        }
        Entrance(4) {
            Field(
                "First message",
                form.message,
                {
                    form.message = it
                    form.refused = null
                },
                tag = "new-session-message",
                singleLine = false,
                maxLines = 6,
            )
        }
        Entrance(5) {
            FButton(
                if (form.sending) "Starting…" else "Start",
                {
                    if (!canStart) return@FButton
                    form.sending = true
                    form.refused = null
                    scope.launch {
                        try {
                            val started = phone.start(
                                NewSession(
                                    machine = project.machine,
                                    project = project.name,
                                    workspace = form.workspace,
                                    agent = agent?.name,
                                    model = agent?.model,
                                    effort = agent?.effort,
                                    mode = form.mode,
                                    message = form.message.trim(),
                                ),
                            )
                            onStarted(project.machine, started)
                        } catch (refused: PhoneException) {
                            form.refused = refused.why
                        } finally {
                            form.sending = false
                        }
                    }
                },
                kind = ButtonKind.Primary,
                enabled = canStart,
                modifier = Modifier.fillMaxWidth().testTag("new-session-start"),
            )
        }
    }
}

/** A labelled row of choices: the label always visible above them. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Section(label: String, content: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
        Label(label, style = Type.Label, color = LocalPalette.current.mute)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalArrangement = Arrangement.spacedBy(Space.Sm)) {
            content()
        }
    }
}
