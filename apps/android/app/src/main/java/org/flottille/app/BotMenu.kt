package org.flottille.app

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.flottille.app.face.LocalInSight
import org.flottille.app.ui.ButtonKind
import org.flottille.app.ui.Choice
import org.flottille.app.ui.Confirm
import org.flottille.app.ui.FButton
import org.flottille.app.ui.Field
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Message
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Sheet
import org.flottille.app.ui.Space
import org.flottille.app.ui.SwitchRow
import org.flottille.app.ui.Type
import org.flottille.core.FaceChange
import org.flottille.core.Bot
import org.flottille.core.BotChanges
import org.flottille.core.BotSettings
import org.flottille.core.MemoryEntry
import org.flottille.core.Phone
import org.flottille.core.PhoneException
import org.flottille.core.PhoneView

/** The entries of a bot's ⋯, in the window's words (`crates/flottille-window/src/bots.rs`, `page_menu`). */
const val SETTINGS_ENTRY = "Settings…"
const val NOTEBOOK_ENTRY = "Notebook"
const val MEMORY_ENTRY = "Memory"
const val SHOW_WORK = "Show its work"
const val MARK_DEFAULT = "Mark as default"
const val REMOVE_BOT = "Remove bot…"

/** What no role changes, under its field. */
const val GATE_STAYS_YOURS = "Requests of the gate stay yours whatever the role says."

/** What Save says when the scope names nothing. */
const val PICK_A_PROJECT = "Pick at least one project, or All projects."

/** The modes a bot runs in, with what each does, as the window's settings say them. */
private val MODES = listOf(
    Triple("ask", "Ask", "Every write and every command waits for you."),
    Triple("auto", "Auto", "Safe calls go through; the judge asks you the rest."),
    Triple("full", "Full", "Your own terminal: nothing is held back."),
)

/** The days a task may go without movement, and the ceilings, as the window's selects offer them. */
private val STALE_DAYS = listOf(1, 2, 3, 5, 7, 14, 30)
private val CEILINGS = listOf(20_000L, 60_000L, 80_000L, 120_000L, 200_000L, 400_000L)

private fun daysSaid(days: Int) = if (days == 1) "1 day" else "$days days"

private fun tokensSaid(tokens: Long) = "%,d tokens".format(java.util.Locale.ROOT, tokens)

/** The short list, and the kept value in its place when it is another (set elsewhere). */
private fun <T : Comparable<T>> offered(list: List<T>, kept: T): List<T> = (list + kept).distinct().sorted()

/** What of a bot's ⋯ is open over its page. */
private enum class Shown { Settings, Notebook, Memory }

/**
 * A bot's ⋯ and what it opens (`docs/bots.md`, "Its settings"): its settings, its notebook (read
 * only), its own memory, Show its work, Mark as default and Remove bot…, each
 * through the window's method on the bot's machine. [open] says the menu is out; [onRemoved] once
 * the bot is gone.
 */
