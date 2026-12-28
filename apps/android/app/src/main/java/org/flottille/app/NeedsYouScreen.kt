package org.flottille.app

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.flottille.app.ui.Entrance
import org.flottille.app.ui.Label
import org.flottille.app.ui.LocalPalette
import org.flottille.app.ui.Motion
import org.flottille.app.ui.Said
import org.flottille.app.ui.Space
import org.flottille.app.ui.Tag
import org.flottille.app.ui.Type
import org.flottille.core.Ask
import org.flottille.core.Phone
import org.flottille.core.PhoneException
import org.flottille.core.PhoneView
import org.flottille.core.Request

/** What waits for the user: a request or a question, of any machine. */
private sealed interface Waiting {
    val key: String
    val machine: String
    val agent: String

    /** The session whose page it is on: a child's request is on its root's. */
    val session: String

    /** The machine that session lives on: [machine] unless a caller of another machine asks. */
    val sessionMachine: String

    /** The child that asked, by its title; empty when the session asked itself. */
    val child: String
    val at: Long
    val number: Long

    data class OfRequest(val request: Request) : Waiting {
        override val key get() = "request:${request.machine}:${request.number}"
        override val machine get() = request.machine
        override val agent get() = request.agent
        override val session get() = request.session
        override val sessionMachine get() = request.sessionMachine
        override val child get() = request.child
        override val at get() = request.at
        override val number get() = request.number
    }

    data class OfAsk(val ask: Ask) : Waiting {
        override val key get() = "ask:${ask.machine}:${ask.asked}"
        override val machine get() = ask.machine
        override val agent get() = ask.agent
        override val session get() = ask.agent
        override val sessionMachine get() = ask.machine
        override val child get() = ""
        override val at get() = ask.at
        override val number get() = ask.asked
    }
}

/** How long a card says why an answer was refused before it folds away, as on the session page. */
private const val REFUSED_MILLIS = 2_500L

/**
 * Needs you (`docs/remote.md`, "The Android app"), where the app opens: each request and question
 * that waits for the user, from every machine, newest first, on the cards of the session page,
 * answered in place. A card leaves when the machine says it is answered, here or elsewhere; a tap
 * on it outside its buttons opens its session.
 */
