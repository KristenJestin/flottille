package org.flottille.app

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.expandVertically
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import org.flottille.app.ui.FormHead
import org.flottille.app.ui.LocalPages
import org.flottille.app.ui.OnBack
import org.flottille.app.ui.Page
import org.flottille.app.ui.Radius
import org.flottille.core.StartPlace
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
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
import org.flottille.app.ui.Said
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

/** A session to start: the form [NewSession][org.flottille.core.NewSession] comes of. */
data object NewSessionPage : Page {
    override val rises get() = true

    @Composable
    override fun Content(back: () -> Unit) {
        val app = LocalApp.current
        val pages = LocalPages.current
        NewSessionForm(app.phone, app.view, app.zone, onClose = back) { machine, agent ->
            app.onOpenSession(machine, agent)
            pages.openInstead(SessionKey(machine, agent))
        }
    }
}

/**
 * **New session** (#1768): a project of any machine first (searchable, each with its machine's
 * mark, the most recent first), then what the window's composer asks, with its defaults: the
 * agent, the mode, where (the project's folder or a workspace) and the first message. The session
 * starts through the window's own method on the project's machine ([Phone.start]); [onStarted]
 * opens it in the form's place. What the machine refuses, and a machine that is off, is said in the form.
 */
@Composable
private fun NewSessionForm(
    phone: Phone,
    view: PhoneView,
    zone: ZoneId,
    onClose: () -> Unit,
    onStarted: (machine: String, agent: String) -> Unit,
) {
    val context = LocalContext.current
    var project by rememberSaveable(stateSaver = ProjectSaver) { mutableStateOf<ListedProject?>(null) }
    var query by rememberSaveable { mutableStateOf("") }
    // What Full's confirmation applies, to the form that asked: none while it is not asked.
    var confirmFull by remember { mutableStateOf<(() -> Unit)?>(null) }
    // A viewer starts nothing.
    LaunchedEffect(view.role) { if (view.role == "viewer") onClose() }
    // Back goes from the project's form to the list, then closes.
    OnBack(enabled = project != null) { project = null }
    Column(Modifier.fillMaxSize().testTag("new-session-sheet")) {
        FormHead("New session", onClose)
        // From the list to the form and back, the one sliding over the other.
        AnimatedContent(
            targetState = project,
            modifier = Modifier.weight(1f),
            transitionSpec = {
                val forward = targetState != null
                (slideInHorizontally(Motion.spec(Motion.PANEL)) { if (forward) it / 4 else -it / 4 } + fadeIn(Motion.spec(Motion.PANEL))) togetherWith
                    (slideOutHorizontally(Motion.spec(Motion.PANEL)) { if (forward) -it / 4 else it / 4 } + fadeOut(Motion.spec(Motion.HOVER)))
            },
            label = "new session step",
        ) { chosen ->
            if (chosen == null) {
                Projects(view, zone, query, { query = it }) { project = it }
            } else {
                // A form of its own per project: an answer for another project never lands here.
                val form = rememberSaveable(chosen, saver = FormState.Saver) { FormState().apply { message = Drafts(context)[Drafts.start(chosen)] } }
                Form(
                    phone, view, zone, chosen, form,
                    // One that slides away says nothing.
                    speaks = chosen == project,
                    onBack = { project = null },
                    onFull = { confirmFull = { form.mode = "full" } },
                    onStarted = onStarted,
                )
            }
        }
    }
    Confirm(
        visible = confirmFull != null,
        title = "Start in Full mode?",
        body = "In Full the agents of this session run commands and change files without asking you, until you switch back to Ask or Auto.",
        confirm = "Use Full",
        onConfirm = {
            confirmFull?.invoke()
            confirmFull = null
        },
        onCancel = { confirmFull = null },
    )
}