@Composable
internal fun BotMenus(
    phone: Phone,
    view: PhoneView,
    bot: Bot,
    open: Boolean,
    onClose: () -> Unit,
    onToast: (String) -> Unit,
    onRemoved: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    var shown by remember(bot.bot) { mutableStateOf<Shown?>(null) }
    var removing by remember(bot.bot) { mutableStateOf(false) }
    // The switch moves at once; the machine keeps the choice, or it moves back with why.
    var work by remember(bot.bot) { mutableStateOf(bot.showWork) }
    LaunchedEffect(bot.showWork) { work = bot.showWork }

    fun set(changes: BotChanges, failed: String, done: String?) {
        scope.launch {
            try {
                phone.setBot(bot.machine, bot.bot, changes)
                if (done != null) onToast(done)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (refused: PhoneException) {
                onToast("$failed: ${refused.why}")
                if (changes.showWork != null) work = bot.showWork
            }
        }
    }

    BotMenu(
        visible = open,
        work = work,
        onClose = onClose,
        onEntry = { entry ->
            when (entry) {
                "settings" -> shown = Shown.Settings
                "notebook" -> shown = Shown.Notebook
                "memory" -> shown = Shown.Memory
                "default" -> set(BotChanges(default = true), "The bot was not changed", "Bot saved")
                "remove" -> removing = true
            }
            onClose()
        },
        onWork = {
            work = it
            set(BotChanges(showWork = it), "Its work could not be shown", null)
        },
    )
    BotSettingsSheet(phone, view, bot, visible = shown == Shown.Settings, onClose = { shown = null }, onToast = onToast)
    NotebookSheet(phone, bot, visible = shown == Shown.Notebook, onClose = { shown = null }, onToast = onToast)
    MemorySheet(phone, bot, visible = shown == Shown.Memory, onClose = { shown = null }, onToast = onToast)
    Confirm(
        visible = removing,
        title = "Remove the bot ${bot.name}?",
        body = "Its conversation, its settings and its own memory go with it. What it noted in a project's memory stays there, and the sessions it launched stay yours.",
        confirm = "Remove bot",
        onConfirm = {
            removing = false
            scope.launch {
                try {
                    phone.removeBot(bot.machine, bot.bot)
                    forgetRail(context, bot.bot)
                    onToast("Bot removed")
                    onRemoved()
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (refused: PhoneException) {
                    onToast("The bot was not removed: ${refused.why}")
                }
            }
        },
        onCancel = { removing = false },
    )
}

/**
 * The ⋯ itself, under the top bar's button (the prototype's phone frame): a card that fades and
 * grows in from its corner over [Motion.PANEL], and goes the same way; a tap outside closes it.
 */
@Composable
private fun BotMenu(visible: Boolean, work: Boolean, onClose: () -> Unit, onEntry: (String) -> Unit, onWork: (Boolean) -> Unit) {
    val palette = LocalPalette.current
    AnimatedVisibility(visible, enter = fadeIn(Motion.spec(Motion.PANEL)), exit = fadeOut(Motion.spec(Motion.PANEL))) {
        Box(Modifier.fillMaxSize()) {
            Box(
                Modifier
                    .fillMaxSize()
                    .testTag("bot-menu-outside")
                    .clickable(indication = null, interactionSource = remember { MutableInteractionSource() }, onClick = onClose),
            )
            Column(
                Modifier
                    .align(Alignment.TopEnd)
                    .padding(top = 52.dp, end = Space.Sm)
                    .animateEnterExit(
                        enter = scaleIn(Motion.spec(Motion.PANEL), initialScale = 0.96f, transformOrigin = TransformOrigin(1f, 0f)),
                        exit = scaleOut(Motion.spec(Motion.PANEL), targetScale = 0.96f, transformOrigin = TransformOrigin(1f, 0f)),
                    )
                    .width(248.dp)
                    .background(palette.card, RoundedCornerShape(10.dp))
                    .border(1.dp, palette.line2, RoundedCornerShape(10.dp))
                    .padding(4.dp)
                    .testTag("bot-menu"),
            ) {
                MenuEntry(Icons.Gear, SETTINGS_ENTRY, "settings", onEntry)
                MenuEntry(Icons.Book, NOTEBOOK_ENTRY, "notebook", onEntry)
                MenuEntry(Icons.Text, MEMORY_ENTRY, "memory", onEntry)
                SwitchRow(SHOW_WORK, on = work, onChange = onWork, tag = "bot-menu:work")
                MenuEntry(Icons.Check, MARK_DEFAULT, "default", onEntry)
                Box(Modifier.padding(vertical = 4.dp).fillMaxWidth().height(1.dp).background(palette.line))
                MenuEntry(Icons.Trash, REMOVE_BOT, "remove", onEntry, danger = true)
            }
        }
    }
}

/** An entry of the ⋯: its icon and its words; its fill and its ink fade over [Motion.HOVER] as it is pressed. */
@Composable
private fun MenuEntry(icon: ImageVector, text: String, tag: String, onEntry: (String) -> Unit, danger: Boolean = false) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val fill by animateColorAsState(if (pressed) palette.hover else palette.hover.copy(alpha = 0f), Motion.spec(Motion.HOVER), label = "menu entry fill")
    val ink by animateColorAsState(
        when {
            pressed && danger -> palette.fail
            pressed -> palette.text
            else -> palette.mute
        },
        Motion.spec(Motion.HOVER),
        label = "menu entry ink",
    )
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 44.dp)
            .background(fill, RoundedCornerShape(6.dp))
            .clickable(interactionSource = source, indication = null, role = Role.Button) { onEntry(tag) }
            .testTag("bot-menu:$tag")
            .padding(horizontal = Space.Md),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Glyph(icon, ink, size = 16.dp)
        Label(text, color = ink)
    }
}