@Composable
fun NeedsYouScreen(
    phone: Phone,
    view: PhoneView,
    onOpen: (machine: String, agent: String) -> Unit,
    onToast: (String) -> Unit,
) {
    val readOnly = view.role == "viewer"
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val uncut = LocalUncut.current
    // What the machine refused as gone stays on its card until it folds.
    val refused = remember { mutableStateMapOf<String, Pair<Waiting, String>>() }
    refused.forEach { (card, why) -> key(card) { Said(why.second) } }
    val folded = remember { mutableStateListOf<String>() }
    val answering = remember { mutableStateListOf<String>() }
    // A session is named as its page's header names it, as the window's (#1661): never by its key.
    val titles = view.projects.flatMap { it.sessions }.associate { (it.machine to it.agent) to it.headerLine(view.leads(it)) }

    // Read again only when what waits changed: a view that says the same of it rebuilds no card.
    val live = remember(view.requests, view.asks) { view.requests.map { Waiting.OfRequest(it) } + view.asks.map { Waiting.OfAsk(it) } }
    val waiting = (live + refused.values.map { it.first }.filter { r -> live.none { it.key == r.key } })
        .filter { it.key !in folded }
    // A card that no longer waits (answered here or elsewhere) stays while it folds away, then goes:
    // what was seen and waits no more is leaving, until its fold has ended.
    val seen = remember { mutableStateMapOf<String, Waiting>() }
    LaunchedEffect(waiting) { waiting.forEach { seen[it.key] = it } }
    val waitingKeys = waiting.map { it.key }.toSet()
    val leaving = seen.filterKeys { it !in waitingKeys }
    // A card keeps its place: it is ordered by the first time it was said to be held, which a view
    // read again never moves, and a tie by what never changes of it.
    val held = remember { mutableMapOf<String, Long>() }
    val listed = waiting + leaving.values
    listed.forEach { held.putIfAbsent(it.key, it.at) }
    held.keys.retainAll(listed.map { it.key }.toSet())
    val shown = listed.sortedWith(
        compareByDescending<Waiting> { held.getValue(it.key) }.thenBy { it.machine }.thenByDescending { it.number }.thenBy { it.key },
    )

    fun answer(item: Waiting, call: suspend () -> Unit) {
        answering += item.key
        scope.launch {
            try {
                uncut.going(Until.Answered, call)
            } catch (refusal: PhoneException) {
                if (refusal.gone) {
                    // Decided already or gone: said on its card, which then folds.
                    refused[item.key] = item to refusal.why
                    delay(REFUSED_MILLIS)
                    folded += item.key
                    refused.remove(item.key)
                } else {
                    // A link that ended, a time out: it still waits, so does its card.
                    onToast(refusal.why)
                }
            } finally {
                answering -= item.key
            }
        }
    }

    // The removal whose confirmation is open, as its card was when it was tapped.
    var removing by remember { mutableStateOf<Request?>(null) }
    Entrance(0, Modifier.fillMaxSize().testTag("needs-you")) {
        // The line of an empty screen fades in once the last card has folded, and out as one comes.
        AnimatedContent(
            targetState = shown.isEmpty(),
            modifier = Modifier.fillMaxSize(),
            contentAlignment = Alignment.TopStart,
            transitionSpec = { fadeIn(Motion.spec(Motion.ENTER)) togetherWith fadeOut(Motion.spec(Motion.HOVER)) },
            label = "nothing waits",
        ) { empty ->
            if (empty) {
                Label("Nothing waits for you.", color = LocalPalette.current.mute, modifier = Modifier.padding(Space.Xl).testTag("needs-you-empty"))
            } else {
                LazyColumn(
                    Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(horizontal = Space.Lg, vertical = Space.Sm),
                    verticalArrangement = Arrangement.Top,
                ) {
                    items(shown, key = { it.key }) { item ->
                        // A card that comes unfolds and fades in, one that leaves fades and folds away,
                        // the others slide.
                        val presence = remember { MutableTransitionState(false) }
                        presence.targetState = item.key !in leaving
                        if (presence.isIdle && !presence.currentState && !presence.targetState) {
                            LaunchedEffect(item.key) { seen.remove(item.key) }
                        }
                        // A card that folds answers nothing: what it would answer is gone.
                        val off = item.key in answering || item.key in leaving
                        AnimatedVisibility(
                            visibleState = presence,
                            modifier = Modifier.animateItem(fadeInSpec = null, placementSpec = Motion.spec(Motion.PANEL), fadeOutSpec = null),
                            // A card grows down from its top edge and folds back up into it, as the list reads.
                            enter = fadeIn(Motion.spec(Motion.ENTER)) + expandVertically(Motion.spec(Motion.ENTER), Alignment.Top),
                            exit = fadeOut(Motion.spec(Motion.HOVER)) + shrinkVertically(Motion.spec(Motion.PANEL), Alignment.Top),
                        ) {
                            // The session's title, where it lives: never an id, which says nothing.
                            val session = titles[item.sessionMachine to item.session]?.takeIf { it.isNotBlank() } ?: "a session"
                            WaitingCard(
                                item = item,
                                title = if (item.child.isEmpty()) session else "$session · ${item.child}",
                                // A caller no machine lists has no session: its card opens nothing.
                                onOpen = { if (item.session.isNotEmpty()) onOpen(item.sessionMachine, item.session) },
                            ) {
                                when (item) {
                                    is Waiting.OfRequest -> RequestCard(
                                        request = item.request,
                                        readOnly = readOnly,
                                        answering = off,
                                        refusal = refused[item.key]?.second,
                                        onAnswer = { allow -> answer(item) { phone.answerRequest(item.request, allow) } },
                                        whole = { phone.wholeRequest(item.machine, item.request.number, item.request.words) },
                                        onRemove = { removing = item.request },
                                    )
                                    is Waiting.OfAsk -> AskCard(
                                        ask = item.ask,
                                        readOnly = readOnly,
                                        answering = off,
                                        refusal = refused[item.key]?.second,
                                        onAnswer = { replies ->
                                            answer(item) {
                                                phone.answerAsk(item.machine, item.agent, item.ask.asked, replies)
                                                Drafts(context).answered(item.ask)
                                            }
                                        },
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    RemovalConfirm(
        asked = removing,
        now = removing?.let { asked -> view.requests.find { it.machine == asked.machine && it.number == asked.number } },
        whole = { phone.wholeRequest(it.machine, it.number, it.words) },
        onAsk = { removing = it },
        onConfirm = { request -> answer(Waiting.OfRequest(request)) { phone.answerRequest(request, true) } },
    )
}

/**
 * A card of Needs you: the session and the machine it waits on, over the session page's own card.
 * A tap outside its buttons opens the session; pressed, it sinks as a button does.
 */
@Composable
private fun WaitingCard(item: Waiting, title: String, onOpen: () -> Unit, card: @Composable () -> Unit) {
    val palette = LocalPalette.current
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val size by animateFloatAsState(if (pressed) PRESSED_CARD else 1f, Motion.spec(Motion.PRESS), label = "card size")
    Column(
        Modifier
            .padding(vertical = Space.Xs)
            .fillMaxWidth()
            .graphicsLayer {
                scaleX = size
                scaleY = size
            }
            .testTag("needs:${item.key}")
            .clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onOpen),
    ) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = Space.Xs),
            horizontalArrangement = Arrangement.spacedBy(Space.Sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // What the session is about changes: its name fades to the new one.
            Crossfade(title, Modifier.weight(1f), animationSpec = Motion.spec(Motion.HOVER), label = "card title") {
                Label(it, style = Type.Label, color = palette.mute, modifier = Modifier.testTag("needs-title:${item.key}"))
            }
            Tag(item.sessionMachine, Modifier.testTag("needs-machine:${item.key}"))
        }
        card()
    }
}

/** A card is larger than a button: it sinks less, so that its text does not swim. */
private const val PRESSED_CARD = 0.98f