/** What the form of one project holds: a refusal leaves the message there. */
private class FormState {
    var choices by mutableStateOf<StartChoices?>(null)
    /** Why the choices could not be read; kept until they are asked again. */
    var unread by mutableStateOf<String?>(null)
    /** Each ask of the choices: Try again asks once more. */
    var asked by mutableIntStateOf(0)
    var agent by mutableStateOf("")
    var mode by mutableStateOf("")
    var workspace by mutableStateOf<String?>(null)
    var message by mutableStateOf("")
    /** Why the machine refused the start: said until the message changes. */
    var refused by mutableStateOf<String?>(null)
    var sending by mutableStateOf(false)
    /** The New workspace form, open or not, and what it holds. */
    var making by mutableStateOf(false)
    var workspaceName by mutableStateOf("")
    var branch by mutableStateOf("")
    val bases = mutableStateMapOf<String, String>()
    var creating by mutableStateOf(false)
    var workspaceRefused by mutableStateOf<String?>(null)

    companion object {
        /** What the user chose and typed, through a rotation and the end of the process: the rest is asked again. */
        val Saver = listSaver<FormState, Any?>(
            save = { listOf(it.agent, it.mode, it.workspace, it.message, it.making, it.workspaceName, it.branch, HashMap(it.bases)) },
            restore = { saved ->
                FormState().apply {
                    agent = saved[0] as String
                    mode = saved[1] as String
                    workspace = saved[2] as String?
                    message = saved[3] as String
                    making = saved[4] as Boolean
                    workspaceName = saved[5] as String
                    branch = saved[6] as String
                    (saved[7] as Map<*, *>).forEach { (path, base) -> bases[path as String] = base as String }
                }
            },
        )
    }
}

