package org.flottille.core

import org.flottille.core.ffi.ArgumentView
import org.flottille.core.ffi.AskView
import org.flottille.core.ffi.BlockedView
import org.flottille.core.ffi.FaceLook as Worn
import org.flottille.core.ffi.MachineView
import org.flottille.core.ffi.MemberView
import org.flottille.core.ffi.ProjectView
import org.flottille.core.ffi.RequestView
import org.flottille.core.ffi.SessionView
import org.flottille.core.ffi.SubjectView
import org.flottille.core.ffi.TunnelView
import org.flottille.core.ffi.ViewState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * What the screens read is not the generated bindings' view state but the module's own types: a
 * session that waits for the user (a request or a question of its agent is open) says so, a
 * machine's state is a state and no sentence, and a phone that claims no role has joined no hub.
 */
class PhoneViewTest {
    private fun machine(name: String, state: String) =
        MachineView(
            name = name, role = "runner", online = state == "online", throughHub = false, state = state, since = 5uL, why = "",
        )

    private fun session(machine: String, agent: String, pilotMachine: String = "", pilot: String = "") =
        SessionView(
            machine = machine, agent = agent, title = "t", state = "idle", last = 7uL, created = 3uL,
            pilot = pilot, pilotMachine = pilotMachine, subject = null, renamed = false, blocked = null, pinned = false, limit = null,
        )

    private fun state(
        machines: List<MachineView> = emptyList(),
        projects: List<ProjectView> = emptyList(),
        requests: List<RequestView> = emptyList(),
        asks: List<AskView> = emptyList(),
        role: String = "controller",
        tunnels: List<TunnelView> = emptyList(),
        ended: List<org.flottille.core.ffi.TunnelEnd> = emptyList(),
        notices: List<org.flottille.core.ffi.NoticeView> = emptyList(),
        dismissed: List<org.flottille.core.ffi.DismissedView> = emptyList(),
        listed: List<org.flottille.core.ffi.ListedProjectView> = emptyList(),
        workspaces: List<org.flottille.core.ffi.WorkspaceView> = emptyList(),
        bots: List<org.flottille.core.ffi.BotView> = emptyList(),
    ) = ViewState(
        role = role,
        name = "pixel",
        hub = "",
        reconnecting = false,
        machines = machines,
        bots = bots,
        members = listOf(
            MemberView(name = "pixel", role = role, icon = "phone", colour = "blue", you = true, addedBy = "the hub"),
        ),
        projects = projects,
        conversation = null,
        requests = requests,
        asks = asks,
        tunnels = tunnels,
        tunnelsEnded = ended,
        notices = notices,
        dismissed = dismissed,
        said = emptyList(),
        asides = listOf(org.flottille.core.ffi.DocumentAside(1uL, "The week", "This document was removed.", "Ten merged.", false, false)),
        messages = listOf(org.flottille.core.ffi.MessageWaiting(4uL, "server", "a1", "Ship it.", emptyList(), null, 0u, emptyList())),
        listed = listed,
        workspaces = workspaces,
    )

    @Test
    fun a_workspace_s_state_is_its_machine_s() {
        val view = state(
            workspaces = listOf(
                org.flottille.core.ffi.WorkspaceView(machine = "server", project = "atlas", name = "login-fix", state = "preparing"),
            ),
        ).toPhoneView()
        assertEquals(listOf(WorkspaceState("server", "atlas", "login-fix", "preparing")), view.workspaces)
    }

    @Test
    fun every_project_of_every_machine_is_listed_with_its_machine_in_the_core_s_order() {
        val view = state(
            listed = listOf(
                org.flottille.core.ffi.ListedProjectView(machine = "laptop", name = "shop", last = 900uL),
                org.flottille.core.ffi.ListedProjectView(machine = "server", name = "atlas", last = 0uL),
            ),
        ).toPhoneView()
        assertEquals(listOf(ListedProject("laptop", "shop", 900), ListedProject("server", "atlas", 0)), view.listed)
    }

