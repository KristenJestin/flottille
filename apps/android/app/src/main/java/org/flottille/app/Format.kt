package org.flottille.app

import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import org.flottille.core.Blocked
import org.flottille.core.Machine
import org.flottille.core.MachineState
import org.flottille.core.PhoneView
import org.flottille.core.SessionRow
import org.flottille.core.StartLimit
import org.flottille.core.Subject

private val clock = DateTimeFormatter.ofPattern("HH:mm")

/** The time of day of a moment, in the user's zone: `22:14`. */
fun timeOfDay(millis: Long, zone: ZoneId): String = clock.withZone(zone).format(Instant.ofEpochMilli(millis))

/** A machine's state, said once: `Online`, `Offline since 22:14`, `Needs an update`. */
fun stateLine(machine: Machine, zone: ZoneId): String =
    when (machine.state) {
        MachineState.Online -> "Online"
        MachineState.Offline -> "Offline since ${timeOfDay(machine.since, zone)}"
        MachineState.NeedsUpdate -> "Needs an update"
    }

/** How long ago a moment was, as a row at rest says it: `now`, `5 min`, `3 h`, `2 d`. */
fun ago(millis: Long, now: Long): String {
    val minutes = (now - millis).coerceAtLeast(0) / 60_000
    return when {
        minutes < 1 -> "now"
        minutes < 60 -> "$minutes min"
        minutes < 24 * 60 -> "${minutes / 60} h"
        else -> "${minutes / (24 * 60)} d"
    }
}

/** Who a session waits on, as the window says them: `Maya`, `Maya and Noor`, `Maya, Noor and Sam`. */
fun Blocked.who(): String =
    when (by.size) {
        0 -> ""
        1 -> by[0]
        else -> "${by.dropLast(1).joinToString(", ")} and ${by.last()}"
    }

/** A blocked row's second line: `waits for Maya · review of #12`. */
fun Blocked.line(): String = "waits for ${who()} · $why"

private val day = DateTimeFormatter.ofPattern("d MMM yyyy, HH:mm", Locale.ENGLISH)

/**
 * What the session's screen says of a wait: `Waits for Maya: review of #12 · since 14:02`, the
 * day too when it is not today (`since 20 Nov 2026, 09:05`).
 */
fun Blocked.waitLine(now: Long, zone: ZoneId): String {
    val at = Instant.ofEpochMilli(since).atZone(zone)
    val when_ = if (at.toLocalDate() == Instant.ofEpochMilli(now).atZone(zone).toLocalDate()) timeOfDay(since, zone) else day.format(at)
    return "Waits for ${who()}: $why · since $when_"
}

/**
 * An account's usage limits on one line, as the window says them: `5-hour limit: 67% used, resets
 * at 13:00 · Weekly limit: 11% used, resets on 28 Dec 2026, 09:00`; `null` when there is none. A
 * window whose reset has passed since it was read is left out.
 */
fun limitsLine(limits: List<StartLimit>, now: Long, zone: ZoneId): String? =
    limits.filter { (it.resetsAt ?: Long.MAX_VALUE) > now }.joinToString(" · ") { limit ->
        val at = limit.resetsAt ?: return@joinToString limit.said
        val local = Instant.ofEpochMilli(at).atZone(zone)
        val today = local.toLocalDate() == Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
        "${limit.said}, resets ${if (today) "at ${timeOfDay(at, zone)}" else "on ${day.format(local)}"}"
    }.ifEmpty { null }

/** That a wait needs nothing of the user: `It comes back by itself when Maya answers.` */
fun Blocked.comesBack(): String = "It comes back by itself when ${if (by.size == 1) "${who()} answers" else "they answer"}."

/**
 * What a session's row says on its first line, as the window's `first_line`: what it is about,
 * unless the user named it or it [leads] other sessions, which keeps its own title; `null` then.
 */
fun SessionRow.aboutLine(leads: Boolean): Subject? = subject?.takeUnless { renamed || leads }

/**
 * The words that name a session outside its row, its page's header and a card of Needs you, as
 * the window's `header_line` (#1661): its row's first line, but its own title when it holds nothing.
 */
fun SessionRow.headerLine(leads: Boolean): String = aboutLine(leads)?.takeUnless { it.free }?.line ?: title

/** Whether a session has ended: it leaves the live list for the ended group. */
fun SessionRow.ended() = state == "ended" || state == "failed"

/**
 * Whether [pilot] leads any session, as the window's `led_by` counts them: a live one, of the
 * pilot's own project (one of another project sits among that project's rows), on any machine,
 * never the pilot itself, by its machine and its agent.
 */
fun PhoneView.leads(pilot: SessionRow): Boolean {
    fun same(a: SessionRow, b: SessionRow) = a.machine == b.machine && a.agent == b.agent
    val home = projects.firstOrNull { project -> project.sessions.any { same(it, pilot) } } ?: return false
    return home.sessions.any { it.pilot == pilot.agent && it.pilotMachine == pilot.machine && !same(it, pilot) && !it.ended() }
}
