package org.flottille.app

import androidx.activity.compose.BackHandler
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
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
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
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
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
import org.flottille.app.ui.Height
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.LocalToasts
import org.flottille.app.ui.Message
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Radius
import org.flottille.app.ui.Said
import org.flottille.app.ui.Sheet
import org.flottille.app.ui.Space
import org.flottille.app.ui.SwitchRow
import org.flottille.app.ui.Type
import org.flottille.core.FaceChange
import org.flottille.core.Bot
import org.flottille.core.BotAccount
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
 * the bot is gone; [onPage] whether a page of its settings is over the whole screen. What is open, and
 * what was changed in it, is kept through a rotation and the end of the process.
 */
@Composable
internal fun BotMenus(
    phone: Phone,
    view: PhoneView,
    bot: Bot,
    open: Boolean,
    onClose: () -> Unit,
    onToast: (String) -> Unit,
    onDone: (String) -> Unit,
    onRemoved: () -> Unit,
    onPage: (Boolean) -> Unit = {},
) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    var shown by rememberSaveable(bot.bot) { mutableStateOf<Shown?>(null) }
    // Each opening has its number: an answer that comes late closes only the one it was asked from.
    var opening by rememberSaveable(bot.bot) { mutableIntStateOf(0) }
    var removing by remember(bot.bot) { mutableStateOf(false) }
    // The switch moves at once; the machine keeps the choice, or it moves back with why.
    var work by remember(bot.bot) { mutableStateOf(bot.showWork) }
    LaunchedEffect(bot.showWork) { work = bot.showWork }

    fun set(changes: BotChanges, failed: String, done: String?) {
        scope.launch {
            try {
                phone.setBot(bot.machine, bot.bot, changes)
                if (done != null) onDone(done)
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
            opening += 1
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
    BotSettingsSheet(phone, view, bot, visible = shown == Shown.Settings, opening, onClose = { if (it == opening) shown = null }, onToast = onToast, onDone = onDone, onPage = onPage)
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
                    onDone("Bot removed")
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
    val toasts = LocalToasts.current
    if (visible) BackHandler(onBack = onClose)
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
                    // Under the toasts while there are some: none is over an entry.
                    .offset { IntOffset(0, (toasts.height + (Space.Sm - 52.dp).roundToPx()).coerceAtLeast(0)) }
                    .animateEnterExit(
                        enter = scaleIn(Motion.spec(Motion.PANEL), initialScale = 0.96f, transformOrigin = TransformOrigin(1f, 0f)),
                        exit = scaleOut(Motion.spec(Motion.PANEL), targetScale = 0.96f, transformOrigin = TransformOrigin(1f, 0f)),
                    )
                    .width(248.dp)
                    .background(palette.card, RoundedCornerShape(Radius.Card))
                    .border(1.dp, palette.line2, RoundedCornerShape(Radius.Card))
                    .padding(Space.Xs)
                    .testTag("bot-menu"),
            ) {
                MenuEntry(Icons.Sliders, SETTINGS_ENTRY, "settings", onEntry)
                MenuEntry(Icons.File, NOTEBOOK_ENTRY, "notebook", onEntry)
                MenuEntry(Icons.Book, MEMORY_ENTRY, "memory", onEntry)
                SwitchRow(SHOW_WORK, on = work, onChange = onWork, tag = "bot-menu:work")
                MenuEntry(null, MARK_DEFAULT, "default", onEntry)
                Box(Modifier.padding(vertical = Space.Xs).fillMaxWidth().height(1.dp).background(palette.line))
                MenuEntry(Icons.Trash, REMOVE_BOT, "remove", onEntry, danger = true)
            }
        }
    }
}

/** An entry of the ⋯: its icon and its words; its fill and its ink fade over [Motion.HOVER] as it is pressed. */
@Composable
private fun MenuEntry(icon: ImageVector?, text: String, tag: String, onEntry: (String) -> Unit, danger: Boolean = false) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val fill by animateColorAsState(if (pressed) palette.card2 else palette.card2.copy(alpha = 0f), Motion.spec(Motion.HOVER), label = "menu entry fill")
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
            .heightIn(min = Height.Line)
            .background(fill, RoundedCornerShape(Radius.Line))
            .clickable(interactionSource = source, indication = null, role = Role.Button) { onEntry(tag) }
            .testTag("bot-menu:$tag")
            .padding(horizontal = Space.Md),
        horizontalArrangement = Arrangement.spacedBy(Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // Without one its words stay in line with the others.
        if (icon != null) Glyph(icon, ink, size = 16.dp) else Spacer(Modifier.size(16.dp))
        Label(text, color = ink)
    }
}