    @Test
    fun a_notice_and_a_dismissal_are_the_runner_s_numbers() {
        val view = state(
            notices = listOf(
                org.flottille.core.ffi.NoticeView(
                    machine = "server", notification = 12uL, kind = "request", session = "a1",
                    title = "Request #7 waits for you", excerpt = "Run make", request = 7uL, words = "w1",
                    allows = true, denies = true, choices = listOf("main"), written = "Answer", placeholder = "Your answer", question = 9uL,
                ),
            ),
            dismissed = listOf(org.flottille.core.ffi.DismissedView(machine = "server", notification = 11uL)),
        ).toPhoneView()
        assertEquals(
            listOf(
                Notice(
                    "server", 12, "request", "a1", "Request #7 waits for you", "Run make", 7, "w1",
                    allows = true, denies = true, choices = listOf("main"), written = "Answer", placeholder = "Your answer", question = 9,
                ),
            ),
            view.notices,
        )
        assertEquals(listOf(Dismissed("server", 11)), view.dismissed)
    }

    @Test
    fun a_machine_s_state_is_a_state_and_its_since_a_time() {
        val view = state(
            machines = listOf(machine("a", "online"), machine("b", "offline"), machine("c", "needs an update")),
        ).toPhoneView()
        assertEquals(
            listOf(MachineState.Online, MachineState.Offline, MachineState.NeedsUpdate),
            view.machines.map { it.state },
        )
        assertEquals(5L, view.machines[0].since)
    }

    @Test
    fun a_session_with_a_request_or_a_question_open_waits_for_the_user() {
        val view = state(
            projects = listOf(
                ProjectView("alpha", listOf(session("server", "a1"), session("server", "a2"), session("laptop", "a1")), ""),
            ),
            requests = listOf(
                RequestView(
                    machine = "server", number = 3uL, agent = "a1", tool = "shell", kind = "call",
                    call = "shell", base = false, says = emptyList(), judgement = "", why = "", always = "", source = "",
                    at = 0uL, session = "a1", child = "", sessionMachine = "server", arguments = emptyList(),
                ),
            ),
            asks = listOf(
                AskView(machine = "server", agent = "a2", asked = 9uL, question = "which one?", questions = emptyList(), at = 0uL),
            ),
        ).toPhoneView()
        val waiting = view.projects[0].sessions.map { Triple(it.machine, it.agent, it.waiting) }
        // The agent's name alone is not enough: laptop's a1 is another session than server's.
        assertEquals(
            listOf(Triple("server", "a1", true), Triple("server", "a2", true), Triple("laptop", "a1", false)),
            waiting,
        )
    }

    @Test
    fun a_session_s_subject_reaches_the_screens() {
        val said = session("server", "a1").copy(subject = SubjectView("ticket", "SHOP-60", "Refunds in the export"), renamed = true)
        val free = session("server", "a2").copy(subject = SubjectView("free", "", "Free · nothing in hand"))
        val view = state(projects = listOf(ProjectView("alpha", listOf(said, free, session("server", "a3")), ""))).toPhoneView()
        assertEquals(
            listOf(
                Subject("SHOP-60", "Refunds in the export") to true,
                Subject("", "Free · nothing in hand", free = true) to false,
                null to false,
            ),
            view.projects[0].sessions.map { it.subject to it.renamed },
        )
    }

    @Test
    fun a_project_s_routines_reach_the_screens() {
        val view = state(projects = listOf(ProjectView("alpha", listOf(session("server", "a1")), "Routines · 1 running"))).toPhoneView()
        assertEquals("Routines · 1 running", view.projects[0].routines)
    }

    @Test
    fun a_session_s_wait_on_someone_else_reaches_the_screens() {
        val blocked = session("server", "a1").copy(blocked = BlockedView(listOf("Maya", "Noor"), "review of #12", 1_700uL))
        val view = state(projects = listOf(ProjectView("alpha", listOf(blocked, session("server", "a2")), ""))).toPhoneView()
        assertEquals(
            listOf(Blocked(listOf("Maya", "Noor"), "review of #12", 1_700L), null),
            view.projects[0].sessions.map { it.blocked },
        )
    }