/** A sheet's content, scrolled when it is taller than the sheet. */
@Composable
private fun Scrolled(content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.Xl - Space.Xs),
        verticalArrangement = Arrangement.spacedBy(Space.Md),
        content = content,
    )
}

/** A section of the settings: its title and the sentence under it. */
@Composable
private fun Section(title: String, sentence: String, modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    val palette = LocalPalette.current
    Column(modifier.fillMaxWidth().padding(top = Space.Sm), verticalArrangement = Arrangement.spacedBy(Space.Sm)) {
        Label(title, style = Type.Body.copy(fontWeight = FontWeight.SemiBold))
        Label(sentence, style = Type.Small, color = palette.faint)
        content()
    }
}

/** Choices laid in rows of [perRow], each as wide as the others. */
@Composable
private fun <T> ChoiceRows(items: List<T>, perRow: Int, said: (T) -> String, chosen: (T) -> Boolean, onChoose: (T) -> Unit, modifier: Modifier = Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Space.Sm)) {
        items.chunked(perRow).forEach { row ->
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.Sm)) {
                row.forEach { Choice(said(it), chosen(it), { onChoose(it) }, Modifier.weight(1f)) }
                repeat(perRow - row.size) { Box(Modifier.weight(1f)) }
            }
        }
    }
}

/**
 * A bot's settings (`bot.show`, then `bot.set` with what changed), as the window's: its name, its
 * role, its face, its scope, its mode, its tasks' days and its compaction are changed here; another
 * look, its models and its machine are read.
 */
