package org.flottille.core

import java.time.ZoneId
import kotlinx.coroutines.flow.Flow

/** A machine's state, which the screens say in words: a machine that needs an update is not offline. */
enum class MachineState { Online, Offline, NeedsUpdate }

/** A runner of the user's. [since] is when it came to be in [state] (milliseconds since the epoch). */
data class Machine(val name: String, val state: MachineState, val since: Long, val why: String = "")

/**
 * A session of a machine, tagged with it; [waiting] when it needs the user (a request or a question
 * is open). [created] orders the list, never [last]; [pilot] is the session of the agent that leads
 * it (an agent that launched it), on [pilotMachine], which is another machine when that agent runs
 * elsewhere; both are empty when no agent leads it: it is the user's own or was handed to them.
 */
data class SessionRow(
    val machine: String,
    val agent: String,
    val title: String,
    val state: String,
    val last: Long,
    val waiting: Boolean = false,
    val created: Long = 0,
    val pilot: String = "",
    val pilotMachine: String = "",
    /** What it is about, as its machine derives it; none while it never held anything. */
    val subject: Subject? = null,
    /** The user named it: their title keeps the first line, the key goes to the second. */
    val renamed: Boolean = false,
    /** At rest, it waits on someone else, as its machine derives it; none otherwise. */
    val blocked: Blocked? = null,
    /** The user keeps it open: never closed for inactivity (`agent.pin`); its row has the pin. */
    val pinned: Boolean = false,
    /** Its wait for its account's usage limit to be over, which [Phone.limitsSaid] says; none otherwise. */
    val limit: String? = null,
)

/**
 * Whom a session blocked by someone else waits on ([by], the names the forge gives them), what for
 * ([why], `review of #12`) and [since] when (milliseconds since the epoch).
 */
data class Blocked(val by: List<String>, val why: String, val since: Long)

/**
 * What a session is about, as its row says it: [key] (`SHOP-60`, `#12`; empty when free) and
 * [line], the words of the first line; [free] once it holds nothing in hand.
 */
data class Subject(val key: String, val line: String, val free: Boolean = false)

/**
 * One entry of a conversation: `user`, `agent`, `thought`, `tool`, `link`, `delivery` or `limit`. [seq] orders and names
 * it. A `link` is one an agent showed: [text] is its title (or host), [link] its address.
 */
data class Entry(
    val seq: Long,
    val kind: String,
    val text: String,
    val images: List<String> = emptyList(),
    val link: String = "",
    /** What a `delivery` entry is (`woken by`, `report`…), said in one [summary]; [text] is its body. */
    val delivery: String = "",
    val summary: String = "",
    /** The paths of files an `agent` entry writes that its machine said are of the session's place: links. */
    val files: List<FileLink> = emptyList(),
    /** The task a bot's `task` entry (its card, drawn from the task as it is now) or `dropped` line is of; 0 for the rest. */
    val task: Long = 0,
    /** A bot's work, as the window decides it: its page draws it only with "Show its work" on. */
    val work: Boolean = false,
    /** For a bot's work, the message it told that this work led to ([seq]), when it offers to show it; 0 for the rest. */
    val ledTo: Long = 0,
    /** When it was said (milliseconds since the epoch). */
    val at: Long = 0,
    /** The memory an agent was given, as the list a `memory` delivery unfolds to in place of [text]. */
    val given: List<GivenLine> = emptyList(),
    /** A message of the user that quotes or places its pictures: what they wrote, cut there, drawn in place of [text]. */
    val parts: List<Part> = emptyList(),
    /** The version of a document a `document` entry is the card of; none for the rest. */
    val document: DocumentCard? = null,
    /** For a `limit` entry, the wait at a usage limit it says ([Phone.limitSaid]). */
    val limit: LimitKept? = null,
    /** Under a message of the user's refused at a usage limit, that it waits; empty otherwise. */
    val waits: String = "",
)

/**
 * A wait at a usage limit, one entry whatever its tries: reached [at], over at [ended], when it went on
 * ([resumed]) or the limit alone was lifted. [refused]: by no limit of its account's. [sentence]: what
 * its provider says to do when there is no reset to wait for.
 */
data class LimitKept(val at: Long, val ended: Long? = null, val resumed: Boolean = false, val refused: Boolean = false, val sentence: String? = null)

/** What a tap on the button of a usage limit's bar does: its choice for the reset, a try at once, or closing the line of a limit near. */
enum class LimitAct { Resume, DontResume, Try, Close }

/**
 * What stands over a composer at a usage limit: its [title], the [detail] after it (empty for none), and what its
 * [button] does ([act], none for no button; not [enabled] while what it asked is on its way). [quiet]: drawn in no
 * colour; [over]: the limit is over, said for a moment; [waiting]: what came meanwhile, counted.
 */
data class LimitBarSaid(
    val title: String,
    val detail: String,
    val act: LimitAct?,
    val button: String,
    val enabled: Boolean = true,
    val quiet: Boolean = false,
    val over: Boolean = false,
    val trying: Boolean = false,
    val waiting: String? = null,
) {
    /** The whole of it in one line. */
    val words: String get() = if (detail.isEmpty()) title else "$title · $detail"
}

/** One that waits at a usage limit: its [id], its [wait] as its row gives it, its name when it is a [bot]. */
data class LimitWaiter(val id: String, val wait: String, val bot: String? = null)

/** The one line of a limit several wait on: whose it is, [who] waits and [until] when. */
data class LimitLine(val key: String, val title: String, val who: String, val until: String)

/** What the row [id] says of its wait: [said], empty when a [LimitLine] says it for several, and the [whole] of it for its mark. */
data class LimitRow(val id: String, val said: String, val whole: String)