/** A sheet's content, scrolled when it is taller than the sheet. */
@Composable
private fun Scrolled(content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.Xl),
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
private fun <T> ChoiceRows(items: List<T>, perRow: Int, said: (T) -> String, chosen: (T) -> Boolean, onChoose: (T) -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Space.Sm)) {
        items.chunked(perRow).forEach { row ->
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.Sm)) {
                row.forEach { Choice(said(it), chosen(it), { onChoose(it) }, Modifier.weight(1f), enabled) }
                repeat(perRow - row.size) { Box(Modifier.weight(1f)) }
            }
        }
    }
}

/** What a bot's settings are being changed to, from what they [was]: nothing of it is kept before Save. */
private class BotForm(val was: BotSettings) {
    var name by mutableStateOf(was.name)
    var role by mutableStateOf(was.role)
    var mode by mutableStateOf(was.mode)
    var all by mutableStateOf(was.allProjects)
    var scope by mutableStateOf(was.scope)
    var days by mutableIntStateOf(was.staleDays)
    var ceiling by mutableLongStateOf(was.ceiling)
    var apart by mutableStateOf(was.apart)

    /** The name of the account chosen, empty for the active one: none while there is nothing to choose. */
    private val runsOn = was.accounts.firstOrNull { it.chosen }?.name
    var account by mutableStateOf(runsOn)

    /** The face being chosen, when its look is one. */
    var face by mutableStateOf(was.face?.let { FaceDraft(it) })
        private set

    /** What was written or chosen here and is on the phone nowhere else. */
    val unkept: Boolean get() = name != was.name || role != was.role || face?.look != was.face

    fun project(project: String) {
        scope = when {
            all -> listOf(project)
            project in scope -> scope - project
            else -> scope + project
        }
        all = false
    }

    fun changes() = BotChanges(
        name = name.trim().takeIf { it != was.name },
        role = role.takeIf { it != was.role },
        mode = mode.takeIf { it != was.mode },
        allProjects = true.takeIf { all && !was.allProjects },
        // The scope as a set: the order of its projects changes nothing.
        scope = scope.takeIf { !all && (was.allProjects || it.toSet() != was.scope.toSet()) },
        staleDays = days.takeIf { it != was.staleDays },
        ceiling = ceiling.takeIf { it != was.ceiling },
        apart = apart.takeIf { it != was.apart },
        account = account.takeIf { it != runsOn },
        face = was.face?.let { had -> face?.look?.takeIf { it != had }?.let { FaceChange(had, it, was.takesParts) } },
    )

    companion object {
        /** Everything of it, through a rotation, a change of theme or the end of the process. */
        val Saver = listSaver<BotForm?, Any>(
            save = { form ->
                if (form == null) {
                    emptyList()
                } else {
                    val was = form.was
                    listOf(
                        arrayListOf<Any>(
                            was.name, was.role, was.mode, was.allProjects, ArrayList(was.scope), was.staleDays, was.ceiling, was.apart,
                            was.botModel, was.botEffort, was.sessionsModel, was.sessionsEffort, was.helpersModel, was.helpersEffort,
                            was.machine, was.face?.kept() ?: arrayListOf<Any>(), was.takesParts,
                            ArrayList(was.accounts.map { arrayListOf<Any>(it.name, it.title, it.detail, it.chosen) }),
                        ),
                        form.name, form.role, form.mode, form.all, ArrayList(form.scope), form.days, form.ceiling, form.apart,
                        form.face?.let { arrayListOf<Any>(it.look.kept(), ArrayList(it.locked)) } ?: arrayListOf<Any>(),
                        arrayListOf<Any>().apply { form.account?.let(::add) },
                    )
                }
            },
            restore = { kept ->
                if (kept.isEmpty()) null else BotForm(keptSettings(kept[0] as List<*>)).apply {
                    name = kept[1] as String
                    role = kept[2] as String
                    mode = kept[3] as String
                    all = kept[4] as Boolean
                    scope = words(kept[5])
                    days = kept[6] as Int
                    ceiling = kept[7] as Long
                    apart = kept[8] as Boolean
                    val chosen = kept[9] as List<*>
                    face = if (chosen.isEmpty()) null else FaceDraft(keptLook(chosen[0] as List<*>), words(chosen[1]).toSet())
                    account = words(kept[10]).firstOrNull()
                }
            },
        )

        private fun words(kept: Any?): List<String> = (kept as List<*>).map { it as String }

        private fun keptSettings(was: List<*>) = BotSettings(
            was[0] as String, was[1] as String, was[2] as String, was[3] as Boolean, words(was[4]), was[5] as Int, was[6] as Long, was[7] as Boolean,
            was[8] as String, was[9] as String, was[10] as String, was[11] as String, was[12] as String, was[13] as String,
            was[14] as String, (was[15] as List<*>).takeIf { it.isNotEmpty() }?.let(::keptLook), was[16] as Boolean,
            (was[17] as List<*>).map { one -> (one as List<*>).let { BotAccount(it[0] as String, it[1] as String, it[2] as String, it[3] as Boolean) } },
        )
    }
}