    @Test
    fun a_pinned_session_reaches_the_screens() {
        val pinned = session("server", "a1").copy(pinned = true)
        val view = state(projects = listOf(ProjectView("alpha", listOf(pinned, session("server", "a2")), ""))).toPhoneView()
        assertEquals(listOf(true, false), view.projects[0].sessions.map { it.pinned })
    }

    @Test
    fun a_session_s_pilot_and_its_machine_reach_the_screens() {
        val led = session("server", "s1", pilotMachine = "laptop", pilot = "r1")
        val view = state(projects = listOf(ProjectView("alpha", listOf(led, session("server", "u1")), ""))).toPhoneView()
        assertEquals(
            listOf(("laptop" to "r1"), ("" to "")),
            view.projects[0].sessions.map { it.pilotMachine to it.pilot },
        )
    }

    @Test
    fun a_phone_that_claims_no_role_has_joined_no_hub() {
        assertTrue(state().toPhoneView().joined)
        assertFalse(state(role = "").toPhoneView().joined)
        val me = state().toPhoneView().members.single()
        assertEquals(Member("pixel", "controller", "phone", "blue", you = true, addedBy = "the hub"), me)
    }

    @Test
    fun a_conversation_its_requests_and_its_asks_are_the_module_s_own_types() {
        val view = state().copy(
            conversation = org.flottille.core.ffi.ConversationView(
                machine = "server", agent = "a1", title = "Fix the login", mode = "full", state = "working", working = true,
                child = false, ended = false, more = true,
                entries = listOf(
                    org.flottille.core.ffi.Entry(seq = 3uL, kind = "user", text = "look [Image 1: shot.png]", images = listOf("shot.png"), link = "", delivery = "", summary = "", files = emptyList(), task = 0uL, work = false, ledTo = 0uL, at = 9uL, given = emptyList(), parts = listOf(org.flottille.core.ffi.Part("look", 0u, "", "", 0uL, "", ""), org.flottille.core.ffi.Part("", 1u, "Merged", "a1", 2uL, "", ""), org.flottille.core.ffi.Part("", 1u, "", "", 0uL, "shot-0.png", "shot.png")), document = null, limit = null, waits = "Waits for the reset"),
                    org.flottille.core.ffi.Entry(seq = 4uL, kind = "link", text = "The app", images = emptyList(), link = "http://localhost:5173/", delivery = "", summary = "", files = emptyList(), task = 0uL, work = false, ledTo = 0uL, at = 9uL, given = emptyList(), parts = emptyList(), document = null, limit = null, waits = ""),
                    org.flottille.core.ffi.Entry(seq = 5uL, kind = "delivery", text = "Done.", images = emptyList(), link = "", delivery = "report", summary = "Report from docs-pass", files = emptyList(), task = 0uL, work = false, ledTo = 0uL, at = 9uL, given = emptyList(), parts = emptyList(), document = null, limit = null, waits = ""),
                ),
                children = listOf(
                    org.flottille.core.ffi.ChildView(agent = "c1", title = "Check", doing = "running", role = "worker", depth = 1u, led = false, parent = "b1"),
                ),
                runs = listOf(org.flottille.core.ffi.RunView(run = "r1", line = "pnpm dev", url = "http://localhost:5173/")),
                bot = false, tasks = emptyList(), tasksRead = false, tidying = null, waits = null, listens = emptyList(), deaf = null, documents = emptyList(), documentsRead = false, limit = "{}",
            ),
            requests = listOf(
                RequestView(
                    machine = "server", number = 4uL, agent = "c1", tool = "connections", kind = "action",
                    call = "rm -rf build", base = true, says = listOf("Adds docs."), judgement = "The judge asks you: x",
                    why = "It deletes.", always = "It always asks.", source = "asked by Check · #4",
                    at = 1_700uL, session = "a1", child = "Check", sessionMachine = "laptop",
                    arguments = listOf(ArgumentView("command", "rm -rf build")),
                ),
            ),
            asks = listOf(
                AskView(
                    machine = "server", agent = "a1", asked = 12uL, question = "Push?",
                    questions = listOf(
                        org.flottille.core.ffi.AskQuestion(
                            question = "Push?", options = listOf(org.flottille.core.ffi.AskOption("Yes", "Squash first")), multiple = true,
                        ),
                    ),
                    at = 1_800uL,
                ),
            ),
        ).toPhoneView()

        val page = view.conversation!!
        assertEquals(
            Conversation(
                "server", "a1", "Fix the login", "full", true, false, false, true, page.entries, page.children,
                listOf(Run("r1", "pnpm dev", "http://localhost:5173/")), limit = "{}",
            ),
            page,
        )
        assertEquals(Entry(3, "user", "look [Image 1: shot.png]", listOf("shot.png"), at = 9, parts = listOf(Part("look"), Part("", 1, "Merged", "a1", 2), Part("", 1, picture = "shot-0.png", name = "shot.png")), waits = "Waits for the reset"), page.entries.first())
        assertEquals(Entry(4, "link", "The app", emptyList(), "http://localhost:5173/", at = 9), page.entries[1])
        assertEquals(Entry(5, "delivery", "Done.", delivery = "report", summary = "Report from docs-pass", files = emptyList(), at = 9), page.entries.last())
        assertEquals(Child("c1", "Check", "running", "worker", 1, parent = "b1"), page.children.single())
        assertEquals(
            Request(
                "server", 4, "c1", "connections", "action", "rm -rf build", true, "The judge asks you: x", "It deletes.",
                "It always asks.", "asked by Check · #4", listOf("Adds docs."), at = 1_700, session = "a1", child = "Check", sessionMachine = "laptop",
                arguments = listOf(Argument("command", "rm -rf build")),
            ),
            view.requests.single(),
        )
        val ask = view.asks.single()
        assertEquals(12L, ask.asked)
        assertEquals(1_800L, ask.at)
        assertEquals(AskQuestion("Push?", listOf(AskOption("Yes", "Squash first")), multiple = true), ask.questions.single())
    }