data class LimitsSaid(val lines: List<LimitLine> = emptyList(), val rows: List<LimitRow> = emptyList())

/**
 * A part of a message that is cut: its [words], or with a [number] what stands there. That is a [quote]
 * and where it was written, the conversation of [agent] (empty when it is not said) and its entry's
 * [seq]; or one of the entry's images, [picture], and the [name] its sender gave it. One quoted
 * [ofDocument] was written in no message: [Phone.quotedDocument] finds it.
 */
data class Part(
    val words: String,
    val number: Int = 0,
    val quote: String = "",
    val agent: String = "",
    val seq: Long = 0,
    val picture: String = "",
    val name: String = "",
    val ofDocument: Boolean = false,
)

/** One line of the memory given: [kind] is `part` (a heading), `memory` ([about]: its kind and its date) or `more`. */
data class GivenLine(val kind: String, val text: String, val about: String = "")

/**
 * A path of a file or a folder a message writes ([src], as written), which the machine of the session
 * serves with [Phone.file], named by the event [shown] that said it; [name] is the copy's.
 */
data class FileLink(
    val src: String,
    val shown: Long,
    val name: String,
    val folder: Boolean,
    /** A file a desktop would run: never copied to the phone, nor opened. */
    val program: Boolean = false,
    /** Why a Markdown link to it opens nothing, which a tap says; empty when it opens. */
    val refused: String = "",
    /** The machine it is on when it is another than its session's, which serves it; empty otherwise. */
    val machine: String = "",
)

/** A command of the session that runs and reports an address: [url] opens through a tunnel. */
data class Run(val run: String, val line: String, val url: String)

/** A tunnel the phone holds to the port of a run on a machine; it listens on `127.0.0.1:`[localPort]. */
data class Tunnel(val tunnel: String, val machine: String, val run: String, val port: Int, val localPort: Int)

/** A tunnel that ended, and why in the machine's or the link's words (`run r1 ended`). */
data class TunnelEnd(val tunnel: String, val machine: String, val run: String, val reason: String)

/** A tunnel opened: [url] is the address as it is read on this phone, through it. */
data class OpenedTunnel(val tunnel: Tunnel, val url: String)

/**
 * A bot of the user's (`docs/bots.md`): someone they talk to, its own object and no session, on
 * [machine]. Its look is one of [colour] (`#rrggbb`), [icon] (a name of the window's set), a
 * [picture] ([Phone.botPicture]) or a [face]. [state] is `working`, `at_rest` or `offline`; [default] marks the
 * bot the app opens on; [waiting] counts its questions to the user; [showWork] is its ⋯'s "Show its work";
 * [expression] is what its face shows, as its machine says it (`awake`, `busy`, `unread`…), [unreadSince]
 * when the message it says is not seen came, in ms after the epoch; [reaction] what it plays once, the last that came.
 */
data class Bot(
    val machine: String,
    val bot: String,
    val name: String,
    val colour: String = "",
    val icon: String = "",
    val picture: Boolean = false,
    val state: String = "at_rest",
    val default: Boolean = false,
    val waiting: Int = 0,
    val face: FaceLook? = null,
    val showWork: Boolean = false,
    val expression: String = "awake",
    val unreadSince: Long? = null,
    val reaction: BotReaction? = null,
    /** Its wait for its usage limit to be over, as a session's ([SessionRow.limit]). */
    val limit: String? = null,
)

/** Something of a bot's that went well, or wrong when [error]; [nth] tells it from the one before. */
data class BotReaction(val error: Boolean, val nth: Long)

/**
 * A task of a bot's, as it is now: [said] its state in words, [open] while it is in the bot's rail,
 * [line] the card's count of its sessions (`Sessions · 2 launched · 2 running`).
 */
data class Task(
    val id: Long,
    val title: String,
    val state: String,
    val said: String,
    val open: Boolean,
    val sessions: List<TaskSession> = emptyList(),
    val line: String = "",
    /** Its tickets and its pull requests, as the bot gave them; what it watches, each as the daemon names it. */
    val tickets: List<String> = emptyList(),
    val pulls: List<String> = emptyList(),
    val watches: List<String> = emptyList(),
    val proof: String = "",
    val reason: String = "",
    /** How many days it had not moved when its bot was last woken for it, while it still has not; none once it moved. */
    val stuckDays: Long? = null,
    /** The file kept of a [proof] that is no link, opened as a path of a message is. */
    val proofFile: FileLink? = null,
)

/**
 * A bot's settings as its machine gives them (`bot.show`): what its Settings sheet reads. Its scope is
 * every project when [allProjects], else [scope]; a model left to the provider's recommended one is empty.
 */
data class BotSettings(
    val name: String,
    val role: String,
    val mode: String,
    val allProjects: Boolean,
    val scope: List<String>,
    val staleDays: Int,
    val ceiling: Long,
    /** Set apart from the user's other bots: it writes to none and takes no message of theirs. */
    val apart: Boolean = false,
    val botModel: String = "",
    val botEffort: String = "",
    val sessionsModel: String = "",
    val sessionsEffort: String = "",
    val helpersModel: String = "",
    val helpersEffort: String = "",
    val machine: String = "",
    /** Its face, when its look is one. */
    val face: FaceLook? = null,
    /** Its machine takes a part of a face, and keeps the rest; one of before takes its head, its colour and its mouth together. */
    val takesParts: Boolean = true,
)

/** A face given to a bot in the place of the one it [had]: what changed alone is sent, when its machine takes [parts]. */
data class FaceChange(val had: FaceLook, val look: FaceLook, val parts: Boolean = true)