private fun accountSaid(account: BotAccount) = listOf(account.title, account.detail).filter { it.isNotEmpty() }.joinToString(" · ")

/**
 * A bot's settings (`bot.show`, then `bot.set` with what changed), as the window's: its name, its
 * role, its face, its scope, its mode, its account, its tasks' days and its compaction are changed
 * here; another look, its models and its machine are read.
 */
@Composable
private fun BotSettingsSheet(
    phone: Phone,
    view: PhoneView,
    bot: Bot,
    visible: Boolean,
    opening: Int,
    onClose: (opening: Int) -> Unit,
    onToast: (String) -> Unit,
    onDone: (String) -> Unit,
    onPage: (Boolean) -> Unit,
) {
    val palette = LocalPalette.current
    val scope = rememberCoroutineScope()
    val now by rememberUpdatedState(opening)
    val open by rememberUpdatedState(visible)
    // Each opening reads it anew, and is not read again once it is there: what was changed stays.
    var form by rememberSaveable(bot.bot, opening, stateSaver = BotForm.Saver) { mutableStateOf<BotForm?>(null) }
    var error by rememberSaveable(bot.bot, opening) { mutableStateOf<String?>(null) }
    var saving by remember(bot.bot, opening) { mutableStateOf(false) }
    // The family whose page is open over the sheet.
    var family by rememberSaveable(bot.bot, opening) { mutableStateOf<String?>(null) }
    val close = {
        family = null
        onClose(opening)
    }

    // Read each time it opens: what changed elsewhere is what it shows.
    LaunchedEffect(visible, opening) {
        if (!visible || form != null) return@LaunchedEffect
        try {
            form = BotForm(phone.botSettings(bot.machine, bot.bot))
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (refused: PhoneException) {
            onToast("The bot's settings could not be read: ${refused.why}")
            close()
        }
    }

    fun save() {
        val asked = form ?: return
        if (!asked.all && asked.scope.isEmpty()) {
            error = PICK_A_PROJECT
            return
        }
        val changes = asked.changes()
        if (changes == BotChanges()) {
            close()
            return
        }
        saving = true
        scope.launch {
            try {
                val whole = phone.setBot(bot.machine, bot.bot, changes)
                // A machine of before what a face wears keeps its head, its colour and its mouth.
                if (whole) onDone("Bot saved") else onToast("${asked.name.trim()} has a part of its face only. Update Flottille on ${bot.machine} to keep the rest of it.")
                close()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (refused: PhoneException) {
                // Its form may be gone, or another opened since: it is said all the same.
                if (now == opening && open) error = refused.why else onToast("The bot was not changed: ${refused.why}")
            } finally {
                saving = false
            }
        }
    }

    Holding(Until.Written) { open && form?.unkept == true }
    LaunchedEffect(visible && family != null) { onPage(visible && family != null) }
    // Refused again after another Save, it is said again.
    Said(error.takeIf { visible && !saving })
    val draws = "bot-face-draft-${bot.machine}-${bot.bot}"
    Sheet(visible = visible, title = "${bot.name}'s settings", tag = "bot-settings", onClose = close) {
        Crossfade(form, animationSpec = Motion.spec(Motion.HOVER), label = "bot settings read") { asked ->
            if (asked == null) {
                Label("Reading its settings…", Modifier.padding(horizontal = Space.Xl, vertical = Space.Md), color = palette.mute)
                return@Crossfade
            }
            val settings = asked.was
            // While it is saved, it is not edited.
            val enabled = !saving
            Scrolled {
                Label("Changes apply from its next message.", style = Type.Label, color = palette.mute)
                Section("Name and look", "How it shows in the sidebar.") {
                    Field("Name", asked.name, { asked.name = it }, tag = "bot-settings-name", enabled = enabled)
                    val draft = asked.face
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
                            FaceForm(draft, draws, enabled, onSurprise = { draft.surprise(others, asked.role) }, onOpen = { family = it })
                        }
                    }
                }
                Section("Role", "In your own words.") {
                    Field("Role", asked.role, { asked.role = it }, tag = "bot-settings-role", singleLine = false, maxLines = 8, enabled = enabled)
                    Label(GATE_STAYS_YOURS, style = Type.Small, color = palette.faint)
                }
                // Every project the user's machines list: machines are one.
                val projects = (view.listed.map { it.name } + asked.scope).distinct().sorted()
                Section("Scope", "The projects it may act in.", Modifier.testTag("bot-settings-scope")) {
                    Choice("All projects", asked.all, { asked.all = true }, Modifier.fillMaxWidth(), enabled)
                    ChoiceRows(projects, 2, { it }, { !asked.all && it in asked.scope }, asked::project, enabled = enabled)
                }
                Section("Mode", "Applied to the bot and to the sessions it launches.", Modifier.testTag("bot-settings-mode")) {
                    ChoiceRows(MODES, 3, { it.second }, { it.first == asked.mode }, { asked.mode = it.first }, enabled = enabled)
                    Crossfade(MODES.firstOrNull { it.first == asked.mode }?.third.orEmpty(), animationSpec = Motion.spec(Motion.HOVER), label = "mode said") {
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
                if (settings.accounts.isNotEmpty()) {
                    Section("Account", "It goes on there with its next turn, at once when something waits.", Modifier.testTag("bot-settings-account")) {
                        ChoiceRows(settings.accounts, 1, ::accountSaid, { it.name == asked.account }, { asked.account = it.name }, enabled = enabled)
                    }
                }
                Section("Tasks", "A task that does not move wakes it.", Modifier.testTag("bot-settings-stale-days")) {
                    Label("A task counts as not moving after", style = Type.Label, color = palette.mute)
                    ChoiceRows(offered(STALE_DAYS, asked.days), 4, ::daysSaid, { it == asked.days }, { asked.days = it }, enabled = enabled)
                }
                Section("Compaction", "Past this size, at rest, it files what lasts and starts afresh.", Modifier.testTag("bot-settings-ceiling")) {
                    Label("Compacts past", style = Type.Label, color = palette.mute)
                    ChoiceRows(offered(CEILINGS, asked.ceiling), 2, ::tokensSaid, { it == asked.ceiling }, { asked.ceiling = it }, enabled = enabled)
                }
                Section("Other bots", "Apart, it writes to none of them and takes no message of theirs.", Modifier.testTag("bot-settings-others")) {
                    ChoiceRows(listOf(false, true), 2, { if (it) "Set apart" else "Talks with them" }, { it == asked.apart }, { asked.apart = it }, enabled = enabled)
                }
                Section("Machine", "Where it runs, its conversation and its memory with it.") {
                    Label(settings.machine.ifEmpty { bot.machine }, Modifier.testTag("bot-settings-machine"))
                }
                Message(error, tag = "bot-settings-error")
                Row(Modifier.fillMaxWidth().padding(top = Space.Sm), horizontalArrangement = Arrangement.End) {
                    FButton("Save", ::save, Modifier.testTag("bot-settings-save"), kind = ButtonKind.Primary, enabled = enabled)
                }
            }
        }
    }
    form?.let { asked -> asked.face?.let { FacePage(it, draws, family.takeIf { visible }, asked.role, onBack = { family = null }) } }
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
                                .background(palette.field, RoundedCornerShape(Radius.Line))
                                .border(1.dp, palette.line, RoundedCornerShape(Radius.Line))
                                .padding(Space.Md)
                                .testTag("bot-notebook-text"),
                            style = Type.Code.copy(color = palette.text),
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
        verticalArrangement = Arrangement.spacedBy(Space.Hair),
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