private val ProjectSaver = listSaver<ListedProject?, Any>(
    save = { if (it == null) emptyList() else listOf(it.machine, it.name, it.last) },
    restore = { (machine, name, last) -> ListedProject(machine as String, name as String, last as Long) },
)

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
        LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false)) {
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
                        .background(pressFill(source), RoundedCornerShape(Radius.Line))
                        .testTag("listed:${listed.machine}:${listed.name}")
                        .clickable(interactionSource = source, indication = null, role = Role.Button) { onPick(listed) }
                        .padding(horizontal = Space.Sm, vertical = Space.Md),
                    horizontalArrangement = Arrangement.spacedBy(Space.Md),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    val on = known?.let { stateLine(it, zone).lowercase() } ?: "not known"
                    ChoicePicture.project(listed.name)()
                    Column(Modifier.weight(1f)) {
                        Label(listed.name, style = Type.Body.copy(fontWeight = FontWeight.Medium))
                        Label(listed.machine, style = Type.Small, color = palette.faint)
                    }
                    MachineMark(members[listed.machine], badgeOf(known?.state), said = "${listed.machine}, $on")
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
    speaks: Boolean,
    onBack: () -> Unit,
    onFull: () -> Unit,
    onStarted: (String, String) -> Unit,
) {
    val palette = LocalPalette.current
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val drafts = remember { Drafts(context) }
    val uncut = LocalUncut.current
    Writing(form.message)
    Holding(Until.Written) { form.workspaceName.isNotEmpty() || form.branch.isNotEmpty() }
    val draft = Drafts.start(project)
    val known = view.machines.firstOrNull { it.name == project.machine }
    val online = known?.state == MachineState.Online
    // Asked of the machine once it is linked, and again on Try again: nothing is asked of one
    // that is off.
    LaunchedEffect(online, form.asked) {
        if (!online || form.choices != null) return@LaunchedEffect
        try {
            val choices = phone.startChoices(project.machine, project.name)
            form.choices = choices
            form.unread = null
            // Asked again after a rotation: what was chosen stays.
            if (form.agent.isEmpty()) form.agent = choices.agent
            if (form.mode.isEmpty()) form.mode = choices.mode
        } catch (refused: PhoneException) {
            form.unread = refused.why
        }
    }
    val choices = form.choices
    val agent = choices?.agents?.firstOrNull { it.name == form.agent }
    // The workspaces the machine listed, and what their events said since: one made here is ready
    // once its machine says so.
    val events = view.workspaces.filter { it.machine == project.machine && it.project == project.name }
    val places = (
        choices?.places.orEmpty().map { place ->
            events.firstOrNull { it.name == place.workspace }?.let { StartPlace(place.workspace, it.state == "ready") } ?: place
        } + events.filter { made -> choices?.places.orEmpty().none { it.workspace == made.name } }
            .map { StartPlace(it.name, it.state == "ready") }
        ).sortedBy { it.workspace }
    val blocked = form.workspace?.takeIf { name -> places.none { it.workspace == name && it.ready } }
    // A state said once: the machine off first, then why nothing can be chosen, then what waits,
    // then a refusal.
    val said = when {
        !online -> "${offlineSentence(project.machine, known, zone)}: pick another machine, or wait for it."
        form.unread != null -> form.unread
        choices != null && choices.agents.isEmpty() -> choices.whyNone.joinToString("\n").ifEmpty { "No agent can start a session on ${project.machine}" }
        blocked != null -> "$blocked is not ready: a session starts there once it is prepared"
        else -> form.refused
    }
    val warning = agent?.warnings?.takeIf { it.isNotEmpty() }?.joinToString(" · ")
    if (speaks) {
        // A machine that goes, a workspace that is prepared: they come and go by themselves.
        Said(said, atOnce = online && blocked == null)
        Said(form.workspaceRefused)
        Said(warning, atOnce = false)
    }
    val canStart = online && agent != null && blocked == null && form.message.isNotBlank() && !form.sending
    Column(
        Modifier
            .fillMaxWidth()
            // The height follows what arrives and leaves, the gap with it.
            .animateContentSize(Motion.spec(Motion.PANEL))
            .verticalScroll(rememberScrollState())
            .padding(start = Space.Lg, end = Space.Lg, bottom = Space.Lg),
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
        Unfolding(online && form.unread != null) {
            FButton(
                "Try again",
                {
                    form.unread = null
                    form.asked += 1
                },
                kind = ButtonKind.Secondary,
                modifier = Modifier.testTag("new-session-retry"),
            )
        }
        // The choices unfold once the machine said them.
        Unfolding(choices != null && choices.agents.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(Space.Md)) {
                val shown = choices ?: return@Column
                Section("Agent") {
                    shown.agents.forEach {
                        Choice(it.title, form.agent == it.name, { form.agent = it.name }, Modifier.testTag("agent:${it.name}"), picture = ChoicePicture.brand(it.name))
                    }
                }
                Message(warning, tag = "new-session-warning", failed = false)
                Message(agent?.let { limitsLine(it.limits, System.currentTimeMillis(), zone) }, tag = "new-session-limits", failed = false)
                Section("Mode") {
                    StartModes.forEach { (value, name) ->
                        Choice(name, form.mode == value, {
                            // Full lets the agents act without asking: it is confirmed first.
                            if (value == "full" && form.mode != "full") onFull() else form.mode = value
                        }, Modifier.testTag("start-mode:$value"))
                    }
                }
                Section("Where") {
                    Choice("main", form.workspace == null, { form.workspace = null }, Modifier.testTag("place:main"))
                    places.forEach { place ->
                        Choice(
                            if (place.ready) place.workspace else "${place.workspace} · not ready",
                            form.workspace == place.workspace,
                            { form.workspace = place.workspace },
                            Modifier.testTag("place:${place.workspace}"),
                            enabled = place.ready,
                        )
                    }
                    // Not a place: it opens the form that makes one, as the window's menu does.
                    Choice("New workspace…", form.making, { form.making = !form.making }, Modifier.testTag("place:new"))
                }
                Unfolding(form.making) {
                    NewWorkspace(shown, form) { name, branch, bases ->
                        form.creating = true
                        form.workspaceRefused = null
                        scope.launch {
                            try {
                                val made = phone.createWorkspace(project.machine, project.name, name, branch, bases)
                                // The workspace made is the place from now on, as in the window.
                                form.workspace = made
                                form.making = false
                                form.workspaceName = ""
                                form.branch = ""
                                form.bases.clear()
                            } catch (refused: PhoneException) {
                                form.workspaceRefused = refused.why
                            } finally {
                                form.creating = false
                            }
                        }
                    }
                }
            }
        }
        Entrance(1) {
            Field(
                "First message",
                form.message,
                {
                    form.message = it
                    form.refused = null
                    if (!form.sending) drafts[draft] = it
                },
                tag = "new-session-message",
                singleLine = false,
                maxLines = 6,
            )
        }
        Entrance(2) {
            FButton(
                if (form.sending) "Starting…" else "Start",
                {
                    if (!canStart) return@FButton
                    form.sending = true
                    form.refused = null
                    scope.launch {
                        try {
                            val started = uncut.going(Until.Sent) {
                                drafts[draft] = ""
                                phone.start(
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
                            }
                            onStarted(project.machine, started)
                        } catch (refused: PhoneException) {
                            form.refused = refused.why
                            drafts[draft] = form.message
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

/** A block that unfolds and fades in, and folds away and fades out, the gap with it. */
@Composable
private fun Unfolding(visible: Boolean, content: @Composable () -> Unit) {
    AnimatedVisibility(
        visible = visible,
        enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
        exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
    ) { content() }
}

/**
 * The window's New workspace form, for the sheet: its name, each repository's base (the project's
 * rule when left empty) and its branch (the machine's own when left empty). [onCreate] is given
 * the name, the branch typed (none when empty) and the bases typed.
 */
@Composable
private fun NewWorkspace(choices: StartChoices, form: FormState, onCreate: (String, String?, Map<String, String>) -> Unit) {
    val palette = LocalPalette.current
    Column(
        Modifier
            .fillMaxWidth()
            .background(palette.card, RoundedCornerShape(Radius.Card))
            .padding(Space.Md)
            .testTag("new-workspace"),
        verticalArrangement = Arrangement.spacedBy(Space.Sm),
    ) {
        Label("New workspace", style = Type.Body.copy(fontWeight = FontWeight.SemiBold))
        Label("A branch of its own in each repository it takes.", style = Type.Small, color = palette.faint)
        Field("Name", form.workspaceName, {
            form.workspaceName = it
            form.workspaceRefused = null
        }, tag = "new-workspace-name")
        Label("For example login-fix", style = Type.Small, color = palette.faint)
        if (choices.repositories.isNotEmpty()) {
            val alone = choices.repositories.singleOrNull()?.path == "."
            Label(if (alone) "Base branch" else "Repositories and their bases", style = Type.Label, color = palette.mute)
            choices.repositories.forEach { repository ->
                Field(
                    if (alone) repository.rule else "${repository.label} · ${repository.rule}",
                    form.bases[repository.path].orEmpty(),
                    { form.bases[repository.path] = it },
                    tag = "new-workspace-base:${repository.path}",
                )
            }
            Label("The base is the project's rule when left empty.", style = Type.Small, color = palette.faint)
        }
        Field("Branch (optional)", form.branch, { form.branch = it }, tag = "new-workspace-branch")
        Label("prefix/name by default. To resume a branch, name it.", style = Type.Small, color = palette.faint)
        Message(form.workspaceRefused, tag = "new-workspace-error")
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.Sm, Alignment.End)) {
            FButton("Cancel", { form.making = false }, kind = ButtonKind.Ghost, modifier = Modifier.testTag("new-workspace-cancel"))
            FButton(
                if (form.creating) "Creating…" else "Create",
                {
                    onCreate(
                        form.workspaceName.trim(),
                        form.branch.trim().ifEmpty { null },
                        form.bases.mapValues { it.value.trim() }.filterValues { it.isNotEmpty() },
                    )
                },
                kind = ButtonKind.Secondary,
                enabled = form.workspaceName.isNotBlank() && !form.creating,
                modifier = Modifier.testTag("new-workspace-create"),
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