/** What a change of a bot (`bot.set`) says: only what is not null. [allProjects] true covers every project. */
data class BotChanges(
    val name: String? = null,
    val role: String? = null,
    val mode: String? = null,
    val allProjects: Boolean? = null,
    val scope: List<String>? = null,
    val staleDays: Int? = null,
    val ceiling: Long? = null,
    val apart: Boolean? = null,
    val showWork: Boolean? = null,
    val default: Boolean? = null,
    val face: FaceChange? = null,
)

/** An entry of a bot's own memory: its [kind] (`decision`, `fact`…), [at] when what it records happened. */
data class MemoryEntry(val id: String, val kind: String, val title: String, val body: String, val at: Long)

/** A session attached to a task: its page opens on [machine]; [facts] says its state, machine and pull request. */
data class TaskSession(val machine: String, val agent: String, val title: String, val state: String, val facts: String)

/**
 * An agent of the session's tree, read only; [led] a session one of the tree leads, none of its own
 * agents; [parent] the agent that started it.
 */
data class Child(
    val agent: String,
    val title: String,
    val doing: String,
    val role: String,
    val depth: Int,
    val led: Boolean = false,
    val parent: String = "",
)

/** The conversation a session page follows, and what its controls depend on. */
data class Conversation(
    val machine: String,
    val agent: String,
    val title: String,
    /** `ask`, `auto` or `full`; empty before the machine said it. */
    val mode: String,
    /** Whether a turn runs: what Stop interrupts. */
    val working: Boolean,
    /** A child is written to by its parent only: its page has no composer. */
    val child: Boolean,
    val ended: Boolean,
    /** Whether older messages remain on the machine. */
    val more: Boolean,
    val entries: List<Entry>,
    val children: List<Child>,
    /** The commands that run and report an address, oldest first. */
    val runs: List<Run> = emptyList(),
    /** The page is a bot's: its tasks above its messages, no mode, no tree. */
    val bot: Boolean = false,
    /** A bot's tasks: the open ones the oldest first, then those done or dropped. */
    val tasks: List<Task> = emptyList(),
    /** Whether its tasks were read: until then a card's state and count are skeletons. */
    val tasksRead: Boolean = false,
    /** What the composer says while a bot tidies its memory; none otherwise. */
    val tidying: String? = null,
    /** What a message sent to the bot says, in place of `Sending…`, while it waits for that. */
    val waits: String? = null,
    /** What a bot listens to, the oldest first; empty for a bot of a machine of before, which knows none of it. */
    val listens: List<Listen> = emptyList(),
    /** What says, under them, that the bot's machine hears no program itself; none otherwise. */
    val deaf: String? = null,
    /** The documents the bot or the session handed, the last changed first; empty on a machine of before. */
    val documents: List<Document> = emptyList(),
    /** Whether its machine listed them: nothing is said of documents until then, nor on a machine of before. */
    val documentsRead: Boolean = false,
    /** What stands over its composer at a usage limit or near one, which [Phone.limitBarSaid] says; none otherwise. */
    val limit: String? = null,
)

/**
 * A subscription of a bot's to what another program of the user's announces; [kept] is what its machine
 * says of it, which [Phone.listenSaid] reads at each instant.
 */
data class Listen(val id: Long, val title: String, val paused: Boolean, val kept: String)

/**
 * What the row of a subscription says at an instant, in the window's words: its last sign ([tag],
 * `Paused` or `Too many`, then [sign]), and, unfolded, [what] it listens to and its condition
 * ([onlyWhen]), the bot's [note], its last events ([newest] when the last came, 0 for none), what the
 * limit held back ([flood]) and what was [lost]. A text that is empty is not said.
 */
data class ListenSaid(
    val tag: String,
    val sign: String,
    val what: String,
    val onlyWhen: String,
    val note: List<NoteWords>,
    val heard: List<ListenHeard>,
    val newest: Long,
    val flood: String?,
    val lost: String?,
)

/** Words of a bot's note, or its [code]. */
data class NoteWords(val words: String, val code: Boolean)

/** An event of a subscription's: what it [said] and [at] what time; [held] when it woke nobody. [key] tells its row from the others. */
data class ListenHeard(val key: String, val said: String, val at: String, val held: Boolean)

/**
 * The card of a version of a document handed in a conversation (`docs/documents.md`): [line] what the
 * document is about, [said] what the version changed; [newer] once another was handed since, which
 * makes a line of the card; [corrected] once the user corrected it.
 */
data class DocumentCard(
    val document: String,
    val title: String,
    val kind: String,
    val version: Long,
    val line: String = "",
    val said: String = "",
    val newer: Boolean = false,
    val corrected: Boolean = false,
)

/** A document in the rail; its last [version] is the user's when [byUser], changed [at] ([choices] left to choose in it). */
data class Document(
    val id: String,
    val title: String,
    val kind: String,
    val version: Long,
    val byUser: Boolean,
    val at: Long,
    val choices: Int = 0,
)

/**
 * A document of any machine, on [machine], which [agent] handed: [said] is its kind and who that was
 * (`Summary · Ada`).
 */
data class KnownDocument(val machine: String, val agent: String, val said: String, val document: Document)

/** A piece of the title of a [Found], [typed] when it is what was searched. */
data class FoundPiece(val words: String, val typed: Boolean = false)

/**
 * What the search found, under its heading [group]: the page of [agent] on [machine], or the
 * [document] it handed (none for a session or a bot). [page] says whether that page is there to
 * open: the session of a document may be closed. [at] is when it changed or was active, 0 for a bot.
 */