@Composable
private fun BotSettingsSheet(phone: Phone, view: PhoneView, bot: Bot, visible: Boolean, onClose: () -> Unit, onToast: (String) -> Unit) {
    val palette = LocalPalette.current
    val scope = rememberCoroutineScope()
    var read by remember(bot.bot) { mutableStateOf<BotSettings?>(null) }
    var name by remember(bot.bot) { mutableStateOf("") }
    var role by remember(bot.bot) { mutableStateOf("") }
    var mode by remember(bot.bot) { mutableStateOf("ask") }
    var all by remember(bot.bot) { mutableStateOf(true) }
    val chosen = remember(bot.bot) { mutableStateListOf<String>() }
    var days by remember(bot.bot) { mutableStateOf(3) }
    var ceiling by remember(bot.bot) { mutableStateOf(120_000L) }
    var apart by remember(bot.bot) { mutableStateOf(false) }
    var error by remember(bot.bot) { mutableStateOf<String?>(null) }
    var saving by remember(bot.bot) { mutableStateOf(false) }
    // The face being chosen, when its look is one, and the family whose page is open over the sheet.
    var face by remember(bot.bot) { mutableStateOf<FaceDraft?>(null) }
    var family by remember(bot.bot) { mutableStateOf<String?>(null) }

    // Read each time it opens: what changed elsewhere is what it shows.
    LaunchedEffect(visible) {
        if (!visible) return@LaunchedEffect
        read = null
        error = null
        family = null
        try {
            val settings = phone.botSettings(bot.machine, bot.bot)
            name = settings.name
            role = settings.role
            mode = settings.mode
            all = settings.allProjects
            chosen.clear()
            chosen.addAll(settings.scope)
            days = settings.staleDays
            ceiling = settings.ceiling
            apart = settings.apart
            face = settings.face?.let(::FaceDraft)
            read = settings
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (refused: PhoneException) {
            onToast("The bot's settings could not be read: ${refused.why}")
            onClose()
        }
    }

    fun save() {
        val was = read ?: return
        if (!all && chosen.isEmpty()) {
            error = PICK_A_PROJECT
            return
        }
        val changes = BotChanges(
            name = name.trim().takeIf { it != was.name },
            role = role.takeIf { it != was.role },
            mode = mode.takeIf { it != was.mode },
            allProjects = true.takeIf { all && !was.allProjects },
            // The scope as a set: the order of its projects changes nothing.
            scope = chosen.toList().takeIf { !all && (was.allProjects || it.toSet() != was.scope.toSet()) },
            staleDays = days.takeIf { it != was.staleDays },
            ceiling = ceiling.takeIf { it != was.ceiling },
            apart = apart.takeIf { it != was.apart },
            face = was.face?.let { had -> face?.look?.takeIf { it != had }?.let { FaceChange(had, it, was.takesParts) } },
        )
        if (changes == BotChanges()) {
            onClose()
            return
        }
        saving = true
        scope.launch {
            try {
                val whole = phone.setBot(bot.machine, bot.bot, changes)
                // A machine of before what a face wears keeps its head, its colour and its mouth.
                onToast(if (whole) "Bot saved" else "${name.trim()} has a part of its face only. Update Flottille on ${bot.machine} to keep the rest of it.")
                onClose()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (refused: PhoneException) {
                error = refused.why
            } finally {
                saving = false
            }
        }
    }

    val open by rememberUpdatedState(visible)
    Holding(Until.Written) { open && read?.let { name != it.name || role != it.role || face?.look != it.face } == true }
    val draws = "bot-face-draft-${bot.machine}-${bot.bot}"
    Sheet(visible = visible, title = "${bot.name}'s settings", tag = "bot-settings", onClose = onClose) {
        Crossfade(read, animationSpec = Motion.spec(Motion.HOVER), label = "bot settings read") { settings ->
            if (settings == null) {
                Label("Reading its settings…", Modifier.padding(horizontal = Space.Xl - Space.Xs, vertical = Space.Md), color = palette.mute)
                return@Crossfade
            }
            Scrolled {
                Label("Changes apply from its next message.", style = Type.Label, color = palette.mute)
                Section("Name and look", "How it shows in the sidebar.") {
                    Field("Name", name, { name = it }, tag = "bot-settings-name")
                    val draft = face
                    if (draft == null) {
                        Row(horizontalArrangement = Arrangement.spacedBy(Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                            BotAvatar(phone, bot, size = 28.dp)
                            Label("Its look changes in the window.", style = Type.Small, color = palette.faint)
                        }
                    } else {
                        // Unlike the user's other bots, whichever machine they are on.
                        val others = view.bots.filterNot { it.machine == bot.machine && it.bot == bot.bot }.mapNotNull { it.face }
                        // Under the page of a family, it is out of sight.
                        CompositionLocalProvider(LocalInSight provides (LocalInSight.current && !covered(family != null))) {
                            FaceForm(draft, draws, onSurprise = { draft.surprise(others, role) }, onOpen = { family = it })
                        }
                    }
                }
                Section("Role", "In your own words.") {
                    Field("Role", role, { role = it }, tag = "bot-settings-role", singleLine = false, maxLines = 8)
                    Label(GATE_STAYS_YOURS, style = Type.Small, color = palette.faint)
                }
                // Every project the user's machines list: machines are one.
                val projects = (view.listed.map { it.name } + chosen).distinct().sorted()
                Section("Scope", "The projects it may act in.", Modifier.testTag("bot-settings-scope")) {
                    Choice("All projects", all, { all = true }, Modifier.fillMaxWidth())
                    ChoiceRows(projects, 2, { it }, { !all && it in chosen }, { project ->
                        if (all) {
                            all = false
                            chosen.clear()
                            chosen += project
                        } else if (project in chosen) {
                            chosen -= project
                        } else {
                            chosen += project
                        }
                    })
                }
                Section("Mode", "Applied to the bot and to the sessions it launches.", Modifier.testTag("bot-settings-mode")) {
                    ChoiceRows(MODES, 3, { it.second }, { it.first == mode }, { mode = it.first })
                    Crossfade(MODES.firstOrNull { it.first == mode }?.third.orEmpty(), animationSpec = Motion.spec(Motion.HOVER), label = "mode said") {
                        Label(it, style = Type.Small, color = palette.mute)
                    }
                }
                Section("Models", "Left alone, each uses the provider's recommended model. They change in the window.") {
                    fun said(model: String, effort: String) = when {
                        model.isEmpty() -> "recommended"
                        effort.isEmpty() -> model
                        else -> "$model · $effort"
                    }
                    Column(Modifier.testTag("bot-settings-models").semantics(mergeDescendants = true) {}, verticalArrangement = Arrangement.spacedBy(Space.Xs)) {
                        Label("Model of the bot: ${said(settings.botModel, settings.botEffort)}", style = Type.Label)
                        Label("Model of its sessions: ${said(settings.sessionsModel, settings.sessionsEffort)}", style = Type.Label)
                        Label("Model of its helpers: ${said(settings.helpersModel, settings.helpersEffort)}", style = Type.Label)
                    }
                }
                Section("Tasks", "A task that does not move wakes it.", Modifier.testTag("bot-settings-stale-days")) {
                    Label("A task counts as not moving after", style = Type.Label, color = palette.mute)
                    ChoiceRows(offered(STALE_DAYS, days), 4, ::daysSaid, { it == days }, { days = it })
                }
                Section("Compaction", "Past this size, at rest, it files what lasts and starts afresh.", Modifier.testTag("bot-settings-ceiling")) {
                    Label("Compacts past", style = Type.Label, color = palette.mute)
                    ChoiceRows(offered(CEILINGS, ceiling), 2, ::tokensSaid, { it == ceiling }, { ceiling = it })
                }
                Section("Other bots", "Apart, it writes to none of them and takes no message of theirs.", Modifier.testTag("bot-settings-others")) {
                    ChoiceRows(listOf(false, true), 2, { if (it) "Set apart" else "Talks with them" }, { it == apart }, { apart = it })
                }
                Section("Machine", "Where it runs, its conversation and its memory with it.") {
                    Label(settings.machine.ifEmpty { bot.machine }, Modifier.testTag("bot-settings-machine"))
                }
                Message(error, tag = "bot-settings-error")
                Row(Modifier.fillMaxWidth().padding(top = Space.Sm), horizontalArrangement = Arrangement.End) {
                    FButton("Save", ::save, Modifier.testTag("bot-settings-save"), kind = ButtonKind.Primary, enabled = !saving)
                }
            }
        }
    }
    face?.let { FacePage(it, draws, family.takeIf { visible }, role, onBack = { family = null }) }
}

/** The bot's notebook (`bot.notebook`), read only: what it keeps for itself. */
@Composable
private fun NotebookSheet(phone: Phone, bot: Bot, visible: Boolean, onClose: () -> Unit, onToast: (String) -> Unit) {
    val palette = LocalPalette.current
    var text by remember(bot.bot) { mutableStateOf<String?>(null) }
    LaunchedEffect(visible) {
        if (!visible) return@LaunchedEffect
        text = null
        try {
            text = phone.botNotebook(bot.machine, bot.bot)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (refused: PhoneException) {
            onToast("The bot's notebook could not be read: ${refused.why}")
            onClose()
        }
    }
    Sheet(visible = visible, title = "${bot.name}'s notebook", aside = "Read only", tag = "bot-notebook", onClose = onClose) {
        Crossfade(text, animationSpec = Motion.spec(Motion.HOVER), label = "notebook read") { read ->
            Scrolled {
                when {
                    read == null -> Label("Reading its notebook…", color = palette.mute)
                    read.isBlank() -> Label("Its notebook is empty: the bot writes in it what it is in the middle of.", color = palette.mute)
                    else -> {
                        Label(
                            "What the bot keeps for itself: what it is in the middle of, why, what it waits for. Read only.",
                            style = Type.Label,
                            color = palette.mute,
                        )
                        BasicText(
                            read,
                            Modifier
                                .fillMaxWidth()
                                .background(palette.field, RoundedCornerShape(8.dp))
                                .border(1.dp, palette.line, RoundedCornerShape(8.dp))
                                .padding(Space.Md)
                                .testTag("bot-notebook-text"),
                            style = Type.Label.copy(color = palette.text, fontFamily = FontFamily.Monospace),
                        )
                    }
                }
            }
        }
    }
}

/**
 * The bot's own memory (`memory.list` of its entries): each entry, its type and its day, its body;
 * Remove asks first (`memory.remove`), and the entry folds away once it is done.
 */
@Composable
private fun MemorySheet(phone: Phone, bot: Bot, visible: Boolean, onClose: () -> Unit, onToast: (String) -> Unit) {
    val palette = LocalPalette.current
    val scope = rememberCoroutineScope()
    var entries by remember(bot.bot) { mutableStateOf<List<MemoryEntry>?>(null) }
    val gone = remember(bot.bot) { mutableStateMapOf<String, Boolean>() }
    var removing by remember(bot.bot) { mutableStateOf<MemoryEntry?>(null) }
    LaunchedEffect(visible) {
        if (!visible) return@LaunchedEffect
        entries = null
        gone.clear()
        try {
            entries = phone.botMemory(bot.machine, bot.bot)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (refused: PhoneException) {
            onToast("The bot's memory could not be read: ${refused.why}")
            onClose()
        }
    }
    Sheet(visible = visible, title = "${bot.name}'s memory", tag = "bot-memory", onClose = onClose) {
        Crossfade(entries, animationSpec = Motion.spec(Motion.HOVER), label = "memory read") { listed ->
            Scrolled {
                when {
                    listed == null -> Label("Reading its memory…", color = palette.mute)
                    listed.isEmpty() -> Label(
                        "No entry yet. Flottille records what happens here as it happens, and the memory writer files what the agents note.",
                        color = palette.mute,
                    )
                    else -> listed.forEach { entry ->
                        key(entry.id) {
                            // A removed entry folds away and fades out, with the gap around it.
                            val state = remember { MutableTransitionState(true) }
                            state.targetState = gone[entry.id] != true
                            AnimatedVisibility(
                                visibleState = state,
                                enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER)),
                                exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL)),
                            ) {
                                MemoryRow(entry, onRemove = { removing = entry })
                            }
                        }
                    }
                }
            }
        }
    }
    Confirm(
        visible = removing != null,
        title = "Remove the entry ${removing?.title.orEmpty()}?",
        body = "It is deleted with its revisions: no session recalls it any more.",
        confirm = "Remove entry",
        onConfirm = {
            val entry = removing ?: return@Confirm
            removing = null
            scope.launch {
                try {
                    phone.removeMemory(bot.machine, entry.id)
                    gone[entry.id] = true
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (refused: PhoneException) {
                    onToast("The entry was not removed: ${refused.why}")
                }
            }
        },
        onCancel = { removing = null },
    )
}

private val DAY = DateTimeFormatter.ofPattern("d MMM yyyy", java.util.Locale.ENGLISH)

/** One entry of the bot's memory: its title, its type and its day, its body, and Remove. */
@Composable
private fun MemoryRow(entry: MemoryEntry, onRemove: () -> Unit) {
    val palette = LocalPalette.current
    Column(
        Modifier.fillMaxWidth().testTag("memory:${entry.id}").semantics(mergeDescendants = true) {}.padding(vertical = Space.Xs),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Label(entry.title, style = Type.Label.copy(fontWeight = FontWeight.Medium))
                val day = if (entry.at > 0) DAY.format(Instant.ofEpochMilli(entry.at).atZone(ZoneId.systemDefault())) else ""
                Label(listOf(entry.kind, day).filter { it.isNotEmpty() }.joinToString(" · "), style = Type.Small, color = palette.faint)
            }
            FButton("Remove", onRemove, Modifier.testTag("memory-remove:${entry.id}"), kind = ButtonKind.Ghost)
        }
        if (entry.body.isNotBlank()) {
            BasicText(entry.body, style = Type.Small.copy(color = palette.mute), maxLines = 4, overflow = TextOverflow.Ellipsis)
        }
    }
}
