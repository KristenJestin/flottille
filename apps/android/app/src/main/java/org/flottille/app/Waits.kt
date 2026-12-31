package org.flottille.app

import org.flottille.core.PhoneView

// What waits for the user, and where: every request and every question is answered on one page, the
// core says which (`page`), and that page has its line on the first one.

/** The pages something waits on: a bot's, a session's, or that of a caller no machine lists. */
fun PhoneView.waitingPages(): Set<SessionKey> =
    (requests.map { SessionKey(it.pageMachine, it.page) } + asks.map { SessionKey(it.pageMachine, it.page) }).toSet()

/** Those that have no line of a bot nor of a session to be seen on. */
fun PhoneView.unlistedPages(): List<SessionKey> {
    val listed = bots.map { SessionKey(it.machine, it.bot) } + projects.flatMap { it.sessions }.map { SessionKey(it.machine, it.agent) }
    return (waitingPages() - listed.toSet()).sortedWith(compareBy({ it.machine }, { it.agent }))
}

/** The page a notification of [key] opens: where what it asks is answered, else its own. */
fun PhoneView.pageOf(key: SessionKey): SessionKey {
    val request = requests.firstOrNull { SessionKey(it.machine, it.agent) == key || SessionKey(it.sessionMachine, it.session) == key }
    if (request != null) return SessionKey(request.pageMachine, request.page)
    val ask = asks.firstOrNull { SessionKey(it.machine, it.agent) == key }
    return if (ask != null) SessionKey(ask.pageMachine, ask.page) else key
}