data class Found(
    val group: String,
    val machine: String,
    val agent: String,
    val title: List<FoundPiece>,
    val line: String,
    val at: Long = 0,
    val document: String = "",
    val page: Boolean = true,
)

/** One version of a document: what it changed in one line. */
data class DocumentVersion(val number: Long, val byUser: Boolean, val said: String, val at: Long)

/**
 * A document as its page reads it: [text] its Markdown, whole, [author] whom its versions are of;
 * [lastCopy] when its machine does not answer, and this is its last copy. [project] is its session's,
 * empty for a bot's; [origin] ends a passage quoted from it, by which its chip leads back to it.
 */
data class DocumentText(
    val title: String,
    val author: String,
    val version: Long,
    val byUser: Boolean,
    val at: Long,
    val text: String,
    val passages: List<DocumentPassage>,
    val versions: List<DocumentVersion> = emptyList(),
    val lastCopy: Boolean = false,
    val project: String = "",
    val origin: String = "",
)

/** The document a passage was quoted from. */
sealed interface QuotedDocument {
    /** [passage] is what was quoted of it, which [Phone.quotedAt] finds in its text. */
    data class There(val document: String, val passage: String) : QuotedDocument

    /** It is no longer there: [why] says it. */
    data class Gone(val why: String) : QuotedDocument
}

/** What the sheet that sends a document to a ticket or a pull request asks now. */
enum class SendStep { Closed, Project, Item, Text }

/** What the button of its last step does: sends it, opens the item to look at, shares the document, asks again. */
enum class SendAct { Send, Open, Share, Again }

/** What became of a comment, said once. */
data class SendSaid(val words: String, val failed: Boolean)

/**
 * The sheet that sends a document, as the core holds it: it changes with [turn]. [opened] numbers its
 * opening and [place] is the project looked in; [problem] says why what is read could not be, or why the
 * [text] cannot go or did not; [act] is what its button does, [ready] whether it does it now. [title] and
 * [document] are what [SendAct.Share] hands over, and [said] what is to be said over the page.
 */
data class DocumentSend(
    val turn: Long = 0,
    val opened: Long = 0,
    val place: String = "",
    val step: SendStep = SendStep.Closed,
    val heading: String = "",
    val reading: Boolean = false,
    val problem: String? = null,
    val sentence: String = "",
    val text: String? = null,
    val act: SendAct? = null,
    val actSaid: String = "",
    val ready: Boolean = false,
    val cancel: String = "",
    val url: String? = null,
    val title: String = "",
    val document: String = "",
    val said: SendSaid? = null,
)

/** A `project`, a `ticket` or a `pull` found, its [kind], under the heading [group]. */
data class SendRow(val key: String, val group: String, val kind: String, val title: List<FoundPiece>, val line: String)

/** What is found of what is typed there; [nothing] is said when nothing is. */
data class SendFound(val rows: List<SendRow> = emptyList(), val nothing: String = "")

/** What a version is read against: nothing (as it was), the one before it, or the one its agent handed before it. */
enum class DocumentAgainst { Nothing, Before, Handed }

/** A version of a document against the version [from], or as it was when that is null; [said] is what it changed. */
data class DocumentCompared(val from: Long?, val to: Long, val said: String, val passages: List<DocumentPassage>, val origin: String = "")

/**
 * What a document's page draws and holds under a finger. [kind] is `title`, `item`, `table` or
 * `text`; [level] a title's level, or how many items it is under; [mark] stands before an item. It is
 * its [markdown], or [words] or [rows] once compared; [change] is `added`, `removed`, `changed` or
 * `moved`, empty when it is as it was; [mine] when the user corrected it; [choices] what both wrote of it.
 * A long table is several passages: one [goesOn] from the one before, and [more] follow it; [widest] is
 * the rows that make the columns of the whole as wide as they are.
 */
data class DocumentPassage(
    val kind: String,
    val level: Int = 0,
    val mark: String = "",
    val markdown: String = "",
    val words: List<DocumentWords> = emptyList(),
    val rows: List<DocumentRow> = emptyList(),
    val change: String = "",
    val goesOn: Boolean = false,
    val more: Boolean = false,
    val widest: String = "",
    val mine: Boolean = false,
    val choices: List<DocumentChoice> = emptyList(),
    /** Whether it is corrected here (a table is not): [written] is what is typed of it, [place] where it is in the text. */
    val corrected: Boolean = false,
    val place: Int = 0,
    val written: String = "",
)

/** A passage corrected: [write] names it, 0 when it changed nothing; [text] is the document with it. */
data class DocumentCorrection(val write: Long, val text: DocumentText?)

/** What became of a correction. */
sealed interface DocumentSettled {
    /** Its machine has it; [notices] is what it says besides. */
    data class Saved(val notices: List<String> = emptyList()) : DocumentSettled

    /** Its machine does not answer: kept on the phone, it goes there once it does. */
    data object Waits : DocumentSettled

    /** No machine takes it: its words are in [PhoneView.asides]. */
    data object Aside : DocumentSettled
}

/** Words the user wrote in the document [title] that no machine took, and [why]: shown until they let them go. */
data class DocumentAside(val id: Long, val title: String, val why: String, val words: String)

/** A passage of the other words of a choice: its [mark] and its [markdown], under [level] items. */
data class DocumentPiece(val markdown: String, val level: Int = 0, val mark: String = "")

/** Words of a comparison: [change] is `added`, `removed` or empty. */
data class DocumentWords(val words: String, val change: String = "")

/** A row of a compared table. */
data class DocumentRow(val cells: List<List<DocumentWords>>, val change: String = "")