    @Test
    fun the_tunnels_and_why_they_ended_are_the_module_s_types() {
        val view = state(
            tunnels = listOf(TunnelView(tunnel = "t1", machine = "server", run = "r1", port = 5173u, localPort = 5174u)),
            ended = listOf(
                org.flottille.core.ffi.TunnelEnd(tunnel = "t0", machine = "server", run = "r0", reason = "run r0 ended"),
            ),
        ).toPhoneView()
        assertEquals(Tunnel("t1", "server", "r1", 5173, 5174), view.tunnels.single())
        assertEquals(TunnelEnd("t0", "server", "r0", "run r0 ended"), view.tunnelsEnded.single())
    }

    @Test
    fun the_bots_their_tasks_and_their_cards_are_the_module_s_types() {
        val view = state(
            bots = listOf(
                org.flottille.core.ffi.BotView(
                    machine = "server", bot = "b1", name = "Ada", colour = "#4f8cf7", icon = "", picture = false,
                    state = "working", default = true, waiting = 2u, face = null,
                    showWork = false, expression = "unread", unreadSince = 9uL, reaction = org.flottille.core.ffi.BotReactionView(error = true, nth = 2uL), limit = null,
                ),
                org.flottille.core.ffi.BotView(
                    machine = "server", bot = "b2", name = "Bea", colour = "", icon = "", picture = false,
                    state = "at_rest", default = false, waiting = 0u, face = Worn("dome", "teal", true, "lashes", "cat", "freckles", "shy"),
                    showWork = true, expression = "awake", unreadSince = null, reaction = null, limit = null,
                ),
            ),
        ).copy(
            conversation = org.flottille.core.ffi.ConversationView(
                machine = "server", agent = "b1", title = "Ada", mode = "ask", state = "working", working = true,
                child = false, ended = false, more = false,
                entries = listOf(
                    org.flottille.core.ffi.Entry(seq = 6uL, kind = "task", text = "Add the export", images = emptyList(), link = "", delivery = "", summary = "", files = emptyList(), task = 3uL, work = false, ledTo = 0uL, at = 9uL, given = emptyList(), parts = emptyList(), document = null, limit = null, waits = ""),
                    org.flottille.core.ffi.Entry(seq = 7uL, kind = "thought", text = "The export first.", images = emptyList(), link = "", delivery = "", summary = "", files = emptyList(), task = 0uL, work = true, ledTo = 8uL, at = 9uL, given = listOf(org.flottille.core.ffi.GivenLine(kind = "memory", text = "Three lines", about = "memo")), parts = emptyList(), document = null, limit = null, waits = ""),
                    org.flottille.core.ffi.Entry(
                        seq = 8uL, kind = "document", text = "The week", images = emptyList(), link = "", delivery = "", summary = "", files = emptyList(), task = 0uL, work = false, ledTo = 0uL, at = 9uL, given = emptyList(), parts = emptyList(),
                        document = org.flottille.core.ffi.DocumentCard(document = "d1", title = "The week", kind = "Summary", version = 2uL, line = "Eleven merged.", said = "Numbers added", newer = false, corrected = true),
                        limit = null,
                        waits = "",
                    ),
                ),
                children = emptyList(), runs = emptyList(), bot = true,
                tasks = listOf(
                    org.flottille.core.ffi.TaskView(
                        id = 3uL, title = "Add the export", state = "in_progress", said = "In progress", open = true,
                        sessions = listOf(
                            org.flottille.core.ffi.TaskSessionView(machine = "server", agent = "s1", title = "Export", state = "working", facts = "working"),
                        ),
                        line = "Sessions · 1 launched · 1 running", tickets = listOf("ABC-12"), pulls = listOf("#7"),
                        watches = listOf("ticket ABC-12 of api"), proof = "logo.svg", reason = "",
                        stuckDays = 4uL,
                        proofFile = org.flottille.core.ffi.FileLink(src = "logo.svg", shown = 12uL, name = "logo.svg", folder = false, program = false, refused = "", machine = ""),
                    ),
                ),
                tasksRead = true, tidying = "Tidying its memory…", waits = "Read right after",
                listens = listOf(org.flottille.core.ffi.ListenView(id = 5uL, title = "Backup failed", paused = true, kept = "{}")), deaf = "server hears no program itself",
                documents = listOf(org.flottille.core.ffi.DocumentView(id = "d1", title = "The week", kind = "Summary", version = 3uL, byUser = true, at = 9uL, choices = 1u)), documentsRead = true, limit = null,
            ),
        ).toPhoneView()
        assertEquals(
            listOf(
                Bot("server", "b1", "Ada", colour = "#4f8cf7", state = "working", default = true, waiting = 2, expression = "unread", unreadSince = 9, reaction = BotReaction(error = true, nth = 2)),
                Bot("server", "b2", "Bea", face = FaceLook("dome", "teal", true, "lashes", "cat", "freckles", "shy"), showWork = true),
            ),
            view.bots,
        )
        val page = view.conversation!!
        assertTrue(page.bot && page.tasksRead && page.documentsRead)
        assertEquals("Tidying its memory…" to "Read right after", page.tidying to page.waits)
        assertEquals(listOf(Listen(5, "Backup failed", paused = true, kept = "{}")) to "server hears no program itself", page.listens to page.deaf)
        // A bot's work is the core's to say, carried as it is.
        assertEquals(
            listOf(
                Entry(6, "task", "Add the export", task = 3, at = 9),
                Entry(7, "thought", "The export first.", work = true, ledTo = 8, at = 9, given = listOf(GivenLine("memory", "Three lines", "memo"))),
                Entry(8, "document", "The week", at = 9, document = DocumentCard("d1", "The week", "Summary", 2, "Eleven merged.", "Numbers added", corrected = true)),
            ),
            page.entries,
        )
        assertEquals(Document("d1", "The week", "Summary", 3, byUser = true, at = 9, choices = 1), page.documents.single())
        assertEquals(
            Task(
                3, "Add the export", "in_progress", "In progress", true,
                listOf(TaskSession("server", "s1", "Export", "working", "working")), "Sessions · 1 launched · 1 running",
                tickets = listOf("ABC-12"), pulls = listOf("#7"), watches = listOf("ticket ABC-12 of api"),
                proof = "logo.svg", stuckDays = 4, proofFile = FileLink("logo.svg", 12, "logo.svg", false),
            ),
            page.tasks.single(),
        )
    }
}
