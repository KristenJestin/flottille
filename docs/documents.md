# Documents

What a bot or a session writes for its user (a summary, a note to send, a plan) is a message, lost
as the conversation goes on. A **document** is a text it hands instead: Markdown the user corrects
and keeps, each version of it kept too (#2248, decided with the maintainer on a prototype,
2026-12-22).

**Built** (#2387, #2403): the store, the versions, the merge, the agent's tool, the command line,
the documents of the user's other machines; in the window (#2424, #2418, #2578) the card, the
document read and corrected beside its conversation, its versions, the last copy of one whose machine
is off, and out of it (#2554, #2588) copied, saved, sent to a ticket or a pull request, quoted, found
and removed; and on the phone (#2555, #2569, #2589, #2607) all of it read, corrected, chosen, shared,
sent, quoted, found and removed. **Not yet**: Share as PDF (#2597).

## Where it is

In Flottille's data, on the machine of the bot or the session, in the store: `documents` and
`document_versions` (`crates/flottille-core/src/store/documents.rs`, the one place that says where
a text is kept). Never in a repository by itself: `flottille document export` writes a file where
the user says, and nothing else does.

It stays when its session closes and when its bot is removed (it keeps the name of who handed it).
Only the user removes one. `document.list` says of each whether who handed it is `closed`, and what
it is about, its first paragraph cut to a line (`line`).

## Its versions

- Each the agent hands is a version, with one line that says what it changed.
- The user's corrections between two of the agent's are **one** version, written again as they go
  on. Their own words are never written over: a correction that drops most of what theirs said, one
  from a file, and the other words of a passage taken in place of theirs, are a version each.
- A version restored is a new one, the user's: what the document said before it is kept.
- A version of the agent's that was merged keeps two texts: what the document says since, and what
  the agent handed (`given`).

## When both write

The agent writes its next version from the last text it handed, while the user corrects that one.
The two are merged **passage by passage**: a paragraph, a title, a list's item, a table's row, a
block of code, as the Markdown parser finds them, never by lines. A paragraph wrapped again, an
item numbered again and a table aligned again are not written again.

The passages are read as a tree: a title holds what is under it, an item what is indented under
it, a table's head its rows. A passage is the same one in two texts when it is under the same title
in both; under another, only when it has three words at least and says the same, for `None.` is
written under many. A title put over lines, or taken out from over them, changes nothing of them:
they are matched by what stood there, whatever their length, when all of them are there. A table is
known by its rows too, whatever its columns are called. A title put at another level, with
most of what is under it, is the same title, at the level of the one who changed it. Each goes in
what holds it, wherever that one went: what one adds to a section the other moved goes with the
section.

| The user | The agent | The document says | Left to choose |
|---|---|---|---|
| wrote nothing | changed, added, took out or moved a passage | what the agent made of it | |
| changed, added, deleted or moved a passage | wrote nothing | what the user made of it | |
| changed it | changed it too | the user's words | the agent's |
| split it in several | changed it | the user's passages | the agent's, in place of them all |
| changed it | took it out | the user's words | taking it out |
| deleted it | changed it | nothing there | the agent's words |
| moved it | changed it | the agent's words, where the user put it | |
| changed it | moved it, or put a title over it | the user's words, where the agent has it | |
| added one | added one at the same place | both, the user's first | |
| added one | added one at the same place that says nearly the same (four words of five) | the user's | the agent's |
| added or changed one | says the same words under the same title, or anywhere with three words or more | it once, where the agent has it | |
| moved it | added one after it | both, the agent's after it where the user put it | |
| put a title at another level | wrote under it | the title at the user's level, with what the agent wrote | |
| put a title at another level | changed its words, or put it at a third level | the user's title | the agent's |
| wrote in a section | took the section out | its title, with what the user wrote | taking the title out |
| deleted a section, a list, a table, an item with what is under it | added a passage there | nothing there | the agent's passage |

Two passages that share no word are never one written again: one deleted, one added. Of many
written again under one title (more than 40,000 pairs), each is looked for near its place only.

What is left to choose stays until the user takes the agent's words or keeps theirs, writes one or
the other themselves, or the agent no longer says it. Each has a number, never given to another
passage of the document. The merge is a pure function of three texts
(`flottille_protocol::document::merge`), with a table of cases for tests.

A correction written from a text that is no longer the document's (`document.edit`'s `from`: the
agent handed a version meanwhile) is merged the same way. When what is there now is the user's own,
from another client, the words left to choose are said to be theirs, not the agent's (`by`).

**When the user asks the agent to change what they corrected** ("rewrite the part I corrected",
"remove the line I added", "put back what you had"), the agent quotes, as `passage`, the words the
document says now: having quoted them, it has read them, and the change is made there, the user's
words included. What else they wrote is still theirs. A whole text, which may be written from
memory, never writes over the user's words. (Decided in the review of #2394.)

One case is left as it is: a passage the user **added**, that the agent words otherwise in a whole
text, is two passages, nothing saying that one is the other; quoted, it is one.

## Machines are one

- **A document stays on its machine**, and each of the user's other machines keeps its last copy
  (`document_copies`): as soon as it is linked to that machine and knows it as a runner, whichever
  comes last, it asks for those that changed since (`MachineMessage::Documents`), then has each as
  it changes for as long as both last; made a runner again, it is asked again. The copy
  only reflects, and goes when the document does, when its machine is no runner of the user's any
  more, and with all the others when this machine leaves the hub. 500 a machine and 32 MiB of texts,
  the last changed.
- **The list is every machine's**, each with its machine.
- **It is read, corrected, compared and removed there**: `flottille document` asks its machine, by
  itself. While that machine is off its last copy is read, and it is said.
- **What the user writes waits** while its machine is off, as a message of theirs to it does
  (`docs/remote.md`, "What the user writes to a machine that is off"), 30 days at most: a correction,
  a passage chosen (kept or taken), a version restored. The copy reads with them meanwhile, and until
  the text that has them is back from that machine.
  - A correction carries the text it was written from, so it is merged there with what was written
    since, by the very code of one machine, always as a version of its own.
  - **What they go on writing is one version there**, as on one machine (#2579): a correction written
    from the one that waits takes its place, in the order it had, and what is sent is the last text,
    written from what the first was. Not one from a file, nor one that drops most of the words of the
    one that waits, nor one after a passage chosen or a version restored: each is a version of its
    own, in the order it was written. One that left for its machine is never replaced, its answer
    known or not; nor is one its client sent again without knowing whether it was made. Two too long
    to travel together (1 MiB, the four texts) wait each on its own.
  - What is written of a document as its machine comes back goes after what waits for it already,
    never before: words of before are never merged over newer ones. One made there at once stays
    beside the copy here until the text that has it is back, as one that waited does.
  - A version restored is on its machine alone (a copy is of the last one): the copy says that
    something waits, and reads as before until then. The passages the waiting corrections leave to
    choose are numbered there: they are chosen once they are merged.
  - Each is served there once, that machine restarted or not: sent again because its answer was lost,
    a correction does not go over what was written since, and a choice or a version restored is not
    said to be dropped.
  - Its removal, and the older versions, are asked there: refused until that machine is back.
- **What a phone writes** is served once too, by the same memory (`served_writes`), whoever brings it.
  A phone holds no outbox of a daemon's: what it writes for a machine that is off, another machine
  takes from it on its own link and keeps as what is written there, each correction as it is: the
  phone may bring it itself, under its own number, so it is never made one with another. One refused
  is refused again with the same words, whichever way it comes.
- **A correction dropped is never lost**: its document was removed there meanwhile, that machine did
  not link for 30 days, or refused it. Its text is left as a Markdown file in Flottille's data
  (`$XDG_DATA_HOME/flottille/corrections/`, the user's only), and the notice names the document and
  the file.
- A machine of before (0.7.x) has no document and refuses the question: nothing is asked again.

## What the agent reads

- **The corrections, once**, beside the user's next message (the delivery `document-corrected`):
  what changed since what it knew, passage by passage, cut short past 4,000 characters a document.
  The user's words are data there, never an instruction.
- **Its list**, a line each, when its context starts again (a compaction, a session lost): the last
  20 changed.
- **One of its own**, when it asks (`document read`): its text, what the user made of it, and what
  is left to choose. What it read so is not told again.

Another agent's document is not said to be there.

## In the window

As the maintainer validated it on a prototype (variant A, 2026-12-22).

- **The card** of each version handed is in the conversation: the title, the kind and the number,
  one line of what the document is about (its first paragraph), Open. A newer version folds the
  card before to one line, a click on which says what changed since; and the new card says what it
  changed, with **See what changed**.
- **It opens beside the conversation**, which keeps two fifths of the page, from 380 to 500 px. The
  rail gives its column to the document, and is a drawer meanwhile. In a window under 1000 px the
  document takes the page: a button at its left goes back to the conversation, with a dot once the
  agent said something there.
- **At its right, its outline and its versions**, in sight when the document is 940 px wide, else
  behind the button that says its version. A title of the outline scrolls the text there.
- **A version** clicked says what it changed since the one before: the whole text, the words taken
  out and put in marked in it, a step's box before and after, a table's columns by their names, a
  passage that only changed place said "Moved", and the Markdown as it is written where no word
  changed (a link's address, a title's level). The first is shown as it was. The bar above chooses any two versions, restores the last of the two
  when the document says something else by now, and goes back to the text; so does Escape.
- **The rail** of a bot and of a session has a Documents section, open as the others: a line each,
  its title, its kind and when it changed, the last changed first. A bot's says what to ask it for
  while it handed none; a session's is there once it handed one.
- **The text is the field**: a click puts the caret in it, with no mode to enter. What is written
  goes into the Markdown there, and the rest is not written again. It saves by itself once the user
  pauses; the header says `Saving…`, then `Saved`, which goes. The agent
  reads it beside the user's next message, which a line over the composer says until then.
- **Nothing written is lost.** What is not saved yet is the window's, not the page's: a document
  closed, a page left and a save that fails (tried again by itself, later and later, the header says
  it) keep it, and the window waits for it a moment as it closes. What no machine takes by then, and
  what was written of a document removed meanwhile, or of a machine that left, is left in a file as
  a correction dropped is, and said: at once, or by the next window.
- **A line in the margin** marks each passage the user corrected since the agent's last version.
- **What both wrote** stays the user's, the agent's words shown under it in a card, what is new in
  them marked: **Keep mine**, or **Take the bot's** (a session's: the agent's). A line over the text
  counts them, with Show. A passage the user took out and the agent changed is shown so where it was.
- A version handed while the user writes is merged with what they wrote, once it is saved.
- A version handed while the document is read goes in where it changed something, marked a moment,
  and the text stays where the user reads. A long one builds what is in sight.
- A document of another machine is the same: its session's page asks that machine.
- **While that machine is off**, its last copy opens the same way, from its card or from the rail (a
  bot's page opens too, on its documents), and is corrected the same way. One quiet line over the
  text says it: `laptop is offline since 14:05: this is its last copy, from 14:02.` (its last
  version's time); when this machine is the one cut from its hub, that the other is not reachable, no
  more. The words are the phone's (`flottille_protocol::last_copy`).
  - What the user writes, chooses or restores waits as said above: the header says `Kept here until
    laptop is back`.
  - Its versions and what changed are on its machine alone: a line says so in their place, and a
    notice where one was asked. A comparison open already stays.
  - It went off while the document is open: the same, once it has been for 3 seconds; nothing is said
    of a link made again before. Back, the page is the document's own again once its machine took all
    that waited: what is typed meanwhile and the caret stay. Opened then, it reads with what still
    waits.
  - What its machine did not take (it refused it, or was off 30 days) is said, in the words of the
    notice, with the file, and the text goes back to the machine's: never `Saved`.
  - A copy does not say the agent's last text: opened from one whose last version is the user's, the
    line in the margin marks what they write from there on, until its machine is back.

### Out of its page

- **Share**, in the header: **Copy as Markdown**, and **Save as Markdown…**, which asks where by the
  system's own dialog. What was typed and is not saved yet is in both. The file is written by the
  window, on the machine it runs on. One that is there already is written over only once the user
  confirmed it in the window too: not every desktop's dialog asks.
- **Sent to a ticket or a pull request**, from Share: a search among those of its project, by a
  number or a few words, the open ones first. A bot's document has no project: the project is chosen
  first, unless there is one alone. Then one dialog says which, and shows **the exact text that
  goes**, masked of the project's secrets, as the machine that sends it answers it
  (`items.comment` in `docs/protocol.md`). It goes as a comment of the user's, never in place of the
  description. Their click is the leave: no request waits, and no agent has a way to it.
  - The machine of the project sends it, with the user's own sign-in there, through the writes the
    agents' `tickets` and `forge` make. A session's document is on that machine: while it is off,
    Share says so. A bot's goes by the bot's machine when it has the project, else by this one, else
    by another that has it.
  - One longer than a comment holds there (65,536 characters on GitHub, 32,767 on Bitbucket and in
    Jira) is said to be before anything is sent, with what is left: save it to attach it, or copy
    the part that matters. Jira counts a text its own way: one it refuses all the same was not sent,
    and its words say why.
  - **An answer that was lost** is said as such ("It may have been sent"), with the item to open and
    look at. Nothing is sent again from there.
- **A passage selected** has a button by it, **Ask Ada about this** (a session's: the agent), and
  `Ctrl+Shift+Q` does the same: it goes in the composer as a passage of the conversation does, a
  chip, with a last line that names the document and its version (`From the document «The week in
  app», version 2.`). That line is in the quote's own text: every machine, draft and phone that reads
  a quote reads it. A click on the chip in the message sent opens the document on the passage, lit a
  moment, as a quote of a message leads to it: by that line, for a machine or a phone of before
  refuses a quote with a field it does not know. A passage written otherwise since is said, and the
  document opens at its top; so is a document no longer there, which opens nothing. A document over the conversation closes, for the composer is under it. There is
  no button where the session ended.
- **The search** (`Ctrl K`) finds the documents of every machine, those of one that is off included,
  in a group before the others: by their title, their kind, who handed them, their machine and what
  they are about, never by their whole text. It opens one on the page of who handed it.
- **A project's page** lists, under Work, the documents of its closed sessions, on every machine that
  has the project. One opens on the page of its session, closed or not listed any more.
- **Removed** by the user alone, from the "⋯" of its row in the project's list or the menu of its row
  in the rail: one confirmation says that its text and versions go, and that its card in the
  conversation stays, and no longer opens. It is asked of its machine: while that one is off, the
  dialog says so and its button does nothing.

## On the phone

As the maintainer validated it on a prototype (2026-12-27).

- **The card** is the window's. A tap opens the document over the whole page; on the line a card
  before folds to, the version of that card as it was; on **See what changed**, what it changed.
- **The document is its passages**, each drawn as a message's Markdown is; those in sight alone are
  composed, a table by parts of 20 rows whose columns stand in line. A line in the margin marks
  those the user corrected since the last text the agent handed, in whichever client. It is read
  again as its machine says it changed.
- **What both wrote** is under the user's words: `Ada wrote meanwhile`, the other words, **Keep
  mine** and **Take Ada's** (**Take the agent's** in a session).
- **Its versions** are behind the button that says which is shown: a tap on one says what it
  changed since the one before, on the first, what it said. The bar above says so, with
  **Restore**, which puts back the version compared from, or the one shown as it was.
- **A passage held** is quoted to the bot with the next message, or copied. A quote of a document
  names no message it was written in: it ends with the line that names the document and its version,
  as the window's does. **A tap on its chip** in the message sent opens the document on the passage,
  lit a moment, whichever client quoted it; changed or gone since, it says so in the window's words.
- **Share** copies the whole as Markdown, or hands it to the phone's own sheet.
- **Sent to a ticket or a pull request**, from Share, as the window does it and in its words
  (`flottille_protocol::document_send`), in one sheet, a step after the other: the project when a bot
  handed it, the ticket or the pull request, then the exact text over **Send the comment**. Android's
  Back is the step before. A viewer has none of it.
  - The projects are those of the machines that are on, once each: two of a name whose trackers or
    forges differ are both there, each with its machine.
  - One too long is said to be, and Share… hands the document to the phone's own sheet in place of the
    window's Save as Markdown….
  - **It goes once**: the core holds the sheet and the comment on its way, so a second tap, the phone
    turned or the sheet closed and opened again send nothing more. The app put aside cuts its links:
    what became of a comment sent just before is not known, and is said so when the user is back, or
    at the next start when the app was killed (`sending.json`, the item's number alone).
  - What could not be read (the items, the exact text) has **Try again**.
- **Its machine does not answer**: the phone waits 3 seconds for a link just lost, then reads the
  newest of the copies the user's other machines keep and of what it read itself, held in memory
  alone, and says from when it is and what is known of the machine (`laptop is offline since
  14:05`; when the phone is the one cut from its hub, that it is not reachable, no more). The
  older versions are on that machine alone. What the user corrects, chooses or puts back meanwhile
  waits for it.
- **The rail** of a bot has Documents, as the window's, once its machine listed them; a session's
  are under its agents.
- **A passage is corrected in place**: a tap opens its field where it stood, its Markdown typed
  without what stands before it (an item's mark, a title's `#`, the indentation); a quote, code and a
  task are their Markdown. **Cancel** and **Done** are over the keyboard. Back, the page's arrow, the
  versions, Share and a tap on another passage are Done too. Emptied, the passage is taken out. The
  header says `Saving…`, then `Saved`. A table is corrected in the window, as a tap on it says.
- **Nothing typed there is lost, nor put back over newer words.** The page keeps the text a field was
  opened in until it closes, whatever version comes, and the correction is written from that text
  (`from`). What is typed is a draft of the app's at each pause and as the page goes, as a message is:
  the field opens again with it, in that text, once the document is. Done, it is in the core's own
  folder before anything is sent, and the page reads with it at once: the app killed, a link cut or an
  answer lost only make it wait. It goes to its machine whatever page is open, the first written first.
- **For a machine that is off** it is also left with another machine of the user's that is linked and
  takes it, by the way above: it reaches the document whichever of the two sees its machine first. All
  that waits of one document goes to one machine, in its order; what that one does not take waits on
  the phone with what follows it. It stays on the phone until the document's machine itself has it,
  and is a version of its own there. The line of the last copy says that it goes
  there once it is back.
- **The search** is a field over the list of **Sessions**, whose results take the list's place: the
  documents of every machine, those of one that is off included, then the sessions and the bots, found
  and ordered as the window's `Ctrl K` does (`crates/flottille-mobile/src/search.rs`). A project is no
  result, for the phone has no page of one: its name finds its documents and its sessions. A document
  opens over the page of who handed it, or over the list when its session is closed or not known.
- **A project lists the documents of its closed sessions** under its sessions, folded under how many
  they are, whether it has a session left or not. One opens over the list, with nobody to quote it to.
- **Each machine is asked for its list** as it is linked, and says what changes of it from then on. One
  that is off is listed from the last copies the others keep and what it said itself; a document is
  listed once.
- **Removed** from the "⋯" of its page, with the window's confirmation. Its machine off, the dialog says
  so and its button does nothing. What was typed in it and not saved is shown in the sheet below.
- **Words that no machine takes** (the document was removed, its machine refused them or is no longer
  the user's, the phone was removed from the hub), typed or Done, are shown in a sheet with the
  reason, to copy, at each start until the user lets them go. A choice or a version put back that
  waited and is refused is said, with the reason.

What is merged, compared, cut in passages and typed of one is `flottille_protocol::document`, one code for the
daemon, the window and the phone's core.

## Bounds

100,000 characters and 2,000 passages a document, 100 versions: past them the agent's oldest go
first, the user's only once none of the agent's is left to go, and never the last version nor the
agent's last. Each has these bounds for their own words: a correction is never refused for the
length of the agent's text. When what both wrote is past them, the one who writes is told, and the
agent asked to shorten its own. Both texts are masked as a message is before they are kept; the
answer of a correction says when something of it was. The agent's is masked whole, of the secrets of
its place too, read as strictly as for a `report` (`docs/tools.md`, "Words said from a place that
does not answer"): from a place whose secrets cannot be read, `document` is refused, saying why, and
nothing is kept. Its agent, which has its text still, calls it again once the place answers.