/**
 * A passage both wrote, the user's words being in the text: [other] is the others (none
 * for a passage taken out), [said] whose they are, [take] the button that takes them, [kept] and
 * [taken] what is said once it is done.
 */
data class DocumentChoice(val id: Long, val said: String, val other: List<DocumentPiece>, val take: String, val kept: String, val taken: String)

/**
 * A request of an agent's that waits for Allow or Deny. What the card says comes from the core as
 * the window says it, never summarised here: [call] the call, [why] every reason and who forwarded
 * it, [always] why a base request always asks, [source] who asked.
 */
data class Request(
    val machine: String,
    val number: Long,
    val agent: String,
    val tool: String,
    /** `call`, or `action`; an `action` of `connections` is never allowed from a card. */
    val kind: String,
    val call: String,
    /** A base request always asks, in every mode. */
    val base: Boolean,
    val judgement: String,
    val why: String,
    val always: String,
    val source: String,
    val says: List<String>,
    /** When it came to wait (milliseconds since the epoch), which orders Needs you across machines. */
    val at: Long = 0,
    /** The session whose tree asked: [agent] itself, or the root of the child that asked. */
    val session: String = agent,
    /** The child that asked, by its title; empty when the session asked itself. */
    val child: String = "",
    /** The machine [session] lives on: where the request waits for a caller of another machine's. */
    val sessionMachine: String = machine,
    /** The call laid out, one entry per argument of the tool, as text: never the call's JSON. */
    val arguments: List<Argument> = emptyList(),
    /** The control that gives what the card leaves out, which says how much; empty when it is whole. */
    val missing: String = "",
    /** The words its card says, by the name its machine gives them: an answer is to these. */
    val words: String = "",
    /** A workspace's removal: what it would lose and what it leaves there, by cause, the first lines its card shows. */
    val losses: List<Loss> = emptyList(),
    /** All of it, for the confirmation. */
    val allLosses: List<Loss> = losses,
    /** Its machine left something out of it: the lines above are not all. */
    val cut: Boolean = false,
) {
    /** A removal that holds work saved nowhere else: allowed from its confirmation alone. */
    val loses: Boolean get() = losses.isNotEmpty()

    /** A proposal to write a connection: what it would write is read on a computer, as in the window. */
    val proposesAConnection: Boolean get() = tool == "connections" && kind == "action"
}

/** What a removal loses or leaves of one [cause] (empty for what says its own), under its [heading]. */
data class Loss(val heading: String, val cause: String, val lines: List<String>)

/** One argument of a call, laid out: its [name] and its [value] as text, line breaks kept. */
data class Argument(val name: String, val value: String)

data class AskOption(val label: String, val description: String)

data class AskQuestion(val question: String, val options: List<AskOption>, val multiple: Boolean)

/** A question of an agent's that waits for the user: [asked] is the number `agent.answer` names. */
data class Ask(
    val machine: String,
    val agent: String,
    val asked: Long,
    val question: String,
    val questions: List<AskQuestion>,
    /** When it was asked (milliseconds since the epoch). */
    val at: Long = 0,
)

/**
 * A picture of a message: its type, its bytes and the name shown for it. Any other file the user
 * attached is one with [file] (#2132): the machine writes it where the agent reads it.
 */
class Picture(val mime: String, val bytes: ByteArray, val name: String = "", val file: Boolean = false)

/**
 * A passage of the conversation the user quoted to answer it, and their [answer] (empty: the quote
 * goes alone); [agent] and [seq] are where it was written, the conversation and its entry; [agent] is
 * empty for a passage of a document, written in no message.
 */
data class Quote(val text: String, val answer: String, val agent: String, val seq: Long)

/** What the user answered to one question: the options chosen and the words written. */
data class Reply(val choices: List<String>, val text: String)

/**
 * The sessions of every machine under a project's name: one group, whichever machine runs them.
 * [routines] says what its routines hold (`Routines · 1 running · 1 result`), empty when nothing
 * runs and every result was opened: a routine's run is no row of [sessions] (#1893). [documents]
 * counts what its closed sessions handed, which [Phone.closedDocuments] lists.
 */
data class Project(val name: String, val sessions: List<SessionRow>, val routines: String = "", val documents: Int = 0)

/**
 * A project of a machine, where a new session can start: [last] is when its latest session there
 * last exchanged (milliseconds since the epoch), 0 while it has none.
 */
data class ListedProject(val machine: String, val name: String, val last: Long = 0)

/**
 * An agent a session can start on: [name] is what the machine takes, [title] what it is shown by;
 * [model] and [effort] are those the window starts a session on it with (none: the machine's
 * default); [warnings] what the user can act on first (a sign-in), as the window says it;
 * [limits] the usage limits of its account on that machine, empty for one that gives none.
 */
data class StartAgent(
    val name: String,
    val title: String,
    val model: String? = null,
    val effort: String? = null,
    val warnings: List<String> = emptyList(),
    val limits: List<StartLimit> = emptyList(),
)

/**
 * One window of an account's usage limits: how much of it is used ([said], `5-hour limit: 67%
 * used`) and when it resets (milliseconds since the epoch), when its agent says it.
 */
data class StartLimit(val said: String, val resetsAt: Long? = null)

/** A workspace of the project, and whether a session can start there now. */
data class StartPlace(val workspace: String, val ready: Boolean)

/**
 * A repository a new workspace takes: its [path], what it is named by ([label]) and what its base
 * field proposes while it is empty ([rule], `base: main, else master`).
 */
data class StartRepository(val path: String, val label: String, val rule: String)

