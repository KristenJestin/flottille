package org.flottille.app

import androidx.compose.animation.Crossfade
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import kotlinx.coroutines.launch
import org.flottille.app.ui.Confirm
import org.flottille.app.ui.Entrance
import org.flottille.app.ui.FButton
import org.flottille.app.ui.FadingWords
import org.flottille.app.ui.Glyph
import org.flottille.app.ui.Group
import org.flottille.app.ui.GroupRow
import org.flottille.app.ui.Icons
import org.flottille.app.ui.Label
import org.flottille.app.ui.Leads
import org.flottille.app.ui.LocalLayer
import org.flottille.app.ui.LocalPages
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.LocalToasts
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Page
import org.flottille.app.ui.PageHead
import org.flottille.app.ui.Sheet
import org.flottille.app.ui.Space
import org.flottille.app.ui.Ticked
import org.flottille.app.ui.Type
import org.flottille.app.ui.Unfolding
import org.flottille.app.ui.Value
import org.flottille.core.PhoneException
import org.flottille.core.PhoneView

/** This phone's own settings: the rest is set on a computer. */
data object SettingsPage : Page {
    @Composable
    override fun Content(back: () -> Unit) {
        val app = LocalApp.current
        val pages = LocalPages.current
        val toasts = LocalToasts.current
        SettingsScreen(
            view = app.view,
            background = app.background,
            sounds = app.sounds,
            updates = app.updates,
            onUpdate = { pages.open(UpdatesPage) },
            onSounds = { pages.open(SoundsPage) },
            onBack = back,
            onRemove = {
                app.scope.launch {
                    try {
                        app.phone.leave()
                        app.view = app.phone.view
                    } catch (refused: PhoneException) {
                        toasts.say(refused.why)
                    }
                }
            },
        )
    }
}

/** The sound of what the agents tell. */
data object SoundsPage : Page {
    @Composable
    override fun Content(back: () -> Unit) {
        val sounds = LocalApp.current.sounds
        var sound by remember { mutableStateOf(sounds.chosen) }
        SoundsScreen(sound, back) {
            sounds.choose(it)
            sound = it
        }
    }
}

/**
 * This phone (`docs/remote.md`, "The Android app"), quiet groups of rows with their value at the end: what
 * Android lets it say when an agent needs the user and its sound (a page of its own), the app's own update
 * and its channel, its hub and what it may do, and Remove this phone, which asks once.
 */
@Composable
fun SettingsScreen(
    view: PhoneView,
    onBack: () -> Unit,
    onRemove: () -> Unit,
    background: Background = Background.None,
    sounds: NotifySounds = NotifySounds.Silent,
    updates: UpdateModel? = null,
    onUpdate: () -> Unit = {},
    onSounds: () -> Unit = {},
) {
    val palette = LocalPalette.current
    var asking by rememberSaveable { mutableStateOf(false) }
    var channel by rememberSaveable { mutableStateOf(false) }
    // Read again as its page is left.
    val shown = LocalLayer.current.onTop
    val sound = remember(shown) { sounds.chosen }
    // Read again each time the user comes back from the system's settings.
    var kept by remember { mutableStateOf(background.state()) }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { kept = background.state() }
    Box(Modifier.fillMaxSize().background(palette.bg)) {
        Column(Modifier.fillMaxSize().testTag("settings")) {
            PageHead(onBack, "settings-back") { Label("This phone", style = Type.Title) }
            Column(
                Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(start = Space.Lg, top = Space.Xs, end = Space.Lg, bottom = 32.dp),
                verticalArrangement = Arrangement.spacedBy(Space.Xl),
            ) {
                Entrance(0) {
                    Group(label = "Notifications") {
                        Notifications(kept, background)
                        GroupRow(Modifier.testTag("sound-row"), onClick = onSounds, end = {
                            Value(sound.alone)
                            Leads()
                        }) { Label("Sound", style = Type.Body) }
                    }
                }
                if (updates != null) {
                    Entrance(1) {
                        Group(label = "Flottille") {
                            UpdateRow(updates, onUpdate)
                            GroupRow(Modifier.testTag("update-channel"), onClick = { channel = true }, end = {
                                Value(if (updates.betas) "Beta" else "Stable")
                                Leads()
                            }) { Label("Channel", style = Type.Body) }
                        }
                    }
                }
                Entrance(2) {
                    Group(label = "Your hub") {
                        HubRow(view, first = true)
                        GroupRow(Modifier.semantics(mergeDescendants = true) {}.testTag("phone-role"), end = { Value(if (view.role == "viewer") "View only" else "Control") }) {
                            Label("What ${view.name} may do", style = Type.Body)
                        }
                        GroupRow(onClick = { asking = true }) {
                            Label("Remove this phone", style = Type.Body, color = palette.fail)
                            Label("It forgets your hub", style = Type.Label, color = palette.mute)
                        }
                    }
                }
            }
        }
        if (updates != null) {
            Sheet(visible = channel, title = "Channel", tag = "update-channels", onClose = { channel = false }) {
                Group(Modifier.padding(start = Space.Lg, end = Space.Lg, bottom = Space.Sm)) {
                    // The version that is being installed was found on the channel it is on.
                    val free = !updates.state.underWay
                    val choose = { betas: Boolean ->
                        updates.follow(betas)
                        channel = false
                    }
                    GroupRow(Modifier.testTag("update-stable"), first = true, onClick = { choose(false) }, enabled = free, chosen = !updates.betas, end = { Ticked(!updates.betas) }) {
                        Label("Stable", style = Type.Body)
                        Label("Releases only", style = Type.Label, color = palette.mute)
                    }
                    GroupRow(Modifier.testTag("update-beta"), onClick = { choose(true) }, enabled = free, chosen = updates.betas, end = { Ticked(updates.betas) }) {
                        Label("Beta", style = Type.Body)
                        Label("Betas too, before each release", style = Type.Label, color = palette.mute)
                    }
                }
            }
        }
        Confirm(
            visible = asking,
            title = "Remove this phone?",
            body = "${view.name} leaves your hub's list of devices. To join again, pair it on the hub.",
            confirm = "Remove",
            onConfirm = {
                asking = false
                onRemove()
            },
            onCancel = { asking = false },
        )
    }
}