/** A workspace whose events the phone saw: [state] is `preparing`, `ready` or `failed`. */
data class WorkspaceState(val machine: String, val project: String, val name: String, val state: String)

/**
 * What the New session sheet offers for a project, with the window's defaults: the [agents] (the
 * one chosen [agent], empty when none can start a session, and then [whyNone] says why), the
 * [mode], and the workspaces ([places]; the project's folder is none of them).
 */
data class StartChoices(
    val agents: List<StartAgent>,
    val agent: String,
    val mode: String,
    val places: List<StartPlace> = emptyList(),
    val whyNone: List<String> = emptyList(),
    /** What a new workspace's form asks the base of. */
    val repositories: List<StartRepository> = emptyList(),
)

/**
 * A session to start in [project] of [machine], as the window's composer starts one: in
 * [workspace] (none for the project's folder), on [agent] with [model] and [effort] (none for the
 * machine's defaults), in [mode], with its first [message].
 */
data class NewSession(
    val machine: String,
    val project: String,
    val workspace: String?,
    val agent: String?,
    val model: String?,
    val effort: String?,
    val mode: String,
    val message: String,
)

/** A device of the user's list. [you] marks this phone. */
data class Member(
    val name: String,
    val role: String,
    val icon: String,
    val colour: String,
    val you: Boolean,
    val addedBy: String,
)

/** The hub a pair code names: what the phone shows before it sends anything. */
data class HubCard(val url: String, val fingerprint: String)

/**
 * What a runner told this phone through the hub (`docs/remote.md`, "Notifications"): [kind] is
 * `request`, `question`, `report` or `failure`, [notification] the runner's number for it, [session]
 * the session it is about (empty for none), [title] and [excerpt] the runner's words. For a request,
 * [request] is the one Allow and Deny answer, 0 while none waits.
 */
data class Notice(
    val machine: String,
    val notification: Long,
    val kind: String,
    val session: String,
    val title: String,
    val excerpt: String,
    val request: Long = 0,
    /** The words of the request as it was told: what Allow is to; empty when they are not known. */
    val words: String = "",
    /** What the runner says may be answered from it: [choices] are a question's, a button each. */
    val allows: Boolean = false,
    val denies: Boolean = false,
    val choices: List<String> = emptyList(),
    /** The button of the field the user writes in, none when empty, and what the field says while it is. */
    val written: String = "",
    val placeholder: String = "",
    /** The question of [session] they answer; 0 for a bot's message, which they are sent back to. */
    val question: Long = 0,
)

/** A notice the runner dismissed: answered or seen elsewhere. */
data class Dismissed(val machine: String, val notification: Long)

/** What the screens draw, whole. [role] is empty until the phone is a member of a hub's list. */
data class PhoneView(
    val role: String = "",
    val name: String = "",
    /** Empty while the hub's session is open, else why it is not. */
    val hub: String = "",
    /** Whether the core dials the hub again: [hub] says why the last session or dial failed. */
    val reconnecting: Boolean = false,
    val machines: List<Machine> = emptyList(),
    /** The user's bots, of every machine, the oldest first: they head Sessions. */
    val bots: List<Bot> = emptyList(),
    val projects: List<Project> = emptyList(),
    /** Every project of every machine, where a session can start: the most recent first. */
    val listed: List<ListedProject> = emptyList(),
    /** The workspaces whose events came: what says a workspace just made is ready. */
    val workspaces: List<WorkspaceState> = emptyList(),
    val members: List<Member> = emptyList(),
    val said: List<String> = emptyList(),
    /** What the user wrote in documents and no machine took, the first set aside first. */
    val asides: List<DocumentAside> = emptyList(),
    /** Moves with what the machines list of the documents: what [Phone] says of them is asked again. */
    val documentsChanged: Long = 0,
    /** The conversation the page on screen follows, none when no page is. */
    val conversation: Conversation? = null,
    /** What waits for the user's Allow or Deny, and the questions that wait for an answer. */
    val requests: List<Request> = emptyList(),
    val asks: List<Ask> = emptyList(),
    /** The tunnels held to the runs of the machines, oldest first. */
    val tunnels: List<Tunnel> = emptyList(),
    /** The tunnels that ended, the newest last. */
    val tunnelsEnded: List<TunnelEnd> = emptyList(),
    /** What the runners told and is not dismissed, the newest last: each is drawn once. */
    val notices: List<Notice> = emptyList(),
    /** The notices dismissed since the core started, the newest last. */
    val dismissed: List<Dismissed> = emptyList(),
) {
    val joined: Boolean get() = role.isNotEmpty()
}

/**
 * Why the core could not do what it was asked: a sentence for the user. [gone] says that what was
 * answered is no longer waiting (decided already, or not on the machine): its card folds.
 * [unanswered] says that no answer came: it may have been done.
 */
class PhoneException(val why: String, val gone: Boolean = false, val unanswered: Boolean = false) : Exception(why)

/**
 * The core as the screens see it (`docs/remote.md`, "The Android app"): the module's own types, never
 * the generated bindings. [RealPhone] is the real core behind it; the screens' tests play it.
 */
interface Phone {
    /** The view as it is now. */
    val view: PhoneView

    /** The view as it changes, while collected: connected to the hub, linked to each machine. */
    fun views(): Flow<PhoneView>

    /** The hub a pair code (scanned or pasted) names; refused with a sentence when it is none. */
    fun card(code: String): HubCard

    /** Pairs with the hub as [name] with [role] (`controller` or `viewer`). */
    suspend fun join(code: String, name: String, role: String)

    /** Removes this device from the user's list. */
    suspend fun leave()

    /** Follows the conversation of [agent] of [machine]: in the view while it is on screen. */
    suspend fun follow(machine: String, agent: String)

    /** The page before the oldest messages held. */
    suspend fun older(machine: String, agent: String)

    /** The page is left: nothing of it is kept. */
    fun unfollow()

    /** A message of the user, with pictures and the passages it quotes in order, as the window's composer sends it. */
    suspend fun send(
        machine: String,
        agent: String,
        text: String,
        pictures: List<Picture>,
        quotes: List<Quote> = emptyList(),
        seen: List<Long> = emptyList(),
    )

    /** A message of the user to the bot [bot] (`bot.send`), as [send] sends one to a session. */
    suspend fun sendBot(machine: String, bot: String, text: String, pictures: List<Picture>, quotes: List<Quote> = emptyList())

    /** The picture of a bot whose look is one: a 128 px square PNG. */
    suspend fun botPicture(machine: String, bot: String): ByteArray

    /** The bot's settings (`bot.show`), as the window's Settings reads them. */
    suspend fun botSettings(machine: String, bot: String): BotSettings

    /**
     * Changes what [changes] says of the bot (`bot.set`): its settings, its default, its "Show its work".
     * False when its machine, of before what a face wears, kept a part only of the face given.
     */
    suspend fun setBot(machine: String, bot: String, changes: BotChanges): Boolean

    /** The bot's notebook, read only (`bot.notebook`). */
    suspend fun botNotebook(machine: String, bot: String): String

    /** The entries of the bot's own memory (`memory.list`). */
    suspend fun botMemory(machine: String, bot: String): List<MemoryEntry>

    /** Removes the memory entry [id] (`memory.remove`). */
    suspend fun removeMemory(machine: String, id: String)

    /** Removes the bot (`bot.remove`): its conversation, its settings and its own memory go. */
    suspend fun removeBot(machine: String, bot: String)

    /** Pauses what the bot listens to as [listen] (`bot.listen_pause`), or resumes it (`bot.listen_resume`). */
    suspend fun pauseListen(machine: String, listen: Long, paused: Boolean)

    /** Removes what the bot listens to as [listen] (`bot.listen_remove`). */
    suspend fun removeListen(machine: String, listen: Long)

    /** The document [document] of [machine] as it says now, or its last copy while that machine does not answer. */
    suspend fun document(machine: String, document: String): DocumentText

    /** What [query] finds of the documents, the sessions and the bots of every machine, in the window's order. */
    fun find(query: String): List<Found>

    /** The documents the closed sessions of [project] handed, on every machine, the last changed first. */
    fun closedDocuments(project: String): List<KnownDocument>

    /** The document [document] of [machine] as the machines list it; none once it is removed. */
    fun knownDocument(machine: String, document: String): KnownDocument?

    /** Whether [machine], which answers, has no document [document] any more. */
    fun documentIsGone(machine: String, document: String): Boolean

    /** The document [quote], a passage of a message of [agent], was quoted from; none when it was of none. */
    fun quotedDocument(machine: String, agent: String, quote: String): QuotedDocument?

    /** Which of the passages drawn of a document that says [text] hold [passage], quoted from it; none when it changed since. */
    fun quotedAt(text: String, passage: String): IntRange?

    /** The sheet that sends a document to a ticket or a pull request, as it is now. */
    val documentSending: DocumentSend

    /** The same, each time it changes. */
    fun documentSendings(): Flow<DocumentSend>

    /** Asks where [read], a document of [machine], goes: in its project, or in the one chosen first when it is a bot's. */
    fun sendDocument(machine: String, read: DocumentText)

    /** What [query] finds of what the sheet asks: the projects, or the tickets and pull requests of one. */
    fun sendFound(query: String): SendFound

    /** A row found is chosen. */
    fun sendChoose(key: String)

    /** The user confirmed the text shown: it goes, once, however often this is asked. */
    fun sendPost()

    /** What could not be read is read again. */
    fun sendAgain()

    /** The step before, or the sheet closed from the first. */
    fun sendBack()

    /** The sheet is closed; a comment on its way goes on. */
    fun sendClose()

    /** [DocumentSend.said] was said. */
    fun sendHeard()

    /** Removes the document [document] of [machine] for good, with its versions: a machine that is off refuses. */
    suspend fun removeDocument(machine: String, document: String)

    /** The version [number] of a document [against] another, what changed marked in it. */
    suspend fun documentVersion(machine: String, document: String, number: Long, against: DocumentAgainst): DocumentCompared

    /** Takes the other words of the passage [choice] both wrote ([take]), or keeps the user's. */
    suspend fun choosePassage(machine: String, document: String, choice: Long, take: Boolean): Boolean

    /** Puts the version [number] of a document back: the number of the new version, 0 when its machine does not say it, null while it waits for that machine. */
    suspend fun restoreDocument(machine: String, document: String, number: Long): Long?

    /**
     * The user made [words] of the passage [place] of [from], the text they read of the document [title]:
     * kept on the phone as this returns, then sent to its machine whatever page is open.
     */
    suspend fun correctDocument(machine: String, document: String, title: String, from: String, place: Int, words: String): DocumentCorrection

    /** The document as it said [from], the text a passage typed before the app went is written in. */
    suspend fun documentTypedIn(machine: String, document: String, from: String): DocumentText

    /** What became of the correction [write], once it is known. */
    suspend fun correctionSettled(write: Long): DocumentSettled

    /** [words] typed in the document [title] and not saved, which nothing takes any more: among [PhoneView.asides]. */
    suspend fun setWordsAside(title: String, words: String, why: String)