/**
 * Whether the phone is told when an agent needs the user (`docs/remote.md`, "Notifications"): it
 * keeps its connection to the hub in the background, which Android allows only when the app may
 * notify and is exempted from battery optimisation. What is missing is said, with the way to it.
 */
@Composable
private fun Notifications(kept: BackgroundState, background: Background) {
    val palette = LocalPalette.current
    GroupRow(first = true, end = {
        Crossfade(kept.notifications, animationSpec = Motion.spec(Motion.HOVER), label = "notifications") { on ->
            if (on) Label("On", style = Type.Body, color = palette.mute) else FButton("Allow", background::allowNotifications, Modifier.testTag("background-allow"))
        }
    }) {
        Label("When an agent needs you", style = Type.Body)
        Shown(!kept.notifications) {
            Label("Android does not let Flottille show them.", Modifier.testTag("background-notifications"), Type.Label, palette.mute)
        }
    }
    Shown(!kept.exempted) {
        GroupRow(end = { FButton("Keep awake", background::exempt, Modifier.testTag("background-exempt")) }) {
            Label("Android may put Flottille to sleep", Modifier.testTag("background-sleep"), Type.Body)
        }
    }
}

/** The hub as this phone reaches it: while the core dials it again, with the last reason under it. */
@Composable
internal fun HubRow(view: PhoneView, first: Boolean) {
    val palette = LocalPalette.current
    val said = if (view.hub.isEmpty()) "Connected" else if (view.reconnecting) "Reconnecting to your hub…" else "Not connected"
    val linked = view.machines.size
    GroupRow(
        Modifier.semantics(mergeDescendants = true) {}.testTag("hub"),
        first = first,
        end = { Crossfade(view.hub.isEmpty(), animationSpec = Motion.spec(Motion.HOVER), label = "hub mark") { if (it) Glyph(Icons.Check, palette.ok, size = 18.dp) } },
    ) {
        FadingWords(said, said)
        val under = view.hub.ifEmpty { if (linked == 1) "1 machine" else "$linked machines" }
        FadingWords(under, under, style = Type.Label, color = if (view.hub.isEmpty() || view.reconnecting) palette.mute else palette.fail)
    }
}

/** A sound's name, capitalised: `Double tap`. */
private val NotifySound.alone: String get() = label.removePrefix("$group ").replaceFirstChar { it.uppercase() }

/**
 * The sound of what the agents tell, on this phone alone: the one tapped is kept and heard once.
 * The phone's own and none first, then every sound, by group: a group unfolds with a tap, and the one
 * that holds the sound chosen is unfolded as the page opens.
 */
@Composable
private fun SoundsScreen(chosen: NotifySound, onBack: () -> Unit, onChoose: (NotifySound) -> Unit) {
    var open by remember { mutableStateOf(setOfNotNull(chosen.group)) }
    Column(Modifier.fillMaxSize().background(LocalPalette.current.bg)) {
        PageHead(onBack, "sounds-back") { Label("Sound", style = Type.Title) }
        Column(
            Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(start = Space.Lg, end = Space.Lg, bottom = 32.dp),
            verticalArrangement = Arrangement.spacedBy(Space.Xl),
        ) {
            Group {
                (listOf(NotifySound.Phone, NotifySound.None)).forEachIndexed { at, sound ->
                    SoundRow(sound, sound == chosen, onChoose, first = at == 0)
                }
            }
            Group(label = "One by one") {
                NotifySound.singles.groupBy { it.group!! }.entries.forEachIndexed { at, (group, singles) ->
                    val unfolded = group in open
                    GroupRow(
                        Modifier.testTag("sounds:$group"),
                        first = at == 0,
                        onClick = { open = if (unfolded) open - group else open + group },
                        unfolded = unfolded,
                        end = {
                            Value(if (chosen.group == group) chosen.alone else "${singles.size}")
                            Leads(unfolded)
                        },
                    ) { Label(group, style = Type.Body) }
                    Shown(unfolded) { Column { singles.forEach { SoundRow(it, it == chosen, onChoose, inset = Space.Lg) } } }
                }
            }
            Label(
                "Nine of the sounds are WoodenBeaver's, by Mads Rosendahl, changed, under CC BY-SA 3.0 " +
                    "(creativecommons.org/licenses/by-sa/3.0); the others are CC0. Who made each is in " +
                    "assets/sounds/README.md of Flottille's sources.",
                Modifier.padding(horizontal = Space.Lg).testTag("sounds-credits"),
                Type.Label,
                LocalPalette.current.mute,
            )
        }
    }
}

@Composable
private fun SoundRow(sound: NotifySound, on: Boolean, onChoose: (NotifySound) -> Unit, first: Boolean = false, inset: Dp = 0.dp) {
    GroupRow(Modifier.testTag("sound:${sound.id}"), first, { onChoose(sound) }, chosen = on, inset = inset, end = { Ticked(on) }) {
        Label(sound.alone, style = Type.Body)
    }
}

/** A control that comes and goes with what it is for: it unfolds and fades in, folds and fades out. */
@Composable
internal fun Shown(visible: Boolean, content: @Composable () -> Unit) = Unfolding(Unit.takeIf { visible }) { content() }