    /** The user let the words [aside] go. */
    suspend fun letAsideGo(aside: Long)

    /** The answers to the ask [asked], one per question. */
    suspend fun answerAsk(machine: String, agent: String, asked: Long, replies: List<Reply>)

    /** A message to the bot [bot] written in a notification, sent again under the same [delivery] when no answer comes. */
    suspend fun reply(machine: String, bot: String, text: String, delivery: String)

    /** The notification of [machine] is read: the user answered it from the phone's. */
    suspend fun readNotice(machine: String, notification: Long)

    /** Allow ([allow]) or Deny for the request [number] of [machine]; an Allow from a card is to its [words]. */
    suspend fun answer(machine: String, number: Long, allow: Boolean, words: String? = null)

    /** Allows the removal [number] of [machine] with what its card, which says [words], says would be lost. */
    suspend fun allowDiscarding(machine: String, number: Long, words: String)

    /** The request [number] of [machine] whole, as text: what the card that says [words] left out. */
    suspend fun wholeRequest(machine: String, number: Long, words: String): String

    /** Puts the session's tree in `ask`, `auto` or `full`. */
    suspend fun setMode(machine: String, agent: String, mode: String)

    /** Pins the root session (`agent.pin`), never closed for inactivity, or unpins it; a child is refused. */
    suspend fun pin(machine: String, agent: String, pinned: Boolean)

    /** Whether [agent], a session or a bot at its usage limit whose page is followed, goes on by itself at the reset (`agent.quota_resume`). */
    suspend fun quotaResume(machine: String, agent: String, resume: Boolean)

    /** It tries at once with what waits for it (`agent.quota_try`). */
    suspend fun quotaTry(machine: String, agent: String)

    /** The line of a limit near is closed, on the page followed: for every session of its account until that reset, on this phone. */
    fun closeLimit()

    /** What a new session in [project] of [machine] can start on, with the window's defaults. */
    suspend fun startChoices(machine: String, project: String): StartChoices

    /**
     * Starts [session] through the window's own method, on its project's machine: the id of the
     * session started, which is under its project at once. Refused with the machine's sentence.
     */
    suspend fun start(session: NewSession): String

    /**
     * Makes the workspace [name] of [project] on [machine] as the window's New workspace form does:
     * [branch] none for the machine's own, [bases] the bases typed by repository path. Its name; it
     * is preparing until [PhoneView.workspaces] says it is ready. Refused with the machine's sentence.
     */
    suspend fun createWorkspace(machine: String, project: String, name: String, branch: String?, bases: Map<String, String>): String

    /** Stops the turn the session runs; the agent stays. */
    suspend fun stop(machine: String, agent: String)

    /** The bytes of a picture of the conversation, by name. */
    suspend fun picture(machine: String, agent: String, name: String): ByteArray

    /** The file of a message's path ([FileLink.shown]), copied whole from its machine to [to], a file of the app's. */
    suspend fun file(machine: String, agent: String, shown: Long, to: String)

    /**
     * Opens [url], an address of [machine] (`localhost…`), through a tunnel: [run]'s own address
     * when a run is named, else the run that serves the port the link writes. A tunnel held to the
     * same run and use is the one answered. [browser] says the address goes to the user's browser
     * (its tunnel ends by itself after ten minutes with no connection), not to the app's own web
     * view (whose panel closes its tunnel). The machine decides what it reaches and refuses with a
     * sentence ([PhoneException]).
     */
    suspend fun openAddress(machine: String, run: String?, url: String, browser: Boolean): OpenedTunnel

    /** Closes the tunnel [tunnel]. */
    fun closeTunnel(tunnel: String)

    /**
     * The time that stands over a message of the user's on a bot's page, said at [at], the one
     * before it said at [before], read at [now] on the clock of [zone], of [twelve] hours or of
     * twenty-four: null when they are close. The window's rule and its words.
     */
    fun timeBetween(before: Long, at: Long, now: Long, zone: ZoneId, twelve: Boolean): String?

    /** The time over a message a bot told, said at [at], read as [timeBetween] reads. The window's words. */
    fun timeSaid(at: Long, now: Long, zone: ZoneId, twelve: Boolean): String

    /** The line of the wait [kept], read as [timeBetween] reads. The window's words. */
    fun limitSaid(kept: LimitKept, now: Long, zone: ZoneId, twelve: Boolean): String

    /**
     * What the bar [bar] ([Conversation.limit]) says, read as [timeBetween] reads: null for nothing. [whom] is
     * whom what came waits for, a bot by its name, empty for a session. The window's words.
     */
    fun limitBarSaid(bar: String, whom: String, now: Long, zone: ZoneId, twelve: Boolean): LimitBarSaid?

    /** What the list says of the limits [waiters] wait on: one line for each two or more wait on, and what each row says. */
    fun limitsSaid(waiters: List<LimitWaiter>, now: Long, zone: ZoneId, twelve: Boolean): LimitsSaid

    /** What the row of [listen], of the bot named [bot], says at [now], on the clock [timeBetween] reads. */
    fun listenSaid(listen: Listen, bot: String, now: Long, zone: ZoneId, twelve: Boolean): ListenSaid

    /** Whether [url] names the machine it is read on: it opens through a tunnel, any other as it is. */
    fun isLocal(url: String): Boolean

    /**
     * Keeps the core connected, whichever screen is on, until the returned handle is closed: the
     * foreground service that keeps a tunnel for the user's browser holds it, since the app is
     * then in the background and its screens no longer collect [views].
     */
    fun keepConnected(): AutoCloseable

    /** Android says the network changed: a hub the core dials again is dialled at once. */
    fun networkChanged()
}
